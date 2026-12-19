//! ZyperOS-derived design system tokens, OKLab contrast derivation, adaptive
//! canvas scaling, and Home Grid layout rules (`DESIGN.md` §§2–8, 11.1).
//!
//! SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};

/// RGBA color value independent of raylib so all design math is unit-testable headless.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    #[allow(clippy::self_named_constructors)]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    pub fn from_hex(hex: &str) -> Option<Self> {
        let s = hex.trim().strip_prefix('#')?;
        if s.len() != 6 {
            return None;
        }
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some(Self::rgb(r, g, b))
    }

    pub fn mix(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let lerp = |a: u8, b: u8| -> u8 {
            ((a as f32) + (b as f32 - a as f32) * t)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Self {
            r: lerp(self.r, other.r),
            g: lerp(self.g, other.g),
            b: lerp(self.b, other.b),
            a: lerp(self.a, other.a),
        }
    }

    /// Relative luminance per WCAG 2.1.
    pub fn luminance(self) -> f32 {
        fn lin(v: u8) -> f32 {
            let s = v as f32 / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * lin(self.r) + 0.7152 * lin(self.g) + 0.0722 * lin(self.b)
    }

    /// WCAG contrast ratio between two opaque colors (1.0 ..= 21.0).
    pub fn contrast_ratio(self, other: Self) -> f32 {
        let l1 = self.luminance();
        let l2 = other.luminance();
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }
}

impl From<Rgba> for raylib_sys::Color {
    fn from(c: Rgba) -> Self {
        raylib_sys::Color {
            r: c.r,
            g: c.g,
            b: c.b,
            a: c.a,
        }
    }
}

/// User-adjustable text scale multiplier (`Menu → Display → Font Size`) so users on
/// 2.8"–4.5" screens or with different viewing distances can tune legibility live.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TextSize {
    #[default]
    Standard,
    Large,
    ExtraLarge,
}

impl TextSize {
    pub const ALL: [Self; 3] = [Self::Standard, Self::Large, Self::ExtraLarge];

    pub const fn factor(self) -> f32 {
        match self {
            Self::Standard => 1.00,
            Self::Large => 1.10,
            Self::ExtraLarge => 1.20,
        }
    }

    pub fn step(self, delta: i32) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0) as i32;
        Self::ALL[(idx + delta).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

/// Logical canvas geometry adapted to any screen aspect ratio (640x480, 720x720, 1024x768, 1280x720).
#[derive(Clone, Copy, Debug)]
pub struct Canvas {
    pub screen_w: f32,
    pub screen_h: f32,
    pub w: f32,
    pub h: f32,
    pub scale: f32,
    pub offset_x: f32,
    pub offset_y: f32,
    pub text_scale: f32,
}

/// Semantic typography roles calibrated from ZyperOS `DESIGN.md` §4 so every element stays
/// crisp and effortlessly readable on 3.5" 640×480 handhelds (R36S) as well as 720×720,
/// 1024×768 (R36MAX2), and 1280×720 panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeRole {
    /// Spotlight hero shelf title (short names).
    HeroTitle,
    /// Spotlight hero shelf title (longer names).
    HeroTitleLong,
    /// Modal / Shelf / Gallery screen title.
    ScreenTitle,
    /// Sub-headings, welcome lead, empty states.
    SectionHead,
    /// Menu rows, list rows, tool items, primary CTA buttons.
    Row,
    /// Modal prose, descriptions, secondary metadata.
    Body,
    /// Top-left status bar clock (`DESIGN.md` `topbar-clock`).
    TopClock,
    /// Top-right battery %, volume, top bar pills (`DESIGN.md` `topbar`).
    TopStatus,
    /// Footer key hint labels, tab labels, dock labels, counters (`DESIGN.md` `support`).
    Action,
    /// Button key glyphs (`A`, `B`, `SELECT`, `L1`, `R1`) & compact badges (`DESIGN.md` `chrome`).
    Badge,
    /// Miniature preview captions inside Theme Editor.
    Mini,
}

