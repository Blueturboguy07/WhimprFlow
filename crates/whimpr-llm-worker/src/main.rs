//! Local-LLM cleanup worker.
//!
//! Loads a GGUF instruction model once, then serves one request per line of stdin:
//! `{"messages": [...], "max_tokens": N}` → `{"text": "...", ...}` on stdout. The WhimprFlow
//! app spawns this and keeps it warm so cleanup is fast and fully offline. It has no network
//! code: the model file is the only input besides stdin.
//!
//! Speed: the prompt (system prompt + examples) is the same for every dictation, so the worker
//! keeps it decoded in the context and only decodes the new tokens of the next request. A
//! request with `"max_tokens": 0` decodes the prompt and answers "" (the app sends one right after
//! the start, so the first dictation does not pay for the examples).
//!
//! Usage: `whimpr-llm-worker <model.gguf>` (or WHIMPR_LLM_MODEL env var).
//! `WHIMPR_LLM_THREADS` sets the CPU threads (default: see [`threads`]).

use std::io::{BufRead, Write};
use std::num::NonZeroU32;
use std::time::Instant;

use anyhow::Context as _;
use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::{AddBos, LlamaModel};
use llama_cpp_2::sampling::LlamaSampler;
use llama_cpp_2::token::LlamaToken;
use llama_cpp_2::TokenToStringError;
use serde::{Deserialize, Serialize};

/// Tokens the context holds: the prompt (about 700 tokens), a long dictation, and its answer.
const N_CTX: u32 = 6144;
/// Tokens decoded in one call.
const N_BATCH: usize = 512;

#[derive(Deserialize)]
struct Msg {
    role: String,
    content: String,
}

#[derive(Deserialize)]
struct Request {
    /// Full multi-turn message list (system + few-shot + user). Preferred.
    #[serde(default)]
    messages: Vec<Msg>,
    /// Back-compat single-turn form, used only when `messages` is empty.
    #[serde(default)]
    system: String,
    #[serde(default)]
    user: String,
    #[serde(default = "default_max")]
    max_tokens: i32,
}
fn default_max() -> i32 {
    400
}

#[derive(Serialize, Default)]
struct Response {
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    /// Prompt tokens of this request, and how many of them were already decoded.
    prompt_tokens: usize,
    reused_tokens: usize,
    /// Tokens the model wrote.
    gen_tokens: usize,
    /// Time for this request, in milliseconds.
    ms: u64,
}

/// CPU threads: `WHIMPR_LLM_THREADS`, else the logical CPUs (at most 8). On x86_64 with more
/// than 4 logical CPUs, half of them: two hyper-threads of one core are slower than one thread.
fn threads() -> i32 {
    if let Some(n) = std::env::var("WHIMPR_LLM_THREADS").ok().and_then(|v| v.parse::<i32>().ok()) {
        if n > 0 {
            return n;
        }
    }
    // Apple silicon: the performance cores only (an efficiency core holds the others back).
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        let perf = std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "hw.perflevel0.physicalcpu"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<i32>().ok())
            .filter(|n| *n > 0);
        if let Some(n) = perf {
            return n.min(8);
        }
    }
    let logical = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) as i32;
    if cfg!(target_arch = "x86_64") && logical > 4 {
        (logical / 2).min(8)
    } else {
        logical.min(8)
    }
}

/// The CPU only, on every computer (WHIMPR_LLM_GPU_LAYERS > 0 puts layers on the GPU, for tests).
///
/// Measured Dec 12 (local cleanup check): on the Apple silicon cloud Mac (a virtual M1, "Apple
/// Paravirtual device") Metal made a 20-word cleanup take 13 s and the start 30 s, against about
/// 1 s on a 4-core x64 CPU. A 0.5B model needs no GPU, and the CPU path is the same on every
/// computer, so the time measured on the cloud machines is the time people get.
fn gpu_layers() -> u32 {
    std::env::var("WHIMPR_LLM_GPU_LAYERS").ok().and_then(|v| v.parse().ok()).unwrap_or(0)
}

