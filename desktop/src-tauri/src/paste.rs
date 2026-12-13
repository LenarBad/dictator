use std::thread;
use std::time::Duration;

use tauri::AppHandle;

const PASTE_DELAY: Duration = Duration::from_millis(80);

pub type Focus = crate::platform::FocusTarget;

pub fn deliver_text(
    app: &AppHandle,
    text: &str,
    paste_enabled: bool,
    only_original: bool,
    start: Option<&Focus>,
) -> Result<crate::platform::Delivery, String> {
    if text.is_empty() {
        return Ok(crate::platform::Delivery::Clipboard(
            crate::platform::ClipboardNotice::CopyOnly,
        ));
    }
    thread::sleep(PASTE_DELAY);
    crate::platform::deliver_text(app, text, paste_enabled, only_original, start)
}
