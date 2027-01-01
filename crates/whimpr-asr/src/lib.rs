//! Local speech-to-text via whisper.cpp (whisper-rs), implementing
//! [`whimpr_core::AsrEngine`]. Expects 16 kHz mono f32 samples.

use std::path::Path;

use whimpr_core::asr::{AsrCaps, AsrEngine, AsrEngineId, Transcript};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

/// A loaded whisper model ready to transcribe utterances.
pub struct WhisperEngine {
    ctx: WhisperContext,
}

impl WhisperEngine {
    /// Load a GGML/GGUF whisper model from `model_path`.
    pub fn load(model_path: &Path) -> anyhow::Result<Self> {
        let path = model_path
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("model path is not valid UTF-8"))?;
        #[allow(unused_mut)]
        let mut params = WhisperContextParameters::default();
        // Intel Macs: whisper.cpp's Metal code is made for Apple GPUs. On an Intel Mac (and on an
        // Intel Mac VM with no GPU) the CPU path with AVX2 is the safe one.
        #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
        params.use_gpu(false);
        let ctx = WhisperContext::new_with_params(path, params)
            .map_err(|e| anyhow::anyhow!("failed to load whisper model: {e}"))?;
        quit::leave_before_metal_cleanup();
        Ok(Self { ctx })
    }
}

/// The app ends with this code. Call it before an exit with a code that is not 0.
pub fn will_exit_with(code: i32) {
    quit::CODE.store(code, std::sync::atomic::Ordering::SeqCst);
}

/// Bug fix (Dec 31, 2026: "WhimprFlow quit unexpectedly" at every quit). The app keeps its engine
/// until the process ends, also while a dictation still runs on another thread. At the exit
/// whisper.cpp takes its Metal device away, finds the memory of the engine still in use, and aborts
/// (`GGML_ASSERT([rsets->data count] == 0)`). Handlers of `atexit` run last in, first out. This one
/// is added after the model is loaded, so it runs before that cleanup and ends the process there.
/// macOS takes all memory back. It also covers the restart after an update.
mod quit {
    use std::sync::atomic::AtomicI32;

    pub static CODE: AtomicI32 = AtomicI32::new(0);

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    pub fn leave_before_metal_cleanup() {
        extern "C" fn leave() {
            // SAFETY: both calls are allowed in an exit handler. fflush writes what is left to write.
            unsafe {
                libc::fflush(std::ptr::null_mut());
                libc::_exit(CODE.load(std::sync::atomic::Ordering::SeqCst));
            }
        }
        // Each load adds one: a later model can bring a new Metal library with its own cleanup.
        // SAFETY: `leave` has the right form and lives as long as the program.
        unsafe { libc::atexit(leave) };
    }

    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    pub fn leave_before_metal_cleanup() {}
}

impl AsrEngine for WhisperEngine {
    fn id(&self) -> AsrEngineId {
        AsrEngineId::WhisperCpp
    }

    fn caps(&self) -> AsrCaps {
        AsrCaps {
            supports_streaming: false,
        }
    }

    fn transcribe(&self, pcm16k: &[f32]) -> anyhow::Result<Transcript> {
        let mut state = self
            .ctx
            .create_state()
            .map_err(|e| anyhow::anyhow!("whisper create_state: {e}"))?;

        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(Some("en"));
        params.set_translate(false);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_suppress_blank(true);
        // Push-to-talk utterances are always one short clip, not long-form audio.
        // Without this, whisper.cpp can split it into multiple internal segments
        // that repeat the same words — which then get concatenated below,
        // producing the sentence twice. Single-segment mode avoids that.
        params.set_single_segment(true);
        params.set_no_context(true);

        state
            .full(params, pcm16k)
            .map_err(|e| anyhow::anyhow!("whisper full: {e}"))?;

        let n = state.full_n_segments();
        let mut text = String::new();
        for i in 0..n {
            if let Some(seg) = state.get_segment(i) {
                text.push_str(&seg.to_string());
            }
        }

        Ok(Transcript {
            text: text.trim().to_string(),
            confidence: None,
        })
    }
}
