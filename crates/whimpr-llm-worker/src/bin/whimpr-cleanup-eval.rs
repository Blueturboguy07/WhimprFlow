//! Local cleanup check: runs dictations through the real worker and the app's local-cleanup
//! rules, and writes one JSON line per dictation (what was said, the model's answer, whether
//! the answer kept every word, the text the app would type, the time).
//!
//! Usage: `whimpr-cleanup-eval <worker> <model.gguf> <cases.json> <out.jsonl>`
//! `cases.json` is a JSON list of strings (transcripts as the speech model writes them).

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::Instant;

use whimpr_core::cleanup::local::{build_local_messages, choose_local};
use whimpr_core::cleanup::{post_process, pre_normalize_layout};
use whimpr_core::CleanupContext;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    anyhow::ensure!(args.len() == 5, "usage: whimpr-cleanup-eval <worker> <model> <cases.json> <out.jsonl>");
    let cases: Vec<String> = serde_json::from_str(&std::fs::read_to_string(&args[3])?)?;
    let mut out = std::fs::File::create(&args[4])?;

    let t_spawn = Instant::now();
    let mut child = Command::new(&args[1])
        .arg(&args[2])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |messages: &serde_json::Value, max_tokens: usize| -> anyhow::Result<serde_json::Value> {
        let req = serde_json::json!({ "messages": messages, "max_tokens": max_tokens });
        writeln!(stdin, "{req}")?;
        stdin.flush()?;
        let mut line = String::new();
        anyhow::ensure!(stdout.read_line(&mut line)? > 0, "worker closed");
        Ok(serde_json::from_str(&line)?)
    };
    let ctx = CleanupContext::default();

    // Warm-up: the prompt without a dictation, as the app sends it after the start.
    let warm = serde_json::to_value(build_local_messages("", &ctx))?;
    let w = ask(&warm, 0)?;
    let ready_ms = t_spawn.elapsed().as_millis();
    writeln!(out, "{}", serde_json::json!({ "warmup": w, "start_to_ready_ms": ready_ms }))?;
    println!("start to ready (load + prompt): {ready_ms} ms; warm-up answer {w}");

    let (mut from_model, mut rules) = (0, 0);
    for (n, said) in cases.iter().enumerate() {
        let spoken = pre_normalize_layout(said);
        let messages = serde_json::to_value(build_local_messages(&spoken, &ctx))?;
        let max_tokens = (spoken.chars().count() / 2).max(64);
        let t = Instant::now();
        let r = ask(&messages, max_tokens)?;
        let wall_ms = t.elapsed().as_millis();
        let answer = r.get("text").and_then(|v| v.as_str()).map(str::to_string);
        let err = r.get("error").and_then(|v| v.as_str()).map(str::to_string);
        let choice = choose_local(&spoken, answer.as_deref().filter(|_| err.is_none()));
        let typed = post_process(&choice.text);
        if choice.from_model {
            from_model += 1;
        } else {
            rules += 1;
        }
        let words = said.split_whitespace().count();
        writeln!(
            out,
            "{}",
            serde_json::json!({
                "n": n + 1, "words": words, "said": said, "model_answer": answer, "error": err,
                "kept_every_word": choice.from_model, "rejected": choice.rejected,
                "typed": typed, "ms": wall_ms, "worker": r,
            })
        )?;
        println!(
            "#{:>2} {:>3} words {:>6} ms  {}\n    said:  {}\n    model: {}\n    typed: {}",
            n + 1,
            words,
            wall_ms,
            if choice.from_model { "MODEL".to_string() } else { format!("RULES ({})", choice.rejected.clone().unwrap_or_default()) },
            said,
            answer.unwrap_or_else(|| format!("<error {}>", err.unwrap_or_default())).replace('\n', "\\n"),
            typed.replace('\n', "\\n"),
        );
    }
    println!("model answer used: {from_model} of {}; rules only: {rules}", cases.len());
    let _ = child.kill();
    Ok(())
}
