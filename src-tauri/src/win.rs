//! Windows platform layer for WhimprFlow: a low-level keyboard hook for
//! push-to-talk, clipboard+SendInput text injection, and foreground-app detection,
//! plus the same dictation pipeline (audio → Whisper ASR → cleanup LLM → paste) and
//! the Hub-facing settings/stats/dictionary functions the Tauri commands call.
//!
//! Built and exercised on a real Windows runner by `.github/workflows/windows.yml`
//! (`scripts/verify-windows.ps1` installs the build, holds the push-to-talk key,
//! presses the hands-free shortcut and reads the Hub's text). It is
//! `cfg(target_os = "windows")`, so the macOS build neither compiles nor checks
//! it. Default push-to-talk key: Right Ctrl (`Settings::push_to_talk_key`).

#![cfg(target_os = "windows")]

use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::AppHandle;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::GetModuleBaseNameW;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL,
    VK_RCONTROL, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, SetWindowsHookExW,
    HHOOK, KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use whimpr_core::{AsrEngine, CleanupContext, CleanupMode, CleanupProvider, StatsSummary};

/// Push-to-talk virtual-key code: Right Ctrl unless Settings says otherwise
/// (`Settings::push_to_talk_key`, the Hub's "Push-to-Talk Key" card). Set at
/// install and on every settings change; the hook reads it on every key event.
/// Bug fix: this was a hard-coded `VK_RCONTROL`, so the card changed its label
/// and nothing else.
static PTT_VK: AtomicU16 = AtomicU16::new(VK_RCONTROL.0);

static APP: OnceLock<AppHandle> = OnceLock::new();
static CLOCK: OnceLock<Instant> = OnceLock::new();
static RECORDING: AtomicBool = AtomicBool::new(false);
/// `now_ms()` when the current hold began, so a release with no audio can
/// tell an accidental tap from a real dictation attempt.
static DOWN_AT_MS: AtomicU64 = AtomicU64::new(0);
static CAPTURE: OnceLock<Mutex<Option<whimpr_audio::CaptureHandle>>> = OnceLock::new();
/// Why the capture for the current hold could not start (`whimpr_audio::start`'s
/// error text), cleared at every key-down. Read at key-up to pick the diagnostic.
static START_ERROR: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static LOCAL: OnceLock<Mutex<Option<crate::local_llm::LocalWorker>>> = OnceLock::new();
/// The cloud speech-to-text engine (`Settings::asr_mode == Cloud`), rebuilt
/// whenever the OpenAI key or the ASR base URL / model changes. `None` when
/// Cloud mode isn't selected or no OpenAI-slot key is saved — the finalize
/// path falls back to `asr_model::engine()` (Local) in that case.
static ASR_CLOUD: OnceLock<Mutex<Option<std::sync::Arc<dyn AsrEngine>>>> = OnceLock::new();
static OPENAI: OnceLock<Mutex<Option<whimpr_cleanup::OpenAiProvider>>> = OnceLock::new();
static PUBLIK: OnceLock<Mutex<Option<whimpr_cleanup::PublikProvider>>> = OnceLock::new();
static SETTINGS: OnceLock<Mutex<whimpr_core::Settings>> = OnceLock::new();
static DICTIONARY: OnceLock<Mutex<whimpr_core::DictionaryStore>> = OnceLock::new();
static STATS: OnceLock<Mutex<whimpr_core::StatsStore>> = OnceLock::new();

fn support_dir() -> std::path::PathBuf {
    // %APPDATA%\WhimprFlow
    let base = std::env::var("APPDATA").unwrap_or_default();
    std::path::PathBuf::from(base).join("WhimprFlow")
}
pub fn settings_path() -> std::path::PathBuf {
    support_dir().join("settings.json")
}
fn dict_path() -> std::path::PathBuf {
    support_dir().join("dictionary.json")
}
fn stats_path() -> std::path::PathBuf {
    support_dir().join("stats.json")
}
fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn now_ms() -> u64 {
    CLOCK.get().map(|c| c.elapsed().as_millis() as u64).unwrap_or(0)
}

fn start_error_slot() -> &'static Mutex<Option<String>> {
    START_ERROR.get_or_init(|| Mutex::new(None))
}

