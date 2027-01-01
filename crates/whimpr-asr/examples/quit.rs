//! Ends like the app: the engine lives in a static, and the process exits with it still loaded.
//! Usage: cargo run -p whimpr-asr --example quit -- <model.bin> [exit code]
//! The exit code must be the one asked for. 134 (SIGABRT) is the crash of Dec 31, 2026.

use std::path::Path;
use std::sync::OnceLock;

use whimpr_asr::{will_exit_with, WhisperEngine};
use whimpr_core::AsrEngine;

static ENGINE: OnceLock<WhisperEngine> = OnceLock::new();

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let model = args.get(1).ok_or_else(|| anyhow::anyhow!("usage: quit <model.bin> [exit code]"))?;
    let code = args.get(2).and_then(|c| c.parse().ok()).unwrap_or(0);
    let engine = ENGINE.get_or_init(|| WhisperEngine::load(Path::new(model)).expect("the model loads"));
    engine.transcribe(&vec![0.0; 16_000])?;
    println!("loaded and used, now exit({code})");
    will_exit_with(code);
    std::process::exit(code);
}
