//! Dual-font renderer pairing ZyperOS's Lexend (Latin) with Gizlet OS's
//! `GIZLET_FONT_DIR` (`GizletSans-Regular.ttf` / `GizletSans-Bold.ttf`) and
//! bundled Noto Sans SC (SIL OFL 1.1) fallback.
//!
//! Zero-allocation hot path for `measure` and `draw` (stack NUL-terminated buffer
//! + streaming run iterator, per `kb/gizlet/raylib-perf.html` §04.6).
//!
//! SPDX-License-Identifier: GPL-3.0-only

use crate::design::Rgba;
use raylib_sys as rl;
use std::cell::Cell;
use std::collections::BTreeSet;
use std::ffi::{CStr, CString, c_char};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Bold,
}

struct FontSlot {
    path: Option<CString>,
    base_size: i32,
    chars: BTreeSet<char>,
    font: Option<rl::Font>,
}

/// Calls `f` with a NUL-terminated `*const c_char` without heap allocation for strings ≤ 255 bytes.
#[inline]
fn with_cstr<R>(text: &str, f: impl FnOnce(*const c_char) -> R) -> R {
    let bytes = text.as_bytes();
    if bytes.len() < 256 && !bytes.contains(&0) {
        let mut stack = [0u8; 256];
        stack[..bytes.len()].copy_from_slice(bytes);
        stack[bytes.len()] = 0;
        f(stack.as_ptr() as *const c_char)
    } else {
        let mut heap = Vec::with_capacity(bytes.len() + 1);
        for &b in bytes {
            if b != 0 {
                heap.push(b);
            }
        }
        heap.push(0);
        let cstr = CStr::from_bytes_with_nul(&heap).unwrap_or(c"");
        f(cstr.as_ptr())
    }
}

/// Streams contiguous Latin vs CJK runs without allocating a `Vec`.
#[inline]
fn for_each_run(text: &str, mut f: impl FnMut(bool, &str)) {
    let mut start = 0;
    let mut cur_latin: Option<bool> = None;
    for (idx, ch) in text.char_indices() {
        let lat = is_latin_face(ch);
        match cur_latin {
            None => cur_latin = Some(lat),
            Some(prev) if prev != lat => {
                f(prev, &text[start..idx]);
                start = idx;
                cur_latin = Some(lat);
            }
            _ => {}
        }
    }
    if let Some(prev) = cur_latin {
        f(prev, &text[start..]);
    }
}

impl FontSlot {
    fn new(path: Option<PathBuf>, base_size: i32) -> Self {
        let cpath = path
            .filter(|p| p.is_file())
            .and_then(|p| CString::new(p.to_string_lossy().as_bytes()).ok());
        let mut chars: BTreeSet<char> = (' '..='~').collect();
        for extra in "·—–•♪★♥©→←↑↓▶■…！？，。：；（）【】「」『』".chars()
        {
            chars.insert(extra);
        }
        Self {
            path: cpath,
            base_size,
            chars,
            font: None,
        }
    }

    fn learn_char(&mut self, ch: char) -> bool {
        if ch.is_control() {
            return false;
        }
        self.chars.insert(ch)
    }

    fn rebuild_if_needed(&mut self, dirty: bool) {
        if !dirty && self.font.is_some() {
            return;
        }
        let Some(path) = &self.path else { return };
        let mut codepoints: Vec<i32> = self.chars.iter().map(|&c| c as i32).collect();
        if codepoints.is_empty() {
            return;
        }
        unsafe {
            let font = rl::LoadFontEx(
                path.as_ptr(),
                self.base_size,
                codepoints.as_mut_ptr(),
                codepoints.len() as i32,
            );
            if font.texture.id == 0 {
                return;
            }
            rl::SetTextureFilter(
                font.texture,
                rl::TextureFilter::TEXTURE_FILTER_BILINEAR as i32,
            );
            if let Some(old) = self.font.replace(font) {
                rl::UnloadFont(old);
            }
        }
    }

    #[inline]
    fn measure_run(&self, text: &str, size: f32) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        with_cstr(text, |ptr| unsafe {
            match self.font {
                Some(font) => rl::MeasureTextEx(font, ptr, size, 0.5).x,
                None => rl::MeasureText(ptr, size.round() as i32) as f32,
            }
        })
    }

    #[inline]
    fn draw_run(&self, text: &str, x: f32, y: f32, size: f32, color: Rgba) {
        if text.is_empty() {
            return;
        }
        with_cstr(text, |ptr| unsafe {
            match self.font {
                Some(font) => rl::DrawTextEx(
                    font,
                    ptr,
                    rl::Vector2 {
                        x: x.round(),
                        y: y.round(),
                    },
                    size,
                    0.5,
                    color.into(),
                ),
                None => rl::DrawText(
                    ptr,
                    x.round() as i32,
                    y.round() as i32,
                    size.round() as i32,
                    color.into(),
                ),
            }
        });
    }

    fn unload(&mut self) {
        if let Some(font) = self.font.take() {
            unsafe { rl::UnloadFont(font) };
        }
    }
}

