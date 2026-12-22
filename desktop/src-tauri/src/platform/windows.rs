//! Windows focus restore, clipboard + Ctrl+V, HUD chrome, and toasts.

#![cfg(target_os = "windows")]

use std::fs;
use std::sync::{mpsc, OnceLock};
use std::thread;
use std::time::Duration;

use clipboard_win::formats::{self, Format};
use clipboard_win::{get, get_clipboard, Clipboard, Setter};
use cpal::traits::HostTrait;
use tauri::{AppHandle, WebviewWindow};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_CONTROL, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetClassNameW, GetForegroundWindow, GetMessageW,
    GetWindowLongPtrW, GetWindowThreadProcessId, IsWindow, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, GWL_EXSTYLE, HC_ACTION,
    HWND_TOPMOST, KBDLLHOOKSTRUCT, MSG, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW,
};

const MAIN_THREAD_TIMEOUT: Duration = Duration::from_secs(4);
const SKIP_CLASSES: &[&str] = &[
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Progman",
    "WorkerW",
    "NotifyIconOverflowWindow",
];

#[derive(Debug, Clone)]
pub struct FocusTarget {
    pub bundle: String,
    pub pid: i32,
    hwnd: isize,
}

pub fn is_trusted() -> bool {
    true
}

pub fn microphone_trusted() -> bool {
    cpal::default_host().default_input_device().is_some()
}

pub fn capture_frontmost() -> Option<FocusTarget> {
    unsafe {
        let hwnd = GetForegroundWindow();
        target_from_hwnd(hwnd)
    }
}

fn target_from_hwnd(hwnd: HWND) -> Option<FocusTarget> {
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return None;
        }
        let class = class_name(hwnd);
        if is_skipped_class(&class) {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32));
        if pid == 0 || pid == GetCurrentProcessId() {
            return None;
        }
        Some(FocusTarget {
            bundle: class,
            pid: pid as i32,
            hwnd: hwnd.0 as isize,
        })
    }
}

fn is_skipped_class(class: &str) -> bool {
    SKIP_CLASSES
        .iter()
        .any(|name| class.eq_ignore_ascii_case(name))
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    if n <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..n as usize])
}

fn hwnd_from_isize(value: isize) -> HWND {
    HWND(value as _)
}

fn restore_focus(target: &FocusTarget) -> bool {
    unsafe {
        let hwnd = hwnd_from_isize(target.hwnd);
        if !IsWindow(Some(hwnd)).as_bool() {
            return false;
        }
        let fg = GetForegroundWindow();
        let fg_tid = GetWindowThreadProcessId(fg, None);
        let dest_tid = GetWindowThreadProcessId(hwnd, None);
        let cur = GetCurrentThreadId();
        let _ = AttachThreadInput(cur, fg_tid, true);
        let _ = AttachThreadInput(cur, dest_tid, true);
        let ok = SetForegroundWindow(hwnd).as_bool();
        let _ = AttachThreadInput(cur, dest_tid, false);
        let _ = AttachThreadInput(cur, fg_tid, false);
        ok
    }
}

/// Plain text to put back after a paste, or `None` when the clipboard is not
/// text or cannot be read. An empty clipboard is `Some("")`. The string is
/// not logged.
fn read_prior_clipboard() -> Option<String> {
    if formats::Unicode.is_format_avail() {
        let text: Result<String, _> = get_clipboard(formats::Unicode);
        return text.ok();
    }
    match clipboard_win::count_formats() {
        Some(0) => Some(String::new()),
        _ => None,
    }
}

fn write_clipboard_text(text: &str) -> Result<(), String> {
    write_clipboard(text, false)
}

/// Plain copy for the history list and the «last dictation» tray item.
pub fn copy_text(text: &str) -> Result<(), String> {
    write_clipboard_text(text)
}

/// Dictation written for Ctrl+V. The extra format keeps that temporary
/// payload out of clipboard history. Restoring the previous text does not
/// use this path.
fn write_dictation_clipboard(text: &str) -> Result<(), String> {
    write_clipboard(text, true)
}

fn write_clipboard(text: &str, exclude_history: bool) -> Result<(), String> {
    let _clip = Clipboard::new_attempts(10).map_err(|err| format!("clipboard open: {err}"))?;
    formats::Unicode
        .write_clipboard(&text)
        .map_err(|err| format!("clipboard write: {err}"))?;
    if exclude_history {
        if let Err(err) = exclude_from_clipboard_history() {
            eprintln!("dictator: {err}");
        }
    }
    let written: String = get(formats::Unicode).unwrap_or_default();
    if written != text {
        write_note(&format!(
            "clipboard readback mismatch: wrote {} chars, read {}",
            text.chars().count(),
            written.chars().count()
        ));
        return Err("clipboard did not keep the recognized text".into());
    }
    Ok(())
}

