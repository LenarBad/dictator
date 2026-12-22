mod chunk_diarize;
mod diarize;
mod dictionary;
mod history;
mod hotkey;
mod hud;
mod notify;
mod paste;
mod pipeline;
mod platform;
mod player;
mod ptt;
mod recorder;
mod segment;
mod settings;
mod speakers;
mod stt;
mod textfix;
mod update;
mod wav;

use std::sync::{mpsc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, Wry};
use tauri_plugin_global_shortcut::{
    Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutEvent, ShortcutState,
};

use crate::hotkey::parse_hotkey;
use crate::settings::{is_macos_conflict_hotkey, Settings};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum AppStatus {
    Idle,
    Recording,
    Transcribing,
}

impl AppStatus {
    fn label_ru(self) -> &'static str {
        match self {
            Self::Idle => "Ожидание",
            Self::Recording => "Запись",
            Self::Transcribing => "Распознавание",
        }
    }
}

struct TrayItems {
    status: MenuItem<Wry>,
    hotkey: MenuItem<Wry>,
    toggle: MenuItem<Wry>,
    copy_last: MenuItem<Wry>,
}

pub(crate) struct AppState {
    pub settings: Mutex<Settings>,
    pub dictionary: Mutex<Vec<dictionary::Rule>>,
    pub status: Mutex<AppStatus>,
    last_toggle: Mutex<Option<Instant>>,
    tray: Mutex<Option<TrayItems>>,
    pub recorder: Mutex<recorder::Recorder>,
    pub engine: Mutex<Option<stt::Engine>>,
    pub diarizer: Mutex<Option<diarize::Diarizer>>,
    pub engine_error: Mutex<Option<String>>,
    pub focus: Mutex<Option<crate::paste::Focus>>,
    pub record_gen: Mutex<u64>,
    /// Serializes segment rotate with stop so a buffer is not dropped between them.
    pub session_gate: Mutex<()>,
    pub segment_run: Mutex<Option<pipeline::SegmentRun>>,
    pub chunk_run: Mutex<Option<pipeline::ChunkRun>>,
    pub ptt: Mutex<ptt::PttLogic>,
    pub cancel_paste: Mutex<bool>,
    pub history: Mutex<history::History>,
    pub player: Mutex<player::Player>,
}

#[derive(Serialize)]
struct UiState {
    status: AppStatus,
    status_label: String,
    settings: Settings,
    recording_wired: bool,
    engine_ready: bool,
    engine_error: Option<String>,
    microphones: Vec<recorder::MicrophoneInfo>,
    accessibility_trusted: bool,
    microphone_trusted: bool,
    app_version: String,
}

#[tauri::command]
fn get_state(app: AppHandle) -> UiState {
    let state = app.state::<AppState>();
    let status = *state.status.lock().expect("status");
    let engine_ready = state
        .engine
        .try_lock()
        .ok()
        .is_some_and(|slot| slot.is_some());
    let engine_error = state.engine_error.lock().expect("engine_error").clone();
    let microphones = recorder::list_microphones();
    let names: Vec<String> = microphones.iter().map(|mic| mic.name.clone()).collect();
    let settings = {
        let mut settings = state.settings.lock().expect("settings");
        settings.apply_microphone_preference(&names);
        settings.clone()
    };
    UiState {
        status,
        status_label: status.label_ru().to_string(),
        settings,
        recording_wired: true,
        engine_ready,
        engine_error,
        microphones,
        accessibility_trusted: accessibility_trusted(),
        microphone_trusted: microphone_trusted(),
        app_version: app.package_info().version.to_string(),
    }
}

