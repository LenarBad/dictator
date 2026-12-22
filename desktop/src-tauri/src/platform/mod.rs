//! OS adapters. Callers go through this module; macOS and Windows
//! implement the same steps with different APIs.

use std::thread;
use std::time::Duration;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod other;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod win;

#[cfg(target_os = "macos")]
use macos as sys;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use other as sys;
#[cfg(target_os = "windows")]
use win as sys;

pub use sys::{
    capture_frontmost, copy_text, deliver_text, demote_hud, is_trusted, microphone_trusted,
    notify, on_settings_closed, on_settings_opened, on_setup, open_permission, style_hud,
    style_settings, FocusTarget,
};

/// What `deliver_text` did. The phrase itself stays out of logs and this enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Pasted,
    Clipboard(ClipboardNotice),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardNotice {
    /// Auto-paste is off. Focus is not consulted.
    CopyOnly,
    /// Guard is on and the frontmost app changed during the recording.
    FocusMoved,
    /// Nothing outside Dictator is focused, so a keystroke would land nowhere.
    NoField,
}

impl ClipboardNotice {
    pub fn log_flag(self) -> &'static str {
        match self {
            Self::CopyOnly => "copy",
            Self::FocusMoved => "focus_moved",
            Self::NoField => "no_field",
        }
    }
}

/// App identity compared by GP-05. Window handles stay on the platform target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FocusSnap {
    pub pid: i32,
    pub bundle: String,
}