fn main() -> anyhow::Result<()> {
    let model_path = std::env::args()
        .nth(1)
        .or_else(|| std::env::var("WHIMPR_LLM_MODEL").ok())
        .context("model path required (argv[1] or WHIMPR_LLM_MODEL)")?;

    let started = Instant::now();
    let mut backend = LlamaBackend::init()?;
    // llama.cpp prints every model detail; the app log needs only the lines below.
    if std::env::var_os("WHIMPR_LLM_VERBOSE").is_none() {
        backend.void_logs();
    }
    let mut model_params = LlamaModelParams::default().with_n_gpu_layers(gpu_layers());
    if gpu_layers() == 0 {
        // An empty device list: llama.cpp then makes no GPU (Metal) context at all, so the start
        // does not compile the Metal shaders.
        model_params = model_params.with_devices(&[]).context("CPU only")?;
    }
    let model = LlamaModel::load_from_file(&backend, &model_path, &model_params)
        .with_context(|| format!("failed to load model {model_path}"))?;
    let n_threads = threads();
    let ctx_params = LlamaContextParams::default()
        .with_n_ctx(NonZeroU32::new(N_CTX))
        .with_n_batch(N_BATCH as u32)
        .with_n_threads(n_threads)
        .with_n_threads_batch(n_threads);
    let mut ctx = model.new_context(&backend, ctx_params)?;
    eprintln!(
        "[llm-worker] model loaded in {} ms ({} threads, gpu layers {}), ready",
        started.elapsed().as_millis(),
        n_threads,
        gpu_layers()
    );

    // The tokens the context holds now, in order.
    let mut cached: Vec<LlamaToken> = Vec::new();
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let t0 = Instant::now();
        let mut resp = match serde_json::from_str::<Request>(&line) {
            Ok(req) => match generate(&model, &mut ctx, &mut cached, &req) {
                Ok(r) => r,
                Err(e) => {
                    // The context may hold half a request now: start clean next time.
                    ctx.clear_kv_cache();
                    cached.clear();
                    Response { error: Some(e.to_string()), ..Default::default() }
                }
            },
            Err(e) => Response { error: Some(format!("bad request: {e}")), ..Default::default() },
        };
        resp.ms = t0.elapsed().as_millis() as u64;
        serde_json::to_writer(&mut stdout, &resp)?;
        stdout.write_all(b"\n")?;
        stdout.flush()?;
    }
    Ok(())
}

/// The ChatML prompt (Qwen2.5) of a request, ending with the assistant turn.
fn prompt_of(req: &Request) -> String {
    let mut prompt = String::new();
    if req.messages.is_empty() {
        prompt.push_str(&format!(
            "<|im_start|>system\n{}<|im_end|>\n<|im_start|>user\n{}<|im_end|>\n",
            req.system, req.user
        ));
    } else {
        for m in &req.messages {
            prompt.push_str(&format!("<|im_start|>{}\n{}<|im_end|>\n", m.role, m.content));
        }
    }
    prompt.push_str("<|im_start|>assistant\n");
    prompt
}

fn piece(model: &LlamaModel, token: LlamaToken) -> Result<Vec<u8>, TokenToStringError> {
    match model.token_to_piece_bytes(token, 64, false, None) {
        Err(TokenToStringError::InsufficientBufferSpace(i)) => {
            model.token_to_piece_bytes(token, (-i).max(1) as usize, false, None)
        }
        x => x,
    }
}

fn generate(
    model: &LlamaModel,
    ctx: &mut LlamaContext,
    cached: &mut Vec<LlamaToken>,
    req: &Request,
) -> anyhow::Result<Response> {
    let tokens = model.str_to_token(&prompt_of(req), AddBos::Always)?;
    if tokens.is_empty() {
        anyhow::bail!("empty prompt");
    }
    let max_tokens = req.max_tokens.max(0) as usize;
    if tokens.len() + max_tokens + 1 > N_CTX as usize {
        anyhow::bail!("too long: {} prompt tokens", tokens.len());
    }

    // Reuse the part of the prompt the context already holds. At least the last prompt token
    // is decoded again: the next token is sampled from its logits.
    let mut keep = cached.iter().zip(tokens.iter()).take_while(|(a, b)| a == b).count();
    keep = keep.min(tokens.len() - 1);
    ctx.clear_kv_cache_seq(Some(0), Some(keep as u32), None)?;
    cached.truncate(keep);

    let mut batch = LlamaBatch::new(N_BATCH, 1);
    let last = tokens.len() - 1;
    let mut pos = keep;
    while pos < tokens.len() {
        batch.clear();
        let end = (pos + N_BATCH).min(tokens.len());
        for (i, tok) in tokens.iter().enumerate().take(end).skip(pos) {
            batch.add(*tok, i as i32, &[0], i == last)?;
        }
        ctx.decode(&mut batch)?;
        cached.extend_from_slice(&tokens[pos..end]);
        pos = end;
    }

    let mut out: Vec<u8> = Vec::new();
    let mut gen = 0usize;
    if max_tokens > 0 {
        let mut sampler = LlamaSampler::greedy();
        let mut n_cur = tokens.len() as i32;
        while gen < max_tokens {
            let token = sampler.sample(ctx, batch.n_tokens() - 1);
            sampler.accept(token);
            if model.is_eog_token(token) {
                break;
            }
            out.extend_from_slice(&piece(model, token)?);
            batch.clear();
            batch.add(token, n_cur, &[0], true)?;
            ctx.decode(&mut batch)?;
            cached.push(token);
            n_cur += 1;
            gen += 1;
        }
    }
    Ok(Response {
        text: String::from_utf8_lossy(&out).trim().to_string(),
        error: None,
        prompt_tokens: tokens.len(),
        reused_tokens: keep,
        gen_tokens: gen,
        ms: 0,
    })
}