impl TypeRole {
    /// `(base_logical_u, compact_screen_boost, user_scale_sensitivity)` on the 1024×768 canvas.
    /// Tuned toward ZyperOS `DESIGN.md` §4 so rows, lists, and prose read comfortably at arm's
    /// length on 3.5" 640×480 handhelds without overflowing chrome bars even at ExtraLarge.
    const fn spec(self) -> (f32, f32, f32) {
        match self {
            Self::HeroTitle => (76.0, 1.00, 0.35),
            Self::HeroTitleLong => (60.0, 1.00, 0.35),
            Self::ScreenTitle => (44.0, 1.03, 0.45),
            Self::SectionHead => (36.0, 1.05, 0.70),
            Self::Row => (35.0, 1.06, 0.80),
            Self::Body => (29.0, 1.08, 0.85),
            Self::TopClock => (34.0, 1.05, 0.30),
            Self::TopStatus => (27.0, 1.08, 0.40),
            Self::Action => (26.0, 1.08, 0.45),
            Self::Badge => (23.0, 1.08, 0.30),
            Self::Mini => (20.0, 1.12, 0.40),
        }
    }
}

impl Canvas {
    /// Computes ZyperOS-style logical canvas units (at least 1024x768) that fill the physical screen
    /// cleanly with no black bars.
    pub fn fit(screen_w: i32, screen_h: i32) -> Self {
        Self::fit_with_text(screen_w, screen_h, TextSize::Standard)
    }

    pub fn fit_with_text(screen_w: i32, screen_h: i32, text_size: TextSize) -> Self {
        let sw = screen_w.max(320) as f32;
        let sh = screen_h.max(240) as f32;
        let aspect = sw / sh;
        let (w, h) = if aspect >= 4.0 / 3.0 {
            let h = 768.0;
            let w = ((h * aspect) / 8.0).round() * 8.0;
            (w.max(1024.0), h)
        } else {
            let w = 1024.0;
            let h = ((w / aspect) / 8.0).round() * 8.0;
            (w, h.max(768.0))
        };
        let scale = (sw / w).min(sh / h);
        let offset_x = (sw - w * scale) * 0.5;
        let offset_y = (sh - h * scale) * 0.5;
        Self {
            screen_w: sw,
            screen_h: sh,
            w,
            h,
            scale,
            offset_x,
            offset_y,
            text_scale: text_size.factor(),
        }
    }

    pub fn x(&self, ux: f32) -> f32 {
        (self.offset_x + ux * self.scale).round()
    }

    pub fn y(&self, uy: f32) -> f32 {
        (self.offset_y + uy * self.scale).round()
    }

    pub fn s(&self, u: f32) -> f32 {
        u * self.scale
    }

    /// Logical font size in canvas units for `role`, gently lifted on compact handhelds
    /// (`640×480` / `720×720`) and honoring user `TextSize` preference while keeping layout
    /// measurements (`measure(...) / c.scale`) 100% self-consistent.
    pub fn font_u(&self, role: TypeRole) -> f32 {
        let (base, compact_boost, user_sens) = role.spec();
        let compact = if self.scale < 0.78 {
            let t = ((0.78 - self.scale) / 0.16).clamp(0.0, 1.0);
            1.0 + (compact_boost - 1.0) * t
        } else {
            1.0
        };
        let user = 1.0 + (self.text_scale - 1.0) * user_sens;
        base * compact * user
    }

    /// Physical pixel font size for `role`.
    pub fn font(&self, role: TypeRole) -> f32 {
        (self.font_u(role) * self.scale).round().max(13.0)
    }

    /// Snaps a thickness (border/hairline) to at least 1 physical pixel.
    pub fn px(&self, u: f32) -> f32 {
        (u * self.scale).round().max(1.0)
    }

