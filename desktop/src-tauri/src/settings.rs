use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

const DEFAULT_HOTKEY: &str = "ctrl+shift+d";
pub const DEFAULT_MODEL: &str = "v3_e2e_rnnt";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub hotkey: String,
    pub paste_enabled: bool,
    /// Paste only when the frontmost app is still the one from recording start.
    /// Old settings files omit this and stay off: paste into the focused field,
    /// or the clipboard when nothing is focused.
    #[serde(default)]
    pub paste_only_original_field: bool,
    /// Drop «э-э» and «мм». Old settings files omit this and stay on.
    #[serde(default = "default_true")]
    pub strip_fillers: bool,
    /// Hold a modifier to dictate. Old settings files omit this and stay on.
    #[serde(default = "default_true")]
    pub ptt_enabled: bool,
    /// `right_command`, `left_command`, `right_control`, `left_control`, `right_option`.
    #[serde(default = "default_ptt_key")]
    pub ptt_key: String,
    /// A second short tap locks the hold so release does not stop. Old files stay on.
    #[serde(default = "default_true")]
    pub ptt_double_tap_lock: bool,
    pub microphone_name: Option<String>,
    pub model_name: String,
    pub preload_model: bool,
    /// Old settings files omit this field and stay off.
    #[serde(default)]
    pub diarization_enabled: bool,
    /// Speakers to look for in the next recording: 2, 3, or -1 (automatic).
    /// Anything else is automatic. Ignored while `diarization_enabled` is false.
    #[serde(default = "default_diarization_speakers")]
    pub diarization_speakers: i32,
    /// Experimental: diarize and transcribe each rotated chunk during the
    /// session, then cluster voice prints once at stop. Off unless the field
    /// is present. Ignored while `diarization_enabled` is false.
    #[serde(default)]
    pub diarization_chunked: bool,
    /// Older settings files still contain this. The session cap is fixed.
    pub max_recording_seconds: f64,
    /// Remember the last dictations in memory (a ring of 20 plus the always-kept
    /// «last dictation»). Old settings files omit this and stay off.
    #[serde(default)]
    pub history_enabled: bool,
    /// Also keep up to 60 s of audio per remembered phrase. Needs
    /// `history_enabled`; alone it stores nothing. Old files omit this and stay off.
    #[serde(default)]
    pub history_audio: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkey: DEFAULT_HOTKEY.to_string(),
            paste_enabled: true,
            paste_only_original_field: false,
            strip_fillers: true,
            ptt_enabled: true,
            ptt_key: default_ptt_key(),
            ptt_double_tap_lock: true,
            microphone_name: None,
            model_name: DEFAULT_MODEL.to_string(),
            preload_model: true,
            diarization_enabled: false,
            diarization_speakers: default_diarization_speakers(),
            diarization_chunked: false,
            max_recording_seconds: 180.0,
            history_enabled: false,
            history_audio: false,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let path = settings_path();
        let Ok(raw) = fs::read_to_string(&path) else {
            return Self::default();
        };
        match serde_json::from_str::<Settings>(&raw) {
            Ok(mut settings) => {
                if settings.hotkey.trim().is_empty() {
                    settings.hotkey = DEFAULT_HOTKEY.to_string();
                }
                if settings.model_name.trim().is_empty() {
                    settings.model_name = DEFAULT_MODEL.to_string();
                }
                if is_macos_conflict_hotkey(&settings.hotkey) {
                    settings.hotkey = DEFAULT_HOTKEY.to_string();
                }
                settings.normalize();
                settings
            }
            Err(_) => Self::default(),
        }
    }

    /// `2` and `3` ask sherpa for that many speakers. Every other value is automatic.
    pub fn speaker_clusters(&self) -> i32 {
        match self.diarization_speakers {
            2 | 3 => self.diarization_speakers,
            _ => -1,
        }
    }

    pub fn normalize(&mut self) {
        self.diarization_speakers = self.speaker_clusters();
        if crate::ptt::PttKey::parse(&self.ptt_key).is_none() {
            self.ptt_key = default_ptt_key();
        }
    }

    pub fn save(&self) -> Result<PathBuf, String> {
        let path = settings_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        let body = serde_json::to_string_pretty(self).map_err(|err| err.to_string())?;
        fs::write(&path, body + "\n").map_err(|err| err.to_string())?;
        Ok(path)
    }

    /// If the user has not picked a mic, persist the built-in one instead of
    /// following macOS system default (often a Bluetooth headset).
    pub fn apply_microphone_preference(&mut self, names: &[String]) -> Option<String> {
        let chosen = crate::recorder::preferred_microphone(names, self.microphone_name.as_deref());
        let saved_missing = self
            .microphone_name
            .as_ref()
            .is_some_and(|saved| !names.is_empty() && !names.iter().any(|name| name == saved));
        if (self.microphone_name.is_none() || saved_missing) && self.microphone_name != chosen {
            self.microphone_name = chosen.clone();
            let _ = self.save();
        }
        self.microphone_name.clone().or(chosen)
    }
}

