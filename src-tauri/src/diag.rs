//! Bridge from `whimpr_core::diagnostics` to the UI.
//!
//! Turns an [`InjectionFailure`] into a loud, visible signal instead of the
//! `eprintln!`-only diagnostics the dictation loop used to have: the flow bar
//! pill switches to its `error` state and lingers long enough to read, every
//! window gets a `whimpr://error` broadcast, and the message is remembered so
//! the Hub can show it via [`last_error`] even if a window wasn't open (or
//! wasn't listening) at the moment it happened.

use std::sync::{Mutex, OnceLock};

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use whimpr_core::diagnostics::InjectionFailure;

#[cfg(target_os = "macos")]
const PLATFORM: whimpr_core::diagnostics::Platform = whimpr_core::diagnostics::Platform::MacOs;
#[cfg(target_os = "windows")]
const PLATFORM: whimpr_core::diagnostics::Platform = whimpr_core::diagnostics::Platform::Windows;
// Diagnostics aren't wired up on other targets (see hotkey::other stubs), but
// this constant must still exist for the crate to build there.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const PLATFORM: whimpr_core::diagnostics::Platform = whimpr_core::diagnostics::Platform::MacOs;

/// How long the error stays on the pill before it reverts to idle — much
/// longer than the ~500ms "done" flash, since this is the one state the user
/// actually needs time to read.
const ERROR_LINGER_MS: u64 = 4500;

static LAST_ERROR: OnceLock<Mutex<Option<ErrorDto>>> = OnceLock::new();

#[derive(Clone, Serialize)]
pub struct ErrorDto {
    pub headline: String,
    pub detail: String,
}

/// Report a failure: log it, push the pill to the `error` state, broadcast
/// the message to every window, and remember it for [`last_error`].
#[allow(dead_code)] // used on macOS/Windows; inert-but-present on other targets
pub fn report(app: &AppHandle, failure: InjectionFailure) {
    let diag = failure.diagnose(PLATFORM);
    report_text(app, diag.headline, diag.detail);
}

/// Same side effects as [`report`] for free-form text — needed where the
/// message carries runtime data (the publik 402 banner names a claim link,
/// and `InjectionFailure` is a `Copy` enum that cannot).
#[allow(dead_code)]
pub fn report_text(app: &AppHandle, headline: String, detail: String) {
    eprintln!("[whimpr] ⚠ {headline}: {detail}");
    let dto = ErrorDto { headline, detail };
    *LAST_ERROR.get_or_init(|| Mutex::new(None)).lock().unwrap() = Some(dto.clone());
    // Shared emitter: also makes the overlay window exist for the error state.
    crate::emit_flowbar_state(app, "error");
    let _ = app.emit("whimpr://error", dto);

    let app2 = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(ERROR_LINGER_MS));
        crate::emit_flowbar_state(&app2, "idle");
    });
}

/// The pill's headline when a dictation was typed without the cleanup the person picked.
pub const TYPED_AS_SPOKEN: &str = "Typed as spoken";
/// Why: the cleanup engine has no key (OpenAI / Anthropic / publik API picked, no key saved).
#[allow(dead_code)]
pub const NO_KEY: &str = "The cleanup engine you picked has no key, so your words were typed as you said them. Open WhimprFlow → Settings → Cleanup Engine.";
/// Why: the cleanup answer changed too much of what was said, and the safety check refused it.
#[allow(dead_code)]
pub const GATE_REJECTED: &str = "The cleanup changed too much of what you said, so your words were typed as you said them.";

/// Why a cleanup error left the words as spoken, for the pill. `None` when another message
/// already says it (a refused or removed publik key: `publik::disconnect` reports that).
#[allow(dead_code)]
pub fn cleanup_error_detail(e: &anyhow::Error) -> Option<String> {
    use whimpr_cleanup::PublikError;
    match e.downcast_ref::<PublikError>() {
        Some(PublikError::InvalidKey | PublikError::KeyRevoked { .. }) => None,
        // A 402 comes with no balance, and also with a small balance when one dictation needs a
        // larger hold than is left (about $0.03 for a long one). Words are never lost: they are
        // typed as spoken and kept in History.
        Some(PublikError::InsufficientCredit { .. }) => Some(
            "Your publik balance is too low for this dictation, so your words were typed as you said them. They are also in WhimprFlow → Home. Open WhimprFlow to see your balance.".to_string(),
        ),
        _ => Some("The cleanup engine did not answer, so your words were typed as you said them.".to_string()),
    }
}