#[tauri::command]
fn save_settings(app: AppHandle, settings: Settings) -> Result<Settings, String> {
    let mut next = settings;
    next.hotkey = next.hotkey.trim().to_string();
    parse_hotkey(&next.hotkey)?;
    if cfg!(target_os = "macos") && is_macos_conflict_hotkey(&next.hotkey) {
        return Err(
            "На macOS ctrl+space занят сменой языка. Выберите другое сочетание, например ctrl+shift+d."
                .into(),
        );
    }
    next.model_name = crate::settings::DEFAULT_MODEL.to_string();
    next.normalize();
    if let Err(err) = register_current_hotkey(&app, &next.hotkey) {
        restore_saved_hotkey(&app);
        return Err(err);
    }
    next.save()?;
    *app.state::<AppState>().settings.lock().expect("settings") = next.clone();
    let ptt_commands = app
        .state::<AppState>()
        .ptt
        .lock()
        .expect("ptt")
        .set_options(next.ptt_enabled, next.ptt_double_tap_lock);
    ptt::publish_binding(next.ptt_enabled, &next.ptt_key);
    apply_ptt_commands(&app, ptt_commands);
    if !next.diarization_enabled {
        *app.state::<AppState>().diarizer.lock().expect("diarizer") = None;
    }
    if !next.history_enabled {
        // Turning history off clears what was collected, it does not hide it.
        app.state::<AppState>().history.lock().expect("history").clear();
    }
    refresh_tray(&app);
    Ok(next)
}

#[tauri::command]
fn get_dictionary(app: AppHandle) -> Vec<dictionary::Rule> {
    app.state::<AppState>()
        .dictionary
        .lock()
        .expect("dictionary")
        .clone()
}

#[tauri::command]
fn save_dictionary(
    app: AppHandle,
    rules: Vec<dictionary::Rule>,
) -> Result<Vec<dictionary::Rule>, String> {
    let rules = dictionary::sanitize(rules);
    dictionary::save(&rules)?;
    *app.state::<AppState>()
        .dictionary
        .lock()
        .expect("dictionary") = rules.clone();
    Ok(rules)
}

#[tauri::command]
fn preview_dictionary(text: String, rules: Vec<dictionary::Rule>) -> String {
    let rules = dictionary::sanitize(rules);
    dictionary::apply_dictionary(&text, &rules)
}

#[tauri::command]
fn get_history(app: AppHandle) -> Vec<history::HistoryItem> {
    app.state::<AppState>().history.lock().expect("history").entries()
}

#[tauri::command]
fn copy_history_item(app: AppHandle, index: usize) -> Result<(), String> {
    let text = app
        .state::<AppState>()
        .history
        .lock()
        .expect("history")
        .text_at(index)
        .map(str::to_string)
        .ok_or_else(|| "диктовка не найдена".to_string())?;
    crate::platform::copy_text(&text)
}

#[tauri::command]
fn play_history_item(app: AppHandle, index: usize) -> Result<(), String> {
    let audio = app
        .state::<AppState>()
        .history
        .lock()
        .expect("history")
        .audio_at(index)
        .map(<[i16]>::to_vec)
        .ok_or_else(|| "звук не записан".to_string())?;
    app.state::<AppState>()
        .player
        .lock()
        .expect("player")
        .play(&audio)
}

#[tauri::command]
fn clear_history(app: AppHandle) {
    app.state::<AppState>().history.lock().expect("history").clear();
}

#[tauri::command]
fn get_last_phrase(app: AppHandle) -> Option<String> {
    app.state::<AppState>()
        .history
        .lock()
        .expect("history")
        .last_phrase()
        .map(str::to_string)
}

#[tauri::command]
fn pause_hotkey(app: AppHandle) -> Result<(), String> {
    app.global_shortcut()
        .unregister_all()
        .map_err(|err| err.to_string())
}

#[tauri::command]
fn resume_hotkey(app: AppHandle) -> Result<(), String> {
    restore_saved_hotkey(&app)
}

#[tauri::command]
fn hud_snapshot(app: AppHandle) -> crate::hud::HudFrame {
    crate::hud::snapshot(&app)
}

#[tauri::command]
fn toggle_recording(app: AppHandle) -> Result<AppStatus, String> {
    run_toggle_on_main(&app)
}