pub fn settings_path() -> PathBuf {
    let mut dir = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    dir.push("dictator");
    dir.join("settings.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_diarization_field_stays_off() {
        let raw = r#"{
            "hotkey": "ctrl+alt+d",
            "paste_enabled": false,
            "microphone_name": "Built-in",
            "model_name": "v3_e2e_rnnt",
            "preload_model": false,
            "max_recording_seconds": 90.0
        }"#;
        let settings: Settings = serde_json::from_str(raw).expect("settings");
        assert!(!settings.diarization_enabled);
        assert_eq!(settings.diarization_speakers, -1);
        assert!(!settings.diarization_chunked);
        assert!(settings.strip_fillers);
        assert!(settings.ptt_enabled);
        assert!(settings.ptt_double_tap_lock);
        assert_eq!(settings.ptt_key, default_ptt_key());
        assert_eq!(settings.hotkey, "ctrl+alt+d");
        assert!(!settings.paste_enabled);
        assert!(!settings.paste_only_original_field);
        assert_eq!(settings.max_recording_seconds, 90.0);
        assert!(!settings.history_enabled);
        assert!(!settings.history_audio);
    }

    #[test]
    fn history_fields_default_off() {
        let settings: Settings = serde_json::from_str("{}").expect("parse");
        assert!(!settings.history_enabled);
        assert!(!settings.history_audio);
        let settings: Settings =
            serde_json::from_str(r#"{"history_enabled":true}"#).expect("parse");
        assert!(settings.history_enabled);
        assert!(!settings.history_audio);
    }

    #[test]
    fn strip_fillers_can_be_turned_off() {
        let raw = r#"{
            "hotkey": "ctrl+shift+d",
            "paste_enabled": true,
            "paste_only_original_field": true,
            "strip_fillers": false,
            "model_name": "v3_e2e_rnnt",
            "preload_model": true,
            "max_recording_seconds": 180.0
        }"#;
        let settings: Settings = serde_json::from_str(raw).expect("settings");
        assert!(!settings.strip_fillers);
        assert!(settings.paste_only_original_field);
        assert!(Settings::default().strip_fillers);
        assert!(!Settings::default().paste_only_original_field);
        assert!(Settings::default().ptt_enabled);
        assert!(Settings::default().ptt_double_tap_lock);
    }

    #[test]
    fn unknown_ptt_key_falls_back_to_the_platform_default() {
        let mut settings = Settings::default();
        settings.ptt_key = "mouse".into();
        settings.normalize();
        assert_eq!(settings.ptt_key, default_ptt_key());
    }

    #[test]
    fn speaker_count_keeps_only_two_or_three() {
        let mut settings = Settings::default();
        settings.diarization_speakers = 4;
        settings.normalize();
        assert_eq!(settings.speaker_clusters(), -1);
        settings.diarization_speakers = 2;
        assert_eq!(settings.speaker_clusters(), 2);
        settings.diarization_speakers = 3;
        assert_eq!(settings.speaker_clusters(), 3);
    }
}

fn default_diarization_speakers() -> i32 {
    -1
}

fn default_true() -> bool {
    true
}

fn default_ptt_key() -> String {
    crate::ptt::PttKey::platform_default().as_str().to_string()
}

pub fn is_macos_conflict_hotkey(combo: &str) -> bool {
    matches!(
        combo.trim().to_lowercase().replace(' ', "").as_str(),
        "ctrl+shift+space"
            | "control+shift+space"
            | "ctrl+space"
            | "control+space"
            | "<ctrl>+<shift>+<space>"
            | "<ctrl>+<space>"
    )
}
