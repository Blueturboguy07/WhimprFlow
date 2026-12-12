//! Local cleanup (owner decision, Dec 12, 2026): a small model on this computer, with no
//! account, no key, no cost and no network after its one-time download. Its quality is lower
//! than publik cleanup, so the person accepts that once before the first use
//! (`settings.local_cleanup_accepted`; the box does not come back).
//!
//! The parts:
//! - The model: one GGUF file, downloaded on first use from Qwen's own Hugging Face page
//!   (pinned commit, size and SHA-256), into the same models folder as the speech models.
//! - The worker (`whimpr-llm-worker`, next to the app's executable): a separate process that
//!   holds the model. It runs only while Local is the picked engine.
//! - [`clean`]: the cleanup call. The model's answer is used only when it kept every word that
//!   was said (`whimpr_core::cleanup::local`); else only filler sounds and stutters go. A
//!   computer that is too old or too slow gets the words as they were said, and the pill says
//!   why.
//!
//! The Hub follows [`LocalStatus`] on `whimpr://local-cleanup`.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};
use whimpr_core::cleanup::local::{build_local_messages, choose_local, rules_cleanup};
use whimpr_core::{CleanupContext, CleanupMode};

// ---- The model ---------------------------------------------------------------------------------

/// The local cleanup model. Qwen2.5 Instruct, Apache-2.0, GGUF Q4_K_M from Qwen's own Hugging
/// Face page, pinned to a commit. The same values are in .github/workflows/local-cleanup-eval.yml.
pub struct ModelInfo {
    pub name: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
    pub license: &'static str,
}

pub const MODEL: ModelInfo = ModelInfo {
    name: "Qwen2.5 0.5B Instruct (Q4_K_M)",
    file: "qwen2.5-0.5b-instruct-q4_k_m.gguf",
    url: "https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF/resolve/9217f5db79a29953eb74d5343926648285ec7e67/qwen2.5-0.5b-instruct-q4_k_m.gguf",
    sha256: "74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db",
    bytes: 491_400_032,
    license: "Apache-2.0",
};

const EVENT: &str = "whimpr://local-cleanup";

/// What the pill says when the words were typed as they were said because local cleanup was
/// too slow on this computer.
pub const TOO_SLOW: &str =
    "Local cleanup is too slow on this computer, so your words were typed as you said them.";

/// Where local cleanup is now. Serialized as `{"state": "...", ...}` for the Hub.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LocalState {
    /// The person has not accepted the lower quality yet.
    NotAccepted,
    /// Accepted; the model is not on this computer yet.
    NeedsDownload,
    Downloading { received: u64, total: u64 },
    /// The model is on disk and the worker is starting, or Local is not the picked engine.
    Idle,
    /// The worker is loading the model.
    Starting,
    Ready,
    /// This computer cannot run local cleanup. Local types the words as they were said.
    TooWeak { message: String },
    /// The download or the start failed. Try again.
    Failed { message: String },
}

#[derive(Debug, Clone, Serialize)]
pub struct LocalStatus {
    #[serde(flatten)]
    pub state: LocalState,
    pub accepted: bool,
    pub model_name: &'static str,
    pub model_bytes: u64,
    pub license: &'static str,
}

static STATE: Mutex<Option<LocalState>> = Mutex::new(None);
static WORKER: Mutex<Option<LocalWorker>> = Mutex::new(None);
static APP: OnceLock<AppHandle> = OnceLock::new();
static CANCEL: AtomicBool = AtomicBool::new(false);
static DOWNLOADING: AtomicBool = AtomicBool::new(false);
static STARTING: AtomicBool = AtomicBool::new(false);
/// Cleanups in a row that ran out of time. Two make the computer "too slow".
static SLOW_IN_A_ROW: AtomicU32 = AtomicU32::new(0);
/// Set when two cleanups in a row ran out of time (kept until the app restarts).
static TOO_SLOW_SEEN: AtomicBool = AtomicBool::new(false);

/// The models folder (the same as the speech models: it survives updates and reinstalls).
pub fn model_path() -> PathBuf {
    crate::asr_model::models_dir().join(MODEL.file)
}