#[tauri::command]
fn open_permission(kind: String) -> Result<(), String> {
    open_permission_inner(&kind)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let settings = Settings::load();
    let dictionary = dictionary::load();
    let startup_hotkey = settings.hotkey.clone();
    let ptt_logic = ptt::PttLogic::new(settings.ptt_enabled, settings.ptt_double_tap_lock);
    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(shortcut_plugin(&startup_hotkey))
        .manage(AppState {
            settings: Mutex::new(settings),
            dictionary: Mutex::new(dictionary),
            status: Mutex::new(AppStatus::Idle),
            last_toggle: Mutex::new(None),
            tray: Mutex::new(None),
            recorder: Mutex::new(recorder::Recorder::default()),
            engine: Mutex::new(None),
            diarizer: Mutex::new(None),
            engine_error: Mutex::new(None),
            focus: Mutex::new(None),
            record_gen: Mutex::new(0),
            session_gate: Mutex::new(()),
            segment_run: Mutex::new(None),
            chunk_run: Mutex::new(None),
            ptt: Mutex::new(ptt_logic),
            cancel_paste: Mutex::new(false),
            history: Mutex::new(history::History::default()),
            player: Mutex::new(player::Player::default()),
        })
        .setup(|app| {
            build_tray(app.handle())?;
            refresh_tray(app.handle());
            {
                let state = app.state::<AppState>();
                let settings = state.settings.lock().expect("settings");
                ptt::publish_binding(settings.ptt_enabled, &settings.ptt_key);
            }
            pipeline::spawn_engine_in_background(app.handle().clone());
            crate::platform::on_setup(app.handle());
            crate::hud::prefetch(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == crate::hud::HUD_LABEL {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
                return;
            }
            if window.label() != "settings" {
                return;
            }
            match event {
                tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed => {
                    let app = window.app_handle().clone();
                    let _ = thread::Builder::new()
                        .name("dictator-hotkey-restore".into())
                        .spawn(move || {
                            if let Err(err) = restore_saved_hotkey(&app) {
                                eprintln!("dictator: failed to restore hotkey: {err}");
                            }
                        });
                    crate::platform::on_settings_closed(window.app_handle());
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            save_settings,
            get_dictionary,
            save_dictionary,
            preview_dictionary,
            hud_snapshot,
            toggle_recording,
            open_permission,
            pause_hotkey,
            resume_hotkey,
            get_history,
            copy_history_item,
            play_history_item,
            clear_history,
            get_last_phrase,
            update::check_update,
            update::open_release
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            match event {
                tauri::RunEvent::ExitRequested { api, code, .. } => {
                    // Last window closed (the settings pane). Keep the tray app alive.
                    // `app.exit(0)` from the tray Quit item still has Some(code).
                    if code.is_none() {
                        api.prevent_exit();
                    }
                }
                tauri::RunEvent::Exit => pipeline::shutdown(app_handle),
                _ => {}
            }
        });
}

fn shortcut_plugin(hotkey: &str) -> tauri::plugin::TauriPlugin<Wry> {
    let builder = tauri_plugin_global_shortcut::Builder::new().with_handler(on_global_shortcut);
    let builder = match parse_hotkey(hotkey) {
        Ok(shortcut) => builder.with_shortcut(shortcut).unwrap_or_else(|err| {
            eprintln!("dictator: failed to attach startup hotkey: {err}");
            tauri_plugin_global_shortcut::Builder::new().with_handler(on_global_shortcut)
        }),
        Err(_) => builder,
    };
    builder.build()
}

fn on_global_shortcut(app: &AppHandle, shortcut: &Shortcut, event: ShortcutEvent) {
    if event.state() != ShortcutState::Pressed {
        return;
    }
    // Return immediately. tauri-plugin-global-shortcut holds a non-reentrant
    // Mutex around this callback; doing AppKit/tray work here deadlocks the
    // main thread when Carbon delivers KeyReleased (hotkeys appear dead).
    if shortcut.matches(Modifiers::empty(), Code::Escape) {
        enqueue_ptt_edge(app, ptt::Edge::Esc, ptt::mono_ms());
        return;
    }
    schedule_toggle(app);
}

fn schedule_toggle(app: &AppHandle) {
    let app = app.clone();
    let _ = thread::Builder::new()
        .name("dictator-toggle".into())
        .spawn(move || {
            if let Err(err) = run_toggle_on_main(&app) {
                crate::notify::show("Dictator", &err);
            }
        });
}

fn run_toggle_on_main(app: &AppHandle) -> Result<AppStatus, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let _ = tx.send(toggle_recording_inner(&handle));
    })
    .map_err(|err| err.to_string())?;
    rx.recv()
        .map_err(|_| "main thread dropped toggle".to_string())?
}