pub struct FontBank {
    latin_reg: FontSlot,
    latin_bold: FontSlot,
    cjk_reg: FontSlot,
    cjk_bold: FontSlot,
    dirty_latin: bool,
    dirty_cjk: bool,
    frame_glyphs: Cell<u32>,
    frame_scissors: Cell<u32>,
}

impl FontBank {
    pub fn new(assets_root: &Path) -> Self {
        let fonts_dir = assets_root.join("fonts");
        let (sys_reg, sys_bold) = runtime_gizlet_fonts();

        let pick_latin = |bundled: &str, fallback: &Option<PathBuf>| -> Option<PathBuf> {
            let p = fonts_dir.join(bundled);
            if p.is_file() {
                Some(p)
            } else {
                fallback.clone()
            }
        };

        // Prefer Gizlet OS Runtime 1's `GizletSans-*.ttf` when available for complete CJK +
        // Unicode coverage of user-installed app titles, falling back to bundled Noto Sans SC.
        let pick_cjk = |runtime_font: &Option<PathBuf>, bundled: &str| -> Option<PathBuf> {
            if let Some(rf) = runtime_font {
                return Some(rf.clone());
            }
            let p = fonts_dir.join(bundled);
            if p.is_file() {
                Some(p)
            } else {
                desktop_cjk_fallback()
            }
        };

        let mut bank = Self {
            latin_reg: FontSlot::new(pick_latin("menu.ttf", &sys_reg), 40),
            latin_bold: FontSlot::new(pick_latin("title.ttf", &sys_bold), 56),
            cjk_reg: FontSlot::new(pick_cjk(&sys_reg, "zh-menu.otf"), 36),
            cjk_bold: FontSlot::new(pick_cjk(&sys_bold, "zh-title.otf"), 48),
            dirty_latin: true,
            dirty_cjk: true,
            frame_glyphs: Cell::new(0),
            frame_scissors: Cell::new(0),
        };
        bank.flush();
        bank
    }

    pub fn reset_frame_stats(&self) {
        self.frame_glyphs.set(0);
        self.frame_scissors.set(0);
    }

    pub fn frame_glyph_quads(&self) -> u32 {
        self.frame_glyphs.get()
    }

    pub fn frame_scissor_calls(&self) -> u32 {
        self.frame_scissors.get()
    }

    pub fn learn(&mut self, text: &str) {
        for ch in text.chars() {
            if is_latin_face(ch) {
                if self.latin_reg.learn_char(ch) | self.latin_bold.learn_char(ch) {
                    self.dirty_latin = true;
                }
            } else if self.cjk_reg.learn_char(ch) | self.cjk_bold.learn_char(ch) {
                self.dirty_cjk = true;
            }
        }
    }

    /// Rebuilds any dirty glyph atlas BEFORE `BeginDrawing()`.
    pub fn flush(&mut self) {
        if self.dirty_latin {
            self.latin_reg.rebuild_if_needed(true);
            self.latin_bold.rebuild_if_needed(true);
            self.dirty_latin = false;
        }
        if self.dirty_cjk {
            self.cjk_reg.rebuild_if_needed(true);
            self.cjk_bold.rebuild_if_needed(true);
            self.dirty_cjk = false;
        }
    }

    #[inline]
    fn slot(&self, latin: bool, weight: Weight) -> &FontSlot {
        match (latin, weight) {
            (true, Weight::Regular) => &self.latin_reg,
            (true, Weight::Bold) => &self.latin_bold,
            (false, Weight::Regular) => &self.cjk_reg,
            (false, Weight::Bold) => &self.cjk_bold,
        }
    }

    pub fn measure(&self, text: &str, size: f32, weight: Weight) -> f32 {
        let mut total = 0.0;
        for_each_run(text, |lat, run| {
            let slot = self.slot(lat, weight);
            let run_size = if lat { size } else { size * 0.96 };
            total += slot.measure_run(run, run_size);
        });
        total
    }

    pub fn draw(&self, text: &str, x: f32, y: f32, size: f32, weight: Weight, color: Rgba) {
        let mut cx = x;
        let mut drawn_glyphs = 0u32;
        for_each_run(text, |lat, run| {
            let slot = self.slot(lat, weight);
            let run_size = if lat { size } else { size * 0.96 };
            let y_adj = if lat { y } else { y + size * 0.02 };
            slot.draw_run(run, cx, y_adj, run_size, color);
            cx += slot.measure_run(run, run_size);
            drawn_glyphs += run.chars().filter(|c| !c.is_whitespace()).count() as u32;
        });
        self.frame_glyphs
            .set(self.frame_glyphs.get().saturating_add(drawn_glyphs));
    }

    pub fn draw_centered(
        &self,
        text: &str,
        cx: f32,
        y: f32,
        size: f32,
        weight: Weight,
        color: Rgba,
    ) {
        let w = self.measure(text, size, weight);
        self.draw(text, cx - w * 0.5, y, size, weight, color);
    }