/// Find the worker binary: next to the app executable (bundled), else the dev build dir.
pub fn worker_bin_path() -> Option<PathBuf> {
    let exe_name = if cfg!(target_os = "windows") { "whimpr-llm-worker.exe" } else { "whimpr-llm-worker" };
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let cand = dir.join(exe_name);
            if cand.exists() {
                return Some(cand);
            }
        }
    }
    // Dev fallback: `tauri dev` builds the app in `target/debug`, and `dev.sh` builds the
    // worker there too — check both profiles.
    let base = std::env::current_dir().unwrap_or_default();
    for profile in ["release", "debug"] {
        let dev = base.join("target").join(profile).join(exe_name);
        if dev.exists() {
            return Some(dev);
        }
    }
    None
}

/// `Err(message)` when this computer cannot run local cleanup at all.
pub fn machine_check() -> Result<(), String> {
    if worker_bin_path().is_none() {
        return Err("This copy of WhimprFlow has no local cleanup program. Install WhimprFlow again from publik.".into());
    }
    #[cfg(target_arch = "x86_64")]
    {
        // The worker is built for AVX2 + FMA + F16C (every Intel Mac that runs macOS 14 has them).
        if !(is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") && is_x86_feature_detected!("f16c")) {
            return Err("This computer's processor is too old for local cleanup, so with Local your words are typed as you said them.".into());
        }
    }
    if TOO_SLOW_SEEN.load(Ordering::SeqCst) {
        return Err(TOO_SLOW.into());
    }
    Ok(())
}

fn settings() -> whimpr_core::Settings {
    crate::hotkey::current_settings()
}

/// The state as it is on disk and in memory now.
fn computed() -> LocalState {
    if let Err(message) = machine_check() {
        return LocalState::TooWeak { message };
    }
    if !settings().local_cleanup_accepted {
        return LocalState::NotAccepted;
    }
    if DOWNLOADING.load(Ordering::SeqCst) {
        if let Some(s @ LocalState::Downloading { .. }) = STATE.lock().unwrap().clone() {
            return s;
        }
        return LocalState::Downloading { received: 0, total: MODEL.bytes };
    }
    if !model_path().exists() {
        if let Some(s @ LocalState::Failed { .. }) = STATE.lock().unwrap().clone() {
            return s;
        }
        return LocalState::NeedsDownload;
    }
    if WORKER.lock().unwrap().is_some() {
        return LocalState::Ready;
    }
    if STARTING.load(Ordering::SeqCst) {
        return LocalState::Starting;
    }
    if let Some(s @ LocalState::Failed { .. }) = STATE.lock().unwrap().clone() {
        return s;
    }
    LocalState::Idle
}

fn status_now() -> LocalStatus {
    LocalStatus {
        state: computed(),
        accepted: settings().local_cleanup_accepted,
        model_name: MODEL.name,
        model_bytes: MODEL.bytes,
        license: MODEL.license,
    }
}

fn set_state(next: LocalState) {
    *STATE.lock().unwrap() = Some(next);
    if let Some(app) = APP.get() {
        let _ = app.emit(EVENT, status_now());
    }
}

/// True when Local can clean up now or soon (accepted, the model on disk, the computer fit):
/// the Hub's "a local engine works" (`StatusReport::local_model_present`).
pub fn usable() -> bool {
    matches!(computed(), LocalState::Ready | LocalState::Starting | LocalState::Idle)
}

/// Call once the app runs: starts the worker when Local is the picked engine.
pub fn init(app: &AppHandle) {
    let _ = APP.set(app.clone());
    refresh();
}

/// Start or stop the worker to match the settings: it runs only while Local is picked (it holds
/// the model in memory). Call after the cleanup engine changed.
pub fn refresh() {
    let s = settings();
    let wanted = matches!(s.cleanup_mode, CleanupMode::Local)
        && s.local_cleanup_accepted
        && machine_check().is_ok()
        && model_path().exists();
    if !wanted {
        if WORKER.lock().unwrap().take().is_some() {
            eprintln!("[whimpr] local cleanup worker stopped (Local is not the picked engine)");
        }
        set_state(computed());
        return;
    }
    start_worker();
}

/// Stop the worker before the app quits or installs an update: Windows cannot replace an .exe that
/// runs, and the installer would stop on whimpr-llm-worker.exe.
pub fn shutdown() {
    if WORKER.lock().unwrap().take().is_some() {
        eprintln!("[whimpr] local cleanup worker stopped");
    }
}