enum PttWake {
    Edge { edge: ptt::Edge, at_ms: u64 },
    Timer(u64),
}

/// Carbon / AppKit callback: leave the hook before any recording or tray work.
pub(crate) fn enqueue_ptt_edge(app: &AppHandle, edge: ptt::Edge, at_ms: u64) {
    let app = app.clone();
    let _ = thread::Builder::new()
        .name("dictator-ptt".into())
        .spawn(move || {
            let _ = deliver_ptt_edge(&app, edge, at_ms);
        });
}

/// Already off the hook and off the main thread.
pub(crate) fn deliver_ptt_edge(app: &AppHandle, edge: ptt::Edge, at_ms: u64) -> Result<(), String> {
    run_ptt_on_main(app, PttWake::Edge { edge, at_ms })
}

fn run_ptt_on_main(app: &AppHandle, wake: PttWake) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let _ = tx.send(apply_ptt_wake(&handle, wake));
    })
    .map_err(|err| err.to_string())?;
    rx.recv()
        .map_err(|_| "main thread dropped push-to-talk".to_string())?
}

fn apply_ptt_wake(app: &AppHandle, wake: PttWake) -> Result<(), String> {
    let state = app.state::<AppState>();
    let status = *state.status.lock().expect("status");
    let commands = {
        let mut logic = state.ptt.lock().expect("ptt");
        match wake {
            PttWake::Edge { edge, at_ms } => logic.on_edge(at_ms, edge, status),
            PttWake::Timer(gen) => logic.on_timer(gen),
        }
    };
    apply_ptt_commands(app, commands);
    Ok(())
}

fn apply_ptt_commands(app: &AppHandle, commands: Vec<ptt::Command>) {
    for command in commands {
        match command {
            ptt::Command::Start => {
                if pipeline::start_recording(app, true).is_err() {
                    app.state::<AppState>().ptt.lock().expect("ptt").abandon();
                }
            }
            ptt::Command::Stop => {
                pipeline::stop_and_transcribe(app);
            }
            ptt::Command::ShowLock => {
                let _ = app.emit("hud-frame", crate::hud::snapshot(app));
            }
            ptt::Command::CancelRecording => pipeline::cancel_recording(app),
            ptt::Command::CancelPaste => {
                *app.state::<AppState>().cancel_paste.lock().expect("cancel") = true;
            }
            ptt::Command::After { ms, gen } => {
                let app = app.clone();
                let _ = thread::Builder::new()
                    .name("dictator-ptt-timer".into())
                    .spawn(move || {
                        thread::sleep(Duration::from_millis(ms));
                        let _ = run_ptt_on_main(&app, PttWake::Timer(gen));
                    });
            }
        }
    }
}

pub(crate) fn sync_escape_shortcut(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || sync_escape_shortcut_on_main(&handle));
}

fn sync_escape_shortcut_on_main(app: &AppHandle) {
    let status = *app.state::<AppState>().status.lock().expect("status");
    let shortcut = Shortcut::new(None, Code::Escape);
    let manager = app.global_shortcut();
    if status == AppStatus::Idle {
        if manager.is_registered(shortcut) {
            let _ = manager.unregister(shortcut);
        }
        return;
    }
    if manager.is_registered(shortcut) {
        return;
    }
    if let Err(err) = manager.register(shortcut) {
        eprintln!("dictator: escape cancel was not registered: {err}");
    }
}