pub(crate) fn focus_snap(target: &FocusTarget) -> FocusSnap {
    FocusSnap {
        pid: target.pid,
        bundle: target.bundle.clone(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PastePlan {
    /// Cmd/Ctrl+V into whatever is focused. Do not activate another app.
    Current,
    /// The frontmost app is still the one from recording start. Activate it and paste.
    Original,
    Hold(ClipboardNotice),
}

/// `only_original` is the optional guard. Off (the default): paste into the
/// focused app, or hold on the clipboard when there is no focused app.
/// On: same, except a different app keeps the text on the clipboard.
pub(crate) fn plan_paste(
    paste_enabled: bool,
    only_original: bool,
    start: Option<&FocusSnap>,
    now: Option<&FocusSnap>,
) -> PastePlan {
    if !paste_enabled {
        return PastePlan::Hold(ClipboardNotice::CopyOnly);
    }
    let Some(now) = now else {
        return PastePlan::Hold(ClipboardNotice::NoField);
    };
    if only_original {
        if let Some(start) = start {
            if start.pid != now.pid || start.bundle != now.bundle {
                return PastePlan::Hold(ClipboardNotice::FocusMoved);
            }
            return PastePlan::Original;
        }
    }
    PastePlan::Current
}

/// How long the focused field has to read the clipboard after Cmd+V / Ctrl+V
/// before the previous text is put back. Checked against Notes.
pub(crate) const CLIPBOARD_RESTORE_AFTER: Duration = Duration::from_millis(50);

/// Windows marks the dictation with this empty format so the phrase does not
/// stay in clipboard history while Ctrl+V runs. The restored text does not
/// get the format: the previous copy may belong in history.
pub(crate) const WINDOWS_CLIPBOARD_HISTORY_EXCLUDE: &str =
    "ExcludeClipboardContentFromMonitorProcessing";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClipboardRestore {
    /// Put the previous plain-text clipboard back.
    PutBack,
    /// The paste landed, but the previous clipboard was not text or could not
    /// be read. Do not overwrite it with an empty string.
    Skipped,
    /// Leave the dictation on the clipboard.
    Leave,
}

/// Restore the previous clipboard only after a keystroke paste that landed
/// and only when that clipboard was plain text.
///
/// Copy-only, a focus change, no focused field, and a failed keystroke keep
/// the dictation: that text is the result the person still has to paste.
pub(crate) fn plan_clipboard_restore(
    plan: PastePlan,
    keystroke_ok: bool,
    prior_is_text: bool,
) -> ClipboardRestore {
    let pasted = matches!(plan, PastePlan::Current | PastePlan::Original) && keystroke_ok;
    if !pasted {
        return ClipboardRestore::Leave;
    }
    if prior_is_text {
        ClipboardRestore::PutBack
    } else {
        ClipboardRestore::Skipped
    }
}

/// `write_back` receives the previous clipboard text and must not log it.
/// `insert_or_paste` is only used for [`PastePlan::Current`] and
/// [`PastePlan::Original`]; both share this decision. Hold paths never call it.
pub(crate) fn apply_clipboard_restore(
    keystroke_ok: bool,
    prior: Option<String>,
    write_back: impl FnOnce(&str) -> Result<(), String>,
) -> &'static str {
    match plan_clipboard_restore(PastePlan::Current, keystroke_ok, prior.is_some()) {
        ClipboardRestore::Leave => "",
        ClipboardRestore::Skipped => "clipboard_restore=skipped\n",
        ClipboardRestore::PutBack => {
            thread::sleep(CLIPBOARD_RESTORE_AFTER);
            let previous = prior.as_deref().unwrap_or("");
            if write_back(previous).is_ok() {
                "clipboard_restore=ok\n"
            } else {
                "clipboard_restore=failed\n"
            }
        }
    }
}

pub fn paste_done_message(preview: &str) -> String {
    if cfg!(target_os = "windows") {
        format!("{preview}  (если не появилось — Ctrl+V)")
    } else if is_trusted() {
        format!("{preview}  (если не появилось — Cmd+V)")
    } else {
        "Текст в буфере. Добавьте Dictator в Универсальный доступ — иначе вставка не сработает."
            .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(pid: i32, bundle: &str) -> FocusSnap {
        FocusSnap {
            pid,
            bundle: bundle.to_string(),
        }
    }

    #[test]
    fn same_pid_and_bundle_paste_into_the_original_app() {
        let start = snap(42, "com.apple.Notes");
        let now = snap(42, "com.apple.Notes");
        assert_eq!(
            plan_paste(true, true, Some(&start), Some(&now)),
            PastePlan::Original
        );
    }

    #[test]
    fn other_pid_does_not_paste_when_guard_is_on() {
        let start = snap(42, "com.apple.Notes");
        let now = snap(99, "com.tinyspeck.slackmacgap");
        assert_eq!(
            plan_paste(true, true, Some(&start), Some(&now)),
            PastePlan::Hold(ClipboardNotice::FocusMoved)
        );
    }

    #[test]
    fn same_pid_different_bundle_does_not_paste_when_guard_is_on() {
        let start = snap(42, "com.apple.Notes");
        let now = snap(42, "com.apple.TextEdit");
        assert_eq!(
            plan_paste(true, true, Some(&start), Some(&now)),
            PastePlan::Hold(ClipboardNotice::FocusMoved)
        );
    }

    #[test]
    fn other_pid_pastes_into_the_current_field_when_guard_is_off() {
        let start = snap(42, "com.apple.Notes");
        let now = snap(99, "com.tinyspeck.slackmacgap");
        assert_eq!(
            plan_paste(true, false, Some(&start), Some(&now)),
            PastePlan::Current
        );
    }

    #[test]
    fn no_focused_app_keeps_text_on_the_clipboard() {
        let start = snap(42, "com.apple.Notes");
        assert_eq!(
            plan_paste(true, false, Some(&start), None),
            PastePlan::Hold(ClipboardNotice::NoField)
        );
        assert_eq!(
            plan_paste(true, true, Some(&start), None),
            PastePlan::Hold(ClipboardNotice::NoField)
        );
    }

    #[test]
    fn missing_start_target_pastes_into_the_current_field() {
        let now = snap(7, "com.apple.Notes");
        assert_eq!(plan_paste(true, true, None, Some(&now)), PastePlan::Current);
    }

    #[test]
    fn copy_only_ignores_a_focus_change() {
        let start = snap(42, "com.apple.Notes");
        let now = snap(99, "com.tinyspeck.slackmacgap");
        assert_eq!(
            plan_paste(false, true, Some(&start), Some(&now)),
            PastePlan::Hold(ClipboardNotice::CopyOnly)
        );
    }

    #[test]
    fn successful_paste_restores_the_previous_clipboard() {
        assert_eq!(
            plan_clipboard_restore(PastePlan::Current, true, true),
            ClipboardRestore::PutBack
        );
        assert_eq!(
            plan_clipboard_restore(PastePlan::Original, true, true),
            ClipboardRestore::PutBack
        );
    }

    #[test]
    fn failed_paste_leaves_the_dictation() {
        assert_eq!(
            plan_clipboard_restore(PastePlan::Current, false, true),
            ClipboardRestore::Leave
        );
        assert_eq!(
            plan_clipboard_restore(PastePlan::Original, false, true),
            ClipboardRestore::Leave
        );
    }

    #[test]
    fn copy_only_does_not_restore_the_clipboard() {
        assert_eq!(
            plan_clipboard_restore(PastePlan::Hold(ClipboardNotice::CopyOnly), true, true),
            ClipboardRestore::Leave
        );
    }

    #[test]
    fn focus_change_does_not_restore_the_clipboard() {
        assert_eq!(
            plan_clipboard_restore(PastePlan::Hold(ClipboardNotice::FocusMoved), true, true),
            ClipboardRestore::Leave
        );
    }

    #[test]
    fn no_field_does_not_restore_the_clipboard() {
        assert_eq!(
            plan_clipboard_restore(PastePlan::Hold(ClipboardNotice::NoField), true, true),
            ClipboardRestore::Leave
        );
    }

    #[test]
    fn unreadable_clipboard_is_not_replaced_with_empty() {
        assert_eq!(
            plan_clipboard_restore(PastePlan::Current, true, false),
            ClipboardRestore::Skipped
        );
        assert_eq!(
            plan_clipboard_restore(PastePlan::Original, true, false),
            ClipboardRestore::Skipped
        );
    }

    #[test]
    fn restore_log_lines_do_not_contain_either_string() {
        let previous = "якорь";
        let dictation = "диктовка";
        let mut written = None;
        let line = apply_clipboard_restore(true, Some(previous.into()), |text| {
            written = Some(text.to_string());
            Ok(())
        });
        assert_eq!(written.as_deref(), Some(previous));
        assert_eq!(line, "clipboard_restore=ok\n");
        assert!(!line.contains(previous));
        assert!(!line.contains(dictation));

        let mut called = false;
        let skipped = apply_clipboard_restore(true, None, |_| {
            called = true;
            Ok(())
        });
        assert!(!called);
        assert_eq!(skipped, "clipboard_restore=skipped\n");
        assert!(!skipped.contains(previous));

        let mut called = false;
        let left = apply_clipboard_restore(false, Some(previous.into()), |_| {
            called = true;
            Err("paste failed".into())
        });
        assert!(!called);
        assert_eq!(left, "");

        let failed = apply_clipboard_restore(true, Some(previous.into()), |_| Err("boom".into()));
        assert_eq!(failed, "clipboard_restore=failed\n");
        assert!(!failed.contains(previous));
        assert!(!failed.contains("boom"));
    }

    #[test]
    fn windows_history_exclude_format_is_the_system_name() {
        assert_eq!(
            WINDOWS_CLIPBOARD_HISTORY_EXCLUDE,
            "ExcludeClipboardContentFromMonitorProcessing"
        );
    }
}
