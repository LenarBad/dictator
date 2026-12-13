//! Push-to-talk beside the session hotkey.
//!
//! Hold the chosen modifier to record and release to paste. A tap shorter
//! than 400 ms waits 200 ms for a second tap, which locks the recording so
//! release no longer stops it. The lock ends itself after 10 minutes.
//! Escape cancels instead of pasting. No microphone and no platform hook.

use std::sync::atomic::{AtomicU16, AtomicU8, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

use crate::AppStatus;

const TAP_MAX_MS: u64 = 400;
const ARM_MS: u64 = 200;
const LOCK_LIMIT_MS: u64 = 10 * 60 * 1000;

const MAC_RIGHT_COMMAND: u16 = 54;
const MAC_LEFT_COMMAND: u16 = 55;
const MAC_LEFT_CONTROL: u16 = 59;
const MAC_RIGHT_CONTROL: u16 = 62;
const MAC_RIGHT_OPTION: u16 = 61;

const MAC_LEFT_COMMAND_MASK: u64 = 0x0000_0008;
const MAC_RIGHT_COMMAND_MASK: u64 = 0x0000_0010;
const MAC_LEFT_CONTROL_MASK: u64 = 0x0000_0001;
const MAC_RIGHT_CONTROL_MASK: u64 = 0x0000_2000;
const MAC_RIGHT_OPTION_MASK: u64 = 0x0000_0040;

/// `VK_ESCAPE`. Observed, never swallowed.
const ESCAPE_VK: u16 = 0x1B;
const VK_LWIN: u16 = 0x5B;
const VK_RWIN: u16 = 0x5C;
const VK_LCONTROL: u16 = 0xA2;
const VK_RCONTROL: u16 = 0xA3;
const VK_RMENU: u16 = 0xA5;

static LISTEN_KEY: AtomicU8 = AtomicU8::new(PttKey::RightCommand as u8);
static SWALLOW_VK: AtomicU16 = AtomicU16::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PttKey {
    RightCommand = 0,
    LeftCommand = 1,
    RightControl = 2,
    LeftControl = 3,
    RightOption = 4,
}

impl PttKey {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RightCommand => "right_command",
            Self::LeftCommand => "left_command",
            Self::RightControl => "right_control",
            Self::LeftControl => "left_control",
            Self::RightOption => "right_option",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Some(match raw.trim() {
            "right_command" => Self::RightCommand,
            "left_command" => Self::LeftCommand,
            "right_control" => Self::RightControl,
            "left_control" => Self::LeftControl,
            "right_option" => Self::RightOption,
            _ => return None,
        })
    }

    pub fn platform_default() -> Self {
        if cfg!(target_os = "windows") {
            Self::RightControl
        } else {
            Self::RightCommand
        }
    }

    /// Lowercase phrase for the tray line: «зажать правый ⌘».
    pub fn tray_label(self) -> &'static str {
        match self {
            Self::RightCommand => "правый ⌘",
            Self::LeftCommand => "левый ⌘",
            Self::RightControl => "правый Ctrl",
            Self::LeftControl => "левый Ctrl",
            Self::RightOption => "правый Option",
        }
    }

    fn mac_keycode(self) -> u16 {
        match self {
            Self::RightCommand => MAC_RIGHT_COMMAND,
            Self::LeftCommand => MAC_LEFT_COMMAND,
            Self::RightControl => MAC_RIGHT_CONTROL,
            Self::LeftControl => MAC_LEFT_CONTROL,
            Self::RightOption => MAC_RIGHT_OPTION,
        }
    }

    fn mac_down_mask(self) -> u64 {
        match self {
            Self::RightCommand => MAC_RIGHT_COMMAND_MASK,
            Self::LeftCommand => MAC_LEFT_COMMAND_MASK,
            Self::RightControl => MAC_RIGHT_CONTROL_MASK,
            Self::LeftControl => MAC_LEFT_CONTROL_MASK,
            Self::RightOption => MAC_RIGHT_OPTION_MASK,
        }
    }

    pub fn windows_vk(self) -> u16 {
        match self {
            Self::RightCommand => VK_RWIN,
            Self::LeftCommand => VK_LWIN,
            Self::RightControl => VK_RCONTROL,
            Self::LeftControl => VK_LCONTROL,
            Self::RightOption => VK_RMENU,
        }
    }

    fn from_tag(tag: u8) -> Self {
        match tag {
            1 => Self::LeftCommand,
            2 => Self::RightControl,
            3 => Self::LeftControl,
            4 => Self::RightOption,
            _ => Self::RightCommand,
        }
    }
}