fn restore_saved_hotkey(app: &AppHandle) -> Result<(), String> {
    let combo = app
        .state::<AppState>()
        .settings
        .lock()
        .expect("settings")
        .hotkey
        .clone();
    register_current_hotkey(app, &combo)
}

fn register_current_hotkey(app: &AppHandle, combo: &str) -> Result<(), String> {
    let shortcut = parse_hotkey(combo)?;
    let manager = app.global_shortcut();
    if manager.is_registered(shortcut) {
        return Ok(());
    }
    manager.unregister_all().map_err(|err| err.to_string())?;
    manager.register(shortcut).map_err(|err| err.to_string())?;
    sync_escape_shortcut(app);
    Ok(())
}

fn build_tray(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let _ = app.remove_tray_by_id("main");
    let status = MenuItem::with_id(app, "status", "Статус: Ожидание", false, None::<&str>)?;
    let hotkey = MenuItem::with_id(app, "hotkey", "Хоткей: ctrl+shift+d", false, None::<&str>)?;
    let toggle = MenuItem::with_id(app, "toggle", "Записать", true, None::<&str>)?;
    let copy_last = MenuItem::with_id(
        app,
        "copy-last",
        "Скопировать последнюю диктовку",
        false,
        None::<&str>,
    )?;
    let settings = MenuItem::with_id(app, "settings", "Настройки…", true, None::<&str>)?;
    let version = MenuItem::with_id(
        app,
        "version",
        format!("Версия {}", app.package_info().version),
        false,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, "quit", "Выход", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &status,
            &hotkey,
            &PredefinedMenuItem::separator(app)?,
            &toggle,
            &copy_last,
            &settings,
            &PredefinedMenuItem::separator(app)?,
            &version,
            &quit,
        ],
    )?;

    let tray = TrayIconBuilder::with_id("main")
        .icon(tray_image(AppStatus::Idle))
        .menu(&menu)
        .show_menu_on_left_click(true)
        .tooltip("Dictator")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "toggle" => schedule_toggle(app),
            "copy-last" => copy_last_phrase(app),
            "settings" => show_settings(app),
            "quit" => {
                pipeline::shutdown(app);
                app.exit(0);
            }
            _ => {}
        });
    #[cfg(target_os = "macos")]
    let tray = tray.icon_as_template(true);
    tray.build(app)?;

    app.state::<AppState>()
        .tray
        .lock()
        .expect("tray")
        .replace(TrayItems {
            status,
            hotkey,
            toggle,
            copy_last,
        });
    Ok(())
}

fn copy_last_phrase(app: &AppHandle) {
    let text = app
        .state::<AppState>()
        .history
        .lock()
        .expect("history")
        .last_phrase()
        .map(str::to_string);
    let Some(text) = text else {
        return;
    };
    match crate::platform::copy_text(&text) {
        Ok(()) => crate::notify::show("Dictator", "Скопировано"),
        Err(err) => crate::notify::show("Dictator", &format!("Буфер недоступен: {err}")),
    }
}

fn toggle_recording_inner(app: &AppHandle) -> Result<AppStatus, String> {
    let state = app.state::<AppState>();
    {
        let mut last = state.last_toggle.lock().expect("debounce");
        if let Some(previous) = *last {
            if previous.elapsed() < Duration::from_millis(350) {
                return Ok(*state.status.lock().expect("status"));
            }
        }
        *last = Some(Instant::now());
    }

    let status = *state.status.lock().expect("status");
    if status == AppStatus::Transcribing {
        return Ok(status);
    }
    state.ptt.lock().expect("ptt").on_session();
    if status == AppStatus::Recording {
        return Ok(pipeline::stop_and_transcribe(app));
    }
    pipeline::start_recording(app, false)
}