/// Start the worker in the background unless it runs or is starting.
fn start_worker() {
    if WORKER.lock().unwrap().is_some() || STARTING.swap(true, Ordering::SeqCst) {
        return;
    }
    set_state(LocalState::Starting);
    std::thread::spawn(|| {
        let result = (|| -> Result<LocalWorker, String> {
            let bin = worker_bin_path().ok_or("no local cleanup program")?;
            let t = Instant::now();
            let mut w = LocalWorker::spawn(&bin, &model_path()).map_err(|e| e.to_string())?;
            // Decode the prompt now, so the first dictation does not pay for it.
            let warm = build_local_messages("", &CleanupContext::default());
            w.request(&warm, 0, Duration::from_secs(180)).map_err(|e| e.to_string())?;
            eprintln!("[whimpr] local cleanup ready in {} ms ({})", t.elapsed().as_millis(), MODEL.name);
            Ok(w)
        })();
        match result {
            Ok(w) => {
                *WORKER.lock().unwrap() = Some(w);
                STARTING.store(false, Ordering::SeqCst);
                set_state(LocalState::Ready);
            }
            Err(e) => {
                eprintln!("[whimpr] local cleanup could not start: {e}");
                STARTING.store(false, Ordering::SeqCst);
                set_state(LocalState::Failed {
                    message: "Local cleanup could not start on this computer. Try again, or pick another engine.".into(),
                });
            }
        }
    });
}

