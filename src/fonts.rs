//! Resolution-aware dual-tier font renderer pairing ZyperOS's Lexend (Latin & marks)
//! with Gizlet OS's `GIZLET_FONT_DIR` (`GizletSans-Regular.ttf` / `GizletSans-Bold.ttf`)
//! and bundled Noto Sans SC (SIL OFL 1.1) fallback.
//!
//! Follows ZyperOS `DESIGN.md` §4:
//! - Button marks (`A`, `B`, `START`, `SELECT`, `L1`, `R1`) and clock digits always render
//!   in Lexend via `draw_mark` / `measure_mark`.
//! - When the UI language is Chinese (`cjk_primary = true`) or a line contains any CJK
//!   character, the entire line renders in one unified CJK face (`GizletSans` / `Noto Sans SC`,
//!   both of which include full printable ASCII & punctuation) for identical stroke weight,
//!   cap-height, and baseline across mixed strings like `5 款作品` and `超级任天堂 · SNES`.
//! - Each face maintains a resolution-matched `small` and `large` atlas tier so 640×480
//!   handheld text renders near 1:1 native pixel density without downsampling blur.
//!
//! Zero-allocation hot path for `measure` and `draw` (`kb/gizlet/raylib-perf.html` §04.6).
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
    sm_size: i32,
    lg_size: i32,
    chars: BTreeSet<char>,
    sm_font: Option<rl::Font>,
    lg_font: Option<rl::Font>,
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

impl FontSlot {
    fn new(path: Option<PathBuf>, sm_size: i32, lg_size: i32) -> Self {
        let cpath = path
            .filter(|p| p.is_file())
            .and_then(|p| CString::new(p.to_string_lossy().as_bytes()).ok());
        let mut chars: BTreeSet<char> = (' '..='~').collect();
        for extra in "·—–•…›‹©×°！？，。：；（）【】「」『』、".chars()
        {
            chars.insert(extra);
        }
        Self {
            path: cpath,
            sm_size,
            lg_size,
            chars,
            sm_font: None,
            lg_font: None,
        }
    }

    fn set_tier_sizes(&mut self, sm_size: i32, lg_size: i32) -> bool {
        if self.sm_size != sm_size || self.lg_size != lg_size {
            self.sm_size = sm_size;
            self.lg_size = lg_size;
            true
        } else {
            false
        }
    }

    fn learn_char(&mut self, ch: char) -> bool {
        if ch.is_control() {
            return false;
        }
        self.chars.insert(ch)
    }

    fn rebuild_tier(path: &CString, size: i32, codepoints: &mut [i32]) -> Option<rl::Font> {
        unsafe {
            let font = rl::LoadFontEx(
                path.as_ptr(),
                size,
                codepoints.as_mut_ptr(),
                codepoints.len() as i32,
            );
            if font.texture.id == 0 {
                return None;
            }
            rl::SetTextureFilter(
                font.texture,
                rl::TextureFilter::TEXTURE_FILTER_BILINEAR as i32,
            );
            Some(font)
        }
    }

    fn rebuild_if_needed(&mut self, dirty: bool) {
        if !dirty && self.sm_font.is_some() && self.lg_font.is_some() {
            return;
        }
        let Some(path) = &self.path else { return };
        let mut codepoints: Vec<i32> = self.chars.iter().map(|&c| c as i32).collect();
        if codepoints.is_empty() {
            return;
        }
        if let Some(new_sm) = Self::rebuild_tier(path, self.sm_size, &mut codepoints)
            && let Some(old) = self.sm_font.replace(new_sm)
        {
            unsafe { rl::UnloadFont(old) };
        }
        if let Some(new_lg) = Self::rebuild_tier(path, self.lg_size, &mut codepoints)
            && let Some(old) = self.lg_font.replace(new_lg)
        {
            unsafe { rl::UnloadFont(old) };
        }
    }

    #[inline]
    fn pick_font(&self, size: f32) -> Option<rl::Font> {
        if size <= self.sm_size as f32 * 1.08 {
            self.sm_font.or(self.lg_font)
        } else {
            self.lg_font.or(self.sm_font)
        }
    }