/// Show "Typed as spoken" with `detail`, after the pill's short "done" tick (500 ms), so the
/// tick does not hide it. Bug fix (blind test r2, problems 5 and 6): the pill said "Cleaning up…"
/// and then the raw words were typed with no word on the pill.
#[allow(dead_code)]
pub fn report_typed_as_spoken(app: &AppHandle, detail: String) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(600));
        report_text(&app, TYPED_AS_SPOKEN.to_string(), detail);
    });
}

/// The most recent diagnostic, so the Hub can show it even after the pill
/// has already reverted to idle (e.g. Settings was opened after the fact).
pub fn last_error() -> Option<ErrorDto> {
    LAST_ERROR.get().and_then(|m| m.lock().unwrap().clone())
}

/// Clear the remembered error — called after a dictation succeeds, so a
/// long-past failure doesn't linger forever in the Hub.
#[allow(dead_code)]
pub fn clear_last_error() {
    if let Some(m) = LAST_ERROR.get() {
        *m.lock().unwrap() = None;
    }
}

/// Clear the remembered error only if it is `failure`'s message — used when
/// the thing that failed recovers on its own (the speech model finished
/// downloading), without wiping an unrelated, still-true error.
pub fn clear_if(failure: InjectionFailure) {
    let headline = failure.diagnose(PLATFORM).headline;
    if let Some(m) = LAST_ERROR.get() {
        let mut slot = m.lock().unwrap();
        if slot.as_ref().is_some_and(|e| e.headline == headline) {
            *slot = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both tests write the one global `LAST_ERROR`; cargo runs tests in
    /// parallel, so they take turns.
    static SERIAL: Mutex<()> = Mutex::new(());

    #[test]
    fn last_error_dto_round_trips_without_an_app() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        // `report_text` needs an AppHandle for the emits; the remembered half
        // is what the Hub reads back, so pin that path directly.
        let dto = ErrorDto { headline: "publik API needs credit".into(), detail: "x".into() };
        *LAST_ERROR.get_or_init(|| Mutex::new(None)).lock().unwrap() = Some(dto.clone());
        let back = last_error().unwrap();
        assert_eq!(back.headline, dto.headline);
        assert_eq!(back.detail, dto.detail);
        clear_last_error();
        assert!(last_error().is_none());
    }

    /// A 402 (no balance, or a balance smaller than the hold of one long dictation) says that the
    /// words were typed as spoken and where they are kept; a refused key says nothing here.
    #[test]
    fn a_too_small_balance_says_the_words_were_typed_and_kept() {
        let e = anyhow::Error::new(whimpr_cleanup::PublikError::InsufficientCredit {
            kind: "insufficient_credit".into(),
            message: "Not enough publik API balance.".into(),
            available_micros: 100_000,
            top_up_url: None,
            claim_state: Some("claimed".into()),
        });
        let why = cleanup_error_detail(&e).expect("a 402 is explained on the pill");
        assert!(why.contains("balance is too low for this dictation"), "{why}");
        assert!(why.contains("typed as you said them"), "{why}");
        assert!(why.contains("Home"), "{why}");
        assert!(cleanup_error_detail(&anyhow::Error::new(whimpr_cleanup::PublikError::InvalidKey)).is_none());
    }

    #[test]
    fn clear_if_leaves_an_unrelated_error_in_place() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let slot = LAST_ERROR.get_or_init(|| Mutex::new(None));
        let other = ErrorDto { headline: "Couldn't paste".into(), detail: "x".into() };
        *slot.lock().unwrap() = Some(other.clone());
        clear_if(InjectionFailure::AsrUnavailable);
        assert_eq!(last_error().map(|e| e.headline), Some(other.headline));

        let asr = InjectionFailure::AsrUnavailable.diagnose(PLATFORM);
        *slot.lock().unwrap() = Some(ErrorDto { headline: asr.headline, detail: asr.detail });
        clear_if(InjectionFailure::AsrUnavailable);
        assert!(last_error().is_none());
    }
}
