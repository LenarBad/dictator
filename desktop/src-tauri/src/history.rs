//! Last dictations, memory only. Nothing here touches disk, and evicting an
//! entry releases its audio with it.

use std::collections::VecDeque;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::settings::Settings;

pub const MAX_ENTRIES: usize = 20;
/// Audio longer than this is not kept; the session stays text-only.
pub const MAX_AUDIO_SECONDS: f64 = 60.0;

#[derive(Debug, Clone, Serialize)]
pub struct HistoryItem {
    pub text: String,
    /// Unix time in milliseconds; the settings window formats it.
    pub at_ms: u64,
    pub has_audio: bool,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub text: String,
    at_ms: u64,
    audio: Option<Vec<i16>>,
}

#[derive(Debug, Default)]
pub struct History {
    ring: VecDeque<Entry>,
    last: Option<String>,
}

impl History {
    /// Remember one finished phrase. The «last dictation» slot is always kept,
    /// even with history off; the ring only when `history_enabled`. Audio needs
    /// `history_audio` too — alone it stores nothing.
    pub fn record(&mut self, settings: &Settings, text: &str, audio: Option<Vec<i16>>) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        self.last = Some(text.to_string());
        if !settings.history_enabled {
            return;
        }
        let audio = if settings.history_audio { audio } else { None };
        self.ring.push_back(Entry {
            text: text.to_string(),
            at_ms: now_ms(),
            audio,
        });
        while self.ring.len() > MAX_ENTRIES {
            self.ring.pop_front();
        }
    }

    /// Drop everything collected so far. The «last dictation» slot stays:
    /// the tray menu and the dictionary button use it even with history off.
    pub fn clear(&mut self) {
        self.ring.clear();
    }

    /// Newest first, for the settings list.
    pub fn entries(&self) -> Vec<HistoryItem> {
        self.ring
            .iter()
            .rev()
            .map(|entry| HistoryItem {
                text: entry.text.clone(),
                at_ms: entry.at_ms,
                has_audio: entry.audio.is_some(),
            })
            .collect()
    }

    pub fn last_phrase(&self) -> Option<&str> {
        self.last.as_deref()
    }

    /// Index into the newest-first list `entries` returns.
    pub fn text_at(&self, index: usize) -> Option<&str> {
        self.entry(index).map(|entry| entry.text.as_str())
    }

    pub fn audio_at(&self, index: usize) -> Option<&[i16]> {
        self.entry(index)?.audio.as_deref()
    }

    fn entry(&self, index: usize) -> Option<&Entry> {
        let len = self.ring.len();
        if index >= len {
            return None;
        }
        self.ring.get(len - 1 - index)
    }
}

/// True while the clip still fits the 60-second audio cap.
pub fn audio_fits(samples_len: usize, sample_rate: u32) -> bool {
    if sample_rate == 0 {
        return false;
    }
    (samples_len as f64) / (sample_rate as f64) <= MAX_AUDIO_SECONDS
}

pub fn to_pcm16(samples: &[f32]) -> Vec<i16> {
    samples
        .iter()
        .map(|sample| (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16)
        .collect()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(history: bool, audio: bool) -> Settings {
        Settings {
            history_enabled: history,
            history_audio: audio,
            ..Settings::default()
        }
    }

    #[test]
    fn ring_keeps_the_last_twenty() {
        let mut history = History::default();
        let cfg = settings(true, false);
        for index in 0..21 {
            history.record(&cfg, &format!("фраза {index}"), None);
        }
        let entries = history.entries();
        assert_eq!(entries.len(), MAX_ENTRIES);
        assert_eq!(entries[0].text, "фраза 20");
        assert_eq!(entries[MAX_ENTRIES - 1].text, "фраза 1");
    }

    #[test]
    fn audio_longer_than_a_minute_is_not_kept() {
        assert!(audio_fits(60 * 16_000, 16_000));
        assert!(!audio_fits(61 * 16_000, 16_000));
        assert!(!audio_fits(61 * 16_000 + 1, 16_000));
    }

    #[test]
    fn audio_needs_its_own_switch() {
        let mut history = History::default();
        let audio = Some(vec![0_i16; 160]);
        history.record(&settings(true, false), "текст без звука", audio.clone());
        assert!(!history.entries()[0].has_audio);
        history.record(&settings(true, true), "текст со звуком", audio);
        assert!(history.entries()[0].has_audio);
        // Audio alone never stores text.
        history.record(&settings(false, true), "только звук", Some(vec![0_i16; 16]));
        assert_eq!(history.entries().len(), 2);
    }

    #[test]
    fn clearing_empties_the_ring_but_keeps_the_last_phrase() {
        let mut history = History::default();
        history.record(&settings(true, true), "первая", Some(vec![0_i16; 16]));
        history.record(&settings(true, true), "вторая", None);
        assert_eq!(history.entries().len(), 2);
        history.clear();
        assert!(history.entries().is_empty());
        assert_eq!(history.last_phrase(), Some("вторая"));
    }

    #[test]
    fn last_phrase_survives_history_off() {
        let mut history = History::default();
        history.record(&settings(false, false), "фраза", None);
        assert!(history.entries().is_empty());
        assert_eq!(history.last_phrase(), Some("фраза"));
    }

    #[test]
    fn blank_phrases_are_not_remembered() {
        let mut history = History::default();
        history.record(&settings(true, true), "  ", None);
        assert!(history.entries().is_empty());
        assert_eq!(history.last_phrase(), None);
    }

    #[test]
    fn indexes_match_the_newest_first_list() {
        let mut history = History::default();
        let cfg = settings(true, true);
        history.record(&cfg, "первая", Some(vec![1_i16; 4]));
        history.record(&cfg, "вторая", Some(vec![2_i16; 4]));
        assert_eq!(history.text_at(0), Some("вторая"));
        assert_eq!(history.text_at(1), Some("первая"));
        assert_eq!(history.audio_at(0), Some(&[2_i16; 4][..]));
        assert_eq!(history.text_at(2), None);
        assert!(history.audio_at(2).is_none());
    }

    #[test]
    fn pcm16_clips_to_range() {
        let pcm = to_pcm16(&[-2.0, -1.0, 0.0, 0.5, 1.0, 2.0]);
        assert_eq!(pcm[0], -32767);
        assert_eq!(pcm[1], -32767);
        assert_eq!(pcm[2], 0);
        assert_eq!(pcm[5], i16::MAX);
    }
}