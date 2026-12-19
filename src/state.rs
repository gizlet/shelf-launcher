//! Interactive state machine, input repeat controller, and host action dispatcher
//! for Shelf Launcher (`io.gizlet.shelf-launcher`).
//!
//! Supports all 8 Gizlet OS host-proxy permissions (`apps.read`, `apps.launch`,
//! `status.read`, `system.open`, `device.control`, `fs.external`, `saves.manage`,
//! `packages.manage`) plus public Gizlet Store catalog discovery with graceful
//! degradation in Preview mode, Kids Mode, and partial-permission setups.
//!
//! SPDX-License-Identifier: GPL-3.0-only

use crate::audio::{AudioEngine, Cue};
use crate::config::{LauncherConfig, format_half_hour};
use crate::design::{
    Appearance, HomeGridRule, HomeLayout, Palette, ShelfView, cyclic_delta, damp, damp_cyclic,
    shelf_grid_cols,
};
use crate::host::{
    ALL_PERMISSIONS, AppItem, DeviceStatus, DownloadJob, ExternalEntry, ExternalVolume, HostClient,
    HostError, ProfileInfo, SaveEntry, StorageInfo, format_bytes, must_exit,
};
use crate::i18n::{
    self, Lang, accent_name, appearance_name, corners_name, dark_tone_name, highlight_name,
    home_layout_name, lang_choice_name, light_tone_name, on_off, pick, shelf_view_name,
    sort_mode_name, sound_voice_name, text_size_name,
};
use crate::pinyin::name_initial;
use crate::shelves::{Shelf, build_all_shelves, build_shelves, locate_return_focus};
use crate::store::StoreCatalog;
use gizlet_device_input::Button;
use serde_json::json;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Filter slots for the A–Z Quick Search modal (`All`, `Fav`, `A`..`Z`, `#`).
pub const SEARCH_FILTERS: &[&str] = &[
    "All", "Fav", "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P",
    "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z", "#",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Home,
    Shelf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuTab {
    Library,
    Display,
    Sound,
    Tools,
    System,
    About,
}

impl MenuTab {
    pub const ALL: [Self; 6] = [
        Self::Library,
        Self::Display,
        Self::Sound,
        Self::Tools,
        Self::System,
        Self::About,
    ];

    pub fn step(self, delta: i32) -> Self {
        let idx = Self::ALL.iter().position(|&t| t == self).unwrap_or(0) as i32;
        Self::ALL[(idx + delta).rem_euclid(Self::ALL.len() as i32) as usize]
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&t| t == self).unwrap_or(0)
    }

    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Library => pick(lang, "Library", "库"),
            Self::Display => pick(lang, "Display", "显示"),
            Self::Sound => pick(lang, "Sound", "声音"),
            Self::Tools => pick(lang, "Tools", "工具"),
            Self::System => pick(lang, "System", "系统"),
            Self::About => pick(lang, "About", "关于"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Modal {
    None,
    SetupGuide {
        connect_error: Option<String>,
    },
    Welcome,
    Search {
        filter_idx: usize,
        row: usize,
    },
    ShelfManager {
        row: usize,
    },
    AppDetails {
        app_id: String,
        row: usize,
        confirm_uninstall: bool,
    },
    Menu {
        tab: MenuTab,
        row: usize,
    },
    ThemeEditor {
        row: usize,
    },
    StorePicks {
        row: usize,
    },
    Files {
        vol_idx: usize,
        path: Vec<String>,
        row: usize,
        confirm_rm: bool,
    },
    Saves {
        row: usize,
        confirm_clear: bool,
    },
    Storage {
        row: usize,
        confirm_uninstall: bool,
    },
    Downloads {
        row: usize,
    },
    Services {
        row: usize,
    },
    Permissions {
        row: usize,
    },
    Licenses {
        page: usize,
    },
}

/// Visual control style for the right side of a 6-Tab Menu row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuWidget {
    Text,
    Toggle(bool),
    Meter(u8),
}

#[derive(Clone, Debug)]
pub struct MenuRow {
    pub label: String,
    pub value: String,
    pub action: MenuAction,
    pub enabled: bool,
    pub destructive: bool,
}

impl MenuRow {
    pub fn widget(&self, state: &AppState) -> MenuWidget {
        match self.action {
            MenuAction::FavoritesFirst => MenuWidget::Toggle(state.config.favorites_first),
            MenuAction::ShowAllShelf => MenuWidget::Toggle(state.config.show_all_shelf),
            MenuAction::DeviceMute => MenuWidget::Toggle(state.status.muted),
            MenuAction::BgmEnabled => MenuWidget::Toggle(state.config.bgm_enabled),
            MenuAction::Brightness => MenuWidget::Meter(state.status.brightness),
            MenuAction::DeviceVolume if !state.status.muted => {
                MenuWidget::Meter(state.status.volume)
            }
            MenuAction::NowPlayingVolume => {
                MenuWidget::Meter(state.status.now_playing.as_ref().map_or(0, |np| np.volume))
            }
            MenuAction::BgmVolume => MenuWidget::Meter(state.config.bgm_volume),
            _ => MenuWidget::Text,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    // Library
    OpenSearch,
    OpenShelfManager,
    HomeLayout,
    DefaultShelfView,
    SortMode,
    FavoritesFirst,
    ShowAllShelf,
    RefreshLibrary,
    // Display
    OpenThemeEditor,
    Appearance,
    AutoDarkStart,
    AutoDarkEnd,
    TextSize,
    Brightness,
    Language,
    // Sound
    DeviceVolume,
    DeviceMute,
    NowPlayingToggle,
    NowPlayingTrack,
    NowPlayingVolume,
    SoundVoice,
    BgmEnabled,
    BgmVolume,
    BgmTrack,
    // Tools
    OpenStorePicks,
    OpenFiles,
    OpenSaves,
    OpenStorage,
    OpenDownloads,
    OpenServicesList,
    // System
    NowPlayingOpen,
    OpenStore,
    OpenStoreSearch,
    OpenUpdates,
    OpenSettings,
    OpenProfiles,
    OpenServicesSystem,
    OpenPower,
    SleepNow,
    OpenSystemHome,
    // About
    ShowWelcome,
    OpenPermissions,
    OpenLicenses,
    Noop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeRowKind {
    Appearance,
    Accent,
    LightTone,
    DarkTone,
    Corners,
    Highlight,
}

impl ThemeRowKind {
    pub const ALL: [Self; 6] = [
        Self::Appearance,
        Self::Accent,
        Self::LightTone,
        Self::DarkTone,
        Self::Corners,
        Self::Highlight,
    ];
}

#[derive(Clone, Debug)]
pub struct Toast {
    pub text: String,
    pub is_warning: bool,
    pub remaining: f32,
}

#[derive(Clone, Debug)]
pub struct OsdHud {
    pub label: String,
    pub percent: u8,
    pub muted: bool,
    pub remaining: f32,
}

/// D-pad directional auto-repeat matching ZyperOS `DESIGN.md` §9 (300ms delay, 90ms repeat).
#[derive(Default)]
pub struct DirRepeat {
    held: [f32; 4], // Up, Down, Left, Right
    fired: [bool; 4],
}

impl DirRepeat {
    pub fn poll(
        &mut self,
        held_flags: [bool; 4],
        press_flags: [bool; 4],
        dt: f32,
    ) -> [(bool, bool); 4] {
        let mut out = [(false, false); 4];
        for i in 0..4 {
            if press_flags[i] {
                self.held[i] = 0.0;
                self.fired[i] = false;
                out[i] = (true, false);
            } else if held_flags[i] {
                self.held[i] += dt;
                let threshold = if self.fired[i] { 0.09 } else { 0.30 };
                if self.held[i] >= threshold {
                    self.held[i] -= threshold;
                    self.fired[i] = true;
                    out[i] = (true, true);
                }
            } else {
                self.held[i] = 0.0;
                self.fired[i] = false;
            }
        }
        out
    }
}

pub struct AppState {
    pub config_path: PathBuf,
    pub config: LauncherConfig,
    pub profile: ProfileInfo,
    pub status: DeviceStatus,
    pub raw_apps: Vec<AppItem>,
    pub shelves: Vec<Shelf>,
    pub downloads: Vec<DownloadJob>,
    pub store: StoreCatalog,
    pub ext_volumes: Vec<ExternalVolume>,
    pub ext_entries: Vec<ExternalEntry>,
    pub ext_error: Option<String>,
    pub saves_list: Vec<SaveEntry>,
    pub saves_error: Option<String>,
    pub storage_info: Option<StorageInfo>,
    pub storage_error: Option<String>,
    pub permission_warning: Option<String>,
    pub screen: Screen,
    pub modal: Modal,
    pub setup_mode: bool,
    pub glyphs_dirty: bool,
    pub shelf_idx: usize,
    pub item_idx: usize,
    pub should_exit: bool,
    pub toast: Option<Toast>,
    pub song_toast: Option<Toast>,
    pub osd: Option<OsdHud>,
    pub focus_age: f32,
    pub sheen_t: f32,
    pub anim_shelf_pos: f32,
    pub anim_item_pos: f32,
    pub anim_grid_scroll: f32,
    pub anim_home_scroll: f32,
    pub modal_t: f32,
    pub screen_t: f32,
    pub shelf_enter_t: f32,
    pub shelf_slide_dir: f32,
    pub anim_menu_tab: f32,
    pub anim_row_slot: f32,
    pub anim_row_snap: bool,
    pub idle_secs: f32,
    pub dir_repeat: DirRepeat,
}

impl AppState {
    pub fn new(
        host: &mut HostClient,
        config_path: PathBuf,
        suppress_welcome: bool,
        setup_connect_error: Option<Option<String>>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let profile = host.profile();
        let profile_dark = Some(profile.theme.eq_ignore_ascii_case("dark"));
        let mut config = LauncherConfig::load(&config_path, profile_dark);
        if suppress_welcome {
            config.welcome_seen = true;
        }
        let lang = Lang::resolve(config.language, &profile.language);

        let (raw_apps, permission_warning) = fetch_apps_and_services(host, lang);

        let mut status = DeviceStatus::default();
        if let Ok(st) = host.call("status.get", json!({})) {
            status.apply_status_json(&st);
        }
        let mut downloads = Vec::new();
        if let Ok(dl) = host.call("downloads.list", json!({}))
            && let Some(jobs) = dl["jobs"].as_array()
        {
            downloads = jobs.iter().filter_map(DownloadJob::from_json).collect();
            status.active_downloads = downloads.len();
        }

        let shelves = build_shelves(&raw_apps, &config, lang.is_zh());
        let mut screen = Screen::Home;
        let mut shelf_idx = 0usize;
        let mut item_idx = 0usize;

        if let Some(rc) = host.return_context() {
            if let Some((si, ai)) =
                locate_return_focus(&shelves, &rc.app_id, config.last_shelf_key.as_deref())
            {
                shelf_idx = si;
                item_idx = ai;
                screen = Screen::Shelf;
            }
        } else if let Some(last_key) = &config.last_shelf_key
            && let Some(si) = shelves.iter().position(|s| &s.key == last_key)
        {
            shelf_idx = si;
        }

        let (setup_mode, modal) = if let Some(connect_error) = setup_connect_error {
            (true, Modal::SetupGuide { connect_error })
        } else if !config.welcome_seen {
            (false, Modal::Welcome)
        } else {
            (false, Modal::None)
        };

        let store = StoreCatalog::new(host.is_demo());

        Ok(Self {
            config_path,
            config,
            profile,
            status,
            raw_apps,
            shelves,
            downloads,
            store,
            ext_volumes: Vec::new(),
            ext_entries: Vec::new(),
            ext_error: None,
            saves_list: Vec::new(),
            saves_error: None,
            storage_info: None,
            storage_error: None,
            permission_warning,
            screen,
            modal,
            setup_mode,
            glyphs_dirty: true,
            shelf_idx,
            item_idx,
            should_exit: false,
            toast: None,
            song_toast: None,
            osd: None,
            focus_age: 0.0,
            sheen_t: 0.0,
            anim_shelf_pos: shelf_idx as f32,
            anim_item_pos: item_idx as f32,
            anim_grid_scroll: 0.0,
            anim_home_scroll: 0.0,
            modal_t: 1.0,
            screen_t: 1.0,
            shelf_enter_t: 1.0,
            shelf_slide_dir: 0.0,
            anim_menu_tab: MenuTab::Display.index() as f32,
            anim_row_slot: 0.0,
            anim_row_snap: true,
            idle_secs: 0.0,
            dir_repeat: DirRepeat::default(),
        })
    }

    pub fn lang(&self) -> Lang {
        Lang::resolve(self.config.language, &self.profile.language)
    }

    pub fn is_dark_now(&self) -> bool {
        let (h, m) = local_hour_minute();
        self.config.is_dark(h, m)
    }

    pub fn palette(&self) -> Palette {
        Palette::compute(
            self.is_dark_now(),
            self.config.accent,
            self.config.light_tone,
            self.config.dark_tone,
        )
    }

    pub fn current_shelf(&self) -> Option<&Shelf> {
        self.shelves.get(self.shelf_idx)
    }

    pub fn current_app(&self) -> Option<&AppItem> {
        self.current_shelf()?.apps.get(self.item_idx)
    }

    pub fn current_shelf_view(&self) -> ShelfView {
        self.current_shelf()
            .map(|s| self.config.shelf_view(&s.key))
            .unwrap_or(self.config.default_shelf_view)
    }

    pub fn installed_apps_count(&self) -> usize {
        self.raw_apps
            .iter()
            .filter(|a| a.kind == "app" && !a.is_self)
            .count()
    }

    pub fn installed_services(&self) -> Vec<&AppItem> {
        let mut svcs: Vec<&AppItem> = self
            .raw_apps
            .iter()
            .filter(|a| a.kind == "service")
            .collect();
        svcs.sort_by(|a, b| b.running.cmp(&a.running).then_with(|| a.name.cmp(&b.name)));
        svcs
    }

    pub fn pending_updates_count(&self) -> usize {
        self.raw_apps
            .iter()
            .filter(|a| a.kind == "app" && a.has_update)
            .count()
    }

    pub fn all_shelves_for_manager(&self) -> Vec<Shelf> {
        build_all_shelves(&self.raw_apps, &self.config, self.lang().is_zh())
    }

    /// Filters installed apps matching the selected slot in `SEARCH_FILTERS`.
    /// Matches both ASCII English names and Simplified Chinese Pinyin initials (`src/pinyin.rs`)
    /// so Chinese-titled apps appear cleanly under A–Z instead of falling into `#`.
    pub fn search_matches(&self, filter_idx: usize) -> Vec<&AppItem> {
        let zh = self.lang().is_zh();
        let slot = SEARCH_FILTERS.get(filter_idx).copied().unwrap_or("All");
        let mut list: Vec<&AppItem> = self
            .raw_apps
            .iter()
            .filter(|a| a.kind == "app" && !a.is_self)
            .filter(|a| match slot {
                "All" => true,
                "Fav" => self.config.favorites.contains(&a.id),
                "#" => {
                    let en_init = name_initial(&a.name);
                    let zh_init = name_initial(&a.localized_name);
                    !en_init.is_some_and(|c| c.is_ascii_alphabetic())
                        && !zh_init.is_some_and(|c| c.is_ascii_alphabetic())
                }
                letter => {
                    let target = letter.chars().next().unwrap_or('A');
                    name_initial(&a.name) == Some(target)
                        || name_initial(&a.localized_name) == Some(target)
                }
            })
            .collect();
        list.sort_by(|a, b| {
            let fa = self.config.favorites.contains(&a.id);
            let fb = self.config.favorites.contains(&b.id);
            fb.cmp(&fa).then_with(|| {
                a.display_name(zh)
                    .to_lowercase()
                    .cmp(&b.display_name(zh).to_lowercase())
            })
        });
        list
    }

    /// Returns whether a given `SEARCH_FILTERS` slot matches at least one installed app.
    pub fn search_slot_has_matches(&self, filter_idx: usize) -> bool {
        let slot = SEARCH_FILTERS.get(filter_idx).copied().unwrap_or("All");
        self.raw_apps
            .iter()
            .filter(|a| a.kind == "app" && !a.is_self)
            .any(|a| match slot {
                "All" => true,
                "Fav" => self.config.favorites.contains(&a.id),
                "#" => {
                    !name_initial(&a.name).is_some_and(|c| c.is_ascii_alphabetic())
                        && !name_initial(&a.localized_name).is_some_and(|c| c.is_ascii_alphabetic())
                }
                letter => {
                    let target = letter.chars().next().unwrap_or('A');
                    name_initial(&a.name) == Some(target)
                        || name_initial(&a.localized_name) == Some(target)
                }
            })
    }

    /// Smart-jumps to the previous or next non-empty slot in `SEARCH_FILTERS` (for `L1`/`R1`).
    pub fn next_nonempty_search_filter(&self, cur: usize, dir: i32) -> usize {
        let n = SEARCH_FILTERS.len();
        for step in 1..n {
            let cand = ((cur as i32 + dir * step as i32).rem_euclid(n as i32)) as usize;
            if self.search_slot_has_matches(cand) {
                return cand;
            }
        }
        cur
    }

    /// Snaps all damped animations to their resting target (for deterministic screenshots).
    pub fn snap_animations(&mut self) {
        self.anim_shelf_pos = self.shelf_idx as f32;
        self.anim_item_pos = self.item_idx as f32;
        self.modal_t = 1.0;
        self.screen_t = 1.0;
        self.shelf_enter_t = 1.0;
        self.shelf_slide_dir = 0.0;
        if let Modal::Menu { tab, .. } = self.modal {
            self.anim_menu_tab = tab.index() as f32;
        }
        self.anim_row_snap = true;
        self.sheen_t = 1.0;
    }

    /// Adaptive idle power-saving target FPS for battery-constrained RK3326 handhelds:
    /// 60 FPS while active/animating, 20 FPS on calm animated Home, 12 FPS on static screens/modals.
    pub fn target_fps(&self) -> i32 {
        let shelf_moving = if self.shelves.len() > 4 {
            cyclic_delta(
                self.anim_shelf_pos,
                self.shelf_idx as f32,
                self.shelves.len(),
            )
            .abs()
                > 0.01
        } else {
            (self.anim_shelf_pos - self.shelf_idx as f32).abs() > 0.01
        };
        let item_moving = (self.anim_item_pos - self.item_idx as f32).abs() > 0.01;
        let tab_moving = match self.modal {
            Modal::Menu { tab, .. } => (self.anim_menu_tab - tab.index() as f32).abs() > 0.01,
            _ => false,
        };
        let animating = self.idle_secs < 1.5
            || self.sheen_t < 1.0
            || self.modal_t < 1.0
            || self.screen_t < 1.0
            || self.shelf_enter_t < 1.0
            || shelf_moving
            || item_moving
            || tab_moving
            || self.toast.is_some()
            || self.song_toast.is_some()
            || self.osd.is_some();
        if animating {
            60
        } else if self.modal == Modal::None && self.screen == Screen::Home {
            // Animated console sprite ticks every 90–600ms; 20 FPS keeps it indistinguishable at 1/3 GPU power.
            20
        } else {
            12
        }
    }

    pub fn save_config(&self) {
        let _ = self.config.save(&self.config_path);
    }

    pub fn show_toast(&mut self, text: impl Into<String>, is_warning: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            is_warning,
            remaining: 3.0,
        });
        self.glyphs_dirty = true;
    }

    pub fn show_song_toast(&mut self, text: impl Into<String>) {
        self.song_toast = Some(Toast {
            text: text.into(),
            is_warning: false,
            remaining: 3.5,
        });
        self.glyphs_dirty = true;
    }

    pub fn show_osd(&mut self, label: impl Into<String>, percent: u8, muted: bool) {
        self.osd = Some(OsdHud {
            label: label.into(),
            percent: percent.min(100),
            muted,
            remaining: 1.8,
        });
        self.glyphs_dirty = true;
    }

    pub fn refresh_apps(&mut self, host: &mut HostClient) {
        let lang = self.lang();
        let (apps, warn) = fetch_apps_and_services(host, lang);
        self.raw_apps = apps;
        self.permission_warning = warn;
        self.rebuild_shelves_preserving_focus();
    }

    pub fn refresh_downloads(&mut self, host: &mut HostClient) {
        if let Ok(dl) = host.call("downloads.list", json!({}))
            && let Some(jobs) = dl["jobs"].as_array()
        {
            self.downloads = jobs.iter().filter_map(DownloadJob::from_json).collect();
            self.status.active_downloads = self.downloads.len();
            self.glyphs_dirty = true;
        }
    }

    pub fn load_external_volumes(&mut self, host: &mut HostClient) {
        let lang = self.lang();
        self.ext_error = None;
        if !host.can("fs.external") {
            self.ext_volumes.clear();
            self.ext_entries.clear();
            self.ext_error = Some(permission_hint(lang, "fs.external", host.kids_mode()));
            self.glyphs_dirty = true;
            return;
        }
        match host.call("fs.external.volumes", json!({})) {
            Ok(resp) => {
                self.ext_volumes = resp["volumes"]
                    .as_array()
                    .map(|arr| arr.iter().filter_map(ExternalVolume::from_json).collect())
                    .unwrap_or_default();
                if let Some(first) = self.ext_volumes.first().cloned() {
                    self.load_external_dir(host, &first.id, &[]);
                } else {
                    self.ext_entries.clear();
                }
            }
            Err(e) => {
                self.ext_volumes.clear();
                self.ext_entries.clear();
                self.ext_error = Some(friendly_host_error(lang, &e));
            }
        }
        self.glyphs_dirty = true;
    }

    pub fn load_external_dir(&mut self, host: &mut HostClient, volume_id: &str, path: &[String]) {
        let lang = self.lang();
        self.ext_error = None;
        let rel = path.join("/");
        match host.call(
            "fs.external.ls",
            json!({ "volume": volume_id, "path": rel }),
        ) {
            Ok(resp) => {
                let mut entries: Vec<ExternalEntry> = resp["entries"]
                    .as_array()
                    .map(|arr| arr.iter().filter_map(ExternalEntry::from_json).collect())
                    .unwrap_or_default();
                // Folders first, then files alphabetically.
                entries.sort_by(|a, b| {
                    b.is_dir()
                        .cmp(&a.is_dir())
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });
                self.ext_entries = entries;
            }
            Err(e) => {
                self.ext_entries.clear();
                self.ext_error = Some(friendly_host_error(lang, &e));
            }
        }
        self.glyphs_dirty = true;
    }

    pub fn load_saves(&mut self, host: &mut HostClient) {
        let lang = self.lang();
        self.saves_error = None;
        if !host.can("saves.manage") {
            self.saves_list.clear();
            self.saves_error = Some(permission_hint(lang, "saves.manage", host.kids_mode()));
            self.glyphs_dirty = true;
            return;
        }
        match host.call("saves.list", json!({})) {
            Ok(resp) => {
                let mut list: Vec<SaveEntry> = resp["saves"]
                    .as_array()
                    .map(|arr| arr.iter().filter_map(SaveEntry::from_json).collect())
                    .unwrap_or_default();
                list.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
                self.saves_list = list;
            }
            Err(e) => {
                self.saves_list.clear();
                self.saves_error = Some(friendly_host_error(lang, &e));
            }
        }
        self.glyphs_dirty = true;
    }

    pub fn load_storage(&mut self, host: &mut HostClient) {
        let lang = self.lang();
        self.storage_error = None;
        if !host.can("packages.manage") {
            self.storage_info = None;
            self.storage_error = Some(permission_hint(lang, "packages.manage", host.kids_mode()));
            self.glyphs_dirty = true;
            return;
        }
        match host.call("packages.storage", json!({})) {
            Ok(resp) => {
                self.storage_info = Some(StorageInfo::from_json(&resp));
            }
            Err(e) => {
                self.storage_info = None;
                self.storage_error = Some(friendly_host_error(lang, &e));
            }
        }
        self.glyphs_dirty = true;
    }

    pub fn rebuild_shelves_preserving_focus(&mut self) {
        self.glyphs_dirty = true;
        let prev_shelf_key = self.current_shelf().map(|s| s.key.clone());
        let prev_app_id = self.current_app().map(|a| a.id.clone());
        let zh = self.lang().is_zh();
        self.shelves = build_shelves(&self.raw_apps, &self.config, zh);
        if self.shelves.is_empty() {
            self.shelf_idx = 0;
            self.item_idx = 0;
            self.screen = Screen::Home;
            return;
        }
        if let Some(key) = prev_shelf_key
            && let Some(pos) = self.shelves.iter().position(|s| s.key == key)
        {
            self.shelf_idx = pos;
        } else {
            self.shelf_idx = self.shelf_idx.min(self.shelves.len() - 1);
        }
        let app_len = self.shelves[self.shelf_idx].apps.len();
        if let Some(id) = prev_app_id
            && let Some(pos) = self.shelves[self.shelf_idx]
                .apps
                .iter()
                .position(|a| a.id == id)
        {
            self.item_idx = pos;
        } else if app_len == 0 {
            self.item_idx = 0;
            if self.screen == Screen::Shelf {
                self.screen = Screen::Home;
            }
        } else {
            self.item_idx = self.item_idx.min(app_len - 1);
        }
    }

    pub fn tick(&mut self, dt: f32, host: &mut HostClient, audio: &mut AudioEngine) {
        self.focus_age += dt;
        self.idle_secs = (self.idle_secs + dt).min(60.0);
        if self.sheen_t < 1.0 {
            self.sheen_t = (self.sheen_t + dt * 2.2).min(1.0);
        }
        if self.modal_t < 1.0 {
            self.modal_t = (self.modal_t + dt * 6.8).min(1.0);
        }
        if self.screen_t < 1.0 {
            self.screen_t = (self.screen_t + dt * 6.5).min(1.0);
        }
        if self.shelf_enter_t < 1.0 {
            self.shelf_enter_t = (self.shelf_enter_t + dt * 6.5).min(1.0);
        }
        if self.shelves.len() > 4 {
            self.anim_shelf_pos = damp_cyclic(
                self.anim_shelf_pos,
                self.shelf_idx as f32,
                self.shelves.len(),
                18.0,
                dt,
            );
        } else {
            self.anim_shelf_pos = damp(self.anim_shelf_pos, self.shelf_idx as f32, 18.0, dt);
        }
        self.anim_item_pos = damp(self.anim_item_pos, self.item_idx as f32, 18.0, dt);
        if let Modal::Menu { tab, .. } = self.modal {
            self.anim_menu_tab = damp(self.anim_menu_tab, tab.index() as f32, 24.0, dt);
        }

        if let Some(t) = &mut self.toast {
            t.remaining -= dt;
            if t.remaining <= 0.0 {
                self.toast = None;
            }
        }
        if let Some(t) = &mut self.song_toast {
            t.remaining -= dt;
            if t.remaining <= 0.0 {
                self.song_toast = None;
            }
        }
        if let Some(o) = &mut self.osd {
            o.remaining -= dt;
            if o.remaining <= 0.0 {
                self.osd = None;
            }
        }

        if self.store.poll() {
            self.glyphs_dirty = true;
            self.idle_secs = 0.0;
        }

        for (event, data) in host.events() {
            self.idle_secs = 0.0;
            match event.as_str() {
                "status.changed" => self.status.apply_status_json(&data),
                "now_playing.changed" => {
                    self.status.now_playing = crate::host::NowPlaying::from_json(&data);
                    self.glyphs_dirty = true;
                }
                "downloads.changed" => {
                    if let Some(jobs) = data["jobs"].as_array() {
                        self.downloads = jobs.iter().filter_map(DownloadJob::from_json).collect();
                        self.status.active_downloads = self.downloads.len();
                        self.glyphs_dirty = true;
                    }
                }
                "session.handoff" | "closed" => {
                    self.save_config();
                    self.should_exit = true;
                }
                _ => {}
            }
        }

        let ext_playing = self.status.now_playing.as_ref().is_some_and(|n| n.playing);
        if let Some(track_msg) = audio.update(ext_playing) {
            self.show_song_toast(track_msg);
        }
    }

    pub fn handle_input(
        &mut self,
        presses: &[bool; 16],
        held: &[bool; 16],
        dt: f32,
        canvas_w: f32,
        host: &mut HostClient,
        audio: &mut AudioEngine,
    ) {
        if presses.iter().any(|&v| v) || held.iter().any(|&v| v) {
            self.idle_secs = 0.0;
        }
        let prev_modal = std::mem::discriminant(&self.modal);
        let prev_was_none = self.modal == Modal::None;
        let prev_screen = self.screen;
        self.handle_input_inner(presses, held, dt, canvas_w, host, audio);

        let cur_modal = std::mem::discriminant(&self.modal);
        if cur_modal != prev_modal {
            self.anim_row_snap = true;
            if self.modal != Modal::None {
                // Full slide-in when opening from main screen; brisk refresh when switching sub-modals.
                self.modal_t = if prev_was_none { 0.0 } else { 0.35 };
            }
            if let Modal::Menu { tab, .. } = self.modal {
                self.anim_menu_tab = tab.index() as f32;
            }
        }
        if self.screen != prev_screen {
            self.screen_t = 0.0;
            self.anim_row_snap = true;
        }
    }

    fn handle_input_inner(
        &mut self,
        presses: &[bool; 16],
        held: &[bool; 16],
        dt: f32,
        canvas_w: f32,
        host: &mut HostClient,
        audio: &mut AudioEngine,
    ) {
        let p = |b: Button| presses[b as usize];
        let h = |b: Button| held[b as usize];

        let dirs = self.dir_repeat.poll(
            [
                h(Button::Up),
                h(Button::Down),
                h(Button::Left),
                h(Button::Right),
            ],
            [
                p(Button::Up),
                p(Button::Down),
                p(Button::Left),
                p(Button::Right),
            ],
            dt,
        );
        let (up, up_rep) = dirs[0];
        let (down, down_rep) = dirs[1];
        let (left, left_rep) = dirs[2];
        let (right, right_rep) = dirs[3];

        // `gizlet-device-input` already resolves `GIZLET_SWAP_AB` into logical A (confirm) and B (back).
        let confirm = p(Button::A);
        let back = p(Button::B);
        let x_btn = p(Button::X);
        let y_btn = p(Button::Y);
        let l_btn = p(Button::L1);
        let r_btn = p(Button::R1);
        let l2_btn = p(Button::L2);
        let r2_btn = p(Button::R2);
        let start_btn = p(Button::Start);
        let select_btn = p(Button::Select);

        match self.modal.clone() {
            Modal::SetupGuide { .. } => {
                if confirm || start_btn {
                    self.modal = Modal::None;
                    self.glyphs_dirty = true;
                    audio.play(Cue::Accept, false);
                } else if back || select_btn {
                    audio.play(Cue::Back, false);
                    self.should_exit = true;
                }
                return;
            }
            Modal::Welcome => {
                if confirm || back || start_btn || select_btn {
                    self.config.welcome_seen = true;
                    self.save_config();
                    self.modal = Modal::None;
                    audio.play(Cue::Reward, false);
                }
                return;
            }
            Modal::Search {
                mut filter_idx,
                mut row,
            } => {
                if back || select_btn {
                    self.modal = Modal::None;
                    audio.play(Cue::Back, false);
                    return;
                }
                let n_filters = SEARCH_FILTERS.len();
                if l_btn {
                    filter_idx = self.next_nonempty_search_filter(filter_idx, -1);
                    row = 0;
                    self.anim_row_snap = true;
                    self.reset_focus_timers();
                    audio.play(Cue::Move, false);
                } else if r_btn {
                    filter_idx = self.next_nonempty_search_filter(filter_idx, 1);
                    row = 0;
                    self.anim_row_snap = true;
                    self.reset_focus_timers();
                    audio.play(Cue::Move, false);
                } else if left {
                    filter_idx = (filter_idx + n_filters - 1) % n_filters;
                    row = 0;
                    self.anim_row_snap = true;
                    self.reset_focus_timers();
                    audio.play(Cue::Move, left_rep);
                } else if right {
                    filter_idx = (filter_idx + 1) % n_filters;
                    row = 0;
                    self.anim_row_snap = true;
                    self.reset_focus_timers();
                    audio.play(Cue::Move, right_rep);
                }
                let matches: Vec<AppItem> = self
                    .search_matches(filter_idx)
                    .into_iter()
                    .cloned()
                    .collect();
                if !matches.is_empty() {
                    row = row.min(matches.len() - 1);
                    if up {
                        if row > 0 {
                            row -= 1;
                            self.reset_focus_timers();
                            audio.play(Cue::Move, up_rep);
                        } else if !up_rep {
                            audio.play(Cue::Edge, false);
                        }
                    } else if down {
                        if row + 1 < matches.len() {
                            row += 1;
                            self.reset_focus_timers();
                            audio.play(Cue::Move, down_rep);
                        } else if !down_rep {
                            audio.play(Cue::Edge, false);
                        }
                    }
                    if let Some(app) = matches.get(row) {
                        if confirm {
                            self.modal = Modal::None;
                            self.launch_app(app, host, audio);
                            return;
                        } else if y_btn {
                            self.toggle_favorite_with_toast(app, audio);
                        } else if x_btn {
                            self.modal = Modal::AppDetails {
                                app_id: app.id.clone(),
                                row: 0,
                                confirm_uninstall: false,
                            };
                            audio.play(Cue::Accept, false);
                            return;
                        }
                    }
                } else {
                    row = 0;
                }
                self.modal = Modal::Search { filter_idx, row };
                return;
            }
            Modal::ShelfManager { mut row } => {
                if back {
                    self.save_config();
                    self.modal = Modal::Menu {
                        tab: MenuTab::Library,
                        row: 1,
                    };
                    audio.play(Cue::Back, false);
                    return;
                }
                if select_btn {
                    self.save_config();
                    self.modal = Modal::None;
                    audio.play(Cue::Back, false);
                    return;
                }
                let all = self.all_shelves_for_manager();
                let keys: Vec<String> = all.iter().map(|s| s.key.clone()).collect();
                if all.is_empty() {
                    self.modal = Modal::Menu {
                        tab: MenuTab::Library,
                        row: 1,
                    };
                    return;
                }
                row = row.min(all.len() - 1);
                if up {
                    if row > 0 {
                        row -= 1;
                        audio.play(Cue::Move, up_rep);
                    } else if !up_rep {
                        audio.play(Cue::Edge, false);
                    }
                } else if down {
                    if row + 1 < all.len() {
                        row += 1;
                        audio.play(Cue::Move, down_rep);
                    } else if !down_rep {
                        audio.play(Cue::Edge, false);
                    }
                } else if confirm {
                    let key = &keys[row];
                    match self.config.toggle_shelf_hidden(key, &keys) {
                        Some(_) => {
                            self.save_config();
                            self.rebuild_shelves_preserving_focus();
                            audio.play(Cue::Move, false);
                        }
                        None => {
                            let lang = self.lang();
                            self.show_toast(
                                pick(
                                    lang,
                                    "At least one shelf must stay visible",
                                    "至少需要保留一个可见书架",
                                ),
                                true,
                            );
                            audio.play(Cue::Deny, false);
                        }
                    }
                } else if left || l_btn {
                    let key = keys[row].clone();
                    if self.config.move_shelf_order(&key, -1, &keys) {
                        row = row.saturating_sub(1);
                        self.save_config();
                        self.rebuild_shelves_preserving_focus();
                        audio.play(Cue::Move, left_rep);
                    } else if !left_rep {
                        audio.play(Cue::Edge, false);
                    }
                } else if right || r_btn {
                    let key = keys[row].clone();
                    if self.config.move_shelf_order(&key, 1, &keys) {
                        row = (row + 1).min(all.len() - 1);
                        self.save_config();
                        self.rebuild_shelves_preserving_focus();
                        audio.play(Cue::Move, right_rep);
                    } else if !right_rep {
                        audio.play(Cue::Edge, false);
                    }
                } else if y_btn {
                    self.config.reset_shelf_layout();
                    self.save_config();
                    self.rebuild_shelves_preserving_focus();
                    row = 0;
                    let lang = self.lang();
                    self.show_toast(
                        pick(
                            lang,
                            "Shelf order & visibility reset",
                            "已重置书架排序与显隐",
                        ),
                        false,
                    );
                    audio.play(Cue::Reward, false);
                }
                self.modal = Modal::ShelfManager { row };
                return;
            }
            Modal::StorePicks { mut row } => {
                if back {
                    self.modal = Modal::Menu {
                        tab: MenuTab::Tools,
                        row: 0,
                    };
                    audio.play(Cue::Back, false);
                    return;
                }
                if select_btn {
                    self.modal = Modal::None;
                    audio.play(Cue::Back, false);
                    return;
                }
                if x_btn {
                    self.store.ensure_fetch(true, host.is_demo());
                    self.glyphs_dirty = true;
                    audio.play(Cue::Move, false);
                }
                let count = self.store.picks.len();
                if count > 0 {
                    row = row.min(count - 1);
                    if up {
                        if row > 0 {
                            row -= 1;
                            audio.play(Cue::Move, up_rep);
                        } else if !up_rep {
                            audio.play(Cue::Edge, false);
                        }
                    } else if down {
                        if row + 1 < count {
                            row += 1;
                            audio.play(Cue::Move, down_rep);
                        } else if !down_rep {
                            audio.play(Cue::Edge, false);
                        }
                    } else if confirm {
                        let repo = self.store.picks[row].repo.clone();
                        let target = format!("store/detail/{repo}");
                        self.modal = Modal::None;
                        self.open_system_target(&target, host, audio);
                        return;
                    }
                } else {
                    row = 0;
                }
                self.modal = Modal::StorePicks { row };
                return;
            }
            Modal::Files {
                mut vol_idx,
                mut path,
                mut row,
                mut confirm_rm,
            } => {
                if select_btn {
                    self.modal = Modal::None;
                    audio.play(Cue::Back, false);
                    return;
                }
                if back {
                    if !path.is_empty() {
                        path.pop();
                        row = 0;
                        confirm_rm = false;
                        if let Some(vol) = self.ext_volumes.get(vol_idx).cloned() {
                            self.load_external_dir(host, &vol.id, &path);
                        }
                        audio.play(Cue::Back, false);
                        self.modal = Modal::Files {
                            vol_idx,
                            path,
                            row,
                            confirm_rm,
                        };
                        return;
                    }
                    self.modal = Modal::Menu {
                        tab: MenuTab::Tools,
                        row: 1,
                    };
                    audio.play(Cue::Back, false);
                    return;
                }
                let n_vols = self.ext_volumes.len();
                if n_vols > 1 && (l_btn || r_btn) {
                    vol_idx = if l_btn {
                        (vol_idx + n_vols - 1) % n_vols
                    } else {
                        (vol_idx + 1) % n_vols
                    };
                    path.clear();
                    row = 0;
                    confirm_rm = false;
                    let vid = self.ext_volumes[vol_idx].id.clone();
                    self.load_external_dir(host, &vid, &path);
                    audio.play(Cue::Move, false);
                }
                let lang = self.lang();
                let current_vol = self.ext_volumes.get(vol_idx).cloned();
                if let Some(vol) = current_vol {
                    let count = self.ext_entries.len();
                    if count > 0 {
                        row = row.min(count - 1);
                    } else {
                        row = 0;
                    }
                    if up {
                        confirm_rm = false;
                        if row > 0 {
                            row -= 1;
                            audio.play(Cue::Move, up_rep);
                        } else if !up_rep {
                            audio.play(Cue::Edge, false);
                        }
                    } else if down {
                        confirm_rm = false;
                        if count > 0 && row + 1 < count {
                            row += 1;
                            audio.play(Cue::Move, down_rep);
                        } else if !down_rep {
                            audio.play(Cue::Edge, false);
                        }
                    } else if y_btn && host.can("fs.external") {
                        confirm_rm = false;
                        let mut candidate = "NewFolder".to_string();
                        let mut suffix = 2u32;
                        while self.ext_entries.iter().any(|e| e.name == candidate) && suffix < 99 {
                            candidate = format!("NewFolder-{suffix}");
                            suffix += 1;
                        }
                        let mut full = path.clone();
                        full.push(candidate.clone());
                        match host.call(
                            "fs.external.mkdir",
                            json!({ "volume": vol.id, "path": full.join("/") }),
                        ) {
                            Ok(_) => {
                                self.load_external_dir(host, &vol.id, &path);
                                self.show_toast(
                                    format!(
                                        "{}: {candidate}",
                                        pick(lang, "Created folder", "已新建文件夹")
                                    ),
                                    false,
                                );
                                audio.play(Cue::Reward, false);
                            }
                            Err(e) => {
                                self.show_toast(friendly_host_error(lang, &e), true);
                                audio.play(Cue::Deny, false);
                            }
                        }
                    } else if let Some(entry) = self.ext_entries.get(row).cloned() {
                        if confirm {
                            confirm_rm = false;
                            if entry.is_dir() {
                                path.push(entry.name);
                                row = 0;
                                self.load_external_dir(host, &vol.id, &path);
                                audio.play(Cue::Accept, false);
                            } else if entry.is_gzl() {
                                if !host.can("packages.manage") {
                                    self.show_toast(
                                        permission_hint(lang, "packages.manage", host.kids_mode()),
                                        true,
                                    );
                                    audio.play(Cue::Deny, false);
                                } else {
                                    let mut full = path.clone();
                                    full.push(entry.name.clone());
                                    match host.call(
                                        "packages.install_local",
                                        json!({
                                            "source": "external",
                                            "volume": vol.id,
                                            "path": full.join("/")
                                        }),
                                    ) {
                                        Ok(res) => {
                                            let id = res["id"].as_str().unwrap_or(&entry.name);
                                            let ver = res["version"].as_str().unwrap_or("");
                                            self.refresh_apps(host);
                                            self.show_toast(
                                                format!(
                                                    "{}: {id} v{ver}",
                                                    pick(lang, "Installed", "已安装")
                                                ),
                                                false,
                                            );
                                            audio.play(Cue::Reward, false);
                                        }
                                        Err(e) => {
                                            self.show_toast(friendly_host_error(lang, &e), true);
                                            audio.play(Cue::Deny, false);
                                        }
                                    }
                                }
                            } else {
                                let sz = entry
                                    .size
                                    .map(format_bytes)
                                    .unwrap_or_else(|| entry.kind.clone());
                                self.show_toast(format!("{} · {sz}", entry.name), false);
                                audio.play(Cue::Move, false);
                            }
                        } else if x_btn && host.can("fs.external") {
                            if !confirm_rm {
                                confirm_rm = true;
                                self.show_toast(
                                    format!(
                                        "{} {}",
                                        pick(
                                            lang,
                                            "Press X again to delete",
                                            "再按一次 X 确认删除"
                                        ),
                                        entry.name
                                    ),
                                    true,
                                );
                                audio.play(Cue::Move, false);
                            } else {
                                confirm_rm = false;
                                let mut full = path.clone();
                                full.push(entry.name.clone());
                                match host.call(
                                    "fs.external.rm",
                                    json!({
                                        "volume": vol.id,
                                        "path": full.join("/"),
                                        "recursive": entry.is_dir()
                                    }),
                                ) {
                                    Ok(_) => {
                                        self.load_external_dir(host, &vol.id, &path);
                                        self.show_toast(
                                            format!(
                                                "{}: {}",
                                                pick(lang, "Deleted", "已删除"),
                                                entry.name
                                            ),
                                            false,
                                        );
                                        audio.play(Cue::Back, false);
                                    }
                                    Err(e) => {
                                        self.show_toast(friendly_host_error(lang, &e), true);
                                        audio.play(Cue::Deny, false);
                                    }
                                }
                            }
                        }
                    }
                }
                self.modal = Modal::Files {
                    vol_idx,
                    path,
                    row,
                    confirm_rm,
                };
                return;
            }
            Modal::Saves {
                mut row,
                mut confirm_clear,
            } => {
                if back {
                    self.modal = Modal::Menu {
                        tab: MenuTab::Tools,
                        row: 2,
                    };
                    audio.play(Cue::Back, false);
                    return;
                }
                if select_btn {
                    self.modal = Modal::None;
                    audio.play(Cue::Back, false);
                    return;
                }
                let lang = self.lang();
                let count = self.saves_list.len();
                if count > 0 {
                    row = row.min(count - 1);
                    if up {
                        confirm_clear = false;
                        if row > 0 {
                            row -= 1;
                            audio.play(Cue::Move, up_rep);
                        } else if !up_rep {
                            audio.play(Cue::Edge, false);
                        }
                    } else if down {
                        confirm_clear = false;
                        if row + 1 < count {
                            row += 1;
                            audio.play(Cue::Move, down_rep);
                        } else if !down_rep {
                            audio.play(Cue::Edge, false);
                        }
                    } else if let Some(entry) = self.saves_list.get(row).cloned() {
                        let zip_rel = format!("backups/{}.zip", entry.app_id);
                        if confirm {
                            confirm_clear = false;
                            match host.call(
                                "saves.export",
                                json!({ "app_id": entry.app_id, "dest_in_home": zip_rel }),
                            ) {
                                Ok(res) => {
                                    let bytes = res["bytes"].as_u64().unwrap_or(entry.bytes);
                                    self.show_toast(
                                        format!(
                                            "{}: {zip_rel} ({})",
                                            pick(lang, "Backed up", "已备份存档"),
                                            format_bytes(bytes)
                                        ),
                                        false,
                                    );
                                    audio.play(Cue::Reward, false);
                                }
                                Err(e) => {
                                    self.show_toast(friendly_host_error(lang, &e), true);
                                    audio.play(Cue::Deny, false);
                                }
                            }
                        } else if y_btn {
                            confirm_clear = false;
                            match host.call(
                                "saves.import",
                                json!({ "app_id": entry.app_id, "src_in_home": zip_rel }),
                            ) {
                                Ok(res) => {
                                    let files = res["restored_files"].as_u64().unwrap_or(0);
                                    self.load_saves(host);
                                    self.show_toast(
                                        format!(
                                            "{}: {} ({files})",
                                            pick(lang, "Restored", "已恢复存档"),
                                            entry.name
                                        ),
                                        false,
                                    );
                                    audio.play(Cue::Reward, false);
                                }
                                Err(e) => {
                                    self.show_toast(friendly_host_error(lang, &e), true);
                                    audio.play(Cue::Deny, false);
                                }
                            }
                        } else if x_btn {
                            if !confirm_clear {
                                confirm_clear = true;
                                self.show_toast(
                                    format!(
                                        "{} {}",
                                        pick(
                                            lang,
                                            "Press X again to clear saves for",
                                            "再按一次 X 确认清空存档："
                                        ),
                                        entry.name
                                    ),
                                    true,
                                );
                                audio.play(Cue::Move, false);
                            } else {
                                confirm_clear = false;
                                match host.call("saves.clear", json!({ "app_id": entry.app_id })) {
                                    Ok(res) => {
                                        let cleared = res["cleared_bytes"].as_u64().unwrap_or(0);
                                        self.load_saves(host);
                                        self.show_toast(
                                            format!(
                                                "{}: {} ({})",
                                                pick(lang, "Cleared saves", "已清空存档"),
                                                entry.name,
                                                format_bytes(cleared)
                                            ),
                                            false,
                                        );
                                        audio.play(Cue::Back, false);
                                    }
                                    Err(e) => {
                                        self.show_toast(friendly_host_error(lang, &e), true);
                                        audio.play(Cue::Deny, false);
                                    }
                                }
                            }
                        }
                    }
                } else {
                    row = 0;
                }
                self.modal = Modal::Saves { row, confirm_clear };
                return;
            }
            Modal::Storage {
                mut row,
                mut confirm_uninstall,
            } => {
                if back {
                    self.modal = Modal::Menu {
                        tab: MenuTab::Tools,
                        row: 3,
                    };
                    audio.play(Cue::Back, false);
                    return;
                }
                if select_btn {
                    self.modal = Modal::None;
                    audio.play(Cue::Back, false);
                    return;
                }
                if y_btn {
                    confirm_uninstall = false;
                    self.load_storage(host);
                    audio.play(Cue::Move, false);
                }
                let lang = self.lang();
                let count = self.storage_info.as_ref().map_or(0, |s| s.apps.len());
                if count > 0 {
                    row = row.min(count - 1);
                    if up {
                        confirm_uninstall = false;
                        if row > 0 {
                            row -= 1;
                            audio.play(Cue::Move, up_rep);
                        } else if !up_rep {
                            audio.play(Cue::Edge, false);
                        }
                    } else if down {
                        confirm_uninstall = false;
                        if row + 1 < count {
                            row += 1;
                            audio.play(Cue::Move, down_rep);
                        } else if !down_rep {
                            audio.play(Cue::Edge, false);
                        }
                    } else if let Some(pkg) = self
                        .storage_info
                        .as_ref()
                        .and_then(|s| s.apps.get(row))
                        .cloned()
                    {
                        if confirm {
                            confirm_uninstall = false;
                            if let Some(app) =
                                self.raw_apps.iter().find(|a| a.id == pkg.id).cloned()
                            {
                                self.modal = Modal::AppDetails {
                                    app_id: app.id,
                                    row: 0,
                                    confirm_uninstall: false,
                                };
                                audio.play(Cue::Accept, false);
                                return;
                            }
                        } else if x_btn {
                            if !confirm_uninstall {
                                confirm_uninstall = true;
                                let display = self.app_display_name(&pkg.id);
                                self.show_toast(
                                    format!(
                                        "{} {display}",
                                        pick(
                                            lang,
                                            "Press X again to uninstall",
                                            "再按一次 X 确认卸载"
                                        )
                                    ),
                                    true,
                                );
                                audio.play(Cue::Move, false);
                            } else {
                                confirm_uninstall = false;
                                self.uninstall_package(&pkg.id, host, audio);
                                self.load_storage(host);
                            }
                        }
                    }
                } else {
                    row = 0;
                }
                self.modal = Modal::Storage {
                    row,
                    confirm_uninstall,
                };
                return;
            }
            Modal::Downloads { mut row } => {
                if back {
                    self.modal = Modal::Menu {
                        tab: MenuTab::Tools,
                        row: 4,
                    };
                    audio.play(Cue::Back, false);
                    return;
                }
                if select_btn {
                    self.modal = Modal::None;
                    audio.play(Cue::Back, false);
                    return;
                }
                if y_btn {
                    self.refresh_downloads(host);
                    audio.play(Cue::Move, false);
                }
                let lang = self.lang();
                let count = self.downloads.len();
                if count > 0 {
                    row = row.min(count - 1);
                    if up {
                        if row > 0 {
                            row -= 1;
                            audio.play(Cue::Move, up_rep);
                        } else if !up_rep {
                            audio.play(Cue::Edge, false);
                        }
                    } else if down {
                        if row + 1 < count {
                            row += 1;
                            audio.play(Cue::Move, down_rep);
                        } else if !down_rep {
                            audio.play(Cue::Edge, false);
                        }
                    } else if x_btn {
                        let job = self.downloads[row].clone();
                        if !job.can_cancel {
                            self.show_toast(
                                pick(
                                    lang,
                                    "This download cannot be cancelled now",
                                    "该下载任务当前无法取消",
                                ),
                                true,
                            );
                            audio.play(Cue::Deny, false);
                        } else {
                            match host.call("downloads.cancel", json!({ "id": job.id })) {
                                Ok(_) => {
                                    self.refresh_downloads(host);
                                    self.show_toast(
                                        format!(
                                            "{}: {}",
                                            pick(lang, "Cancelled", "已取消下载"),
                                            job.name
                                        ),
                                        false,
                                    );
                                    audio.play(Cue::Back, false);
                                }
                                Err(e) => {
                                    self.show_toast(friendly_host_error(lang, &e), true);
                                    audio.play(Cue::Deny, false);
                                }
                            }
                        }
                    }
                } else if confirm && host.can("system.open") && !host.kids_mode() {
                    self.modal = Modal::None;
                    self.open_system_target("store", host, audio);
                    return;
                }
                self.modal = Modal::Downloads { row };
                return;
            }
            Modal::Services { mut row } => {
                if back {
                    self.modal = Modal::Menu {
                        tab: MenuTab::Tools,
                        row: 5,
                    };
                    audio.play(Cue::Back, false);
                    return;
                }
                if select_btn {
                    self.modal = Modal::None;
                    audio.play(Cue::Back, false);
                    return;
                }
                let svcs: Vec<AppItem> = self.installed_services().into_iter().cloned().collect();
                if y_btn && host.can("system.open") && !host.kids_mode() {
                    self.modal = Modal::None;
                    self.open_system_target("services", host, audio);
                    return;
                }
                if !svcs.is_empty() {
                    row = row.min(svcs.len() - 1);
                    if up {
                        if row > 0 {
                            row -= 1;
                            audio.play(Cue::Move, up_rep);
                        } else if !up_rep {
                            audio.play(Cue::Edge, false);
                        }
                    } else if down {
                        if row + 1 < svcs.len() {
                            row += 1;
                            audio.play(Cue::Move, down_rep);
                        } else if !down_rep {
                            audio.play(Cue::Edge, false);
                        }
                    } else if confirm {
                        let target = format!("service_detail/{}", svcs[row].id);
                        self.modal = Modal::None;
                        self.open_system_target(&target, host, audio);
                        return;
                    }
                } else {
                    row = 0;
                }
                self.modal = Modal::Services { row };
                return;
            }
            Modal::Permissions { mut row } => {
                if back {
                    self.modal = Modal::Menu {
                        tab: MenuTab::About,
                        row: 1,
                    };
                    audio.play(Cue::Back, false);
                    return;
                }
                if select_btn {
                    self.modal = Modal::None;
                    audio.play(Cue::Back, false);
                    return;
                }
                let count = ALL_PERMISSIONS.len();
                row = row.min(count - 1);
                if up {
                    if row > 0 {
                        row -= 1;
                        audio.play(Cue::Move, up_rep);
                    } else if !up_rep {
                        audio.play(Cue::Edge, false);
                    }
                } else if down {
                    if row + 1 < count {
                        row += 1;
                        audio.play(Cue::Move, down_rep);
                    } else if !down_rep {
                        audio.play(Cue::Edge, false);
                    }
                } else if confirm {
                    let target = format!("app_detail/{}", host.self_app_id());
                    self.modal = Modal::None;
                    self.open_system_target(&target, host, audio);
                    return;
                }
                self.modal = Modal::Permissions { row };
                return;
            }
            Modal::Licenses { page } => {
                let pages = i18n::license_pages(self.lang());
                let total = pages.len().max(1);
                if back || select_btn {
                    self.modal = Modal::Menu {
                        tab: MenuTab::About,
                        row: 2,
                    };
                    audio.play(Cue::Back, false);
                } else if left || l_btn {
                    if page > 0 {
                        self.modal = Modal::Licenses { page: page - 1 };
                        audio.play(Cue::Move, left_rep);
                    } else if !left_rep {
                        audio.play(Cue::Edge, false);
                    }
                } else if right || r_btn || confirm {
                    if page + 1 < total {
                        self.modal = Modal::Licenses { page: page + 1 };
                        audio.play(Cue::Move, right_rep);
                    } else if confirm {
                        self.modal = Modal::Menu {
                            tab: MenuTab::About,
                            row: 2,
                        };
                        audio.play(Cue::Back, false);
                    } else if !right_rep {
                        audio.play(Cue::Edge, false);
                    }
                }
                return;
            }
            Modal::ThemeEditor { mut row } => {
                let total = ThemeRowKind::ALL.len();
                if back {
                    self.save_config();
                    self.modal = Modal::Menu {
                        tab: MenuTab::Display,
                        row: 0,
                    };
                    audio.play(Cue::Back, false);
                    return;
                }
                if select_btn {
                    self.save_config();
                    self.modal = Modal::None;
                    audio.play(Cue::Back, false);
                    return;
                }
                if up {
                    if row > 0 {
                        row -= 1;
                        audio.play(Cue::Move, up_rep);
                    } else if !up_rep {
                        audio.play(Cue::Edge, false);
                    }
                }
                if down {
                    if row + 1 < total {
                        row += 1;
                        audio.play(Cue::Move, down_rep);
                    } else if !down_rep {
                        audio.play(Cue::Edge, false);
                    }
                }
                if left || right || confirm {
                    let delta = if left { -1 } else { 1 };
                    match ThemeRowKind::ALL[row] {
                        ThemeRowKind::Appearance => {
                            self.config.appearance = self.config.appearance.step(delta);
                        }
                        ThemeRowKind::Accent => {
                            self.config.accent = self.config.accent.step(delta);
                        }
                        ThemeRowKind::LightTone => {
                            self.config.light_tone = self.config.light_tone.step(delta);
                        }
                        ThemeRowKind::DarkTone => {
                            self.config.dark_tone = self.config.dark_tone.step(delta);
                        }
                        ThemeRowKind::Corners => {
                            self.config.corners = self.config.corners.toggle();
                        }
                        ThemeRowKind::Highlight => {
                            self.config.highlight = self.config.highlight.step(delta);
                        }
                    }
                    self.save_config();
                    audio.play(Cue::Move, left_rep || right_rep);
                }
                self.modal = Modal::ThemeEditor { row };
                return;
            }
            Modal::AppDetails {
                app_id,
                mut row,
                mut confirm_uninstall,
            } => {
                let Some(app) = self.raw_apps.iter().find(|a| a.id == app_id).cloned() else {
                    self.modal = Modal::None;
                    return;
                };
                let rows = self.app_detail_actions(&app, host);
                if back || x_btn {
                    self.modal = Modal::None;
                    audio.play(Cue::Back, false);
                    return;
                }
                if up {
                    confirm_uninstall = false;
                    if row > 0 {
                        row -= 1;
                        audio.play(Cue::Move, up_rep);
                    } else if !up_rep {
                        audio.play(Cue::Edge, false);
                    }
                }
                if down {
                    confirm_uninstall = false;
                    if row + 1 < rows.len() {
                        row += 1;
                        audio.play(Cue::Move, down_rep);
                    } else if !down_rep {
                        audio.play(Cue::Edge, false);
                    }
                }
                if confirm && let Some((_, action_id, _)) = rows.get(row) {
                    let lang = self.lang();
                    match *action_id {
                        "launch" => {
                            self.modal = Modal::None;
                            self.launch_app(&app, host, audio);
                            return;
                        }
                        "favorite" => {
                            self.toggle_favorite_with_toast(&app, audio);
                        }
                        "export_save" => {
                            let dest = format!("backups/{}.zip", app.id);
                            match host.call(
                                "saves.export",
                                json!({ "app_id": app.id, "dest_in_home": dest }),
                            ) {
                                Ok(res) => {
                                    let bytes = res["bytes"].as_u64().unwrap_or(0);
                                    self.show_toast(
                                        format!(
                                            "{}: {dest} ({})",
                                            pick(lang, "Save backed up", "已备份存档"),
                                            format_bytes(bytes)
                                        ),
                                        false,
                                    );
                                    audio.play(Cue::Reward, false);
                                }
                                Err(e) => {
                                    self.show_toast(friendly_host_error(lang, &e), true);
                                    audio.play(Cue::Deny, false);
                                }
                            }
                        }
                        "sys_detail" => {
                            let target = format!("app_detail/{}", app.id);
                            self.modal = Modal::None;
                            self.open_system_target(&target, host, audio);
                            return;
                        }
                        "updates" => {
                            self.modal = Modal::None;
                            self.open_system_target("store/updates", host, audio);
                            return;
                        }
                        "uninstall" => {
                            if !confirm_uninstall {
                                confirm_uninstall = true;
                                self.show_toast(
                                    format!(
                                        "{} {}",
                                        pick(
                                            lang,
                                            "Press A again to uninstall",
                                            "再按一次 A 确认卸载"
                                        ),
                                        app.display_name(lang.is_zh())
                                    ),
                                    true,
                                );
                                audio.play(Cue::Move, false);
                            } else {
                                self.modal = Modal::None;
                                self.uninstall_package(&app.id, host, audio);
                                return;
                            }
                        }
                        _ => {}
                    }
                }
                self.modal = Modal::AppDetails {
                    app_id,
                    row,
                    confirm_uninstall,
                };
                return;
            }
            Modal::Menu { mut tab, mut row } => {
                if back || select_btn {
                    self.save_config();
                    self.modal = Modal::None;
                    audio.play(Cue::Back, false);
                    return;
                }
                if l_btn {
                    tab = tab.step(-1);
                    row = 0;
                    self.anim_row_snap = true;
                    audio.play(Cue::Move, false);
                } else if r_btn {
                    tab = tab.step(1);
                    row = 0;
                    self.anim_row_snap = true;
                    audio.play(Cue::Move, false);
                }
                let rows = self.menu_rows(tab, host, audio);
                let count = rows.len().max(1);
                row = row.min(count - 1);
                if up {
                    if row > 0 {
                        row -= 1;
                        audio.play(Cue::Move, up_rep);
                    } else if !up_rep {
                        audio.play(Cue::Edge, false);
                    }
                }
                if down {
                    if row + 1 < count {
                        row += 1;
                        audio.play(Cue::Move, down_rep);
                    } else if !down_rep {
                        audio.play(Cue::Edge, false);
                    }
                }
                if (left || right || confirm)
                    && let Some(selected) = rows.get(row)
                {
                    if !selected.enabled {
                        audio.play(Cue::Deny, false);
                    } else {
                        let delta = if left { -1 } else { 1 };
                        self.activate_menu_action(
                            selected.action,
                            confirm,
                            left || right,
                            delta,
                            left_rep || right_rep,
                            host,
                            audio,
                        );
                        if !matches!(self.modal, Modal::Menu { .. }) {
                            return;
                        }
                    }
                }
                self.modal = Modal::Menu { tab, row };
                return;
            }
            Modal::None => {}
        }

        // Top-level screens (Home or Shelf)
        if select_btn {
            self.modal = Modal::Menu {
                tab: MenuTab::Display,
                row: 0,
            };
            audio.play(Cue::Accept, false);
            return;
        }

        match self.screen {
            Screen::Home => {
                if x_btn && self.installed_apps_count() > 0 {
                    self.modal = Modal::Search {
                        filter_idx: 0,
                        row: 0,
                    };
                    self.reset_focus_timers();
                    audio.play(Cue::Accept, false);
                    return;
                }
                let count = self.shelves.len();
                if count == 0 {
                    return;
                }
                if start_btn {
                    self.config.home_layout = self.config.home_layout.next();
                    self.save_config();
                    self.reset_focus_timers();
                    audio.play(Cue::Move, false);
                    return;
                }
                let prev = self.shelf_idx;
                let mut slide_dir = 0.0f32;
                match self.config.home_layout {
                    HomeLayout::Spotlight | HomeLayout::Gallery => {
                        if left || l_btn {
                            self.shelf_idx = (self.shelf_idx + count - 1) % count;
                            slide_dir = -1.0;
                        } else if right || r_btn {
                            self.shelf_idx = (self.shelf_idx + 1) % count;
                            slide_dir = 1.0;
                        } else if l2_btn {
                            let step = 3.min(count.saturating_sub(1));
                            self.shelf_idx = (self.shelf_idx + count - step) % count;
                            slide_dir = -1.0;
                        } else if r2_btn {
                            let step = 3.min(count.saturating_sub(1));
                            self.shelf_idx = (self.shelf_idx + step) % count;
                            slide_dir = 1.0;
                        }
                    }
                    HomeLayout::Grid => {
                        let rule = HomeGridRule::for_count(count, canvas_w);
                        let cols = rule.cols.max(1);
                        if left {
                            if self.shelf_idx > 0 {
                                self.shelf_idx -= 1;
                            } else if !left_rep {
                                audio.play(Cue::Edge, false);
                            }
                        } else if right {
                            if self.shelf_idx + 1 < count {
                                self.shelf_idx += 1;
                            } else if !right_rep {
                                audio.play(Cue::Edge, false);
                            }
                        } else if up {
                            if self.shelf_idx >= cols {
                                self.shelf_idx -= cols;
                            } else if !up_rep {
                                audio.play(Cue::Edge, false);
                            }
                        } else if down {
                            if self.shelf_idx + cols < count {
                                self.shelf_idx += cols;
                            } else if !down_rep {
                                audio.play(Cue::Edge, false);
                            }
                        } else if l2_btn {
                            self.shelf_idx = self.shelf_idx.saturating_sub(cols);
                        } else if r2_btn {
                            self.shelf_idx = (self.shelf_idx + cols).min(count - 1);
                        }
                    }
                }
                if self.shelf_idx != prev {
                    self.config.last_shelf_key = Some(self.shelves[self.shelf_idx].key.clone());
                    self.shelf_slide_dir = slide_dir;
                    self.shelf_enter_t = 0.0;
                    self.reset_focus_timers();
                    audio.play(Cue::Move, left_rep || right_rep || up_rep || down_rep);
                }
                if confirm {
                    if self.shelves[self.shelf_idx].apps.is_empty() {
                        audio.play(Cue::Deny, false);
                    } else {
                        self.config.last_shelf_key = Some(self.shelves[self.shelf_idx].key.clone());
                        self.item_idx = 0;
                        self.anim_item_pos = 0.0;
                        self.anim_grid_scroll = 0.0;
                        self.screen = Screen::Shelf;
                        self.reset_focus_timers();
                        audio.play(Cue::Accept, false);
                    }
                } else if back && (self.setup_mode || host.is_preview()) {
                    if self.setup_mode {
                        self.modal = Modal::SetupGuide {
                            connect_error: None,
                        };
                        self.glyphs_dirty = true;
                        audio.play(Cue::Back, false);
                    } else {
                        audio.play(Cue::Back, false);
                        self.should_exit = true;
                    }
                } else if y_btn {
                    // Quick open Tools / Store Picks on Y from Home.
                    self.modal = Modal::Menu {
                        tab: MenuTab::Tools,
                        row: 0,
                    };
                    audio.play(Cue::Accept, false);
                }
            }
            Screen::Shelf => {
                if back {
                    self.screen = Screen::Home;
                    self.reset_focus_timers();
                    audio.play(Cue::Back, false);
                    return;
                }
                if (l2_btn || r2_btn) && self.shelves.len() > 1 {
                    let sc = self.shelves.len();
                    self.shelf_idx = if l2_btn {
                        (self.shelf_idx + sc - 1) % sc
                    } else {
                        (self.shelf_idx + 1) % sc
                    };
                    self.config.last_shelf_key = Some(self.shelves[self.shelf_idx].key.clone());
                    self.item_idx = 0;
                    self.anim_item_pos = 0.0;
                    self.anim_grid_scroll = 0.0;
                    self.anim_row_snap = true;
                    self.screen_t = 0.0;
                    self.reset_focus_timers();
                    audio.play(Cue::Move, false);
                    return;
                }
                let Some(shelf) = self.shelves.get(self.shelf_idx) else {
                    self.screen = Screen::Home;
                    return;
                };
                let shelf_key = shelf.key.clone();
                let count = shelf.apps.len();
                if count == 0 {
                    self.screen = Screen::Home;
                    return;
                }
                if start_btn {
                    let next = self.config.shelf_view(&shelf_key).next();
                    self.config.set_shelf_view(&shelf_key, next);
                    self.save_config();
                    self.reset_focus_timers();
                    audio.play(Cue::Move, false);
                    return;
                }
                let view = self.config.shelf_view(&shelf_key);
                let prev = self.item_idx;
                match view {
                    ShelfView::Covers => {
                        if left {
                            self.item_idx = (self.item_idx + count - 1) % count;
                        } else if right {
                            self.item_idx = (self.item_idx + 1) % count;
                        } else if l_btn {
                            self.item_idx = self.item_idx.saturating_sub(4);
                        } else if r_btn {
                            self.item_idx = (self.item_idx + 4).min(count - 1);
                        }
                    }
                    ShelfView::Grid => {
                        let cols = shelf_grid_cols(canvas_w);
                        if left {
                            if self.item_idx > 0 {
                                self.item_idx -= 1;
                            } else if !left_rep {
                                audio.play(Cue::Edge, false);
                            }
                        } else if right {
                            if self.item_idx + 1 < count {
                                self.item_idx += 1;
                            } else if !right_rep {
                                audio.play(Cue::Edge, false);
                            }
                        } else if up {
                            if self.item_idx >= cols {
                                self.item_idx -= cols;
                            } else if !up_rep {
                                audio.play(Cue::Edge, false);
                            }
                        } else if down {
                            if self.item_idx + cols < count {
                                self.item_idx += cols;
                            } else if !down_rep {
                                audio.play(Cue::Edge, false);
                            }
                        } else if l_btn {
                            self.item_idx = self.item_idx.saturating_sub(cols * 2);
                        } else if r_btn {
                            self.item_idx = (self.item_idx + cols * 2).min(count - 1);
                        }
                    }
                    ShelfView::List => {
                        if up {
                            if self.item_idx > 0 {
                                self.item_idx -= 1;
                            } else if !up_rep {
                                audio.play(Cue::Edge, false);
                            }
                        } else if down {
                            if self.item_idx + 1 < count {
                                self.item_idx += 1;
                            } else if !down_rep {
                                audio.play(Cue::Edge, false);
                            }
                        } else if l_btn || left {
                            self.item_idx = self.item_idx.saturating_sub(6);
                        } else if r_btn || right {
                            self.item_idx = (self.item_idx + 6).min(count - 1);
                        }
                    }
                }
                if self.item_idx != prev {
                    self.reset_focus_timers();
                    audio.play(Cue::Move, left_rep || right_rep || up_rep || down_rep);
                }

                if let Some(app) = self.current_app().cloned() {
                    if confirm {
                        self.launch_app(&app, host, audio);
                    } else if x_btn {
                        self.modal = Modal::AppDetails {
                            app_id: app.id,
                            row: 0,
                            confirm_uninstall: false,
                        };
                        audio.play(Cue::Accept, false);
                    } else if y_btn {
                        self.toggle_favorite_with_toast(&app, audio);
                    }
                }
            }
        }
    }

    fn toggle_favorite_with_toast(&mut self, app: &AppItem, audio: &mut AudioEngine) {
        let fav = self.config.toggle_favorite(&app.id);
        self.save_config();
        self.rebuild_shelves_preserving_focus();
        let lang = self.lang();
        let name = app.display_name(lang.is_zh());
        let msg = if fav {
            format!(
                "{} — {}",
                name,
                pick(lang, "Added to Favorites", "已加入收藏")
            )
        } else {
            format!(
                "{} — {}",
                name,
                pick(lang, "Removed from Favorites", "已取消收藏")
            )
        };
        self.show_toast(msg, false);
        audio.play(if fav { Cue::Reward } else { Cue::Back }, false);
    }

    fn uninstall_package(&mut self, app_id: &str, host: &mut HostClient, audio: &mut AudioEngine) {
        let lang = self.lang();
        let name = self.app_display_name(app_id);
        match host.call("packages.uninstall", json!({ "id": app_id })) {
            Ok(_) => {
                self.config.favorites.remove(app_id);
                self.save_config();
                self.refresh_apps(host);
                self.show_toast(
                    format!("{}: {name}", pick(lang, "Uninstalled", "已卸载")),
                    false,
                );
                audio.play(Cue::Back, false);
            }
            Err(e) => {
                self.show_toast(friendly_host_error(lang, &e), true);
                audio.play(Cue::Deny, false);
            }
        }
    }

    pub fn app_display_name(&self, app_id: &str) -> String {
        let zh = self.lang().is_zh();
        self.raw_apps
            .iter()
            .find(|a| a.id == app_id)
            .map(|a| a.display_name(zh).to_string())
            .unwrap_or_else(|| app_id.to_string())
    }

    fn reset_focus_timers(&mut self) {
        self.focus_age = 0.0;
        self.sheen_t = 0.0;
    }

    fn launch_app(&mut self, app: &AppItem, host: &mut HostClient, audio: &mut AudioEngine) {
        let lang = self.lang();
        if host.is_preview() {
            audio.play(Cue::Deny, false);
            self.show_toast(
                pick(
                    lang,
                    "Preview mode (read-only) — set as home launcher to launch apps",
                    "当前为只读试用模式，设为主屏启动器后即可直接启动应用",
                ),
                true,
            );
            return;
        }
        if !host.can("apps.launch") {
            audio.play(Cue::Deny, false);
            self.show_toast(
                pick(
                    lang,
                    "Missing \"Launch apps\" permission",
                    "未授予「启动应用」权限",
                ),
                true,
            );
            return;
        }
        self.save_config();
        let method = if app.running {
            "apps.resume"
        } else {
            "apps.launch"
        };
        match host.call(method, json!({ "id": app.id })) {
            Ok(answer) => {
                audio.play(Cue::Accept, false);
                if must_exit(&answer) {
                    self.should_exit = true;
                } else {
                    self.show_toast(
                        format!(
                            "{}: {}",
                            pick(lang, "Demo launch", "演示启动"),
                            app.display_name(lang.is_zh())
                        ),
                        false,
                    );
                }
            }
            Err(e) => {
                audio.play(Cue::Deny, false);
                self.show_toast(friendly_host_error(lang, &e), true);
            }
        }
    }

    fn open_system_target(&mut self, target: &str, host: &mut HostClient, audio: &mut AudioEngine) {
        let lang = self.lang();
        if host.is_preview() {
            audio.play(Cue::Deny, false);
            self.show_toast(
                pick(
                    lang,
                    "Preview mode (read-only) — system shortcuts require home launcher mode",
                    "只读试用模式下无法跳转系统页",
                ),
                true,
            );
            return;
        }
        if !host.can("system.open") {
            audio.play(Cue::Deny, false);
            self.show_toast(
                pick(
                    lang,
                    "Missing \"Open system pages\" permission",
                    "未授予「打开系统页面」权限",
                ),
                true,
            );
            return;
        }
        self.save_config();
        match host.call("system.open", json!({ "target": target })) {
            Ok(answer) => {
                audio.play(Cue::Accept, false);
                if must_exit(&answer) {
                    self.should_exit = true;
                } else {
                    self.show_toast(format!("system.open(\"{target}\")"), false);
                }
            }
            Err(e) => {
                audio.play(Cue::Deny, false);
                self.show_toast(friendly_host_error(lang, &e), true);
            }
        }
    }

    /// Returns `(label, action_id, destructive)` rows for `Modal::AppDetails`.
    pub fn app_detail_actions(
        &self,
        app: &AppItem,
        host: &HostClient,
    ) -> Vec<(String, &'static str, bool)> {
        let lang = self.lang();
        let is_fav = self.config.favorites.contains(&app.id);
        let mut rows = vec![
            (
                if app.running {
                    pick(lang, "Resume Background App", "恢复后台应用").into()
                } else {
                    pick(lang, "Launch App", "启动应用").into()
                },
                "launch",
                false,
            ),
            (
                if is_fav {
                    pick(lang, "Remove from Favorites", "从收藏中移除").into()
                } else {
                    pick(lang, "Add to Favorites", "加入收藏").into()
                },
                "favorite",
                false,
            ),
        ];
        if host.can("saves.manage") && !host.is_preview() && !host.kids_mode() {
            rows.push((
                pick(lang, "Export Save Backup (.zip)", "备份应用存档（.zip）").into(),
                "export_save",
                false,
            ));
        }
        if host.can("system.open") && !host.kids_mode() {
            rows.push((
                pick(lang, "System App Details", "系统应用详情").into(),
                "sys_detail",
                false,
            ));
            if app.has_update {
                rows.push((
                    pick(lang, "Open Store Updates", "前往商店更新").into(),
                    "updates",
                    false,
                ));
            }
        }
        if host.can("packages.manage") && !host.is_preview() && !host.kids_mode() {
            rows.push((
                pick(lang, "Uninstall App", "卸载应用").into(),
                "uninstall",
                true,
            ));
        }
        rows
    }

    pub fn menu_rows(&self, tab: MenuTab, host: &HostClient, audio: &AudioEngine) -> Vec<MenuRow> {
        let lang = self.lang();
        let can_ctrl = host.can("device.control") && !host.is_preview();
        let can_sys = host.can("system.open") && !host.is_preview();
        let kids = host.kids_mode();

        match tab {
            MenuTab::Library => vec![
                MenuRow {
                    label: pick(lang, "Quick Search (A–Z)", "A–Z 快速检索").into(),
                    value: format!("{} ›", self.installed_apps_count()),
                    action: MenuAction::OpenSearch,
                    enabled: self.installed_apps_count() > 0,
                    destructive: false,
                },
                MenuRow {
                    label: pick(lang, "Manage Shelves", "管理书架排序与显隐").into(),
                    value: format!("{} ›", self.shelves.len()),
                    action: MenuAction::OpenShelfManager,
                    enabled: !self.raw_apps.is_empty(),
                    destructive: false,
                },
                MenuRow {
                    label: pick(lang, "Home Screen", "首页布局").into(),
                    value: home_layout_name(lang, self.config.home_layout).into(),
                    action: MenuAction::HomeLayout,
                    enabled: true,
                    destructive: false,
                },
                MenuRow {
                    label: pick(lang, "Default Shelf View", "默认书架视图").into(),
                    value: shelf_view_name(lang, self.config.default_shelf_view).into(),
                    action: MenuAction::DefaultShelfView,
                    enabled: true,
                    destructive: false,
                },
                MenuRow {
                    label: pick(lang, "Sort Order", "排序方式").into(),
                    value: sort_mode_name(lang, self.config.sort_mode).into(),
                    action: MenuAction::SortMode,
                    enabled: true,
                    destructive: false,
                },
                MenuRow {
                    label: pick(lang, "Favorites First", "收藏置顶").into(),
                    value: on_off(lang, self.config.favorites_first).into(),
                    action: MenuAction::FavoritesFirst,
                    enabled: true,
                    destructive: false,
                },
                MenuRow {
                    label: pick(lang, "Show \"All\" Shelf", "显示「全部」书架").into(),
                    value: on_off(lang, self.config.show_all_shelf).into(),
                    action: MenuAction::ShowAllShelf,
                    enabled: true,
                    destructive: false,
                },
                MenuRow {
                    label: pick(lang, "Refresh Library", "刷新应用库").into(),
                    value: "›".into(),
                    action: MenuAction::RefreshLibrary,
                    enabled: host.can("apps.read"),
                    destructive: false,
                },
            ],
            MenuTab::Display => {
                let mut rows = vec![
                    MenuRow {
                        label: pick(lang, "Theme & Live Preview", "主题配色与预览").into(),
                        value: format!(
                            "{} · {} ›",
                            accent_name(lang, self.config.accent),
                            highlight_name(lang, self.config.highlight)
                        ),
                        action: MenuAction::OpenThemeEditor,
                        enabled: true,
                        destructive: false,
                    },
                    MenuRow {
                        label: pick(lang, "Appearance", "外观模式").into(),
                        value: appearance_name(lang, self.config.appearance).into(),
                        action: MenuAction::Appearance,
                        enabled: true,
                        destructive: false,
                    },
                ];
                if self.config.appearance == Appearance::Auto {
                    rows.push(MenuRow {
                        label: pick(lang, "Dark Hours Start", "夜间深色开始").into(),
                        value: format_half_hour(
                            self.config.auto_dark_start,
                            self.profile.clock_24h,
                        ),
                        action: MenuAction::AutoDarkStart,
                        enabled: true,
                        destructive: false,
                    });
                    rows.push(MenuRow {
                        label: pick(lang, "Dark Hours End", "夜间深色结束").into(),
                        value: format_half_hour(self.config.auto_dark_end, self.profile.clock_24h),
                        action: MenuAction::AutoDarkEnd,
                        enabled: true,
                        destructive: false,
                    });
                }
                rows.push(MenuRow {
                    label: pick(lang, "Font Size", "字体大小").into(),
                    value: text_size_name(lang, self.config.text_size).into(),
                    action: MenuAction::TextSize,
                    enabled: true,
                    destructive: false,
                });
                rows.push(MenuRow {
                    label: pick(lang, "Screen Brightness", "屏幕亮度").into(),
                    value: format!("{}%", self.status.brightness),
                    action: MenuAction::Brightness,
                    enabled: can_ctrl,
                    destructive: false,
                });
                rows.push(MenuRow {
                    label: pick(lang, "Language", "界面语言").into(),
                    value: lang_choice_name(lang, self.config.language).into(),
                    action: MenuAction::Language,
                    enabled: true,
                    destructive: false,
                });
                rows
            }
            MenuTab::Sound => {
                let mut rows = vec![
                    MenuRow {
                        label: pick(lang, "Device Volume", "设备音量").into(),
                        value: if self.status.muted {
                            pick(lang, "Muted", "已静音").into()
                        } else {
                            format!("{}%", self.status.volume)
                        },
                        action: MenuAction::DeviceVolume,
                        enabled: can_ctrl,
                        destructive: false,
                    },
                    MenuRow {
                        label: pick(lang, "Mute Output", "静音输出").into(),
                        value: on_off(lang, self.status.muted).into(),
                        action: MenuAction::DeviceMute,
                        enabled: can_ctrl,
                        destructive: false,
                    },
                ];
                if let Some(np) = &self.status.now_playing {
                    rows.push(MenuRow {
                        label: format!("Now: {}", np.title),
                        value: if np.playing {
                            pick(lang, "Pause", "暂停").into()
                        } else {
                            pick(lang, "Play", "播放").into()
                        },
                        action: MenuAction::NowPlayingToggle,
                        enabled: can_ctrl && !kids,
                        destructive: false,
                    });
                    rows.push(MenuRow {
                        label: pick(lang, "Media Track", "切歌与停止").into(),
                        value: pick(lang, "< Prev · Next > · Stop", "< 上首 · 下首 > · 停止")
                            .into(),
                        action: MenuAction::NowPlayingTrack,
                        enabled: can_ctrl && !kids,
                        destructive: false,
                    });
                    rows.push(MenuRow {
                        label: pick(lang, "Media Volume", "媒体音量").into(),
                        value: format!("{}%", np.volume),
                        action: MenuAction::NowPlayingVolume,
                        enabled: can_ctrl && !kids,
                        destructive: false,
                    });
                }
                rows.push(MenuRow {
                    label: pick(lang, "Interface Sound", "界面音效").into(),
                    value: sound_voice_name(lang, self.config.sound_voice).into(),
                    action: MenuAction::SoundVoice,
                    enabled: true,
                    destructive: false,
                });
                rows.push(MenuRow {
                    label: pick(lang, "Menu Music (CC0 8-bit)", "菜单音乐（CC0）").into(),
                    value: on_off(lang, self.config.bgm_enabled).into(),
                    action: MenuAction::BgmEnabled,
                    enabled: true,
                    destructive: false,
                });
                rows.push(MenuRow {
                    label: pick(lang, "Music Volume", "音乐音量").into(),
                    value: format!("{}%", self.config.bgm_volume),
                    action: MenuAction::BgmVolume,
                    enabled: self.config.bgm_enabled,
                    destructive: false,
                });
                rows.push(MenuRow {
                    label: pick(lang, "Current Track", "当前曲目").into(),
                    value: audio.track_label(self.config.bgm_track),
                    action: MenuAction::BgmTrack,
                    enabled: self.config.bgm_enabled && !audio.tracks.is_empty(),
                    destructive: false,
                });
                rows
            }
            MenuTab::Tools => {
                let perm_badge = |granted: bool| -> String {
                    if granted {
                        "›".into()
                    } else if kids {
                        pick(lang, "Kids Lock ›", "儿童模式限制 ›").into()
                    } else {
                        pick(lang, "Perm Off ›", "未授权 ›").into()
                    }
                };
                let svc_count = self.installed_services().len();
                let running_svcs = self
                    .installed_services()
                    .iter()
                    .filter(|s| s.running)
                    .count();
                vec![
                    MenuRow {
                        label: pick(lang, "Store Picks & Discover", "商店精选发现").into(),
                        value: if self.store.picks.is_empty() {
                            pick(lang, "Browse ›", "查看 ›").into()
                        } else {
                            format!("{} ›", self.store.picks.len())
                        },
                        action: MenuAction::OpenStorePicks,
                        enabled: !kids,
                        destructive: false,
                    },
                    MenuRow {
                        label: pick(lang, "External Files & .gzl", "外置存储与 .gzl 安装").into(),
                        value: perm_badge(host.can("fs.external")),
                        action: MenuAction::OpenFiles,
                        enabled: true,
                        destructive: false,
                    },
                    MenuRow {
                        label: pick(lang, "Save Vault (Backup)", "存档保险箱（备份/恢复）").into(),
                        value: perm_badge(host.can("saves.manage")),
                        action: MenuAction::OpenSaves,
                        enabled: true,
                        destructive: false,
                    },
                    MenuRow {
                        label: pick(lang, "Storage & Packages", "存储空间与卸载").into(),
                        value: perm_badge(host.can("packages.manage")),
                        action: MenuAction::OpenStorage,
                        enabled: true,
                        destructive: false,
                    },
                    MenuRow {
                        label: pick(lang, "Downloads Queue", "下载队列").into(),
                        value: if self.downloads.is_empty() {
                            pick(lang, "Idle ›", "空闲 ›").into()
                        } else {
                            format!("{} ›", self.downloads.len())
                        },
                        action: MenuAction::OpenDownloads,
                        enabled: host.can("status.read"),
                        destructive: false,
                    },
                    MenuRow {
                        label: pick(lang, "Background Services", "后台服务状态").into(),
                        value: format!("{running_svcs}/{svc_count} ›"),
                        action: MenuAction::OpenServicesList,
                        enabled: !kids,
                        destructive: false,
                    },
                ]
            }
            MenuTab::System => {
                let mut rows = Vec::new();
                if self.status.now_playing.is_some() && can_sys && !kids {
                    rows.push(MenuRow {
                        label: pick(lang, "Now Playing Screen", "正在播放页面").into(),
                        value: "›".into(),
                        action: MenuAction::NowPlayingOpen,
                        enabled: true,
                        destructive: false,
                    });
                }
                if !kids {
                    rows.push(MenuRow {
                        label: pick(lang, "Gizlet Store", "质子商店").into(),
                        value: "›".into(),
                        action: MenuAction::OpenStore,
                        enabled: can_sys,
                        destructive: false,
                    });
                    rows.push(MenuRow {
                        label: pick(lang, "Store Search", "商店搜索").into(),
                        value: "›".into(),
                        action: MenuAction::OpenStoreSearch,
                        enabled: can_sys,
                        destructive: false,
                    });
                    let updates = self.pending_updates_count();
                    rows.push(MenuRow {
                        label: pick(lang, "Store Updates", "检查应用更新").into(),
                        value: if updates > 0 {
                            format!("{updates} ›")
                        } else {
                            pick(lang, "Up to date ›", "已是最新 ›").into()
                        },
                        action: MenuAction::OpenUpdates,
                        enabled: can_sys,
                        destructive: false,
                    });
                    rows.push(MenuRow {
                        label: pick(lang, "System Settings", "系统设置").into(),
                        value: "›".into(),
                        action: MenuAction::OpenSettings,
                        enabled: can_sys,
                        destructive: false,
                    });
                    rows.push(MenuRow {
                        label: pick(lang, "System Services", "系统服务管理").into(),
                        value: "›".into(),
                        action: MenuAction::OpenServicesSystem,
                        enabled: can_sys,
                        destructive: false,
                    });
                }
                rows.push(MenuRow {
                    label: pick(lang, "Switch Profile", "切换档案").into(),
                    value: format!("{} ›", self.profile.name),
                    action: MenuAction::OpenProfiles,
                    enabled: can_sys,
                    destructive: false,
                });
                rows.push(MenuRow {
                    label: pick(lang, "Sleep Now", "立即休眠").into(),
                    value: "›".into(),
                    action: MenuAction::SleepNow,
                    enabled: can_ctrl,
                    destructive: false,
                });
                rows.push(MenuRow {
                    label: pick(lang, "Power Menu", "电源选项").into(),
                    value: "›".into(),
                    action: MenuAction::OpenPower,
                    enabled: can_sys,
                    destructive: false,
                });
                rows.push(MenuRow {
                    label: pick(lang, "Gizlet System Home", "返回系统内置主屏").into(),
                    value: "›".into(),
                    action: MenuAction::OpenSystemHome,
                    enabled: can_sys || host.is_demo() || host.is_preview(),
                    destructive: true,
                });
                rows
            }
            MenuTab::About => {
                let granted = ALL_PERMISSIONS
                    .iter()
                    .filter(|(p, _, _)| host.can(p))
                    .count();
                vec![
                    MenuRow {
                        label: pick(lang, "Welcome & ZyperOS QR", "欢迎页与 ZyperOS 二维码").into(),
                        value: "›".into(),
                        action: MenuAction::ShowWelcome,
                        enabled: true,
                        destructive: false,
                    },
                    MenuRow {
                        label: pick(lang, "Host Permissions", "主机代理权限状态").into(),
                        value: format!("{granted}/{} ›", ALL_PERMISSIONS.len()),
                        action: MenuAction::OpenPermissions,
                        enabled: true,
                        destructive: false,
                    },
                    MenuRow {
                        label: pick(
                            lang,
                            "Licenses & NOTICE (GPL-3.0)",
                            "开源协议与声明（GPL-3.0）",
                        )
                        .into(),
                        value: "›".into(),
                        action: MenuAction::OpenLicenses,
                        enabled: true,
                        destructive: false,
                    },
                    MenuRow {
                        label: pick(lang, "Upstream Website", "上游项目网站").into(),
                        value: "https://zyperos.com".into(),
                        action: MenuAction::Noop,
                        enabled: true,
                        destructive: false,
                    },
                    MenuRow {
                        label: pick(lang, "Version", "版本号").into(),
                        value: format!("v{}", env!("SHELF_LAUNCHER_VERSION")),
                        action: MenuAction::Noop,
                        enabled: true,
                        destructive: false,
                    },
                    MenuRow {
                        label: pick(lang, "Installed Library", "已装应用数").into(),
                        value: format!("{}", self.installed_apps_count()),
                        action: MenuAction::Noop,
                        enabled: true,
                        destructive: false,
                    },
                ]
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn activate_menu_action(
        &mut self,
        action: MenuAction,
        confirm: bool,
        step_dir: bool,
        delta: i32,
        held_rep: bool,
        host: &mut HostClient,
        audio: &mut AudioEngine,
    ) {
        let lang = self.lang();
        match action {
            MenuAction::OpenSearch => {
                if confirm {
                    self.modal = Modal::Search {
                        filter_idx: 0,
                        row: 0,
                    };
                    self.reset_focus_timers();
                    audio.play(Cue::Accept, false);
                }
            }
            MenuAction::OpenShelfManager => {
                if confirm {
                    self.modal = Modal::ShelfManager { row: 0 };
                    audio.play(Cue::Accept, false);
                }
            }
            MenuAction::HomeLayout => {
                self.config.home_layout = self.config.home_layout.step(delta);
                self.save_config();
                audio.play(Cue::Move, held_rep);
            }
            MenuAction::DefaultShelfView => {
                self.config.default_shelf_view = self.config.default_shelf_view.step(delta);
                self.save_config();
                audio.play(Cue::Move, held_rep);
            }
            MenuAction::SortMode => {
                self.config.sort_mode = self.config.sort_mode.step(delta);
                self.save_config();
                self.rebuild_shelves_preserving_focus();
                audio.play(Cue::Move, held_rep);
            }
            MenuAction::FavoritesFirst => {
                self.config.favorites_first = !self.config.favorites_first;
                self.save_config();
                self.rebuild_shelves_preserving_focus();
                audio.play(Cue::Move, held_rep);
            }
            MenuAction::ShowAllShelf => {
                self.config.show_all_shelf = !self.config.show_all_shelf;
                self.save_config();
                self.rebuild_shelves_preserving_focus();
                audio.play(Cue::Move, held_rep);
            }
            MenuAction::RefreshLibrary => {
                if confirm {
                    self.refresh_apps(host);
                    self.show_toast(
                        format!(
                            "{} ({})",
                            pick(lang, "Library refreshed", "已刷新应用库"),
                            self.installed_apps_count()
                        ),
                        false,
                    );
                    audio.play(Cue::Reward, false);
                }
            }
            MenuAction::OpenThemeEditor => {
                if confirm {
                    self.modal = Modal::ThemeEditor { row: 0 };
                    audio.play(Cue::Accept, false);
                } else {
                    audio.play(Cue::Deny, false);
                }
            }
            MenuAction::Appearance => {
                self.config.appearance = self.config.appearance.step(delta);
                self.save_config();
                audio.play(Cue::Move, held_rep);
            }
            MenuAction::AutoDarkStart => {
                self.config.auto_dark_start =
                    (self.config.auto_dark_start as i32 + delta).rem_euclid(48) as u8;
                self.save_config();
                audio.play(Cue::Move, held_rep);
            }
            MenuAction::AutoDarkEnd => {
                self.config.auto_dark_end =
                    (self.config.auto_dark_end as i32 + delta).rem_euclid(48) as u8;
                self.save_config();
                audio.play(Cue::Move, held_rep);
            }
            MenuAction::TextSize => {
                self.config.text_size = self.config.text_size.step(delta);
                self.save_config();
                audio.play(Cue::Move, held_rep);
            }
            MenuAction::Brightness => {
                let next = (self.status.brightness as i32 + delta * 5).clamp(5, 100) as u8;
                if next == self.status.brightness {
                    if !held_rep {
                        audio.play(Cue::Edge, false);
                    }
                    return;
                }
                if host
                    .call("device.set_brightness", json!({ "percent": next }))
                    .is_ok()
                {
                    self.status.brightness = next;
                    self.show_osd(pick(lang, "Brightness", "亮度"), next, false);
                    audio.play(Cue::Move, held_rep);
                } else {
                    audio.play(Cue::Deny, false);
                }
            }
            MenuAction::Language => {
                self.config.language = self.config.language.step(delta);
                self.save_config();
                self.rebuild_shelves_preserving_focus();
                audio.play(Cue::Move, held_rep);
            }
            MenuAction::DeviceVolume => {
                let next = (self.status.volume as i32 + delta * 5).clamp(0, 100) as u8;
                if next == self.status.volume {
                    if !held_rep {
                        audio.play(Cue::Edge, false);
                    }
                    return;
                }
                if host
                    .call("device.set_volume", json!({ "percent": next }))
                    .is_ok()
                {
                    self.status.volume = next;
                    if next > 0 {
                        self.status.muted = false;
                    }
                    self.show_osd(pick(lang, "Volume", "音量"), next, self.status.muted);
                    audio.play(Cue::Move, held_rep);
                } else {
                    audio.play(Cue::Deny, false);
                }
            }
            MenuAction::DeviceMute => {
                let next = !self.status.muted;
                if host
                    .call("device.set_muted", json!({ "muted": next }))
                    .is_ok()
                {
                    self.status.muted = next;
                    self.show_osd(pick(lang, "Volume", "音量"), self.status.volume, next);
                    audio.play(Cue::Move, held_rep);
                } else {
                    audio.play(Cue::Deny, false);
                }
            }
            MenuAction::NowPlayingToggle => {
                if confirm && let Some(np) = self.status.now_playing.clone() {
                    let cmd = if np.playing { "pause" } else { "play" };
                    if host
                        .call("media.command", json!({ "id": np.id, "command": cmd }))
                        .is_ok()
                    {
                        if let Some(cur) = &mut self.status.now_playing {
                            cur.playing = cmd == "play";
                            cur.state = if cur.playing { "playing" } else { "paused" }.into();
                        }
                        audio.play(Cue::Accept, false);
                    } else {
                        audio.play(Cue::Deny, false);
                    }
                }
            }
            MenuAction::NowPlayingTrack => {
                if let Some(np) = self.status.now_playing.clone() {
                    let cmd = if step_dir {
                        if delta < 0 { "previous" } else { "next" }
                    } else {
                        "stop"
                    };
                    if host
                        .call("media.command", json!({ "id": np.id, "command": cmd }))
                        .is_ok()
                    {
                        if cmd == "stop" {
                            self.status.now_playing = None;
                        }
                        audio.play(Cue::Move, false);
                    } else {
                        audio.play(Cue::Deny, false);
                    }
                }
            }
            MenuAction::NowPlayingVolume => {
                if let Some(np) = self.status.now_playing.clone() {
                    let next = (np.volume as i32 + delta * 5).clamp(0, 100) as u8;
                    if host
                        .call("media.set_volume", json!({ "id": np.id, "percent": next }))
                        .is_ok()
                    {
                        if let Some(cur) = &mut self.status.now_playing {
                            cur.volume = next;
                        }
                        self.show_osd(pick(lang, "Media Vol", "媒体音量"), next, false);
                        audio.play(Cue::Move, held_rep);
                    } else {
                        audio.play(Cue::Deny, false);
                    }
                }
            }
            MenuAction::SoundVoice => {
                self.config.sound_voice = self.config.sound_voice.step(delta);
                audio.set_voice(self.config.sound_voice);
                self.save_config();
                audio.play(Cue::Move, false);
            }
            MenuAction::BgmEnabled => {
                self.config.bgm_enabled = !self.config.bgm_enabled;
                self.save_config();
                if let Some(msg) = audio.configure_bgm(
                    self.config.bgm_enabled,
                    self.config.bgm_volume,
                    self.config.bgm_track,
                ) {
                    self.show_song_toast(msg);
                }
                audio.play(Cue::Move, held_rep);
            }
            MenuAction::BgmVolume => {
                let next = (self.config.bgm_volume as i32 + delta * 5).clamp(0, 100) as u8;
                if next == self.config.bgm_volume {
                    if !held_rep {
                        audio.play(Cue::Edge, false);
                    }
                    return;
                }
                self.config.bgm_volume = next;
                self.save_config();
                audio.configure_bgm(
                    self.config.bgm_enabled,
                    self.config.bgm_volume,
                    self.config.bgm_track,
                );
                self.show_osd(pick(lang, "Music", "音乐"), next, false);
                audio.play(Cue::Move, held_rep);
            }
            MenuAction::BgmTrack => {
                if !audio.tracks.is_empty() {
                    let n = audio.tracks.len() as i32;
                    self.config.bgm_track =
                        (self.config.bgm_track as i32 + delta).rem_euclid(n) as usize;
                    self.save_config();
                    if let Some(msg) = audio.configure_bgm(
                        self.config.bgm_enabled,
                        self.config.bgm_volume,
                        self.config.bgm_track,
                    ) {
                        self.show_song_toast(msg);
                    }
                    audio.play(Cue::Move, held_rep);
                }
            }
            MenuAction::OpenStorePicks => {
                if confirm {
                    self.store.ensure_fetch(false, host.is_demo());
                    self.modal = Modal::StorePicks { row: 0 };
                    self.glyphs_dirty = true;
                    audio.play(Cue::Accept, false);
                }
            }
            MenuAction::OpenFiles => {
                if confirm {
                    self.load_external_volumes(host);
                    self.modal = Modal::Files {
                        vol_idx: 0,
                        path: Vec::new(),
                        row: 0,
                        confirm_rm: false,
                    };
                    audio.play(Cue::Accept, false);
                }
            }
            MenuAction::OpenSaves => {
                if confirm {
                    self.load_saves(host);
                    self.modal = Modal::Saves {
                        row: 0,
                        confirm_clear: false,
                    };
                    audio.play(Cue::Accept, false);
                }
            }
            MenuAction::OpenStorage => {
                if confirm {
                    self.load_storage(host);
                    self.modal = Modal::Storage {
                        row: 0,
                        confirm_uninstall: false,
                    };
                    audio.play(Cue::Accept, false);
                }
            }
            MenuAction::OpenDownloads => {
                if confirm {
                    self.refresh_downloads(host);
                    self.modal = Modal::Downloads { row: 0 };
                    audio.play(Cue::Accept, false);
                }
            }
            MenuAction::OpenServicesList => {
                if confirm {
                    self.modal = Modal::Services { row: 0 };
                    self.glyphs_dirty = true;
                    audio.play(Cue::Accept, false);
                }
            }
            MenuAction::NowPlayingOpen => {
                if confirm {
                    self.modal = Modal::None;
                    self.open_system_target("now_playing", host, audio);
                }
            }
            MenuAction::OpenStore => {
                if confirm {
                    self.modal = Modal::None;
                    self.open_system_target("store", host, audio);
                }
            }
            MenuAction::OpenStoreSearch => {
                if confirm {
                    self.modal = Modal::None;
                    self.open_system_target("store/search", host, audio);
                }
            }
            MenuAction::OpenUpdates => {
                if confirm {
                    self.modal = Modal::None;
                    self.open_system_target("store/updates", host, audio);
                }
            }
            MenuAction::OpenSettings => {
                if confirm {
                    self.modal = Modal::None;
                    self.open_system_target("settings", host, audio);
                }
            }
            MenuAction::OpenProfiles => {
                if confirm {
                    self.modal = Modal::None;
                    self.open_system_target("profiles", host, audio);
                }
            }
            MenuAction::OpenServicesSystem => {
                if confirm {
                    self.modal = Modal::None;
                    self.open_system_target("services", host, audio);
                }
            }
            MenuAction::OpenPower => {
                if confirm {
                    self.modal = Modal::None;
                    self.open_system_target("power", host, audio);
                }
            }
            MenuAction::SleepNow => {
                if confirm {
                    self.modal = Modal::None;
                    let _ = host.call("power.sleep", json!({}));
                    audio.play(Cue::Back, false);
                }
            }
            MenuAction::OpenSystemHome => {
                if confirm {
                    self.modal = Modal::None;
                    if host.is_demo() || host.is_preview() {
                        audio.play(Cue::Back, false);
                        self.should_exit = true;
                    } else {
                        self.open_system_target("home", host, audio);
                    }
                }
            }
            MenuAction::ShowWelcome => {
                if confirm {
                    self.modal = Modal::Welcome;
                    audio.play(Cue::Accept, false);
                }
            }
            MenuAction::OpenPermissions => {
                if confirm {
                    self.modal = Modal::Permissions { row: 0 };
                    audio.play(Cue::Accept, false);
                }
            }
            MenuAction::OpenLicenses => {
                if confirm {
                    self.modal = Modal::Licenses { page: 0 };
                    audio.play(Cue::Accept, false);
                }
            }
            MenuAction::Noop => {
                if confirm || step_dir {
                    audio.play(Cue::Deny, false);
                }
            }
        }
    }
}

fn fetch_apps_and_services(host: &mut HostClient, lang: Lang) -> (Vec<AppItem>, Option<String>) {
    match host.call("apps.list", json!({ "include_services": true })) {
        Ok(resp) => {
            let list = resp["apps"]
                .as_array()
                .map(|arr| arr.iter().filter_map(AppItem::from_json).collect())
                .unwrap_or_default();
            (list, None)
        }
        Err(HostError { code, .. }) if code == "permission_denied" => (
            Vec::new(),
            Some(
                pick(
                    lang,
                    "Allow \"Read installed apps\" in this launcher's details, or press FN > Quit.",
                    "请在系统应用详情里开启「读取已装应用」权限，或按 FN > 退出。",
                )
                .to_string(),
            ),
        ),
        Err(e) => (
            Vec::new(),
            Some(if lang.is_zh() {
                format!("暂时无法读取应用列表：{}", e.message)
            } else {
                format!("Could not read installed apps: {}", e.message)
            }),
        ),
    }
}

pub fn permission_hint(lang: Lang, perm: &str, kids: bool) -> String {
    if kids {
        if lang.is_zh() {
            format!("儿童模式下已禁用 {perm} 权限。")
        } else {
            format!("{perm} is disabled in Kids Mode.")
        }
    } else if lang.is_zh() {
        format!("尚未授予 {perm} 权限。请前往「关于 > 主机代理权限状态」按 A 开启。")
    } else {
        format!("Permission {perm} is off. Open About > Host Permissions and press A to grant it.")
    }
}

pub fn friendly_host_error(lang: Lang, err: &HostError) -> String {
    match err.code.as_str() {
        "user_cancelled" => pick(
            lang,
            "Cancelled on confirmation overlay",
            "已在确认弹窗取消",
        )
        .into(),
        "kids_mode_blocked" => {
            pick(lang, "Blocked in Kids Mode", "儿童模式下不可执行此操作").into()
        }
        "permission_denied" => {
            if lang.is_zh() {
                format!("权限未开启：{}", err.message)
            } else {
                format!("Permission needed: {}", err.message)
            }
        }
        "busy" => pick(lang, "App is currently running", "该应用正在运行中").into(),
        "space_exhausted" => pick(lang, "Not enough storage space", "存储空间不足").into(),
        "too_large" => pick(lang, "File exceeds supported limit", "文件超过大小上限").into(),
        "not_found" => {
            if lang.is_zh() {
                format!("未找到目标：{}", err.message)
            } else {
                format!("Not found: {}", err.message)
            }
        }
        _ => err.message.clone(),
    }
}

pub fn local_hour_minute() -> (u8, u8) {
    #[cfg(unix)]
    {
        unsafe {
            let now = libc::time(std::ptr::null_mut());
            let mut tm: libc::tm = std::mem::zeroed();
            if !libc::localtime_r(&now, &mut tm).is_null() {
                return (tm.tm_hour.clamp(0, 23) as u8, tm.tm_min.clamp(0, 59) as u8);
            }
        }
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mins = (secs / 60) % 1440;
    ((mins / 60) as u8, (mins % 60) as u8)
}

pub fn format_clock(clock_24h: bool, fixed_capture: bool) -> String {
    let (h, m) = if fixed_capture {
        (10, 8)
    } else {
        local_hour_minute()
    };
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

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub fn theme_row_label_value(
    kind: ThemeRowKind,
    cfg: &LauncherConfig,
    lang: Lang,
) -> (&'static str, &'static str) {
    match kind {
        ThemeRowKind::Appearance => (
            pick(lang, "Appearance", "外观模式"),
            appearance_name(lang, cfg.appearance),
        ),
        ThemeRowKind::Accent => (
            pick(lang, "Accent Color", "主题强调色"),
            accent_name(lang, cfg.accent),
        ),
        ThemeRowKind::LightTone => (
            pick(lang, "Light Background", "浅色底调"),
            light_tone_name(lang, cfg.light_tone),
        ),
        ThemeRowKind::DarkTone => (
            pick(lang, "Dark Background", "深色底调"),
            dark_tone_name(lang, cfg.dark_tone),
        ),
        ThemeRowKind::Corners => (
            pick(lang, "Corners", "圆角样式"),
            corners_name(lang, cfg.corners),
        ),
        ThemeRowKind::Highlight => (
            pick(lang, "Focus Highlight", "焦点高亮"),
            highlight_name(lang, cfg.highlight),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::OtherAudio;
    use crate::host::DemoHost;

    fn press(button: Button) -> [bool; 16] {
        let mut arr = [false; 16];
        arr[button as usize] = true;
        arr
    }

    #[test]
    fn welcome_layout_shelf_and_favorite_flows() {
        let mut host = HostClient::Demo(DemoHost::default());
        let cfg_path =
            std::env::temp_dir().join(format!("shelf-state-test-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&cfg_path);
        let mut state = AppState::new(&mut host, cfg_path.clone(), false, None).unwrap();
        let mut audio = AudioEngine::new(PathBuf::from("assets"), false, OtherAudio::default());
        let empty = [false; 16];

        assert_eq!(state.modal, Modal::Welcome);
        state.handle_input(
            &press(Button::A),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert_eq!(state.modal, Modal::None);
        assert!(state.config.welcome_seen);

        assert_eq!(state.config.home_layout, HomeLayout::Spotlight);
        state.handle_input(
            &press(Button::Start),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert_eq!(state.config.home_layout, HomeLayout::Gallery);
        state.handle_input(
            &press(Button::Start),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert_eq!(state.config.home_layout, HomeLayout::Grid);

        state.handle_input(
            &press(Button::A),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert_eq!(state.screen, Screen::Shelf);
        let initial_view = state.current_shelf_view();
        state.handle_input(
            &press(Button::Start),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert_eq!(state.current_shelf_view(), initial_view.next());

        let app_id = state.current_app().unwrap().id.clone();
        state.handle_input(
            &press(Button::Y),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert!(state.config.favorites.contains(&app_id));

        state.handle_input(
            &press(Button::B),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert_eq!(state.screen, Screen::Home);

        // Quick Search via X from Home
        state.handle_input(
            &press(Button::X),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert_eq!(
            state.modal,
            Modal::Search {
                filter_idx: 0,
                row: 0
            }
        );
        assert!(state.search_matches(0).len() >= 15);
        // Filter ★ should contain the favorited app
        assert!(state.search_matches(1).iter().any(|a| a.id == app_id));
        state.handle_input(
            &press(Button::B),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert_eq!(state.modal, Modal::None);

        state.handle_input(
            &press(Button::Select),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert!(matches!(state.modal, Modal::Menu { .. }));

        let _ = std::fs::remove_file(&cfg_path);
    }

    #[test]
    fn tools_external_files_saves_storage_and_shelf_manager() {
        let mut host = HostClient::Demo(DemoHost::default());
        let cfg_path =
            std::env::temp_dir().join(format!("shelf-tools-test-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&cfg_path);
        let mut state = AppState::new(&mut host, cfg_path.clone(), true, None).unwrap();
        let mut audio = AudioEngine::new(PathBuf::from("assets"), false, OtherAudio::default());
        let empty = [false; 16];

        // External files: load volumes, create folder, install .gzl
        state.load_external_volumes(&mut host);
        assert_eq!(state.ext_volumes.len(), 2);
        assert!(!state.ext_entries.is_empty());
        state.modal = Modal::Files {
            vol_idx: 0,
            path: Vec::new(),
            row: 0,
            confirm_rm: false,
        };
        let before_entries = state.ext_entries.len();
        state.handle_input(
            &press(Button::Y),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert_eq!(state.ext_entries.len(), before_entries + 1);

        // Save Vault: load & export
        state.load_saves(&mut host);
        assert!(!state.saves_list.is_empty());
        state.modal = Modal::Saves {
            row: 0,
            confirm_clear: false,
        };
        state.handle_input(
            &press(Button::A),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert!(state.toast.is_some());

        // Storage & uninstall
        state.load_storage(&mut host);
        let storage = state.storage_info.as_ref().unwrap();
        assert!(storage.data_total.unwrap() > 0);
        assert!(!storage.apps.is_empty());
        let services = state.installed_services();
        assert_eq!(services.len(), 2);

        // Shelf Manager: hide one shelf & reset
        let before_shelves = state.shelves.len();
        state.modal = Modal::ShelfManager { row: 0 };
        state.handle_input(
            &press(Button::A),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert_eq!(state.shelves.len(), before_shelves - 1);
        state.handle_input(
            &press(Button::Y),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert_eq!(state.shelves.len(), before_shelves);

        let _ = std::fs::remove_file(&cfg_path);
    }

    #[test]
    fn setup_guide_opens_when_connect_error_present() {
        let mut host = HostClient::Demo(DemoHost::default());
        let cfg_path =
            std::env::temp_dir().join(format!("shelf-setup-test-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&cfg_path);
        let mut state = AppState::new(&mut host, cfg_path.clone(), false, Some(None)).unwrap();
        let mut audio = AudioEngine::new(PathBuf::from("assets"), false, OtherAudio::default());
        let empty = [false; 16];

        assert!(state.setup_mode);
        assert_eq!(
            state.modal,
            Modal::SetupGuide {
                connect_error: None
            }
        );
        state.handle_input(
            &press(Button::A),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert_eq!(state.modal, Modal::None);
        assert!(!state.should_exit);
        state.handle_input(
            &press(Button::B),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert_eq!(
            state.modal,
            Modal::SetupGuide {
                connect_error: None
            }
        );
        state.handle_input(
            &press(Button::B),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert!(state.should_exit);

        let _ = std::fs::remove_file(&cfg_path);
    }

    #[test]
    fn pinyin_and_english_search_matches_and_smart_jump() {
        let mut host = HostClient::Demo(DemoHost::default());
        let cfg_path =
            std::env::temp_dir().join(format!("shelf-pinyin-test-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&cfg_path);
        let state = AppState::new(&mut host, cfg_path.clone(), true, None).unwrap();

        // Filter 'C' (index 4: All=0, Fav=1, A=2, B=3, C=4) matches Chinese "吃吃吃" (Chi)
        // AND English "Celeste" ("蔚蓝经典版")!
        let c_idx = SEARCH_FILTERS.iter().position(|&s| s == "C").unwrap();
        let c_matches = state.search_matches(c_idx);
        assert!(
            c_matches.iter().any(|a| a.id == "io.gizlet.overeaten"),
            "expected '吃吃吃' under C"
        );
        assert!(
            c_matches.iter().any(|a| a.id == "io.gizlet.port.celeste"),
            "expected 'Celeste / 蔚蓝经典版' under C"
        );
        // Filter 'W' matches "蔚蓝经典版" via Pinyin initial 'W' too!
        let w_idx = SEARCH_FILTERS.iter().position(|&s| s == "W").unwrap();
        assert!(
            state
                .search_matches(w_idx)
                .iter()
                .any(|a| a.id == "io.gizlet.port.celeste")
        );
        // Smart jump skips empty slots and always lands on a populated slot
        let next = state.next_nonempty_search_filter(c_idx, 1);
        assert!(state.search_slot_has_matches(next));

        let _ = std::fs::remove_file(&cfg_path);
    }

    #[test]
    fn idle_target_fps_scales_down_and_wakes_on_input() {
        let mut host = HostClient::Demo(DemoHost::default());
        let cfg_path =
            std::env::temp_dir().join(format!("shelf-idle-test-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&cfg_path);
        let mut state = AppState::new(&mut host, cfg_path.clone(), true, None).unwrap();
        let mut audio = AudioEngine::new(PathBuf::from("assets"), false, OtherAudio::default());
        state.snap_animations();
        assert_eq!(state.target_fps(), 60);

        // After 2 seconds idle on animated Home -> 20 FPS power-saving cadence
        state.idle_secs = 2.0;
        assert_eq!(state.target_fps(), 20);

        // On a settled static Modal -> 12 FPS
        state.modal = Modal::Menu {
            tab: MenuTab::Display,
            row: 0,
        };
        state.snap_animations();
        assert_eq!(state.target_fps(), 12);

        // Any button press instantly wakes back to 60 FPS!
        state.handle_input(
            &press(Button::Down),
            &[false; 16],
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert_eq!(state.target_fps(), 60);

        let _ = std::fs::remove_file(&cfg_path);
    }
}