/// Point the hook at the key Settings names. Unknown strings keep Right Ctrl.
fn apply_ptt_key(settings: &whimpr_core::Settings) {
    let vk = whimpr_core::keys::windows_virtual_key(&settings.push_to_talk_key)
        .unwrap_or(VK_RCONTROL.0);
    PTT_VK.store(vk, Ordering::SeqCst);
}

/// The key's name for log lines ("Right Ctrl"), from the same helper the Hub's
/// copy comes from, so both always agree.
fn ptt_label() -> String {
    whimpr_core::keys::push_to_talk_label("windows", &current_settings_inner().push_to_talk_key)
}

fn emit_bar(state: &'static str) {
    if let Some(app) = APP.get() {
        // Shared emitter: also toggles the overlay window (hidden at idle).
        crate::emit_flowbar_state(app, state);
    }
}

/// The foreground process's executable name (e.g. "chrome.exe"), for per-app
/// cleanup formatting — the Windows analogue of the macOS bundle id.
fn foreground_app() -> Option<String> {
    unsafe {
        let hwnd: HWND = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let handle =
            OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid).ok()?;
        let mut buf = [0u16; 260];
        let len = GetModuleBaseNameW(handle, None, &mut buf);
        if len == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

// ── Text injection: clipboard + Ctrl+V via SendInput ────────────────────────────

fn key_event(vk: u16, up: bool) -> INPUT {
    let mut ki = KEYBDINPUT {
        wVk: VIRTUAL_KEY(vk),
        ..Default::default()
    };
    if up {
        ki.dwFlags = KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_0 { ki },
    }
}

pub fn paste_text(text: &str) -> anyhow::Result<()> {
    use arboard::Clipboard;
    let mut cb = Clipboard::new()?;
    let saved = cb.get_text().ok();
    cb.set_text(text.to_string())?;
    std::thread::sleep(Duration::from_millis(60));
    let inputs = [
        key_event(VK_CONTROL.0, false),
        key_event(VK_V.0, false),
        key_event(VK_V.0, true),
        key_event(VK_CONTROL.0, true),
    ];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
    std::thread::sleep(Duration::from_millis(150));
    if let Some(prev) = saved {
        let _ = cb.set_text(prev);
    }
    Ok(())
}

// ── Cleanup (shared, cross-platform building blocks) ────────────────────────────

fn current_settings_inner() -> whimpr_core::Settings {
    SETTINGS
        .get()
        .map(|m| m.lock().unwrap().clone())
        .unwrap_or_default()
}

/// The text to type, and why it is the raw transcript when the person picked a cleanup that did
/// not run (`None` when cleanup ran, or Raw / Local was picked). The pipeline shows the reason on
/// the pill ("Typed as spoken"), so a raw paste is never silent (blind test r2, problems 5 and 6).
fn clean_transcript(raw: &str) -> (String, Option<String>) {
    let settings = current_settings_inner();
    let level = settings.cleanup_level;
    if matches!(settings.cleanup_mode, CleanupMode::Raw) || level.bypasses_llm() {
        return (raw.to_string(), None);
    }
    let raw_norm = whimpr_core::cleanup::pre_normalize_layout(raw);
    let raw_out = whimpr_core::cleanup::post_process(&raw_norm);
    let vocab = DICTIONARY
        .get()
        .map(|d| d.lock().unwrap().prefilter(&raw_norm, 15))
        .unwrap_or_default();
    let ctx = CleanupContext {
        level,
        vocab,
        app_bundle_id: foreground_app(),
        ..Default::default()
    };
    let run_local = || -> Option<anyhow::Result<String>> {
        LOCAL.get().and_then(|m| {
            m.lock().unwrap().as_mut().map(|w| {
                let messages = whimpr_core::cleanup::build_messages(&raw_norm, &ctx);
                w.cleanup(&messages)
            })
        })
    };
    let result = match settings.cleanup_mode {
        CleanupMode::OpenAi => OPENAI
            .get()
            .and_then(|m| m.lock().unwrap().as_ref().map(|p| p.cleanup(&raw_norm, &ctx)))
            .or_else(run_local),
        CleanupMode::Publik => PUBLIK
            .get()
            .and_then(|m| m.lock().unwrap().as_ref().map(|p| p.cleanup(&raw_norm, &ctx)))
            .or_else(run_local),
        CleanupMode::Local => run_local(),
        _ => run_local(),
    };
    match result {
        Some(Ok(cleaned)) => {
            // Same as the macOS arm: the gateway's balance headers move the
            // Settings card's balance line.
            if matches!(settings.cleanup_mode, CleanupMode::Publik) {
                let snap = PUBLIK
                    .get()
                    .and_then(|m| m.lock().unwrap().as_ref().and_then(|p| p.last_balance()));
                if let (Some(snap), Some(app)) = (snap, APP.get()) {
                    crate::publik::set_balance_from_snapshot(app, &snap);
                }
            }
            let cleaned = whimpr_core::cleanup::post_process(&cleaned);
            if whimpr_core::cleanup::evaluate_gates(&raw_out, &cleaned, level).passed() {
                (cleaned, None)
            } else {
                eprintln!("[whimpr:win] cleanup gate rejected the edit — pasting raw");
                (raw_out, Some(crate::diag::GATE_REJECTED.to_string()))
            }
        }
        Some(Err(e)) => {
            if let (Some(pe), Some(app)) = (e.downcast_ref::<whimpr_cleanup::PublikError>(), APP.get()) {
                crate::publik::handle_error(app, pe);
            }
            eprintln!("[whimpr:win] cleanup failed ({e}) — pasting raw");
            let why = crate::diag::cleanup_error_detail(&e);
            (raw_out, why)
        }
        None if !matches!(settings.cleanup_mode, CleanupMode::Local) => {
            eprintln!("[whimpr:win] cleanup engine has no key — pasting raw");
            (raw_out, Some(crate::diag::NO_KEY.to_string()))
        }
        None => (raw_out, None),
    }
}

fn record_dictation(text: &str, duration_secs: f32, app: Option<String>) {
    let words = whimpr_core::stats::count_words(text);
    if words == 0 {
        return;
    }
    if let Some(m) = STATS.get() {
        let mut store = m.lock().unwrap();
        let duration_ms = (duration_secs.max(0.0) * 1000.0) as u32;
        let chars = text.chars().count() as u32;
        store.record(words, duration_ms, chars, unix_now(), text.to_string(), app);
        let _ = store.save(&stats_path());
    }
}

// ── The push-to-talk pipeline ───────────────────────────────────────────────────

fn on_ptt_down() {
    if RECORDING.swap(true, Ordering::SeqCst) {
        return; // already recording
    }
    DOWN_AT_MS.store(now_ms(), Ordering::SeqCst);
    *start_error_slot().lock().unwrap() = None;
    emit_bar("recording");
    std::thread::spawn(|| match whimpr_audio::start(|_: &[f32]| {}) {
        Ok(handle) => {
            *CAPTURE.get_or_init(|| Mutex::new(None)).lock().unwrap() = Some(handle);
        }
        Err(e) => {
            // Remembered for the key-up, which decides whether this hold was a
            // real attempt worth a loud diagnostic (see `on_ptt_up`).
            eprintln!("[whimpr:win] mic capture failed: {e}");
            *start_error_slot().lock().unwrap() = Some(e.to_string());
        }
    });
}

/// The capture handle for the hold that just ended. `whimpr_audio::start` runs
/// on its own thread and returns only once the stream plays, so a release that
/// follows the press closely can beat it; wait a little (or until the start is
/// known to have failed) rather than declare "no audio" over a race.
fn take_capture_handle() -> Option<whimpr_audio::CaptureHandle> {
    for _ in 0..10 {
        if let Some(handle) = CAPTURE.get().and_then(|slot| slot.lock().unwrap().take()) {
            return Some(handle);
        }
        if start_error_slot().lock().unwrap().is_some() {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

/// How a dictation ended, for the pill.
enum Ended {
    /// Nothing to show (an accidental tap, or no audio on a short hold).
    Quiet,
    /// Text was typed.
    Typed,
    /// A diagnostic took the pill over (`diag::report`); it returns the pill to idle itself.
    Reported,
}

fn on_ptt_up() {
    if !RECORDING.swap(false, Ordering::SeqCst) {
        return; // wasn't recording
    }
    // Bug fix (blind test r2, problem 13): the pill went to idle here, before speech-to-text,
    // so nothing showed during the wait. It now says "Transcribing…" until the text is typed.
    emit_bar("transcribing");
    let app = foreground_app();
    let held_ms = now_ms().saturating_sub(DOWN_AT_MS.load(Ordering::SeqCst));
    std::thread::spawn(move || match finalize(app, held_ms) {
        Ended::Quiet => emit_bar("idle"),
        Ended::Typed => {
            emit_bar("done");
            std::thread::sleep(Duration::from_millis(500));
            if !RECORDING.load(Ordering::SeqCst) {
                emit_bar("idle");
            }
        }
        Ended::Reported => {}
    });
}

/// Stop the capture, transcribe, clean up, type. Runs on its own thread.
fn finalize(app: Option<String>, held_ms: u64) -> Ended {
    let started = Instant::now();
    // Below ~600ms is very likely an accidental brief tap, so don't alarm
    // the user over it — only surface a loud diagnostic for holds long
    // enough to be a real, intentional dictation attempt. Bug fix: this
    // whole function used to fail silently on every one of these paths
    // (no eprintln, no UI signal, nothing) — indistinguishable from
    // "held the key, spoke, nothing happened".
    let Some(res) = take_capture_handle().and_then(|h| h.stop()) else {
        // Bug fix (0.2.2, measured on a real Windows runner, GitHub Actions
        // run 41374831510): a microphone Windows could not open ended here
        // with an `eprintln!` that release builds hide. The pill showed
        // "recording", then idle, and no banner — exactly like a dictation
        // that typed nothing. Now the hold's own failure is reported
        // ("No microphone found" / "Microphone access blocked"), or "No
        // audio came in" when the capture never landed at all.
        let start_error = start_error_slot().lock().unwrap().clone();
        eprintln!(
            "[whimpr:win] no audio captured ({}, held {held_ms} ms)",
            start_error.as_deref().unwrap_or("capture never started")
        );
        let failure = whimpr_core::keys::missing_capture_failure(start_error.as_deref(), held_ms);
        if let (Some(failure), Some(app)) = (failure, APP.get()) {
            crate::diag::report(app, failure);
            return Ended::Reported;
        }
        return Ended::Quiet;
    };
    let was_real_attempt = res.duration_secs() >= 0.6;
    let peak = res.samples.iter().fold(0f32, |m, &s| m.max(s.abs()));
    if peak < 0.005 {
        eprintln!("[whimpr:win] ⚠ audio is silent — the mic isn't being captured");
        if was_real_attempt {
            if let Some(app) = APP.get() {
                crate::diag::report(app, whimpr_core::InjectionFailure::NoAudioCaptured);
                return Ended::Reported;
            }
        }
        return Ended::Quiet;
    }
    // A hosted engine takes priority when the person picked one: publik API
    // (the key of this computer), or their own key (Settings::asr_mode ==
    // Cloud, with an OpenAI-slot key saved). Otherwise the shared local
    // Whisper engine (asr_model.rs).
    let cloud = crate::asr_model::publik_engine()
        .or_else(|| ASR_CLOUD.get().and_then(|m| m.lock().unwrap().clone()));
    let asr: std::sync::Arc<dyn AsrEngine> = match cloud {
        Some(engine) => engine,
        None => match crate::asr_model::engine() {
            Some(engine) => engine,
            None => {
                eprintln!("[whimpr:win] ASR not ready (model still loading or missing)");
                if was_real_attempt {
                    if let Some(app) = APP.get() {
                        crate::asr_model::report_unavailable(app);
                        return Ended::Reported;
                    }
                }
                return Ended::Quiet;
            }
        },
    };
    let pcm = whimpr_audio::resample_to_16k(&res.samples, res.sample_rate);
    let asr_started = Instant::now();
    let result = match APP.get() {
        Some(app) => crate::asr_model::transcribe(app, &asr, &pcm),
        None => asr.transcribe(&pcm),
    };
    let asr_ms = asr_started.elapsed().as_millis();
    match result {
        Ok(t) => {
            let cleanup_started = Instant::now();
            let (text, typed_as_spoken) = clean_transcript(&t.text);
            let cleanup_ms = cleanup_started.elapsed().as_millis();
            // One line per dictation with the time of each step, so a slow dictation
            // shows where the time went.
            eprintln!(
                "[whimpr:win] dictation: {:.1} s of audio; speech-to-text {asr_ms} ms, cleanup {cleanup_ms} ms, total {} ms after release",
                res.duration_secs(),
                started.elapsed().as_millis()
            );
            if text.is_empty() {
                if was_real_attempt {
                    if let Some(app) = APP.get() {
                        crate::diag::report(app, whimpr_core::InjectionFailure::EmptyTranscript);
                        return Ended::Reported;
                    }
                }
                return Ended::Quiet;
            }
            let ended = if let Err(e) = paste_text(&text) {
                eprintln!("[whimpr:win] paste failed: {e}");
                match APP.get() {
                    Some(app) => {
                        crate::diag::report(app, whimpr_core::InjectionFailure::ClipboardUnavailable);
                        Ended::Reported
                    }
                    None => Ended::Quiet,
                }
            } else {
                crate::diag::clear_last_error();
                Ended::Typed
            };
            record_dictation(&text, res.duration_secs(), app);
            if matches!(ended, Ended::Typed) {
                if let (Some(why), Some(app)) = (typed_as_spoken, APP.get()) {
                    crate::diag::report_typed_as_spoken(app, why);
                    return Ended::Reported;
                }
            }
            ended
        }
        Err(e) => {
            eprintln!("[whimpr:win] ASR error: {e}");
            if was_real_attempt {
                if let Some(app) = APP.get() {
                    crate::diag::report(app, whimpr_core::InjectionFailure::TranscriptionFailed);
                    return Ended::Reported;
                }
            }
            Ended::Quiet
        }
    }
}

// ── Low-level keyboard hook ─────────────────────────────────────────────────────

/// Key presses and releases of the push-to-talk key, from the hook to [`spawn_ptt_worker`].
static PTT_EVENTS: OnceLock<std::sync::mpsc::Sender<bool>> = OnceLock::new();

/// The thread that starts and stops dictation for the hook.
///
/// Bug fix (blind test r2 repro, Dec 12): the hook procedure itself started the recording, and
/// that moves and shows the overlay window, which waits for the main thread. Windows gives a
/// low-level hook only LowLevelHooksTimeout to answer; past it, the key event goes on without
/// the hook (a key release was lost and one recording ran for 93 s), and Windows 7+ can remove a
/// slow hook without notice. The hook now only queues the event and returns at once.
fn spawn_ptt_worker() {
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    if PTT_EVENTS.set(tx).is_err() {
        return;
    }
    std::thread::spawn(move || {
        for down in rx {
            if down {
                on_ptt_down();
            } else {
                on_ptt_up();
            }
        }
    });
}

/// Keys whose own action in the app in front is a problem while they are the talk key: the
/// function keys (F9 opens Edge's reader, F5 reloads, F7 asks about caret browsing…) and Caps
/// Lock. The hook keeps them from the app (blind test r2, problem 31). Modifier keys go through.
fn swallows(vk: u16) -> bool {
    (0x70..=0x7B).contains(&vk) || vk == 0x14
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let vk = kb.vkCode as u16;
        if vk == PTT_VK.load(Ordering::Relaxed) {
            let down = match wparam.0 as u32 {
                WM_KEYDOWN | WM_SYSKEYDOWN => Some(true),
                WM_KEYUP | WM_SYSKEYUP => Some(false),
                _ => None,
            };
            if let (Some(down), Some(tx)) = (down, PTT_EVENTS.get()) {
                let _ = tx.send(down);
            }
            if swallows(vk) {
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(HHOOK::default(), code, wparam, lparam)
}

/// Install the hook on a dedicated thread with its own message pump (required for
/// WH_KEYBOARD_LL to deliver events).
///
/// Bug fix: this used to try `SetWindowsHookExW` exactly once and, on failure,
/// give up FOREVER with only an `eprintln!` — Right Ctrl would then do nothing
/// for the rest of the run, indistinguishable from "text isn't typed" with no
/// visible explanation. Now it reports the failure loudly (once) and keeps
/// retrying, so recovering (e.g. after whatever was holding a conflicting
/// global hook closes) doesn't require relaunching WhimprFlow.
fn spawn_hook_thread() {
    std::thread::spawn(|| unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let mut reported = false;
        let hook = loop {
            match SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), hinst, 0) {
                Ok(h) => break h,
                Err(_) => {
                    eprintln!("[whimpr:win] failed to install keyboard hook — retrying…");
                    if !reported {
                        if let Some(app) = APP.get() {
                            crate::diag::report(app, whimpr_core::InjectionFailure::HotkeyTapFailed);
                        }
                        reported = true;
                    }
                    std::thread::sleep(Duration::from_secs(5));
                }
            }
        };
        if reported {
            eprintln!("[whimpr:win] keyboard hook recovered — {} is live now.", ptt_label());
            crate::diag::clear_last_error();
        }
        let _ = hook; // keeps the hook alive for the lifetime of this thread
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {}
    });
}

// ── Public surface (mirrors the macOS `hotkey::` functions the commands call) ────

pub fn install(app: AppHandle) {
    let _ = APP.set(app);
    let _ = CLOCK.set(Instant::now());
    let _ = SETTINGS.set(Mutex::new(whimpr_core::Settings::load(&settings_path())));
    let _ = DICTIONARY.set(Mutex::new(whimpr_core::DictionaryStore::load(&dict_path())));
    let _ = STATS.set(Mutex::new(whimpr_core::StatsStore::load(&stats_path())));
    let _ = OPENAI.set(Mutex::new(None));
    let _ = LOCAL.set(Mutex::new(None));
    rebuild_providers();

    // Find and load Whisper (a model in %APPDATA%\WhimprFlow\models, else the
    // copy bundled with the app).
    if let Some(app) = APP.get() {
        crate::asr_model::start(app);
    }
    // Start the local cleanup worker.
    std::thread::spawn(|| {
        if let Some(w) = crate::local_llm::spawn_default() {
            if let Some(slot) = LOCAL.get() {
                *slot.lock().unwrap() = Some(w);
            }
        }
    });

    apply_ptt_key(&current_settings_inner());
    spawn_ptt_worker();
    spawn_hook_thread();
    eprintln!("[whimpr:win] keyboard hook installed (push-to-talk: {})", ptt_label());
}

pub fn current_settings() -> whimpr_core::Settings {
    current_settings_inner()
}

pub fn update_settings(new: whimpr_core::Settings) {
    if let Some(m) = SETTINGS.get() {
        *m.lock().unwrap() = new.clone();
    }
    let _ = new.save(&settings_path());
    apply_ptt_key(&new);
    rebuild_providers();
}

/// Stop and finalize the current recording — the overlay pill's red Stop
/// button. Same path as releasing the key.
pub fn stop_dictation() {
    on_ptt_up();
}

/// Discard the current recording — the overlay pill's ✕ button.
pub fn cancel_dictation() {
    if !RECORDING.swap(false, Ordering::SeqCst) {
        return; // wasn't recording
    }
    emit_bar("idle");
    std::thread::spawn(|| {
        if let Some(handle) = take_capture_handle() {
            let _ = handle.stop();
        }
        eprintln!("[whimpr:win] dictation cancelled");
    });
}

/// The first time the Hub's X hides it: say once where WhimprFlow went. Bug fix (blind test r2,
/// problem 28): the X hid the app among the hidden tray icons with no word. A marker file in
/// %APPDATA%\WhimprFlow keeps it to once.
pub fn hub_closed_hint() {
    let marker = support_dir().join("close-hint-shown");
    if marker.exists() {
        return;
    }
    let _ = std::fs::create_dir_all(support_dir());
    let _ = std::fs::write(&marker, b"1");
    let text = format!(
        "WhimprFlow keeps running, so dictation still works: hold {} and speak.\n\n\
         To open this window again, click the WhimprFlow icon next to the clock. It can be under the ^ arrow. \
         To quit, right-click that icon and choose Quit WhimprFlow.",
        ptt_label()
    );
    std::thread::spawn(move || {
        use windows::core::PCWSTR;
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND, MB_TOPMOST};
        let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let (body, title) = (wide(&text), wide("WhimprFlow is still running"));
        unsafe {
            MessageBoxW(
                HWND::default(),
                PCWSTR(body.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_OK | MB_ICONINFORMATION | MB_TOPMOST | MB_SETFOREGROUND,
            );
        }
    });
}

/// Toggle hands-free dictation — the global shortcut lib.rs registers (default
/// Ctrl+Shift+Space) fires this: once to start recording with no key held,
/// again to stop and transcribe. Bug fix: this was an empty stub while the
/// chord was still registered system-wide, so the Hub advertised a shortcut
/// that swallowed Ctrl+Shift+Space from every app and did nothing (0.2.2,
/// GitHub Actions run 41374831510: no log line, no state change).
pub fn trigger_hands_free() {
    if RECORDING.load(Ordering::SeqCst) {
        eprintln!("[whimpr:win] hands-free: stop");
        on_ptt_up();
    } else {
        eprintln!("[whimpr:win] hands-free: start");
        on_ptt_down();
    }
}

pub fn rebuild_providers() {
    let settings = current_settings_inner();
    let model = settings.openai_model.clone();
    let base_url = settings.openai_base_url.clone();
    let key = keyring::Entry::new("com.whimpr.whimprflow", "openai_api_key")
        .ok()
        .and_then(|e| e.get_password().ok())
        .filter(|k| !k.trim().is_empty());
    if let Some(slot) = OPENAI.get() {
        *slot.lock().unwrap() = key.clone().map(|k| {
            whimpr_cleanup::OpenAiProvider::with_base_url(k, model, Some(base_url))
        });
    }
    rebuild_cloud_asr(&settings, key);
    crate::asr_model::rebuild_publik(&settings);
    let publik = crate::publik::read_key().map(|k| {
        whimpr_cleanup::PublikProvider::new(
            k,
            &whimpr_cleanup::publik::resolve_base_url(&settings.publik_base_url),
            &settings.publik_model,
        )
    });
    match PUBLIK.get() {
        Some(m) => *m.lock().unwrap() = publik,
        None => {
            let _ = PUBLIK.set(Mutex::new(publik));
        }
    }
}

/// (Re)build the cloud speech-to-text engine to match `Settings::asr_mode`.
/// Cloud ASR reuses the OpenAI-slot key (already looked up by the caller);
/// `None` (Local, or Cloud with no key saved) means the finalize path falls
/// back to `asr_model::engine()`.
fn rebuild_cloud_asr(settings: &whimpr_core::Settings, openai_key: Option<String>) {
    let engine: Option<std::sync::Arc<dyn AsrEngine>> =
        if matches!(settings.asr_mode, whimpr_core::AsrMode::Cloud) {
            openai_key.map(|key| {
                let engine: std::sync::Arc<dyn AsrEngine> =
                    std::sync::Arc::new(whimpr_cleanup::CloudAsr::with_base_url(
                        key,
                        settings.asr_model.clone(),
                        Some(settings.asr_base_url.clone()),
                    ));
                engine
            })
        } else {
            None
        };
    match ASR_CLOUD.get() {
        Some(m) => *m.lock().unwrap() = engine,
        None => {
            let _ = ASR_CLOUD.set(Mutex::new(engine));
        }
    }
}

pub fn stats_summary(tz_offset_minutes: i32) -> StatsSummary {
    STATS
        .get()
        .map(|m| m.lock().unwrap().summary(tz_offset_minutes, unix_now()))
        .unwrap_or_else(|| whimpr_core::StatsStore::default().summary(tz_offset_minutes, unix_now()))
}

pub fn history(limit: usize) -> Vec<whimpr_core::HistoryItem> {
    STATS.get().map(|m| m.lock().unwrap().history(limit)).unwrap_or_default()
}

pub fn dictionary_entries() -> Vec<crate::hotkey::DictEntryDto> {
    DICTIONARY
        .get()
        .map(|m| {
            m.lock()
                .unwrap()
                .entries
                .iter()
                .map(|e| crate::hotkey::DictEntryDto {
                    correct: e.correct.clone(),
                    mishears: e.mishears.clone(),
                    auto: matches!(e.source, whimpr_core::DictSource::Auto),
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn dictionary_add(correct: String, mishears: Vec<String>) {
    if let Some(m) = DICTIONARY.get() {
        let mut store = m.lock().unwrap();
        store.add(correct, mishears, whimpr_core::DictSource::Manual);
        let _ = store.save(&dict_path());
    }
}

pub fn dictionary_remove(correct: &str) {
    if let Some(m) = DICTIONARY.get() {
        let mut store = m.lock().unwrap();
        if store.remove(correct) {
            let _ = store.save(&dict_path());
        }
    }
}

pub fn dictionary_learn(correct: String, mishears: Vec<String>) {
    if let Some(m) = DICTIONARY.get() {
        let mut store = m.lock().unwrap();
        store.add(correct, mishears, whimpr_core::DictSource::Auto);
        let _ = store.save(&dict_path());
    }
}