/// The text to type for a Local cleanup (before `post_process`), and a note for the pill when
/// the words were typed as they were said for a reason the person should know.
/// `spoken` is the transcript with the [[NL]] / [[NP]] markers (`pre_normalize_layout`).
pub fn clean(spoken: &str, ctx: &CleanupContext) -> (String, Option<String>) {
    match computed() {
        LocalState::TooWeak { message } => {
            eprintln!("[whimpr] local cleanup: {message}");
            return (spoken.to_string(), Some(message));
        }
        LocalState::Ready | LocalState::Starting | LocalState::Idle => {}
        other => {
            // Not accepted, not downloaded, downloading, or failed: the Hub says what to do.
            eprintln!("[whimpr] local cleanup not set up ({other:?}) — typing the words as spoken");
            return (spoken.to_string(), None);
        }
    }
    // The worker may still be loading (just after the start, or after Local was picked).
    if WORKER.lock().unwrap().is_none() {
        start_worker();
        let t = Instant::now();
        while WORKER.lock().unwrap().is_none() && STARTING.load(Ordering::SeqCst) && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let messages = build_local_messages(spoken, ctx);
    let max_tokens = (spoken.chars().count() / 2).max(64);
    // Generous: about 20 words a second on a slow computer, plus the start.
    let words = spoken.split_whitespace().count() as u64;
    let limit = Duration::from_secs(12 + words / 4);
    let t = Instant::now();
    let answer = {
        let mut guard = WORKER.lock().unwrap();
        match guard.as_mut() {
            None => {
                eprintln!("[whimpr] local cleanup worker not ready — fillers only");
                let c = choose_local(spoken, None);
                return (c.text, None);
            }
            Some(w) => {
                let r = w.request(&messages, max_tokens, limit);
                if r.is_err() {
                    // A worker that ran out of time or failed is not trusted with the next one.
                    guard.take();
                }
                r
            }
        }
    };
    match answer {
        Ok(answer) => {
            SLOW_IN_A_ROW.store(0, Ordering::SeqCst);
            let c = choose_local(spoken, Some(&answer));
            match &c.rejected {
                None => eprintln!("[whimpr] local cleanup: model answer used ({} ms)", t.elapsed().as_millis()),
                Some(why) => eprintln!(
                    "[whimpr] local cleanup: model answer not used ({why}); fillers only ({} ms)",
                    t.elapsed().as_millis()
                ),
            }
            (c.text, None)
        }
        Err(WorkerError::Timeout) => {
            let n = SLOW_IN_A_ROW.fetch_add(1, Ordering::SeqCst) + 1;
            eprintln!("[whimpr] local cleanup ran out of time after {} ms ({n} in a row)", t.elapsed().as_millis());
            if n >= 2 {
                TOO_SLOW_SEEN.store(true, Ordering::SeqCst);
                set_state(computed());
            } else {
                start_worker();
            }
            (spoken.to_string(), Some(TOO_SLOW.to_string()))
        }
        Err(e) => {
            eprintln!("[whimpr] local cleanup failed ({e}) — fillers only; starting the worker again");
            start_worker();
            (rules_cleanup(spoken), None)
        }
    }
}

// ---- The Hub's commands -----------------------------------------------------------------------

#[tauri::command]
pub fn local_cleanup_status() -> LocalStatus {
    status_now()
}

/// The person accepted the lower quality (the box), or asked to download again: remember the
/// answer, download the model when it is not here, then pick Local. The engine changes only when
/// the model is on disk; a failed or cancelled download leaves the earlier engine picked.
#[tauri::command]
pub fn local_cleanup_accept() -> LocalStatus {
    if let Err(message) = machine_check() {
        set_state(LocalState::TooWeak { message });
        return status_now();
    }
    let mut s = settings();
    if !s.local_cleanup_accepted {
        s.local_cleanup_accepted = true;
        crate::hotkey::update_settings(s);
        eprintln!("[whimpr] local cleanup: the person accepted the lower quality");
        if let Some(app) = APP.get() {
            let _ = app.emit("whimpr://settings-changed", ());
        }
    }
    if model_path().exists() {
        pick_local();
    } else {
        download();
    }
    status_now()
}

/// Stop a running download. The answer to the box stays; the earlier engine stays picked.
#[tauri::command]
pub fn local_cleanup_cancel() -> LocalStatus {
    CANCEL.store(true, Ordering::SeqCst);
    status_now()
}

fn pick_local() {
    let before = settings();
    if !matches!(before.cleanup_mode, CleanupMode::Local) {
        let mut after = before.clone();
        after.cleanup_mode = CleanupMode::Local;
        crate::publik::sync_choice(&before, &after);
        crate::hotkey::update_settings(after);
    }
    refresh();
    if let Some(app) = APP.get() {
        // The Hub re-reads Settings: the picker shows Local now.
        let _ = app.emit("whimpr://settings-changed", ());
    }
}

fn download() {
    if DOWNLOADING.swap(true, Ordering::SeqCst) {
        return;
    }
    CANCEL.store(false, Ordering::SeqCst);
    set_state(LocalState::Downloading { received: 0, total: MODEL.bytes });
    std::thread::spawn(|| {
        let dir = crate::asr_model::models_dir();
        let part = dir.join(format!("{}.part", MODEL.file));
        let result = fetch(&dir, &part, |received, total| {
            *STATE.lock().unwrap() = Some(LocalState::Downloading { received, total });
            if let Some(app) = APP.get() {
                let _ = app.emit(EVENT, status_now());
            }
        });
        DOWNLOADING.store(false, Ordering::SeqCst);
        match result {
            Ok(_) => {
                eprintln!("[whimpr] local cleanup model downloaded ({})", MODEL.file);
                *STATE.lock().unwrap() = None;
                pick_local();
            }
            Err(message) => {
                let _ = std::fs::remove_file(&part);
                eprintln!("[whimpr] local cleanup model download: {message}");
                if CANCEL.swap(false, Ordering::SeqCst) {
                    *STATE.lock().unwrap() = None;
                    set_state(computed());
                } else {
                    set_state(LocalState::Failed { message });
                }
            }
        }
    });
}

/// Download into `part`, check size and SHA-256, then move it into place. `progress` gets
/// (received, total) about 5 times a second and once at the end.
fn fetch(dir: &Path, part: &Path, mut progress: impl FnMut(u64, u64)) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(60))
        .user_agent(concat!("WhimprFlow/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())?;
    let mut resp = client.get(MODEL.url).send().and_then(|r| r.error_for_status()).map_err(|e| match e.status() {
        Some(status) => format!("The download server answered {status}. Try again later."),
        None => "WhimprFlow could not reach huggingface.co. Check your internet connection, then try again.".to_string(),
    })?;
    let total = resp.content_length().unwrap_or(MODEL.bytes);
    let save = |e: std::io::Error| format!("Could not save the model to {}: {e}", dir.display());
    let mut file = std::fs::File::create(part).map_err(save)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut received: u64 = 0;
    let mut last_emit = Instant::now();
    loop {
        if CANCEL.load(Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        let n = resp
            .read(&mut buf)
            .map_err(|_| "The download stopped part way. Check your internet connection, then try again.".to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(save)?;
        hasher.update(&buf[..n]);
        received += n as u64;
        if last_emit.elapsed() >= Duration::from_millis(200) {
            progress(received, total);
            last_emit = Instant::now();
        }
    }
    file.sync_all().map_err(save)?;
    drop(file);
    progress(received, total);
    let digest: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if received != MODEL.bytes || digest != MODEL.sha256 {
        return Err("The downloaded file was damaged (checksum mismatch). Try again.".into());
    }
    let dest = dir.join(MODEL.file);
    std::fs::rename(part, &dest).map_err(save)?;
    Ok(dest)
}

// ---- The worker process -----------------------------------------------------------------------

#[derive(Debug)]
pub enum WorkerError {
    Timeout,
    Closed,
    Other(String),
}

impl std::fmt::Display for WorkerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WorkerError::Timeout => write!(f, "no answer in time"),
            WorkerError::Closed => write!(f, "the worker stopped"),
            WorkerError::Other(e) => write!(f, "{e}"),
        }
    }
}

