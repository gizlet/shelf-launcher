//! Persistent launcher preferences and favorites, stored atomically under
//! `GIZLET_SAVE_DIR` (or `$HOME/.config/io.gizlet.shelf-launcher` on desktop).
//!
//! SPDX-License-Identifier: GPL-3.0-only

use crate::design::{
    Accent, Appearance, Corners, DarkTone, HighlightStyle, HomeLayout, LightTone, ShelfView,
    SoundVoice, TextSize,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SortMode {
    #[default]
    Name,
    Recent,
    Installed,
}

impl SortMode {
    pub const ALL: [Self; 3] = [Self::Name, Self::Recent, Self::Installed];

    pub fn step(self, delta: i32) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0) as i32;
        Self::ALL[(idx + delta).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LanguageChoice {
    #[default]
    Auto,
    En,
    ZhCn,
}

impl LanguageChoice {
    pub const ALL: [Self; 3] = [Self::Auto, Self::En, Self::ZhCn];

    pub fn step(self, delta: i32) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0) as i32;
        Self::ALL[(idx + delta).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherConfig {
    pub appearance: Appearance,
    /// Half-hour slot (0..=47) when Auto switches to Dark. Default 42 = 21:00.
    pub auto_dark_start: u8,
    /// Half-hour slot (0..=47) when Auto switches back to Light. Default 14 = 07:00.
    pub auto_dark_end: u8,
    pub accent: Accent,
    pub light_tone: LightTone,
    pub dark_tone: DarkTone,
    pub corners: Corners,
    pub highlight: HighlightStyle,
    pub home_layout: HomeLayout,
    pub default_shelf_view: ShelfView,
    pub per_shelf_view: BTreeMap<String, ShelfView>,
    pub sort_mode: SortMode,
    pub favorites_first: bool,
    pub show_all_shelf: bool,
    pub sound_voice: SoundVoice,
    pub bgm_enabled: bool,
    pub bgm_volume: u8,
    pub bgm_track: usize,
    pub text_size: TextSize,
    pub language: LanguageChoice,
    pub favorites: BTreeSet<String>,
    pub hidden_shelves: BTreeSet<String>,
    pub shelf_order: Vec<String>,
    pub welcome_seen: bool,
    pub last_shelf_key: Option<String>,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            appearance: Appearance::Light,
            auto_dark_start: 42, // 21:00
            auto_dark_end: 14,   // 07:00
            accent: Accent::Lime,
            light_tone: LightTone::Warm,
            dark_tone: DarkTone::Black,
            corners: Corners::Rounded,
            highlight: HighlightStyle::Bar,
            home_layout: HomeLayout::Spotlight,
            default_shelf_view: ShelfView::Covers,
            per_shelf_view: BTreeMap::new(),
            sort_mode: SortMode::Name,
            favorites_first: true,
            show_all_shelf: false,
            sound_voice: SoundVoice::Wood,
            bgm_enabled: true,
            bgm_volume: 45,
            bgm_track: 0,
            text_size: TextSize::Standard,
            language: LanguageChoice::Auto,
            favorites: BTreeSet::new(),
            hidden_shelves: BTreeSet::new(),
            shelf_order: Vec::new(),
            welcome_seen: false,
            last_shelf_key: None,
        }
    }
}

impl LauncherConfig {
    pub fn default_path() -> PathBuf {
        if let Some(dir) = std::env::var_os("GIZLET_SAVE_DIR").filter(|p| !p.is_empty()) {
            return PathBuf::from(dir).join("state.json");
        }
        if let Some(home) = std::env::var_os("HOME").filter(|p| !p.is_empty()) {
            return PathBuf::from(home)
                .join(".config")
                .join("io.gizlet.shelf-launcher")
                .join("state.json");
        }
        PathBuf::from("state.json")
    }

    pub fn load(path: &Path, profile_dark_default: Option<bool>) -> Self {
        if let Ok(raw) = std::fs::read_to_string(path)
            && let Ok(mut cfg) = serde_json::from_str::<Self>(&raw)
        {
            cfg.auto_dark_start = cfg.auto_dark_start.min(47);
            cfg.auto_dark_end = cfg.auto_dark_end.min(47);
            cfg.bgm_volume = cfg.bgm_volume.min(100);
            return cfg;
        }
        let mut cfg = Self::default();
        if let Some(true) = profile_dark_default {
            cfg.appearance = Appearance::Dark;
        }
        cfg
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        let body = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(&tmp, body)?;
        std::fs::rename(tmp, path)
    }

    pub fn shelf_view(&self, key: &str) -> ShelfView {
        self.per_shelf_view
            .get(key)
            .copied()
            .unwrap_or(self.default_shelf_view)
    }

    pub fn set_shelf_view(&mut self, key: &str, view: ShelfView) {
        self.per_shelf_view.insert(key.to_string(), view);
    }

    pub fn toggle_favorite(&mut self, app_id: &str) -> bool {
        if self.favorites.contains(app_id) {
            self.favorites.remove(app_id);
            false
        } else {
            self.favorites.insert(app_id.to_string());
            true
        }
    }

    pub fn is_shelf_hidden(&self, key: &str) -> bool {
        self.hidden_shelves.contains(key)
    }

    /// Toggles visibility of `key` while ensuring at least one shelf stays visible.
    pub fn toggle_shelf_hidden(&mut self, key: &str, all_keys: &[String]) -> Option<bool> {
        if self.hidden_shelves.contains(key) {
            self.hidden_shelves.remove(key);
            Some(false)
        } else {
            let visible_count = all_keys
                .iter()
                .filter(|k| !self.hidden_shelves.contains(k.as_str()))
                .count();
            if visible_count <= 1 {
                return None;
            }
            self.hidden_shelves.insert(key.to_string());
            Some(true)
        }
    }

    /// Moves `key` one step earlier (`delta < 0`) or later (`delta > 0`) in `shelf_order`.
    pub fn move_shelf_order(&mut self, key: &str, delta: i32, current_keys: &[String]) -> bool {
        for k in current_keys {
            if !self.shelf_order.contains(k) {
                self.shelf_order.push(k.clone());
            }
        }
        self.shelf_order.retain(|k| current_keys.contains(k));
        let Some(pos) = self.shelf_order.iter().position(|k| k == key) else {
            return false;
        };
        let next = if delta < 0 {
            if pos == 0 {
                return false;
            }
            pos - 1
        } else {
            if pos + 1 >= self.shelf_order.len() {
                return false;
            }
            pos + 1
        };
        self.shelf_order.swap(pos, next);
        true
    }

    pub fn reset_shelf_layout(&mut self) {
        self.hidden_shelves.clear();
        self.shelf_order.clear();
    }

    /// Resolves whether dark mode is currently active given local `(hour, minute)`.
    pub fn is_dark(&self, hour: u8, minute: u8) -> bool {
        match self.appearance {
            Appearance::Light => false,
            Appearance::Dark => true,
            Appearance::Auto => {
                let slot = hour.min(23) * 2 + u8::from(minute >= 30);
                let start = self.auto_dark_start;
                let end = self.auto_dark_end;
                if start == end {
                    false
                } else if start < end {
                    slot >= start && slot < end
                } else {
                    slot >= start || slot < end
                }
            }
        }
    }
}

pub fn format_half_hour(slot: u8, clock_24h: bool) -> String {
    let slot = slot % 48;
    let h = slot / 2;
    let m = (slot % 2) * 30;
    if clock_24h {
        format!("{h:02}:{m:02}")
    } else {
        let suffix = if h < 12 { "AM" } else { "PM" };
        let h12 = match h % 12 {
            0 => 12,
            v => v,
        };
        format!("{h12}:{m:02} {suffix}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_dark_schedule_handles_overnight_and_daytime() {
        let mut cfg = LauncherConfig {
            appearance: Appearance::Auto,
            auto_dark_start: 42, // 21:00
            auto_dark_end: 14,   // 07:00
            ..LauncherConfig::default()
        };
        assert!(cfg.is_dark(22, 0));
        assert!(cfg.is_dark(6, 59));
        assert!(!cfg.is_dark(7, 0));
        assert!(!cfg.is_dark(20, 59));

        cfg.auto_dark_start = 18; // 09:00
        cfg.auto_dark_end = 34; // 17:00
        assert!(cfg.is_dark(12, 0));
        assert!(!cfg.is_dark(20, 0));
    }

    #[test]
    fn save_and_reload_round_trips() {
        let dir = std::env::temp_dir().join(format!("shelf-cfg-{}", std::process::id()));
        let path = dir.join("state.json");
        let mut cfg = LauncherConfig {
            accent: Accent::Teal,
            home_layout: HomeLayout::Grid,
            welcome_seen: true,
            ..LauncherConfig::default()
        };
        cfg.toggle_favorite("io.gizlet.overeaten");
        cfg.set_shelf_view("gba", ShelfView::List);
        cfg.save(&path).unwrap();

        let loaded = LauncherConfig::load(&path, None);
        assert_eq!(loaded, cfg);
        let _ = std::fs::remove_dir_all(dir);
    }
}