    pub fn rect(&self, ux: f32, uy: f32, uw: f32, uh: f32) -> raylib_sys::Rectangle {
        let x0 = self.x(ux);
        let y0 = self.y(uy);
        let x1 = self.x(ux + uw);
        let y1 = self.y(uy + uh);
        raylib_sys::Rectangle {
            x: x0,
            y: y0,
            width: (x1 - x0).max(1.0),
            height: (y1 - y0).max(1.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    #[default]
    Light,
    Dark,
    Auto,
}

impl Appearance {
    pub const ALL: [Self; 3] = [Self::Light, Self::Dark, Self::Auto];

    pub fn step(self, delta: i32) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0) as i32;
        Self::ALL[(idx + delta).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    Lime,
    Green,
    Teal,
    Blue,
    Purple,
    Pink,
    Red,
    Orange,
    Yellow,
    Silver,
}

impl Accent {
    pub const ALL: [Self; 10] = [
        Self::Lime,
        Self::Green,
        Self::Teal,
        Self::Blue,
        Self::Purple,
        Self::Pink,
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Silver,
    ];

    pub const fn fill(self) -> Rgba {
        match self {
            Self::Lime => Rgba::rgb(0xbe, 0xf2, 0x3c),
            Self::Green => Rgba::rgb(0x5e, 0xe0, 0x8a),
            Self::Teal => Rgba::rgb(0x3f, 0xd4, 0xc0),
            Self::Blue => Rgba::rgb(0x74, 0xb0, 0xff),
            Self::Purple => Rgba::rgb(0xb5, 0x9b, 0xff),
            Self::Pink => Rgba::rgb(0xff, 0x94, 0xc8),
            Self::Red => Rgba::rgb(0xff, 0x7a, 0x70),
            Self::Orange => Rgba::rgb(0xff, 0xa0, 0x4d),
            Self::Yellow => Rgba::rgb(0xff, 0xd8, 0x4d),
            Self::Silver => Rgba::rgb(0xd3, 0xd5, 0xcf),
        }
    }

    pub fn step(self, delta: i32) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0) as i32;
        Self::ALL[(idx + delta).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LightTone {
    #[default]
    Warm,
    Neutral,
    Cool,
}

impl LightTone {
    pub const ALL: [Self; 3] = [Self::Warm, Self::Neutral, Self::Cool];

    pub const fn ground(self) -> Rgba {
        match self {
            Self::Warm => Rgba::rgb(0xe6, 0xe4, 0xda),
            Self::Neutral => Rgba::rgb(0xe3, 0xe3, 0xe1),
            Self::Cool => Rgba::rgb(0xdd, 0xe2, 0xe7),
        }
    }

    pub fn step(self, delta: i32) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0) as i32;
        Self::ALL[(idx + delta).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DarkTone {
    #[default]
    Black,
    DeepBlue,
    DarkGrey,
}

impl DarkTone {
    pub const ALL: [Self; 3] = [Self::Black, Self::DeepBlue, Self::DarkGrey];

    pub const fn ground(self) -> Rgba {
        match self {
            Self::Black => Rgba::rgb(0x11, 0x13, 0x10),
            Self::DeepBlue => Rgba::rgb(0x0e, 0x15, 0x26),
            Self::DarkGrey => Rgba::rgb(0x1e, 0x21, 0x20),
        }
    }

    pub fn step(self, delta: i32) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0) as i32;
        Self::ALL[(idx + delta).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Corners {
    #[default]
    Rounded,
    Square,
}

impl Corners {
    pub fn toggle(self) -> Self {
        match self {
            Self::Rounded => Self::Square,
            Self::Square => Self::Rounded,
        }
    }

    /// Returns raylib `roundness` (0.0..=1.0) for a rectangle of size (w, h) given logical radius.
    pub fn roundness(self, radius_px: f32, w: f32, h: f32) -> f32 {
        match self {
            Self::Square => 0.0,
            Self::Rounded => {
                let min_side = w.min(h).max(1.0);
                ((radius_px * 2.0) / min_side).clamp(0.0, 0.5)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HighlightStyle {
    #[default]
    Bar,
    Border,
    Lift,
    None,
}

impl HighlightStyle {
    pub const ALL: [Self; 4] = [Self::Bar, Self::Border, Self::Lift, Self::None];

    pub fn step(self, delta: i32) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0) as i32;
        Self::ALL[(idx + delta).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HomeLayout {
    #[default]
    Spotlight,
    Gallery,
    Grid,
}

impl HomeLayout {
    pub const ALL: [Self; 3] = [Self::Spotlight, Self::Gallery, Self::Grid];

    pub fn next(self) -> Self {
        self.step(1)
    }

    pub fn step(self, delta: i32) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0) as i32;
        Self::ALL[(idx + delta).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ShelfView {
    #[default]
    Covers,
    Grid,
    List,
}

impl ShelfView {
    pub const ALL: [Self; 3] = [Self::Covers, Self::Grid, Self::List];

    pub fn next(self) -> Self {
        self.step(1)
    }

    pub fn step(self, delta: i32) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0) as i32;
        Self::ALL[(idx + delta).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SoundVoice {
    #[default]
    Wood,
    Glass,
    Bubble,
    Off,
}

impl SoundVoice {
    pub const ALL: [Self; 4] = [Self::Wood, Self::Glass, Self::Bubble, Self::Off];

    pub fn dir_name(self) -> Option<&'static str> {
        match self {
            Self::Wood => Some("wood"),
            Self::Glass => Some("glass"),
            Self::Bubble => Some("bubble"),
            Self::Off => None,
        }
    }

    pub fn step(self, delta: i32) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0) as i32;
        Self::ALL[(idx + delta).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

/// Semantic color palette matching ZyperOS `DESIGN.md` §3.2 & §3.5.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub ground: Rgba,
    pub surface: Rgba,
    pub raised: Rgba,
    pub edge: Rgba,
    pub track: Rgba,
    pub text: Rgba,
    pub text_soft: Rgba,
    pub text_dim: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub accent_ink: Rgba,
    pub light: Rgba,
    pub favorite: Rgba,
    pub warning: Rgba,
    pub ink: Rgba,
    pub scrim_menu: Rgba,
    pub hairline: Rgba,
}

impl Palette {
    pub fn compute(dark: bool, accent: Accent, light_tone: LightTone, dark_tone: DarkTone) -> Self {
        let ink = Rgba::rgb(0x11, 0x13, 0x10);
        let paper = Rgba::rgb(0xf5, 0xf4, 0xee);
        let accent_fill = accent.fill();
        let on_accent = if accent_fill.contrast_ratio(ink) >= accent_fill.contrast_ratio(paper) {
            ink
        } else {
            paper
        };

        if !dark {
            let ground = light_tone.ground();
            let (surface, raised, edge, track, text, text_soft, text_dim) = match light_tone {
                LightTone::Warm => (
                    Rgba::rgb(0xf5, 0xf4, 0xee),
                    Rgba::rgb(0xd9, 0xd7, 0xcc),
                    Rgba::rgb(0xc9, 0xc7, 0xbc),
                    Rgba::rgb(0xcf, 0xcd, 0xc2),
                    Rgba::rgb(0x1a, 0x1c, 0x1a),
                    Rgba::rgb(0x3d, 0x40, 0x3e),
                    Rgba::rgb(0x5a, 0x5d, 0x5a),
                ),
                LightTone::Neutral => (
                    Rgba::rgb(0xf3, 0xf3, 0xf1),
                    Rgba::rgb(0xd6, 0xd6, 0xd3),
                    Rgba::rgb(0xc5, 0xc5, 0xc2),
                    Rgba::rgb(0xcc, 0xcc, 0xc9),
                    Rgba::rgb(0x1a, 0x1b, 0x1a),
                    Rgba::rgb(0x3e, 0x40, 0x3e),
                    Rgba::rgb(0x5b, 0x5d, 0x5b),
                ),
                LightTone::Cool => (
                    Rgba::rgb(0xee, 0xf2, 0xf5),
                    Rgba::rgb(0xcf, 0xd6, 0xde),
                    Rgba::rgb(0xbd, 0xc5, 0xce),
                    Rgba::rgb(0xc5, 0xcd, 0xd6),
                    Rgba::rgb(0x17, 0x1c, 0x22),
                    Rgba::rgb(0x39, 0x41, 0x4a),
                    Rgba::rgb(0x56, 0x60, 0x6b),
                ),
            };
            let accent_ink = if accent == Accent::Lime && light_tone == LightTone::Warm {
                Rgba::rgb(0x47, 0x6b, 0x00)
            } else {
                walk_for_contrast(accent_fill, ground, surface, false, 4.5)
            };
            Self {
                dark: false,
                ground,
                surface,
                raised,
                edge,
                track,
                text,
                text_soft,
                text_dim,
                accent: accent_fill,
                on_accent,
                accent_ink,
                light: Rgba::rgb(0x9a, 0x62, 0x00),
                favorite: Rgba::rgb(0xc2, 0x55, 0x7a),
                warning: Rgba::rgb(0xb2, 0x3f, 0x28),
                ink,
                scrim_menu: ink.with_alpha(72), // ~28%
                hairline: ink.with_alpha(41),   // ~16%
            }
        } else {
            let ground = dark_tone.ground();
            let (surface, raised, edge, track, text, text_soft, text_dim) = match dark_tone {
                DarkTone::Black => (
                    Rgba::rgb(0x1d, 0x20, 0x1e),
                    Rgba::rgb(0x30, 0x34, 0x33),
                    Rgba::rgb(0x3a, 0x3e, 0x3c),
                    Rgba::rgb(0x3f, 0x43, 0x41),
                    Rgba::rgb(0xe4, 0xe2, 0xd8),
                    Rgba::rgb(0xc3, 0xc3, 0xba),
                    Rgba::rgb(0x96, 0x99, 0x98),
                ),
                DarkTone::DeepBlue => (
                    Rgba::rgb(0x18, 0x21, 0x36),
                    Rgba::rgb(0x27, 0x33, 0x4d),
                    Rgba::rgb(0x33, 0x41, 0x5e),
                    Rgba::rgb(0x37, 0x46, 0x64),
                    Rgba::rgb(0xe2, 0xe6, 0xee),
                    Rgba::rgb(0xbe, 0xc6, 0xd4),
                    Rgba::rgb(0x8e, 0x98, 0xa8),
                ),
                DarkTone::DarkGrey => (
                    Rgba::rgb(0x2a, 0x2d, 0x2c),
                    Rgba::rgb(0x3c, 0x40, 0x3f),
                    Rgba::rgb(0x47, 0x4b, 0x4a),
                    Rgba::rgb(0x4c, 0x50, 0x4f),
                    Rgba::rgb(0xe6, 0xe5, 0xde),
                    Rgba::rgb(0xc5, 0xc6, 0xc0),
                    Rgba::rgb(0x9a, 0x9d, 0x9b),
                ),
            };
            let accent_ink = walk_for_contrast(accent_fill, ground, surface, true, 4.5);
            Self {
                dark: true,
                ground,
                surface,
                raised,
                edge,
                track,
                text,
                text_soft,
                text_dim,
                accent: accent_fill,
                on_accent,
                accent_ink,
                light: Rgba::rgb(0xf2, 0xd2, 0x7a),
                favorite: Rgba::rgb(0xde, 0x92, 0x9e),
                warning: Rgba::rgb(0xe0, 0x70, 0x5a),
                ink,
                scrim_menu: ink.with_alpha(120),         // ~47%
                hairline: Rgba::rgba(255, 255, 255, 26), // ~10%
            }
        }
    }

    /// Mixes a system's signature color for crisp legibility on the current ground (`DESIGN.md` §3.3).
    pub fn system_mark(&self, raw: Rgba) -> Rgba {
        if !self.dark {
            let mixed = raw.mix(self.text, 0.25);
            walk_for_contrast(mixed, self.ground, self.surface, false, 3.2)
        } else {
            walk_for_contrast(raw, self.ground, self.surface, true, 3.2)
        }
    }
}

/// Walks a color darker (light theme) or lighter (dark theme) until WCAG contrast reaches `target`.
fn walk_for_contrast(mut c: Rgba, ground: Rgba, surface: Rgba, lighten: bool, target: f32) -> Rgba {
    let toward = if lighten {
        Rgba::rgb(0xf5, 0xf4, 0xee)
    } else {
        Rgba::rgb(0x11, 0x13, 0x10)
    };
    for _ in 0..48 {
        if c.contrast_ratio(ground) >= target && c.contrast_ratio(surface) >= target {
            return c;
        }
        c = c.mix(toward, 0.08);
    }
    c
}

/// ZyperOS adaptive Home Grid rule (`DESIGN.md` §11.1 `gh_layout`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HomeGridRule {
    pub still_size: f32,
    pub cols: usize,
    pub rows_visible: usize,
    pub label_size: f32,
    pub gap: f32,
}

impl HomeGridRule {
    pub fn for_count(count: usize, canvas_w: f32) -> Self {
        let count = count.max(1);
        let extra_cols = ((canvas_w - 1024.0) / 200.0).floor().max(0.0) as usize;
        match count {
            1..=3 => Self {
                still_size: 256.0,
                cols: count,
                rows_visible: 1,
                label_size: 40.0,
                gap: 28.0,
            },
            4 => Self {
                still_size: 176.0,
                cols: 4,
                rows_visible: 1,
                label_size: 32.0,
                gap: 24.0,
            },
            5..=8 => {
                let cols = count.div_ceil(2).min(4 + extra_cols);
                Self {
                    still_size: 176.0,
                    cols,
                    rows_visible: 2,
                    label_size: 32.0,
                    gap: 22.0,
                }
            }
            9..=10 => Self {
                still_size: 136.0,
                cols: 5 + extra_cols,
                rows_visible: 2,
                label_size: 31.0,
                gap: 18.0,
            },
            _ => Self {
                still_size: 122.0,
                cols: 6 + extra_cols,
                rows_visible: 3,
                label_size: 30.0,
                gap: 14.0,
            },
        }
    }
}

/// Responsive column count for the Shelf Grid view (4 on 4:3/1:1, 5 on wide 16:9 screens).
pub fn shelf_grid_cols(canvas_w: f32) -> usize {
    if canvas_w >= 1240.0 { 5 } else { 4 }
}

/// Smooth exponential damp for framerate-independent motion (`DESIGN.md` §8).
pub fn damp(current: f32, target: f32, speed: f32, dt: f32) -> f32 {
    let alpha = 1.0 - (-speed * dt.clamp(0.0, 0.1)).exp();
    current + (target - current) * alpha
}

/// Shortest signed angular distance from `from` to `to` on a ring of length `count`.
pub fn cyclic_delta(from: f32, to: f32, count: usize) -> f32 {
    if count <= 1 {
        return 0.0;
    }
    let n = count as f32;
    let mut d = (to - from).rem_euclid(n);
    if d > n * 0.5 {
        d -= n;
    }
    d
}

/// Shortest-path cyclic exponential damp on `[0, count)` for wrap-around carousels.
pub fn damp_cyclic(current: f32, target: f32, count: usize, speed: f32, dt: f32) -> f32 {
    if count <= 1 {
        return 0.0;
    }
    let n = count as f32;
    let cur = current.rem_euclid(n);
    let delta = cyclic_delta(cur, target.rem_euclid(n), count);
    if delta.abs() < 0.002 {
        return target.rem_euclid(n);
    }
    let alpha = 1.0 - (-speed * dt.clamp(0.0, 0.1)).exp();
    (cur + delta * alpha).rem_euclid(n)
}

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_handheld_fonts_meet_legibility_floors() {
        let r36s = Canvas::fit(640, 480);
        assert!(r36s.font(TypeRole::Badge) >= 15.0);
        assert!(r36s.font(TypeRole::Action) >= 17.0);
        assert!(r36s.font(TypeRole::Body) >= 19.0);
        assert!(r36s.font(TypeRole::Row) >= 23.0);
        assert!(r36s.font(TypeRole::TopClock) >= 22.0);
        assert!(r36s.font(TypeRole::ScreenTitle) >= 27.0);

        let r36s_xl = Canvas::fit_with_text(640, 480, TextSize::ExtraLarge);
        assert!(r36s_xl.font(TypeRole::Row) > r36s.font(TypeRole::Row));

        let max2 = Canvas::fit(1024, 768);
        assert_eq!(max2.font(TypeRole::Row), 35.0);
        assert_eq!(max2.font(TypeRole::Body), 29.0);
    }

    #[test]
    fn default_palettes_meet_wcag_contrast() {
        for &accent in &Accent::ALL {
            for &lt in &LightTone::ALL {
                let p = Palette::compute(false, accent, lt, DarkTone::Black);
                assert!(
                    p.text.contrast_ratio(p.ground) >= 4.5,
                    "light text contrast failed for {accent:?} / {lt:?}"
                );
                assert!(
                    p.accent_ink.contrast_ratio(p.ground) >= 4.5,
                    "light accent_ink contrast failed for {accent:?} / {lt:?}"
                );
                assert!(
                    p.on_accent.contrast_ratio(p.accent) >= 4.5,
                    "light on_accent contrast failed for {accent:?}"
                );
            }
            for &dt in &DarkTone::ALL {
                let p = Palette::compute(true, accent, LightTone::Warm, dt);
                assert!(
                    p.text.contrast_ratio(p.ground) >= 4.5,
                    "dark text contrast failed for {accent:?} / {dt:?}"
                );
                assert!(
                    p.accent_ink.contrast_ratio(p.ground) >= 4.5,
                    "dark accent_ink contrast failed for {accent:?} / {dt:?}"
                );
                assert!(
                    p.on_accent.contrast_ratio(p.accent) >= 4.5,
                    "dark on_accent contrast failed for {accent:?}"
                );
            }
        }
    }

    #[test]
    fn canvas_fits_handheld_resolutions() {
        let r36s = Canvas::fit(640, 480);
        assert_eq!((r36s.w, r36s.h), (1024.0, 768.0));
        assert!((r36s.scale - 0.625).abs() < 1e-4);

        let max2 = Canvas::fit(1024, 768);
        assert_eq!((max2.w, max2.h), (1024.0, 768.0));
        assert!((max2.scale - 1.0).abs() < 1e-4);

        let square = Canvas::fit(720, 720);
        assert_eq!((square.w, square.h), (1024.0, 1024.0));

        let wide = Canvas::fit(1280, 720);
        assert!(wide.w >= 1360.0 && wide.h == 768.0);
    }

    #[test]
    fn home_grid_rule_scales_with_shelf_count() {
        assert_eq!(HomeGridRule::for_count(2, 1024.0).still_size, 256.0);
        assert_eq!(HomeGridRule::for_count(5, 1024.0).cols, 3);
        assert_eq!(HomeGridRule::for_count(7, 1024.0).cols, 4);
        assert_eq!(HomeGridRule::for_count(9, 1024.0).still_size, 136.0);
        assert_eq!(HomeGridRule::for_count(15, 1024.0).still_size, 122.0);
    }

    #[test]
    fn cyclic_damp_takes_shortest_wrap_path() {
        assert!((cyclic_delta(10.0, 0.0, 11) - 1.0).abs() < 1e-4);
        assert!((cyclic_delta(0.0, 10.0, 11) + 1.0).abs() < 1e-4);
        let next = damp_cyclic(10.0, 0.0, 11, 18.0, 0.016);
        assert!(
            next > 10.0 && next < 11.0,
            "expected wrap forward, got {next}"
        );
    }
}