/// The worker process: one JSON request per line on stdin, one answer per line on stdout (read
/// on its own thread, so a request can give up after a time limit).
pub struct LocalWorker {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
}

impl LocalWorker {
    pub fn spawn(worker_bin: &Path, model: &Path) -> anyhow::Result<Self> {
        let mut cmd = Command::new(worker_bin);
        cmd.arg(model).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console window for the worker
        }
        let mut child = cmd.spawn()?;
        let stdin = child.stdin.take().ok_or_else(|| anyhow::anyhow!("no stdin"))?;
        let stdout = child.stdout.take().ok_or_else(|| anyhow::anyhow!("no stdout"))?;
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self { child, stdin, lines })
    }

    /// Send one request and wait at most `limit` for the answer's text.
    pub fn request(
        &mut self,
        messages: &[whimpr_core::cleanup::CleanupMsg],
        max_tokens: usize,
        limit: Duration,
    ) -> Result<String, WorkerError> {
        // An answer left over from a request that ran out of time belongs to that request.
        while self.lines.try_recv().is_ok() {}
        let req = serde_json::json!({ "messages": messages, "max_tokens": max_tokens });
        let mut line = req.to_string();
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).map_err(|_| WorkerError::Closed)?;
        self.stdin.flush().map_err(|_| WorkerError::Closed)?;
        let resp = match self.lines.recv_timeout(limit) {
            Ok(l) => l,
            Err(RecvTimeoutError::Timeout) => return Err(WorkerError::Timeout),
            Err(RecvTimeoutError::Disconnected) => return Err(WorkerError::Closed),
        };
        let v: serde_json::Value = serde_json::from_str(&resp).map_err(|e| WorkerError::Other(e.to_string()))?;
        if let Some(err) = v.get("error").and_then(|e| e.as_str()) {
            return Err(WorkerError::Other(format!("local llm: {err}")));
        }
        eprintln!(
            "[whimpr] local worker: {} prompt tokens ({} reused), {} written, {} ms",
            v["prompt_tokens"], v["reused_tokens"], v["gen_tokens"], v["ms"]
        );
        Ok(v.get("text").and_then(|t| t.as_str()).unwrap_or("").to_string())
    }
}

impl Drop for LocalWorker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_serializes_for_the_hub() {
        let s = LocalStatus {
            state: LocalState::Downloading { received: 5, total: 10 },
            accepted: true,
            model_name: MODEL.name,
            model_bytes: MODEL.bytes,
            license: MODEL.license,
        };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["state"], "downloading");
        assert_eq!(v["received"], 5);
        assert_eq!(v["accepted"], true);
        assert_eq!(v["model_bytes"], MODEL.bytes);
    }

    #[test]
    fn the_model_is_pinned() {
        assert!(MODEL.url.contains("/resolve/") && !MODEL.url.contains("/resolve/main/"));
        assert!(MODEL.url.ends_with(MODEL.file));
        assert_eq!(MODEL.sha256.len(), 64);
    }
}