    #[inline]
    fn measure_str(&self, text: &str, size: f32) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        with_cstr(text, |ptr| unsafe {
            match self.pick_font(size) {
                Some(font) => rl::MeasureTextEx(font, ptr, size, 0.5).x,
                None => rl::MeasureText(ptr, size.round() as i32) as f32,
            }
        })
    }

    #[inline]
    fn draw_str(&self, text: &str, x: f32, y: f32, size: f32, color: Rgba) {
        if text.is_empty() {
            return;
        }
        with_cstr(text, |ptr| unsafe {
            match self.pick_font(size) {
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
        if let Some(font) = self.sm_font.take() {
            unsafe { rl::UnloadFont(font) };
        }
        if let Some(font) = self.lg_font.take() {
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
    cjk_primary: bool,
    last_scale: f32,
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

        Self {
            latin_reg: FontSlot::new(pick_latin("menu.ttf", &sys_reg), 36, 64),
            latin_bold: FontSlot::new(pick_latin("title.ttf", &sys_bold), 37, 72),
            cjk_reg: FontSlot::new(pick_cjk(&sys_reg, "zh-menu.otf"), 36, 58),
            cjk_bold: FontSlot::new(pick_cjk(&sys_bold, "zh-title.otf"), 37, 66),
            dirty_latin: true,
            dirty_cjk: true,
            cjk_primary: false,
            last_scale: 0.0,
            frame_glyphs: Cell::new(0),
            frame_scissors: Cell::new(0),
        }
    }

    /// Sets whether Chinese is the active UI language (`DESIGN.md` §4: in Chinese mode every
    /// prose/menu line uses the unified CJK face so mixed Latin/digit lines match seamlessly).
    pub fn set_cjk_primary(&mut self, cjk: bool) {
        self.cjk_primary = cjk;
    }

    /// Updates small & large atlas tier sizes near 1:1 native pixel density whenever the display
    /// scale changes meaningfully (e.g., 640×480 `0.625` vs 1024×768 `1.0`). Call `flush()`
    /// before `BeginDrawing()` to bake any dirty atlases in a single pass.
    pub fn sync_scale(&mut self, scale: f32) {
        let scale = scale.clamp(0.45, 2.0);
        if (scale - self.last_scale).abs() < 0.05 {
            return;
        }
        self.last_scale = scale;
        let lat_sm = (36.0 * scale).round().clamp(22.0, 44.0) as i32;
        let lat_lg = (64.0 * scale).round().clamp(40.0, 84.0) as i32;
        let lat_bold_sm = (37.0 * scale).round().clamp(23.0, 46.0) as i32;
        let lat_bold_lg = (72.0 * scale).round().clamp(44.0, 90.0) as i32;
        let cjk_sm = (36.0 * scale).round().clamp(22.0, 44.0) as i32;
        let cjk_lg = (58.0 * scale).round().clamp(36.0, 76.0) as i32;
        let cjk_bold_sm = (37.0 * scale).round().clamp(23.0, 46.0) as i32;
        let cjk_bold_lg = (66.0 * scale).round().clamp(40.0, 82.0) as i32;

        if self.latin_reg.set_tier_sizes(lat_sm, lat_lg)
            | self.latin_bold.set_tier_sizes(lat_bold_sm, lat_bold_lg)
        {
            self.dirty_latin = true;
        }
        if self.cjk_reg.set_tier_sizes(cjk_sm, cjk_lg)
            | self.cjk_bold.set_tier_sizes(cjk_bold_sm, cjk_bold_lg)
        {
            self.dirty_cjk = true;
        }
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
            if is_latin_face(ch) && (self.latin_reg.learn_char(ch) | self.latin_bold.learn_char(ch))
            {
                self.dirty_latin = true;
            }
            // Always register every character into CJK too so unified CJK lines have full ASCII + CJK.
            if self.cjk_reg.learn_char(ch) | self.cjk_bold.learn_char(ch) {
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
    fn use_cjk_for_line(&self, text: &str) -> bool {
        if self.cjk_reg.path.is_none() {
            return false;
        }
        self.cjk_primary || text.chars().any(|ch| !is_latin_face(ch))
    }

    #[inline]
    fn slot(&self, use_cjk: bool, weight: Weight) -> &FontSlot {
        match (use_cjk, weight) {
            (false, Weight::Regular) => &self.latin_reg,
            (false, Weight::Bold) => &self.latin_bold,
            (true, Weight::Regular) => &self.cjk_reg,
            (true, Weight::Bold) => &self.cjk_bold,
        }
    }

    /// Measures a UI mark (button glyph `A`/`B`/`SELECT`/`L1`, clock `10:08`) in Lexend.
    pub fn measure_mark(&self, text: &str, size: f32, weight: Weight) -> f32 {
        self.slot(false, weight).measure_str(text, size)
    }

    /// Draws a UI mark (button glyph, clock) in Lexend regardless of UI language.
    pub fn draw_mark(&self, text: &str, x: f32, y: f32, size: f32, weight: Weight, color: Rgba) {
        self.slot(false, weight).draw_str(text, x, y, size, color);
        let glyphs = text.chars().filter(|c| !c.is_whitespace()).count() as u32;
        self.frame_glyphs
            .set(self.frame_glyphs.get().saturating_add(glyphs));
    }

    pub fn draw_mark_centered(
        &self,
        text: &str,
        cx: f32,
        y: f32,
        size: f32,
        weight: Weight,
        color: Rgba,
    ) {
        let w = self.measure_mark(text, size, weight);
        self.draw_mark(text, cx - w * 0.5, y, size, weight, color);
    }

    pub fn measure(&self, text: &str, size: f32, weight: Weight) -> f32 {
        let use_cjk = self.use_cjk_for_line(text);
        self.slot(use_cjk, weight).measure_str(text, size)
    }

    pub fn draw(&self, text: &str, x: f32, y: f32, size: f32, weight: Weight, color: Rgba) {
        let use_cjk = self.use_cjk_for_line(text);
        self.slot(use_cjk, weight).draw_str(text, x, y, size, color);
        let drawn_glyphs = text.chars().filter(|c| !c.is_whitespace()).count() as u32;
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
    ch.is_ascii()
        || matches!(
            ch,
            '·' | '—' | '–' | '•' | '…' | '›' | '‹' | '©' | '×' | '°'
        )
}

#[inline]
fn is_no_line_start(ch: char) -> bool {
    matches!(
        ch,
        '、' | '，'
            | '。'
            | '：'
            | '；'
            | '！'
            | '？'
            | '）'
            | '》'
            | '」'
            | '』'
            | '】'
            | '…'
            | '·'
            | ','
            | '.'
            | ':'
            | ';'
            | '!'
            | '?'
            | ')'
    )
}

#[inline]
fn is_no_line_end(ch: char) -> bool {
    matches!(ch, '（' | '《' | '「' | '『' | '【' | '(')
}

fn split_wrap_tokens(s: &str) -> Vec<&str> {
    let mut raw: Vec<(usize, usize)> = Vec::new();
    let mut start = 0;
    for (idx, ch) in s.char_indices() {
        if ch.is_ascii() || ch == '–' || ch == '—' {
            if ch == ' ' {
                if start < idx {
                    raw.push((start, idx));
                }
                raw.push((idx, idx + 1));
                start = idx + 1;
            }
        } else {
            if start < idx {
                raw.push((start, idx));
            }
            let end = idx + ch.len_utf8();
            raw.push((idx, end));
            start = end;
        }
    }
    if start < s.len() {
        raw.push((start, s.len()));
    }

    // Apply CJK kinsoku (避头尾点): bind closing/comma punctuation to the preceding token,
    // and opening brackets to the following token, so punctuation never starts a wrapped line.
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let (a, mut b) = raw[i];
        let first_ch = s[a..b].chars().next();
        if let Some(ch) = first_ch
            && is_no_line_start(ch)
            && let Some(prev) = merged.last_mut()
            && &s[prev.0..prev.1] != " "
        {
            prev.1 = b;
            i += 1;
            continue;
        }
        while let Some(ch) = s[a..b].chars().last()
            && is_no_line_end(ch)
            && i + 1 < raw.len()
            && &s[raw[i + 1].0..raw[i + 1].1] != " "
        {
            i += 1;
            b = raw[i].1;
        }
        merged.push((a, b));
        i += 1;
    }
    merged.into_iter().map(|(a, b)| &s[a..b]).collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinsoku_keeps_cjk_punctuation_attached() {
        let toks = split_wrap_tokens("授予权限，因此支持「书架」、A–Z。");
        assert!(toks.contains(&"限，"), "got {toks:?}");
        assert!(toks.contains(&"「书"), "got {toks:?}");
        assert!(toks.contains(&"架」、"), "got {toks:?}");
        assert!(toks.contains(&"A–Z。"), "got {toks:?}");
    }
}