pub(crate) fn refresh_tray(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || refresh_tray_on_main(&handle));
}

fn refresh_tray_on_main(app: &AppHandle) {
    let state = app.state::<AppState>();
    let status = *state.status.lock().expect("status");
    let (hotkey, gesture) = {
        let settings = state.settings.lock().expect("settings");
        let gesture =
            ptt::tray_hotkey_line(&settings.hotkey, settings.ptt_enabled, &settings.ptt_key);
        (settings.hotkey.clone(), gesture)
    };
    if let Some(items) = state.tray.lock().expect("tray").as_ref() {
        let _ = items
            .status
            .set_text(format!("Статус: {}", status.label_ru()));
        let _ = items.hotkey.set_text(format!("Хоткей: {gesture}"));
        let toggle_label = if status == AppStatus::Recording {
            "Остановить запись"
        } else {
            "Записать"
        };
        let _ = items.toggle.set_text(toggle_label);
        let _ = items.toggle.set_enabled(status != AppStatus::Transcribing);
        let has_last = state.history.lock().expect("history").last_phrase().is_some();
        let _ = items.copy_last.set_enabled(has_last);
    }
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_tooltip(Some(format!("Dictator — {} ({hotkey})", status.label_ru())));
        #[cfg(target_os = "macos")]
        let _ = tray
            .set_icon_with_as_template(Some(tray_image(status)), matches!(status, AppStatus::Idle));
        #[cfg(not(target_os = "macos"))]
        let _ = tray.set_icon(Some(tray_image(status)));
    }
}

fn tray_image(status: AppStatus) -> Image<'static> {
    let bytes: &[u8] = match status {
        // macOS: black template so the menu bar tints it. Windows/Linux: same
        // green as the settings status pip — black vanishes on a dark tray.
        #[cfg(target_os = "macos")]
        AppStatus::Idle => include_bytes!("../icons/tray-idle.png"),
        #[cfg(not(target_os = "macos"))]
        AppStatus::Idle => include_bytes!("../icons/tray-idle-windows.png"),
        AppStatus::Recording => include_bytes!("../icons/tray-recording.png"),
        AppStatus::Transcribing => include_bytes!("../icons/tray-transcribing.png"),
    };
    Image::from_bytes(bytes).expect("tray icon png")
}

fn apply_window_glass(window: &tauri::WebviewWindow) {
    let _ = window.set_theme(Some(tauri::Theme::Dark));
    // macOS: keep the webview clear so darker vibrancy can show in chrome.
    // Windows: WebView2 transparency is unreliable — solid dark backing instead.
    #[cfg(target_os = "macos")]
    let _ = window.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
    #[cfg(not(target_os = "macos"))]
    let _ = window.set_background_color(Some(tauri::window::Color(28, 28, 30, 255)));
    crate::platform::style_settings(window);
}

fn show_settings(app: &AppHandle) {
    crate::platform::on_settings_opened(app);
    if let Some(window) = app.get_webview_window("settings") {
        apply_window_glass(&window);
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    let Some(config) = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == "settings")
        .cloned()
    else {
        eprintln!("dictator: settings window is not configured");
        return;
    };
    match tauri::WebviewWindowBuilder::from_config(app, &config).and_then(|builder| {
        builder
            .transparent(cfg!(target_os = "macos"))
            .theme(Some(tauri::Theme::Dark))
            .visible(true)
            .build()
    }) {
        Ok(window) => {
            apply_window_glass(&window);
            let _ = window.show();
            let _ = window.set_focus();
        }
        Err(err) => eprintln!("dictator: failed to open settings: {err}"),
    }
}

fn open_permission_inner(kind: &str) -> Result<(), String> {
    crate::platform::open_permission(kind)
}

fn microphone_trusted() -> bool {
    crate::platform::microphone_trusted()
}

fn accessibility_trusted() -> bool {
    crate::platform::is_trusted()
}