fn exclude_from_clipboard_history() -> Result<(), String> {
    let Some(format) =
        clipboard_win::register_format(crate::platform::WINDOWS_CLIPBOARD_HISTORY_EXCLUDE)
    else {
        return Err("clipboard history format was not registered".into());
    };
    // clipboard-win treats an empty slice as a no-op. One zero byte places
    // the format; history and cloud clipboard then skip this payload.
    clipboard_win::raw::set_without_clear(format.get(), &[0])
        .map_err(|err| format!("clipboard history exclude: {err}"))?;
    Ok(())
}

fn send_ctrl_v() -> Result<(), String> {
    let inputs = [
        key_input(VK_CONTROL, false),
        key_input(VK_V, false),
        key_input(VK_V, true),
        key_input(VK_CONTROL, true),
    ];
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        return Err(format!("SendInput posted {sent}/{} events", inputs.len()));
    }
    Ok(())
}

fn key_input(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn insert_or_paste(text: &str, target: Option<&FocusTarget>) -> Result<String, String> {
    let mut log = String::new();
    let prior = read_prior_clipboard();
    if let Err(err) = write_dictation_clipboard(text) {
        if let Some(previous) = &prior {
            let _ = write_clipboard_text(previous);
        }
        return Err(err);
    }
    log.push_str(&format!("clipboard ok ({} chars)\n", text.chars().count()));

    if let Some(target) = target {
        let restored = restore_focus(target);
        thread::sleep(Duration::from_millis(120));
        log.push_str(&format!(
            "restore={restored} pid={} class={}\n",
            target.pid, target.bundle
        ));
    } else {
        log.push_str("paste into current focus\n");
    }

    let posted = send_ctrl_v();
    match &posted {
        Ok(()) => log.push_str("posted Ctrl+V\n"),
        Err(err) => log.push_str(&format!("Ctrl+V failed: {err}\n")),
    }
    log.push_str(&crate::platform::apply_clipboard_restore(
        posted.is_ok(),
        prior,
        |previous| match write_clipboard_text(previous) {
            Ok(()) => Ok(()),
            Err(err) => {
                let _ = write_clipboard_text(text);
                Err(err)
            }
        },
    ));
    write_note(&log);
    match posted {
        Ok(()) => Ok("sendinput".into()),
        // Text is already on the clipboard — same fallback as Mac without AX.
        Err(_) => Ok("clipboard".into()),
    }
}

pub fn deliver_text(
    app: &AppHandle,
    text: &str,
    paste_enabled: bool,
    only_original: bool,
    start: Option<&FocusTarget>,
) -> Result<crate::platform::Delivery, String> {
    let text = text.to_string();
    let start = start.cloned();
    match run_on_main(app, move || {
        apply_delivery(&text, paste_enabled, only_original, start)
    }) {
        Ok(Ok(delivery)) => Ok(delivery),
        Ok(Err(err)) => {
            eprintln!("dictator: paste failed ({err})");
            Err(err)
        }
        Err(err) => {
            eprintln!("dictator: paste dispatch failed ({err})");
            Err(err)
        }
    }
}

fn apply_delivery(
    text: &str,
    paste_enabled: bool,
    only_original: bool,
    start: Option<FocusTarget>,
) -> Result<crate::platform::Delivery, String> {
    let now = capture_frontmost();
    let start_snap = start.as_ref().map(crate::platform::focus_snap);
    let now_snap = now.as_ref().map(crate::platform::focus_snap);
    match crate::platform::plan_paste(
        paste_enabled,
        only_original,
        start_snap.as_ref(),
        now_snap.as_ref(),
    ) {
        crate::platform::PastePlan::Current => {
            insert_or_paste(text, None)?;
            Ok(crate::platform::Delivery::Pasted)
        }
        crate::platform::PastePlan::Original => {
            insert_or_paste(text, start.as_ref())?;
            Ok(crate::platform::Delivery::Pasted)
        }
        crate::platform::PastePlan::Hold(notice) => {
            write_clipboard_text(text)?;
            write_note(&format!(
                "hold={} chars={}",
                notice.log_flag(),
                text.chars().count()
            ));
            Ok(crate::platform::Delivery::Clipboard(notice))
        }
    }
}

fn run_on_main<T, F>(app: &AppHandle, work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(work());
    })
    .map_err(|err| err.to_string())?;
    rx.recv_timeout(MAIN_THREAD_TIMEOUT)
        .map_err(|_| "timed out waiting for the main thread".into())
}

