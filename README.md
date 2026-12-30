# WhimprFlow

A **local-first, cross-platform voice dictation app** — hold a key, speak, and clean text lands wherever your cursor is. Speech is transcribed on-device with Whisper and cleaned up (filler removal, self-corrections, punctuation, lists/newlines) by a local LLM, with an optional cloud path. It re-creates the workflow of a Wispr-Flow-style dictation tool from scratch, with its own name, palette, and code.

> ⚠️ **This is a proof of concept, vibe-coded in a few hours.** It works and the core loop is real, but it is rough and needs a lot of polish, testing, and hardening before it's anything like production quality. Treat it as a starting point, not a finished product.

---

## Platform status

| Platform | Status |
|----------|--------|
| **macOS 14+** | **Built and working** — developed and tested locally (Apple Silicon). |
| **Windows 10/11** | **Built and working** — compiles and runs on real Windows 11 (MSVC). Push-to-talk (hold **Right Ctrl**), Whisper ASR, clipboard+`SendInput` paste, and cloud cleanup (OpenAI or any OpenAI-compatible API, e.g. OpenRouter) are verified end-to-end. Auto-learn dictionary capture is still macOS-only; the local (on-device) LLM cleanup worker builds but is CPU-only for now (no CUDA/Vulkan yet). |

## Install

**Windows 10/11** — in PowerShell:

```powershell
irm https://raw.githubusercontent.com/Blueturboguy07/WhimprFlow/main/install.ps1 | iex
```

This downloads the latest release's installer, checks its SHA-256 against the one GitHub publishes, and installs it silently for your user (`%LOCALAPPDATA%\WhimprFlow`, no admin). Or download `WhimprFlow_<version>_x64-setup.exe` yourself from [Releases](https://github.com/Blueturboguy07/WhimprFlow/releases/latest). The installer is **not code-signed**, so Windows SmartScreen may warn: click **More info → Run anyway**.

