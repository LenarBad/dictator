//! Non-macOS stand-ins until `windows.rs` exists. Clipboard-only paste.

#![cfg(not(any(target_os = "macos", target_os = "windows")))]

use tauri::AppHandle;
use tauri::WebviewWindow;
use tauri_plugin_clipboard_manager::ClipboardExt;

#[derive(Debug, Clone)]
pub struct FocusTarget {
    pub bundle: String,
    pub pid: i32,
}

pub fn is_trusted() -> bool {
    true
}

pub fn copy_text(_text: &str) -> Result<(), String> {
    Err("копирование не поддерживается на этой платформе".to_string())
}

pub fn microphone_trusted() -> bool {
    true
}

pub fn capture_frontmost() -> Option<FocusTarget> {
    None
}

pub fn deliver_text(
    app: &AppHandle,
    text: &str,
    paste_enabled: bool,
    only_original: bool,
    start: Option<&FocusTarget>,
) -> Result<crate::platform::Delivery, String> {
    let _ = (only_original, start);
    app.clipboard()
        .write_text(text)
        .map_err(|err| err.to_string())?;
    if !paste_enabled {
        return Ok(crate::platform::Delivery::Clipboard(
            crate::platform::ClipboardNotice::CopyOnly,
        ));
    }
    Err("paste is only wired on macOS and Windows in this build; text is on the clipboard".into())
}

pub fn notify(title: &str, message: &str) {
    eprintln!("dictator: {title}: {message}");
}

pub fn open_permission(kind: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let uri = match kind {
            "microphone" => "ms-settings:privacy-microphone",
            _ => "ms-settings:easeofaccess",
        };
        std::process::Command::new("cmd")
            .args(["/C", "start", uri])
            .spawn()
            .map_err(|err| err.to_string())?;
        return Ok(());
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = kind;
        Err("opening system settings is not wired on this OS yet".into())
    }
}

pub fn on_setup(_app: &AppHandle) {}

pub fn on_settings_opened(_app: &AppHandle) {}

pub fn on_settings_closed(_app: &AppHandle) {}

pub fn style_settings(_window: &WebviewWindow) {}

pub fn style_hud(_window: &WebviewWindow) {}

pub fn demote_hud(_window: &WebviewWindow) {}