pub fn publish_binding(enabled: bool, key: &str) {
    let key = PttKey::parse(key).unwrap_or_else(PttKey::platform_default);
    LISTEN_KEY.store(key as u8, Ordering::Relaxed);
    let vk = if enabled { key.windows_vk() } else { 0 };
    SWALLOW_VK.store(vk, Ordering::Relaxed);
}

pub fn listen_key() -> PttKey {
    PttKey::from_tag(LISTEN_KEY.load(Ordering::Relaxed))
}

pub fn swallow_vk() -> u16 {
    SWALLOW_VK.load(Ordering::Relaxed)
}

pub fn mono_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    u64::try_from(START.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub fn tray_hotkey_line(hotkey: &str, enabled: bool, key: &str) -> String {
    if !enabled {
        return hotkey.to_string();
    }
    let key = PttKey::parse(key).unwrap_or_else(PttKey::platform_default);
    format!("{hotkey}, зажать {}", key.tray_label())
}

/// `flagsChanged` for the selected modifier only. Other key codes are ignored.
pub fn classify_macos_flags(listen: PttKey, key_code: u16, flags: u64) -> Option<Edge> {
    if key_code != listen.mac_keycode() {
        return None;
    }
    if flags & listen.mac_down_mask() != 0 {
        Some(Edge::Down)
    } else {
        Some(Edge::Up)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookAction {
    Ignore,
    /// Deliver, and let the key reach the focused app.
    Pass(Edge),
    /// Deliver, and do not call the next hook.
    Swallow(Edge),
}

/// Low-level keyboard hook policy. Only the chosen modifier is eaten.
pub fn classify_windows_key(vk: u16, swallow_vk: u16, down: bool) -> HookAction {
    if down && vk == ESCAPE_VK {
        return HookAction::Pass(Edge::Esc);
    }
    if swallow_vk != 0 && vk == swallow_vk {
        let edge = if down { Edge::Down } else { Edge::Up };
        return HookAction::Swallow(edge);
    }
    HookAction::Ignore
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Down,
    Up,
    Esc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Start,
    /// Stop and paste.
    Stop,
    ShowLock,
    /// Drop the audio. Must not publish.
    CancelRecording,
    /// `publish_transcript` inserts nothing if this landed before the paste.
    CancelPaste,
    After {
        ms: u64,
        gen: u64,
    },
}

impl Command {
    pub fn inserts(self) -> bool {
        matches!(self, Self::Stop)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Holding {
        down_ms: u64,
    },
    Arming {
        up_ms: u64,
    },
    Locked,
    /// Key is still down after a stop or cancel. The matching release is not a new hold.
    IgnoringUntilUp,
}

pub struct PttLogic {
    enabled: bool,
    double_tap_locks: bool,
    phase: Phase,
    timer_gen: u64,
}

impl PttLogic {
    pub fn new(enabled: bool, double_tap_locks: bool) -> Self {
        Self {
            enabled,
            double_tap_locks,
            phase: Phase::Idle,
            timer_gen: 0,
        }
    }

    pub fn is_locked(&self) -> bool {
        self.phase == Phase::Locked
    }

    pub fn on_edge(&mut self, now_ms: u64, edge: Edge, status: AppStatus) -> Vec<Command> {
        match edge {
            Edge::Down => self.on_down(now_ms, status),
            Edge::Up => self.on_up(now_ms),
            Edge::Esc => self.on_esc(status),
        }
    }

    pub fn on_timer(&mut self, gen: u64) -> Vec<Command> {
        if gen != self.timer_gen {
            return Vec::new();
        }
        match self.phase {
            Phase::Arming { .. } | Phase::Locked => {
                self.phase = Phase::Idle;
                self.bump();
                vec![Command::Stop]
            }
            _ => Vec::new(),
        }
    }

    /// The session hotkey, tray, or plaque took the recorder. Do not stop again on release.
    pub fn on_session(&mut self) {
        self.phase = if matches!(self.phase, Phase::Holding { .. }) {
            Phase::IgnoringUntilUp
        } else {
            Phase::Idle
        };
        self.bump();
    }

    pub fn set_options(&mut self, enabled: bool, double_tap_locks: bool) -> Vec<Command> {
        let was = self.enabled;
        self.enabled = enabled;
        self.double_tap_locks = double_tap_locks;
        if was && !enabled && self.owns_session() {
            self.phase = Phase::Idle;
            self.bump();
            vec![Command::Stop]
        } else {
            Vec::new()
        }
    }

    pub fn abandon(&mut self) {
        self.phase = Phase::Idle;
        self.bump();
    }

    fn on_down(&mut self, now_ms: u64, status: AppStatus) -> Vec<Command> {
        if !self.enabled {
            return Vec::new();
        }
        match self.phase {
            Phase::IgnoringUntilUp | Phase::Holding { .. } => Vec::new(),
            Phase::Locked => {
                self.phase = Phase::IgnoringUntilUp;
                self.bump();
                vec![Command::Stop]
            }
            Phase::Arming { up_ms }
                if self.double_tap_locks && now_ms.saturating_sub(up_ms) <= ARM_MS =>
            {
                self.phase = Phase::Locked;
                let gen = self.bump();
                vec![
                    Command::ShowLock,
                    Command::After {
                        ms: LOCK_LIMIT_MS,
                        gen,
                    },
                ]
            }
            Phase::Arming { .. } => Vec::new(),
            Phase::Idle => {
                if status != AppStatus::Idle {
                    return Vec::new();
                }
                self.phase = Phase::Holding { down_ms: now_ms };
                vec![Command::Start]
            }
        }
    }

    fn on_up(&mut self, now_ms: u64) -> Vec<Command> {
        match self.phase {
            Phase::IgnoringUntilUp => {
                self.phase = Phase::Idle;
                Vec::new()
            }
            Phase::Holding { down_ms } => {
                let held = now_ms.saturating_sub(down_ms);
                if !self.double_tap_locks || held >= TAP_MAX_MS {
                    self.phase = Phase::Idle;
                    self.bump();
                    vec![Command::Stop]
                } else {
                    self.phase = Phase::Arming { up_ms: now_ms };
                    let gen = self.bump();
                    vec![Command::After { ms: ARM_MS, gen }]
                }
            }
            _ => Vec::new(),
        }
    }

    fn on_esc(&mut self, status: AppStatus) -> Vec<Command> {
        match status {
            AppStatus::Recording => {
                self.phase = if matches!(self.phase, Phase::Holding { .. }) {
                    Phase::IgnoringUntilUp
                } else {
                    Phase::Idle
                };
                self.bump();
                vec![Command::CancelRecording]
            }
            AppStatus::Transcribing => {
                self.phase = Phase::Idle;
                self.bump();
                vec![Command::CancelPaste]
            }
            AppStatus::Idle => Vec::new(),
        }
    }

    fn owns_session(&self) -> bool {
        matches!(
            self.phase,
            Phase::Holding { .. } | Phase::Arming { .. } | Phase::Locked
        )
    }

    fn bump(&mut self) -> u64 {
        self.timer_gen = self.timer_gen.wrapping_add(1);
        self.timer_gen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn logic() -> PttLogic {
        PttLogic::new(true, true)
    }

    fn after_ms(commands: &[Command], ms: u64) -> Option<u64> {
        commands.iter().find_map(|command| match command {
            Command::After { ms: delay, gen } if *delay == ms => Some(*gen),
            _ => None,
        })
    }

    #[test]
    fn hold_500ms_stops_on_release_without_waiting() {
        let mut ptt = logic();
        assert_eq!(
            ptt.on_edge(0, Edge::Down, AppStatus::Idle),
            vec![Command::Start]
        );
        let up = ptt.on_edge(500, Edge::Up, AppStatus::Recording);
        assert_eq!(up, vec![Command::Stop]);
        assert!(up
            .iter()
            .all(|command| !matches!(command, Command::After { .. })));
    }

    #[test]
    fn two_taps_of_50ms_with_100ms_gap_lock() {
        let mut ptt = logic();
        assert_eq!(
            ptt.on_edge(0, Edge::Down, AppStatus::Idle),
            vec![Command::Start]
        );
        let up = ptt.on_edge(50, Edge::Up, AppStatus::Recording);
        assert!(after_ms(&up, ARM_MS).is_some());
        let second = ptt.on_edge(150, Edge::Down, AppStatus::Recording);
        assert!(second.contains(&Command::ShowLock));
        assert_eq!(after_ms(&second, LOCK_LIMIT_MS), Some(ptt.timer_gen));
        assert!(ptt.is_locked());
        assert!(ptt.on_edge(200, Edge::Up, AppStatus::Recording).is_empty());
        assert!(ptt.is_locked());
    }

    #[test]
    fn escape_while_recording_does_not_publish() {
        let mut ptt = logic();
        ptt.on_edge(0, Edge::Down, AppStatus::Idle);
        let cancel = ptt.on_edge(80, Edge::Esc, AppStatus::Recording);
        assert!(cancel.contains(&Command::CancelRecording));
        assert!(cancel.iter().all(|command| !command.inserts()));
        let release = ptt.on_edge(120, Edge::Up, AppStatus::Idle);
        assert!(release.iter().all(|command| !command.inserts()));
        assert!(!release.contains(&Command::Start));
    }

    #[test]
    fn escape_while_transcribing_cancels_paste_only() {
        let mut ptt = logic();
        let commands = ptt.on_edge(0, Edge::Esc, AppStatus::Transcribing);
        assert_eq!(commands, vec![Command::CancelPaste]);
        assert!(commands.iter().all(|command| !command.inserts()));
    }

    #[test]
    fn short_tap_stops_when_the_arm_timer_fires() {
        let mut ptt = logic();
        ptt.on_edge(0, Edge::Down, AppStatus::Idle);
        let up = ptt.on_edge(50, Edge::Up, AppStatus::Recording);
        let gen = after_ms(&up, ARM_MS).expect("arm");
        assert!(ptt.on_timer(gen.wrapping_sub(1)).is_empty());
        assert_eq!(ptt.on_timer(gen), vec![Command::Stop]);
    }

    #[test]
    fn lock_timer_stops_and_a_stale_arm_timer_does_not() {
        let mut ptt = logic();
        ptt.on_edge(0, Edge::Down, AppStatus::Idle);
        let arm = ptt.on_edge(50, Edge::Up, AppStatus::Recording);
        let arm_gen = after_ms(&arm, ARM_MS).expect("arm");
        let locked = ptt.on_edge(150, Edge::Down, AppStatus::Recording);
        let lock_gen = after_ms(&locked, LOCK_LIMIT_MS).expect("lock");
        assert!(ptt.on_timer(arm_gen).is_empty());
        assert!(ptt.is_locked());
        assert_eq!(ptt.on_timer(lock_gen), vec![Command::Stop]);
        assert!(!ptt.is_locked());
    }

    #[test]
    fn session_hotkey_during_hold_does_not_stop_again_on_release() {
        let mut ptt = logic();
        ptt.on_edge(0, Edge::Down, AppStatus::Idle);
        ptt.on_session();
        assert!(ptt
            .on_edge(500, Edge::Up, AppStatus::Transcribing)
            .is_empty());
    }

    #[test]
    fn session_hotkey_drops_the_lock_timer() {
        let mut ptt = logic();
        ptt.on_edge(0, Edge::Down, AppStatus::Idle);
        ptt.on_edge(50, Edge::Up, AppStatus::Recording);
        let locked = ptt.on_edge(150, Edge::Down, AppStatus::Recording);
        let lock_gen = after_ms(&locked, LOCK_LIMIT_MS).expect("lock");
        ptt.on_session();
        assert!(ptt.on_timer(lock_gen).is_empty());
        assert!(!ptt.is_locked());
    }

    #[test]
    fn press_while_locked_stops_and_release_does_not_start() {
        let mut ptt = logic();
        ptt.on_edge(0, Edge::Down, AppStatus::Idle);
        ptt.on_edge(50, Edge::Up, AppStatus::Recording);
        ptt.on_edge(150, Edge::Down, AppStatus::Recording);
        ptt.on_edge(200, Edge::Up, AppStatus::Recording);
        assert_eq!(
            ptt.on_edge(1_000, Edge::Down, AppStatus::Recording),
            vec![Command::Stop]
        );
        assert!(ptt
            .on_edge(1_100, Edge::Up, AppStatus::Transcribing)
            .is_empty());
    }

    #[test]
    fn double_tap_off_stops_a_short_tap_immediately() {
        let mut ptt = PttLogic::new(true, false);
        ptt.on_edge(0, Edge::Down, AppStatus::Idle);
        assert_eq!(
            ptt.on_edge(50, Edge::Up, AppStatus::Recording),
            vec![Command::Stop]
        );
    }

    #[test]
    fn disabled_or_busy_press_does_not_start() {
        let mut off = PttLogic::new(false, true);
        assert!(off.on_edge(0, Edge::Down, AppStatus::Idle).is_empty());

        let mut ptt = logic();
        assert!(ptt
            .on_edge(0, Edge::Down, AppStatus::Transcribing)
            .is_empty());
        assert!(ptt.on_edge(0, Edge::Down, AppStatus::Recording).is_empty());
    }

    #[test]
    fn turning_ptt_off_mid_hold_asks_to_stop() {
        let mut ptt = logic();
        ptt.on_edge(0, Edge::Down, AppStatus::Idle);
        assert_eq!(ptt.set_options(false, true), vec![Command::Stop]);
        assert!(ptt.on_edge(500, Edge::Up, AppStatus::Idle).is_empty());
    }

    #[test]
    fn right_command_is_not_left_command() {
        let right = PttKey::RightCommand;
        assert_eq!(
            classify_macos_flags(right, MAC_RIGHT_COMMAND, MAC_RIGHT_COMMAND_MASK),
            Some(Edge::Down)
        );
        assert_eq!(
            classify_macos_flags(right, MAC_RIGHT_COMMAND, MAC_LEFT_COMMAND_MASK),
            Some(Edge::Up)
        );
        assert_eq!(
            classify_macos_flags(
                right,
                MAC_LEFT_COMMAND,
                MAC_LEFT_COMMAND_MASK | MAC_RIGHT_COMMAND_MASK
            ),
            None
        );
        assert_eq!(
            classify_macos_flags(
                PttKey::RightControl,
                MAC_LEFT_CONTROL,
                MAC_RIGHT_CONTROL_MASK
            ),
            None
        );
        assert_eq!(
            classify_macos_flags(
                PttKey::RightControl,
                MAC_RIGHT_CONTROL,
                MAC_RIGHT_CONTROL_MASK
            ),
            Some(Edge::Down)
        );
    }

    #[test]
    fn windows_hook_swallows_only_the_chosen_modifier() {
        let right_ctrl = VK_RCONTROL;
        assert_eq!(
            classify_windows_key(b'A' as u16, right_ctrl, true),
            HookAction::Ignore
        );
        assert_eq!(
            classify_windows_key(VK_LCONTROL, right_ctrl, true),
            HookAction::Ignore
        );
        assert_eq!(
            classify_windows_key(ESCAPE_VK, right_ctrl, true),
            HookAction::Pass(Edge::Esc)
        );
        assert_eq!(
            classify_windows_key(ESCAPE_VK, right_ctrl, false),
            HookAction::Ignore
        );
        assert_eq!(
            classify_windows_key(right_ctrl, right_ctrl, true),
            HookAction::Swallow(Edge::Down)
        );
        assert_eq!(
            classify_windows_key(right_ctrl, right_ctrl, false),
            HookAction::Swallow(Edge::Up)
        );
        assert_eq!(
            classify_windows_key(right_ctrl, 0, true),
            HookAction::Ignore
        );
    }

    #[test]
    fn tray_line_names_both_gestures_when_ptt_is_on() {
        assert_eq!(
            tray_hotkey_line("ctrl+shift+d", true, "right_command"),
            "ctrl+shift+d, зажать правый ⌘"
        );
        assert_eq!(
            tray_hotkey_line("ctrl+shift+d", false, "right_command"),
            "ctrl+shift+d"
        );
    }
}
