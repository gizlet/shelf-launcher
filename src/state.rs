//! Interactive state machine, input repeat controller, and host action dispatcher
//! for Shelf Launcher.
//!
//! SPDX-License-Identifier: GPL-3.0-only

use crate::audio::{AudioEngine, Cue};
use crate::config::{LauncherConfig, format_half_hour};
use crate::design::{
    Appearance, HomeGridRule, HomeLayout, Palette, ShelfView, damp, shelf_grid_cols,
};
use crate::host::{AppItem, DeviceStatus, HostClient, HostError, ProfileInfo, must_exit};
use crate::i18n::{
    self, Lang, accent_name, appearance_name, corners_name, dark_tone_name, highlight_name,
    home_layout_name, lang_choice_name, light_tone_name, on_off, pick, shelf_view_name,
    sort_mode_name, sound_voice_name,
};
use crate::shelves::{Shelf, build_shelves, locate_return_focus};
use gizlet_device_input::Button;
use serde_json::json;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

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
    System,
    About,
}

impl MenuTab {
    pub const ALL: [Self; 5] = [
        Self::Library,
        Self::Display,
        Self::Sound,
        Self::System,
        Self::About,
    ];

    pub fn step(self, delta: i32) -> Self {
        let idx = Self::ALL.iter().position(|&t| t == self).unwrap_or(0) as i32;
        Self::ALL[(idx + delta).rem_euclid(Self::ALL.len() as i32) as usize]
    }

    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Library => pick(lang, "Library", "库与排序"),
            Self::Display => pick(lang, "Display", "显示"),
            Self::Sound => pick(lang, "Sound", "声音"),
            Self::System => pick(lang, "System", "系统"),
            Self::About => pick(lang, "About", "关于"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Modal {
    None,
    SetupGuide { connect_error: Option<String> },
    Welcome,
    AppDetails { app_id: String, row: usize },
    Menu { tab: MenuTab, row: usize },
    ThemeEditor { row: usize },
    Licenses { page: usize },
}

#[derive(Clone, Debug)]
pub struct MenuRow {
    pub label: String,
    pub value: String,
    pub action: MenuAction,
    pub enabled: bool,
    pub destructive: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    // Library
    HomeLayout,
    DefaultShelfView,
    SortMode,
    FavoritesFirst,
    ShowAllShelf,
    // Display
    OpenThemeEditor,
    Appearance,
    AutoDarkStart,
    AutoDarkEnd,
    Brightness,
    Language,
    // Sound
    DeviceVolume,
    DeviceMute,
    SoundVoice,
    BgmEnabled,
    BgmVolume,
    BgmTrack,
    // System
    NowPlayingToggle,
    NowPlayingOpen,
    OpenStore,
    OpenUpdates,
    OpenSettings,
    OpenProfiles,
    OpenServices,
    OpenPower,
    SleepNow,
    OpenSystemHome,
    // About
    ShowWelcome,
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
    pub focus_age: f32,
    pub sheen_t: f32,
    pub anim_shelf_pos: f32,
    pub anim_item_pos: f32,
    pub anim_grid_scroll: f32,
    pub anim_home_scroll: f32,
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

        let (raw_apps, permission_warning) = match host.call("apps.list", json!({})) {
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
        };

        let mut status = DeviceStatus::default();
        if let Ok(st) = host.call("status.get", json!({})) {
            status.apply_status_json(&st);
        }
        if let Ok(dl) = host.call("downloads.list", json!({}))
            && let Some(jobs) = dl["jobs"].as_array()
        {
            status.active_downloads = jobs.len();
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

        Ok(Self {
            config_path,
            config,
            profile,
            status,
            raw_apps,
            shelves,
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
            focus_age: 0.0,
            sheen_t: 0.0,
            anim_shelf_pos: shelf_idx as f32,
            anim_item_pos: item_idx as f32,
            anim_grid_scroll: 0.0,
            anim_home_scroll: 0.0,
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

    pub fn pending_updates_count(&self) -> usize {
        self.raw_apps.iter().filter(|a| a.has_update).count()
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
        if self.sheen_t < 1.0 {
            self.sheen_t = (self.sheen_t + dt * 2.2).min(1.0);
        }
        self.anim_shelf_pos = damp(self.anim_shelf_pos, self.shelf_idx as f32, 16.0, dt);
        self.anim_item_pos = damp(self.anim_item_pos, self.item_idx as f32, 16.0, dt);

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

        for (event, data) in host.events() {
            match event.as_str() {
                "status.changed" => self.status.apply_status_json(&data),
                "now_playing.changed" => {
                    self.status.now_playing = crate::host::NowPlaying::from_json(&data);
                    self.glyphs_dirty = true;
                }
                "downloads.changed" => {
                    if let Some(jobs) = data["jobs"].as_array() {
                        self.status.active_downloads = jobs.len();
                    }
                }
                "session.handoff" | "closed" => {
                    self.save_config();
                    self.should_exit = true;
                }
                _ => {}
            }
        }

        let ext_playing = self
            .status
            .now_playing
            .as_ref()
            .is_some_and(|n| n.state == "playing");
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
            Modal::Licenses { page } => {
                let pages = i18n::license_pages(self.lang());
                let total = pages.len().max(1);
                if back || select_btn {
                    self.modal = Modal::Menu {
                        tab: MenuTab::About,
                        row: 1,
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
                            row: 1,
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
            Modal::AppDetails { app_id, mut row } => {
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
                    if row > 0 {
                        row -= 1;
                        audio.play(Cue::Move, up_rep);
                    } else if !up_rep {
                        audio.play(Cue::Edge, false);
                    }
                }
                if down {
                    if row + 1 < rows.len() {
                        row += 1;
                        audio.play(Cue::Move, down_rep);
                    } else if !down_rep {
                        audio.play(Cue::Edge, false);
                    }
                }
                if confirm && let Some((_, action_id)) = rows.get(row) {
                    match *action_id {
                        "launch" => {
                            self.modal = Modal::None;
                            self.launch_app(&app, host, audio);
                            return;
                        }
                        "favorite" => {
                            let fav = self.config.toggle_favorite(&app.id);
                            self.save_config();
                            self.rebuild_shelves_preserving_focus();
                            audio.play(if fav { Cue::Reward } else { Cue::Back }, false);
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
                        _ => {}
                    }
                }
                self.modal = Modal::AppDetails { app_id, row };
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
                    audio.play(Cue::Move, false);
                } else if r_btn {
                    tab = tab.step(1);
                    row = 0;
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
                match self.config.home_layout {
                    HomeLayout::Spotlight | HomeLayout::Gallery => {
                        if left || l_btn {
                            self.shelf_idx = (self.shelf_idx + count - 1) % count;
                        } else if right || r_btn {
                            self.shelf_idx = (self.shelf_idx + 1) % count;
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
                        }
                    }
                }
                if self.shelf_idx != prev {
                    self.config.last_shelf_key = Some(self.shelves[self.shelf_idx].key.clone());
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
                    // Quick jump to Store on Y from Home if permitted.
                    if host.can("system.open") && !host.kids_mode() && !host.is_preview() {
                        self.open_system_target("store", host, audio);
                    } else {
                        self.modal = Modal::Menu {
                            tab: MenuTab::About,
                            row: 0,
                        };
                        audio.play(Cue::Accept, false);
                    }
                }
            }
            Screen::Shelf => {
                if back {
                    self.screen = Screen::Home;
                    self.reset_focus_timers();
                    audio.play(Cue::Back, false);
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
                        };
                        audio.play(Cue::Accept, false);
                    } else if y_btn {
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
                }
            }
        }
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
                self.show_toast(e.to_string(), true);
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
                self.show_toast(e.to_string(), true);
            }
        }
    }

    pub fn app_detail_actions(
        &self,
        app: &AppItem,
        host: &HostClient,
    ) -> Vec<(String, &'static str)> {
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
            ),
            (
                if is_fav {
                    pick(lang, "Remove from Favorites", "从收藏中移除").into()
                } else {
                    pick(lang, "Add to Favorites", "加入收藏").into()
                },
                "favorite",
            ),
        ];
        if host.can("system.open") && !host.kids_mode() {
            rows.push((
                pick(lang, "Open System App Details", "打开系统应用详情").into(),
                "sys_detail",
            ));
            if app.has_update {
                rows.push((
                    pick(lang, "Open Store Updates", "前往商店更新").into(),
                    "updates",
                ));
            }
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
            ],
            MenuTab::Display => {
                let mut rows = vec![
                    MenuRow {
                        label: pick(lang, "Theme & Live Preview", "主题配色与实时预览").into(),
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
            MenuTab::Sound => vec![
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
                MenuRow {
                    label: pick(lang, "Interface Sound", "界面音效").into(),
                    value: sound_voice_name(lang, self.config.sound_voice).into(),
                    action: MenuAction::SoundVoice,
                    enabled: true,
                    destructive: false,
                },
                MenuRow {
                    label: pick(lang, "Menu Music (CC0 8-bit)", "菜单背景音乐（CC0）").into(),
                    value: on_off(lang, self.config.bgm_enabled).into(),
                    action: MenuAction::BgmEnabled,
                    enabled: true,
                    destructive: false,
                },
                MenuRow {
                    label: pick(lang, "Music Volume", "音乐音量").into(),
                    value: format!("{}%", self.config.bgm_volume),
                    action: MenuAction::BgmVolume,
                    enabled: self.config.bgm_enabled,
                    destructive: false,
                },
                MenuRow {
                    label: pick(lang, "Current Track", "当前曲目").into(),
                    value: audio.track_label(self.config.bgm_track),
                    action: MenuAction::BgmTrack,
                    enabled: self.config.bgm_enabled && !audio.tracks.is_empty(),
                    destructive: false,
                },
            ],
            MenuTab::System => {
                let mut rows = Vec::new();
                if let Some(np) = &self.status.now_playing {
                    rows.push(MenuRow {
                        label: format!("Now: {}", np.title),
                        value: if np.state == "playing" {
                            pick(lang, "Pause", "暂停").into()
                        } else {
                            pick(lang, "Play", "播放").into()
                        },
                        action: MenuAction::NowPlayingToggle,
                        enabled: can_ctrl && !kids,
                        destructive: false,
                    });
                    if can_sys && !kids {
                        rows.push(MenuRow {
                            label: pick(lang, "Now Playing", "正在播放").into(),
                            value: "›".into(),
                            action: MenuAction::NowPlayingOpen,
                            enabled: true,
                            destructive: false,
                        });
                    }
                }
                if !kids {
                    rows.push(MenuRow {
                        label: pick(lang, "Gizlet Store", "质子商店").into(),
                        value: "›".into(),
                        action: MenuAction::OpenStore,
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
                        label: pick(lang, "Background Services", "后台服务").into(),
                        value: "›".into(),
                        action: MenuAction::OpenServices,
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
            MenuTab::About => vec![
                MenuRow {
                    label: pick(
                        lang,
                        "Welcome & Upstream Intro",
                        "欢迎页与 ZyperOS 来源介绍",
                    )
                    .into(),
                    value: "›".into(),
                    action: MenuAction::ShowWelcome,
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
                    value: format!("{}", self.raw_apps.len()),
                    action: MenuAction::Noop,
                    enabled: true,
                    destructive: false,
                },
            ],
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
        match action {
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
                    audio.play(Cue::Move, held_rep);
                } else {
                    audio.play(Cue::Deny, false);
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
            MenuAction::NowPlayingToggle => {
                if confirm && let Some(np) = self.status.now_playing.clone() {
                    let cmd = if np.state == "playing" {
                        "pause"
                    } else {
                        "play"
                    };
                    let _ = host.call("media.command", json!({ "id": np.id, "command": cmd }));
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
            MenuAction::OpenServices => {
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
    fn kids_mode_restricts_system_menu_targets() {
        let mut demo = DemoHost::default();
        demo.hello["kids_mode"] = serde_json::json!(true);
        let mut host = HostClient::Demo(demo);
        let cfg_path =
            std::env::temp_dir().join(format!("shelf-kids-test-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&cfg_path);
        let state = AppState::new(&mut host, cfg_path.clone(), true, None).unwrap();
        let audio = AudioEngine::new(PathBuf::from("assets"), false, OtherAudio::default());

        let sys_rows = state.menu_rows(MenuTab::System, &host, &audio);
        assert!(!sys_rows.iter().any(|r| matches!(
            r.action,
            MenuAction::OpenStore | MenuAction::OpenSettings | MenuAction::OpenServices
        )));
        assert!(
            sys_rows
                .iter()
                .any(|r| r.action == MenuAction::OpenProfiles)
        );
        assert!(sys_rows.iter().any(|r| r.action == MenuAction::OpenPower));
        assert!(
            sys_rows
                .iter()
                .any(|r| r.action == MenuAction::OpenSystemHome)
        );

        let _ = std::fs::remove_file(&cfg_path);
    }

    #[test]
    fn setup_guide_allows_demo_exploration_and_clean_exit() {
        let mut host = HostClient::Demo(DemoHost::default());
        let cfg_path =
            std::env::temp_dir().join(format!("shelf-setup-test-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&cfg_path);
        let mut state = AppState::new(&mut host, cfg_path.clone(), false, Some(None)).unwrap();
        let mut audio = AudioEngine::new(PathBuf::from("assets"), false, OtherAudio::default());
        let empty = [false; 16];

        assert!(state.setup_mode);
        assert!(matches!(state.modal, Modal::SetupGuide { .. }));

        // Pressing A enters interactive Demo Mode cleanly.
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

        // Pressing B on Home reopens Setup Guide, and B again exits cleanly (exit code 0).
        state.handle_input(
            &press(Button::B),
            &empty,
            0.016,
            1024.0,
            &mut host,
            &mut audio,
        );
        assert!(matches!(state.modal, Modal::SetupGuide { .. }));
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
}