**macOS 14+ (Apple Silicon)** — download the signed, notarized `.dmg` from [Releases](https://github.com/Blueturboguy07/WhimprFlow/releases/latest).

To build from source instead, follow the steps below.

---

## What's in it

- **On-device ASR** — Whisper (via `whisper.cpp`), running on the GPU. Ships a small English model by default; larger models are auto-preferred if present.
- **Hosted speech with publik API (0.2.11)** — Settings → Speech-to-Text → **publik API** sends the recorded audio to a hosted speech model, with the publik key of this computer. There is no key to paste and no speech model on this computer does the work. It costs $0.006 for each minute of speech, from your publik plan or balance. A dictation longer than two minutes goes up in parts. With no connection or no balance, the model on this computer does the work, so a dictation is not lost. Local stays the default; your own key (OpenAI, Groq) is the third option.
- **Local LLM cleanup** — Qwen3-4B-Instruct (via `llama.cpp`) runs as a separate worker process and cleans the transcript: removes fillers, resolves spoken self-corrections ("meet at 2… no wait, 3" → "3"), applies spoken punctuation, and formats lists/paragraphs. Deterministic gates guard against over-editing, with a raw-transcript fallback.
- **Sign in with publik** — WhimprFlow opens with a sign-in window. After you sign in, the app opens at once: there is no pay screen. The cleanup engine stays as it is (Local for a new person), so your words go to the cloud only when you pick a cloud engine. Settings → Cleanup Engine changes the engine (publik API, Local, Raw or your own key), and the app keeps that answer. With publik API, the app asks you to get a plan only when your publik usage is at zero (a banner with one link).
- **Optional cloud cleanup** — **publik API** (the built-in cloud option: this computer's publik key is minted when you sign in; priced per use at 50% of the model's published list price, most people spend under $2 a month; a plan or a balance on your publik account pays for it, and the Settings card shows your plan or balance, why it costs money, and a "Pick a plan" / "Manage plan" button), or your own OpenAI / Anthropic key, all behind one trait. Local stays the default. Your own keys are stored in the OS keychain (macOS Keychain / Windows Credential Manager), **never in a file**; this computer's publik key is in the publik folder (`apps/whimprflow.json`, readable by your account only).
- **Floating pill UI** — an always-on-top bar that appears only while WhimprFlow is working (recording, cleaning up, the done flash, or an error) and disappears the moment it's idle, so it never sits on your screen at rest.
- **Personal dictionary + auto-learn** — teach it names and terms; on macOS a post-paste Accessibility observer watches for a one-word correction and learns it automatically (conservative filters to avoid junk). *Auto-learn capture is macOS-only so far.*
- **Usage stats** — words dictated, words-per-minute, day streak, time saved, 7-day activity, all stored locally.

## Architecture

Tauri v2 (Rust core + React/TypeScript webviews). Platform-agnostic logic lives in `crates/whimpr-core` (state machine, cleanup prompts/gates, dictionary, stats). ASR, audio, and the LLM worker are separate crates. The Tauri app in `src-tauri/` hosts the UI and wires the native hotkey/injection per platform (`hotkey.rs` on macOS, `win.rs` on Windows).

```
crates/
  whimpr-core/       state machine, cleanup (prompts/gates/levels), dictionary, stats
  whimpr-asr/        Whisper ASR
  whimpr-audio/      mic capture + resampling
  whimpr-cleanup/    OpenAI / Anthropic cloud providers
  whimpr-llm-worker/ local llama.cpp cleanup worker (separate process)
src-tauri/           Tauri shell: hotkey/paste/autolearn (macOS), win.rs (Windows)
ui/                  React Hub + overlay pill
docs/                spec, architecture notes, research
```

## Releasing (macOS)

A release build needs two things in the environment: a Developer ID identity (see `scripts/build-macos.sh`) and `PUBLIK_APP_TOKEN` — the app token that lets a downloaded copy mint this computer's publik key when the user signs in. The script refuses a release without either. The token must be exactly `pat_whimprflow_` plus 32 of `[a-z0-9]` (47 characters); the script and the compiler both refuse any other shape, because the 0.2.3 Mac build shipped a token with 12 extra characters and every publik link failed. To read the token off an earlier build, match the exact length: `strings <binary> | grep -oE 'pat_whimprflow_[a-z0-9]{32}' | head -1`. The token is read at compile time and never printed; `scripts/verify-macos.sh` checks the module is compiled in without touching the value. CI does the same from the `PUBLIK_APP_TOKEN` repository secret on a `v*` tag (`.github/workflows/release.yml`). A dev build (`--skip-notarize`, or `./dev.sh`) may omit the token — it then cannot sign in a new computer, and the sign-in window says so; a computer that is already signed in keeps working, as do Local / your own key. A notarized build also packs the update bundle from the stapled app, which needs the publik update key; the release steps are in [docs/updates.md](docs/updates.md).

## Build (macOS)

Requires Rust (stable), Node + pnpm, and the Xcode command-line tools.

```bash
cd ui && pnpm install && cd ..
# If pnpm reports [ERR_PNPM_IGNORED_BUILDS] (esbuild's postinstall was
# skipped), this is a one-time, harmless-if-not-needed insurance step:
pnpm --dir ui approve-builds --all
# Dev:
./dev.sh
# Or a signed .app bundle — build ONLY via `tauri build`; a bare `cargo
# build` + manual codesign will NOT bundle the UI and can drop TCC grants:
ui/node_modules/.bin/tauri build --bundles app
```

Models are **not** committed (they're multi-GB). `scripts/build-macos.sh`
bundles the speech model (`ggml-base.en.bin`) into release builds. A build
without it shows a **Download speech model** button on first launch — see
**[docs/MODELS.md](docs/MODELS.md)** (a Qwen GGUF for local/offline cleanup is
optional).

## Build (Windows)

Requires Rust (stable, MSVC toolchain), [CMake](https://cmake.org/download/), the
**Visual Studio Build Tools** (Desktop development with C++ workload), Node + pnpm,
and **LLVM 18.1.x specifically** (not "latest" — see
**[docs/BUILD-PREREQUISITES.md](docs/BUILD-PREREQUISITES.md)**, this is the #1
first-build failure on Windows). Verify your toolchain before building:

```powershell
node scripts/check-build-prereqs.mjs
```

```powershell
cd ui; pnpm install; cd ..
# If pnpm reports [ERR_PNPM_IGNORED_BUILDS] (esbuild's postinstall was
# skipped), this is a one-time, harmless-if-not-needed insurance step:
pnpm --dir ui approve-builds --all
# Dev (starts the Vite UI server + the app with hot reload):
ui\node_modules\.bin\tauri.CMD dev
# Or a release build — this produces an NSIS installer (.exe) on Windows:
ui\node_modules\.bin\tauri.CMD build
```

On first launch the app offers a **Download speech model** button and puts
the file in `%APPDATA%\WhimprFlow\models\` — see
**[docs/MODELS.md](docs/MODELS.md)** to place models by hand (a Qwen GGUF for
local/offline cleanup is optional). No local LLM model?
Set Cleanup Engine to **OpenAI** in the Hub's Settings pane and point the base URL at
any OpenAI-compatible API — for example `https://openrouter.ai/api/v1` for
[OpenRouter](https://openrouter.ai), with your OpenRouter key pasted into the
"OpenAI API key" field.

Push-to-talk defaults to **Right Ctrl** (hold to record, release to paste) — the
Windows analogue of Wispr Flow's own `Ctrl+Win` default. Pick another key under
Settings → Push-to-Talk Key; the Hub names the key it expects on Home, Settings
and Help. Ctrl+Shift+Space starts a hands-free dictation and stops it.

The Windows GPU backend for Whisper/llama.cpp is CPU-only for now (the macOS build
uses Metal); CUDA/Vulkan feature flags can be added in `crates/whimpr-asr/Cargo.toml`
and `crates/whimpr-llm-worker/Cargo.toml` for anyone wanting to pick that up.

## Troubleshooting: "I hold the key, speak, and nothing gets typed"

WhimprFlow now surfaces the exact reason on the pill and in the Hub instead of
failing silently (previously this only ever logged to a terminal, which is
why it looked like nothing was happening at all). If you still hit this:

- **macOS — Accessibility.** This is the #1 cause. Open **System Settings →
  Privacy & Security → Accessibility** and confirm WhimprFlow is toggled ON.
  The Hub's onboarding screen blocks you here on first launch; if you granted
  it once and it still doesn't work, especially after **rebuilding** the app,
  see the next point.
- **macOS — "granted but still nothing" after a rebuild.** Every local
  `tauri build` produces a differently-signed binary, and macOS can leave a
  stale Accessibility entry for the old signature that *looks* granted but
  isn't. Fix: in System Settings → Privacy & Security → Accessibility, remove
  WhimprFlow with the **−** button and re-add it (or toggle it off/on), then
  relaunch. WhimprFlow's pill and Hub will now show "Fn key isn't wired up"
  when this happens instead of just doing nothing.
- **Windows — Right Ctrl does nothing.** Another app may be holding a
  conflicting global keyboard hook (some anti-cheat/security tools do this);
  close it and relaunch WhimprFlow.
- **Windows — the pill says "Microphone access blocked" or "No microphone
  found".** Windows refused to open the microphone, or has no input device.
  Open Settings → Privacy & security → Microphone and turn on "Let desktop
  apps access your microphone", or plug in / enable a microphone under
  Settings → System → Sound → Input, then hold Right Ctrl again. (0.2.2 showed
  nothing at all here: the pill said "recording", then went idle.)
- **"Speech model not installed".** Click **Download speech model** in the
  popup or on the Hub banner (148 MB, no relaunch). To place a model by hand,
  see [docs/MODELS.md](docs/MODELS.md).
- Still stuck? Run the app from a terminal (`./dev.sh` on macOS, or the built
  `.exe` from PowerShell on Windows) and hold the key once — every failure
  path also logs a `[whimpr]`-prefixed line explaining what happened.

## Updates

WhimprFlow checks for a new version 10 s after launch and once a day, from `https://publikhq.com/api/updates/whimprflow/latest.json`. "Check for Updates…" in the tray menu checks at once. It installs only a package signed with the publik update key, and it asks before it restarts. `PUBLIK_NO_AUTO_UPDATE=1` turns off the automatic checks. Release steps, the key and the proof: **[docs/updates.md](docs/updates.md)**.

## Usage counts

WhimprFlow sends two small usage events to publik: `app_opened` at each launch and `active_session` every 30 minutes while it runs. An event holds the app name, the app version, the operating system, the CPU type and a random install ID. It holds nothing else: no audio, no transcript, no file name, none of your own provider keys. The event goes out with this computer's publik key (from the sign-in), so publik counts one account and not one computer.

To turn it off, set `DO_NOT_TRACK=1` (or `PUBLIK_TELEMETRY=0`) in the environment, or put `"usage": false` in `consent.json` in the publik folder (`~/Library/Application Support/publik` on macOS, `%LOCALAPPDATA%\publik` on Windows). Then nothing is sent and no install ID is made. Details: https://publikhq.com/skills/telemetry.md

## Report a Bug

The round button at the top right, and "Report a Bug" on the app's icon (menu bar or tray menu; on a Mac also the Help menu and the Dock menu, on Windows also the taskbar menu), open a page that goes to publik. The page shows everything that it sends: your text, the pictures you add, your email address if you give it, the version, the system, the pages you opened and the last error messages. It never holds dictated text or audio.

## Notes & disclaimers

- **Not affiliated with, endorsed by, or connected to Wispr Flow or any other product.** WhimprFlow is an independent, from-scratch reimplementation of the dictation workflow, with its own name, branding, colors, strings, and code. No third-party code or assets are included.
- **Proof of concept.** Rushed, under-tested, and missing plenty (auto-learn is macOS-only and conservative, no installer/notarization/signing pipeline on either OS, error handling is thin). Contributions and fixes welcome.
- **Privacy.** ASR and default cleanup run on-device. Cloud cleanup is opt-in and only sends the transcript (not audio) to the provider you choose. Hosted speech is opt-in too (Settings → Speech-to-Text): it sends the recorded audio to publik API, or to the provider of your own key. With publik API your transcript goes through publik's servers to a shared model account; publik never trains on it and does not store it — the same two sentences the app shows before you turn it on. API keys never touch disk in plaintext.

## License

MIT — see [LICENSE](LICENSE).