pub fn notify(title: &str, message: &str) {
    let title = title.to_string();
    let message = message.to_string();
    let _ = thread::Builder::new()
        .name("dictator-notify".into())
        .spawn(move || {
            let shown = tauri_winrt_notification::Toast::new(
                tauri_winrt_notification::Toast::POWERSHELL_APP_ID,
            )
            .title(&title)
            .text1(&message)
            .show();
            if let Err(err) = shown {
                eprintln!("dictator: toast failed: {err}");
            }
        });
}

pub fn open_permission(kind: &str) -> Result<(), String> {
    let uri = match kind {
        "microphone" => "ms-settings:privacy-microphone",
        _ => "ms-settings:easeofaccess",
    };
    std::process::Command::new("cmd")
        .args(["/C", "start", "", uri])
        .spawn()
        .map_err(|err| err.to_string())?;
    Ok(())
}

static HOOK_TX: OnceLock<mpsc::Sender<(crate::ptt::Edge, u64)>> = OnceLock::new();

pub fn on_setup(app: &AppHandle) {
    let (tx, rx) = mpsc::channel();
    let _ = HOOK_TX.set(tx);
    let app = app.clone();
    let _ = thread::Builder::new()
        .name("dictator-ptt-win".into())
        .spawn(move || {
            while let Ok((edge, at_ms)) = rx.recv() {
                let _ = crate::deliver_ptt_edge(&app, edge, at_ms);
            }
        });
    let _ = thread::Builder::new()
        .name("dictator-kbd-hook".into())
        .spawn(|| {
            if let Err(err) = run_keyboard_hook() {
                eprintln!("dictator: push-to-talk hook was not installed: {err}");
            }
        });
}

fn run_keyboard_hook() -> Result<(), String> {
    unsafe {
        // Low-level hooks run in this process, so the module handle stays null.
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(low_level_keyboard), None, 0)
            .map_err(|err| err.to_string())?;
        let mut msg = MSG::default();
        loop {
            // 0 is WM_QUIT, negative is an error. Both should leave the loop.
            if GetMessageW(&mut msg, None, 0, 0).0 <= 0 {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = UnhookWindowsHookEx(hook);
        Ok(())
    }
}

unsafe extern "system" fn low_level_keyboard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let vk = info.vkCode as u16;
        let message = wparam.0 as u32;
        let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
        let up = message == WM_KEYUP || message == WM_SYSKEYUP;
        if down || up {
            match crate::ptt::classify_windows_key(vk, crate::ptt::swallow_vk(), down) {
                crate::ptt::HookAction::Ignore => {}
                crate::ptt::HookAction::Pass(edge) => {
                    send_edge(edge);
                }
                crate::ptt::HookAction::Swallow(edge) => {
                    send_edge(edge);
                    return LRESULT(1);
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn send_edge(edge: crate::ptt::Edge) {
    let Some(tx) = HOOK_TX.get() else {
        return;
    };
    let _ = tx.send((edge, crate::ptt::mono_ms()));
}

pub fn on_settings_opened(_app: &AppHandle) {}

pub fn on_settings_closed(_app: &AppHandle) {}

pub fn style_settings(window: &WebviewWindow) {
    let _ = window.set_skip_taskbar(false);
}

pub fn style_hud(window: &WebviewWindow) {
    apply_noactivate(window);
}

pub fn demote_hud(window: &WebviewWindow) {
    apply_noactivate(window);
}

fn apply_noactivate(window: &WebviewWindow) {
    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    unsafe {
        let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let updated = current | WS_EX_NOACTIVATE.0 as isize | WS_EX_TOOLWINDOW.0 as isize;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, updated);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

fn write_note(message: &str) {
    eprintln!("dictator: {message}");
    let mut path = dirs::config_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
    path.push("dictator");
    let _ = fs::create_dir_all(&path);
    path.push("last-paste.log");
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "?".into());
    let body = format!("exe={exe}\n{message}");
    let _ = fs::write(path, body);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_shell_and_desktop() {
        assert!(is_skipped_class("Shell_TrayWnd"));
        assert!(is_skipped_class("Progman"));
        assert!(!is_skipped_class("Notepad"));
    }
}