    pub fn draw_right(
        &self,
        text: &str,
        right_x: f32,
        y: f32,
        size: f32,
        weight: Weight,
        color: Rgba,
    ) {
        let w = self.measure(text, size, weight);
        self.draw(text, right_x - w, y, size, weight, color);
    }

    /// Truncates with ellipsis when `max_w` is exceeded (used for inactive labels).
    pub fn fit_ellipsis(&self, text: &str, max_w: f32, size: f32, weight: Weight) -> String {
        if self.measure(text, size, weight) <= max_w {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len());
        let mut probe = String::with_capacity(text.len() + 3);
        for ch in text.chars() {
            probe.clear();
            probe.push_str(&out);
            probe.push(ch);
            probe.push('…');
            if self.measure(&probe, size, weight) > max_w {
                break;
            }
            out.push(ch);
        }
        if !out.is_empty() {
            out.push('…');
        }
        out
    }

    /// Draws focused text that smoothly scrolls horizontally if wider than `max_w`
    /// (ZyperOS Principle #8: nothing is cut off). Skips `BeginScissorMode` when text fits.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_marquee(
        &self,
        text: &str,
        x: f32,
        y: f32,
        max_w: f32,
        size: f32,
        weight: Weight,
        color: Rgba,
        focus_age_secs: f32,
    ) {
        let full_w = self.measure(text, size, weight);
        if full_w <= max_w {
            self.draw(text, x, y, size, weight, color);
            return;
        }
        let overflow = full_w - max_w + 16.0;
        let pause = 1.2;
        let speed = 55.0; // px/s
        let travel = overflow / speed;
        let cycle = pause + travel + pause + travel * 0.5;
        let t = focus_age_secs.max(0.0) % cycle;
        let shift = if t < pause {
            0.0
        } else if t < pause + travel {
            (t - pause) * speed
        } else if t < pause + travel + pause {
            overflow
        } else {
            let back = (t - (pause + travel + pause)) / (travel * 0.5);
            overflow * (1.0 - back.clamp(0.0, 1.0))
        };

        self.frame_scissors
            .set(self.frame_scissors.get().saturating_add(1));
        unsafe {
            rl::BeginScissorMode(
                x.floor() as i32,
                (y - 6.0).floor() as i32,
                max_w.ceil() as i32,
                (size * 1.45).ceil() as i32,
            );
        }
        self.draw(text, x - shift, y, size, weight, color);
        unsafe {
            rl::EndScissorMode();
        }
    }

    /// Word/character wraps text into lines fitting within `max_w`.
    pub fn wrap_lines(&self, text: &str, max_w: f32, size: f32, weight: Weight) -> Vec<String> {
        let mut lines = Vec::new();
        for para in text.split('\n') {
            if para.trim().is_empty() {
                lines.push(String::new());
                continue;
            }
            let mut cur = String::new();
            for token in split_wrap_tokens(para) {
                let candidate = if cur.is_empty() {
                    token.trim_start().to_string()
                } else {
                    format!("{cur}{token}")
                };
                if !cur.is_empty() && self.measure(&candidate, size, weight) > max_w {
                    lines.push(cur.trim_end().to_string());
                    cur = token.trim_start().to_string();
                } else {
                    cur = candidate;
                }
            }
            if !cur.is_empty() {
                lines.push(cur.trim_end().to_string());
            }
        }
        lines
    }

    pub fn unload(&mut self) {
        self.latin_reg.unload();
        self.latin_bold.unload();
        self.cjk_reg.unload();
        self.cjk_bold.unload();
    }
}

impl Drop for FontBank {
    fn drop(&mut self) {
        self.unload();
    }
}

#[inline]
fn is_latin_face(ch: char) -> bool {
    ch.is_ascii() || matches!(ch, '·' | '—' | '–' | '•' | '…' | '›' | '©' | '×' | '°')
}

fn split_wrap_tokens(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    for (idx, ch) in s.char_indices() {
        if ch.is_ascii() {
            if ch == ' ' {
                if start < idx {
                    out.push(&s[start..idx]);
                }
                out.push(&s[idx..idx + 1]);
                start = idx + 1;
            }
        } else {
            if start < idx {
                out.push(&s[start..idx]);
            }
            let end = idx + ch.len_utf8();
            out.push(&s[idx..end]);
            start = end;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// Checks Gizlet OS Runtime 1's shared font directory (`GIZLET_FONT_DIR`).
fn runtime_gizlet_fonts() -> (Option<PathBuf>, Option<PathBuf>) {
    if let Some(dir) = std::env::var_os("GIZLET_FONT_DIR").filter(|d| !d.is_empty()) {
        let base = PathBuf::from(dir);
        let reg = base.join("GizletSans-Regular.ttf");
        let bold = base.join("GizletSans-Bold.ttf");
        let r = reg.is_file().then_some(reg);
        let b = bold.is_file().then_some(bold).or_else(|| r.clone());
        if r.is_some() {
            return (r, b);
        }
    }
    (None, None)
}

fn desktop_cjk_fallback() -> Option<PathBuf> {
    for cand in [
        "/System/Library/Fonts/PingFang.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    ] {
        let p = PathBuf::from(cand);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}
