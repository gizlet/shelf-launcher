//! Single-texture 256×192 RGBA8 `ShapeAtlas` for pure `RL_QUADS` 2D rendering on
//! RK3326 / Mali-G31 Panfrost (following `kb/gizlet/raylib-perf.html` §04.1).
//!
//! Replaces high-vertex raylib primitives (`DrawRectangleRounded`, `DrawCircleV`,
//! `DrawEllipse`, `DrawTriangle`) with single-batch textured quads:
//! - Solid rect / bar / divider:       4 vertices
//! - Anti-aliased circle / icon / dot: 4 vertices (vs 144–291v)
//! - Pill badge:                      12 vertices (vs 130+v)
//! - Rounded panel:                   36 vertices (vs 110–220v)
//! - Hollow 9-slice soft shadow:      32 vertices (vs 220–1,500v, zero interior overdraw)
//! - Rounded outline ring:            32 vertices (pure `RL_QUADS`, zero `RL_TRIANGLES` breaks)
//!
//! SPDX-License-Identifier: GPL-3.0-only

use crate::design::{Corners, Rgba};
use raylib_sys as rl;

const ATLAS_W: i32 = 256;
const ATLAS_H: i32 = 192;
const TILE: i32 = 64;

/// Per-frame draw budget telemetry for `SHELF_PROFILE=1` and regression tests.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameStats {
    pub shape_quads: u32,
    pub text_quads: u32,
    pub sprite_quads: u32,
    pub scissor_calls: u32,
}

impl FrameStats {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn total_vertices(&self) -> u32 {
        (self.shape_quads + self.text_quads + self.sprite_quads) * 4
    }
}

pub struct ShapeAtlas {
    tex: rl::Texture2D,
    pub stats: FrameStats,
}

impl ShapeAtlas {
    /// Generates and uploads the 256×128 RGBA8 SDF atlas. Must be called after `InitWindow`.
    pub fn new() -> Self {
        let pixels = build_atlas_rgba();
        let tex = unsafe {
            if !rl::IsWindowReady() {
                rl::Texture2D {
                    id: 0,
                    width: 0,
                    height: 0,
                    mipmaps: 0,
                    format: 0,
                }
            } else {
                let mut buf = pixels;
                let img = rl::Image {
                    data: buf.as_mut_ptr() as *mut std::ffi::c_void,
                    width: ATLAS_W,
                    height: ATLAS_H,
                    mipmaps: 1,
                    format: rl::PixelFormat::PIXELFORMAT_UNCOMPRESSED_R8G8B8A8 as i32,
                };
                let t = rl::LoadTextureFromImage(img);
                if t.id != 0 {
                    rl::SetTextureFilter(t, rl::TextureFilter::TEXTURE_FILTER_BILINEAR as i32);
                    rl::SetTextureWrap(t, rl::TextureWrap::TEXTURE_WRAP_CLAMP as i32);
                }
                t
            }
        };
        Self {
            tex,
            stats: FrameStats::default(),
        }
    }

    pub fn unload(&mut self) {
        if self.tex.id != 0 {
            unsafe { rl::UnloadTexture(self.tex) };
            self.tex.id = 0;
        }
    }

    /// Emits a single textured quad from the ShapeAtlas into the active `RL_QUADS` batch.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn quad(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        u0: f32,
        v0: f32,
        u1: f32,
        v1: f32,
        color: Rgba,
    ) {
        if color.a == 0 || x1 <= x0 || y1 <= y0 || self.tex.id == 0 {
            return;
        }
        self.stats.shape_quads += 1;
        unsafe {
            rl::rlSetTexture(self.tex.id);
            rl::rlBegin(rl::RL_QUADS as i32);
            rl::rlColor4ub(color.r, color.g, color.b, color.a);
            rl::rlNormal3f(0.0, 0.0, 1.0);
            // Counter-clockwise quad (matches raylib's DrawTexturePro winding).
            rl::rlTexCoord2f(u0, v0);
            rl::rlVertex2f(x0, y0);
            rl::rlTexCoord2f(u0, v1);
            rl::rlVertex2f(x0, y1);
            rl::rlTexCoord2f(u1, v1);
            rl::rlVertex2f(x1, y1);
            rl::rlTexCoord2f(u1, v0);
            rl::rlVertex2f(x1, y0);
            rl::rlEnd();
        }
    }

    #[inline]
    fn u(px: f32) -> f32 {
        px / ATLAS_W as f32
    }

    #[inline]
    fn v(px: f32) -> f32 {
        px / ATLAS_H as f32
    }

    /// Solid axis-aligned rectangle (1 quad = 4 vertices).
    pub fn rect(&mut self, r: rl::Rectangle, color: Rgba) {
        let wu = Self::u(32.0);
        let wv = Self::v(32.0);
        self.quad(
            r.x,
            r.y,
            r.x + r.width,
            r.y + r.height,
            wu,
            wv,
            wu,
            wv,
            color,
        );
    }

    /// Hollow 4-strip scrim covering the viewport EXCEPT the opaque interior of `hole`,
    /// inset vertically by `corner_radius` so rounded modal corners are seamlessly framed
    /// with zero pale corner notches and zero interior alpha overdraw (`kb/gizlet/raylib-perf.html` §04.1).
    pub fn scrim_around(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        hole: rl::Rectangle,
        corner_radius: f32,
        color: Rgba,
    ) {
        let r = corner_radius.clamp(0.0, hole.height * 0.45);
        let hx0 = (hole.x + 2.0).clamp(0.0, screen_w);
        let hx1 = (hole.x + hole.width - 2.0).clamp(hx0, screen_w);
        let hy0 = (hole.y + r).clamp(0.0, screen_h);
        let hy1 = (hole.y + hole.height - r).clamp(hy0, screen_h);
        // Top strip (covers top two rounded corner outsides)
        self.rect(
            rl::Rectangle {
                x: 0.0,
                y: 0.0,
                width: screen_w,
                height: hy0,
            },
            color,
        );
        // Bottom strip (covers bottom two rounded corner outsides)
        self.rect(
            rl::Rectangle {
                x: 0.0,
                y: hy1,
                width: screen_w,
                height: (screen_h - hy1).max(0.0),
            },
            color,
        );
        // Left strip
        self.rect(
            rl::Rectangle {
                x: 0.0,
                y: hy0,
                width: hx0,
                height: (hy1 - hy0).max(0.0),
            },
            color,
        );
        // Right strip
        self.rect(
            rl::Rectangle {
                x: hx1,
                y: hy0,
                width: (screen_w - hx1).max(0.0),
                height: (hy1 - hy0).max(0.0),
            },
            color,
        );
    }

    /// Crisp anti-aliased rounded rectangle (4v square, 12v pill, or 36v 9-slice rounded).
    pub fn rounded_rect(&mut self, rect: rl::Rectangle, radius_px: f32, color: Rgba) {
        if color.a == 0 || rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let r = radius_px.min(rect.width * 0.5).min(rect.height * 0.5);
        if r <= 1.25 {
            self.rect(rect, color);
            return;
        }

        // Tile (0, 0): disc center (32, 32), radius 28.5, outer AA fade reaches 29.0 (pixel 3..61).
        let u_l = Self::u(3.0);
        let u_c = Self::u(32.0);
        let u_r = Self::u(61.0);
        let v_t = Self::v(3.0);
        let v_c = Self::v(32.0);
        let v_b = Self::v(61.0);

        let x0 = rect.x;
        let y0 = rect.y;
        let x1 = rect.x + rect.width;
        let y1 = rect.y + rect.height;

        // Horizontal pill fast path (h <= 2*r + 0.5): 3 quads = 12 vertices!
        if rect.height <= r * 2.0 + 0.5 && rect.width >= rect.height - 0.5 {
            let cap = rect.height * 0.5;
            if rect.width <= rect.height + 0.5 {
                // Full circle! 1 quad = 4 vertices.
                self.quad(x0, y0, x1, y1, u_l, v_t, u_r, v_b, color);
            } else {
                self.quad(x0, y0, x0 + cap, y1, u_l, v_t, u_c, v_b, color);
                self.quad(x0 + cap, y0, x1 - cap, y1, u_c, v_t, u_c, v_b, color);
                self.quad(x1 - cap, y0, x1, y1, u_c, v_t, u_r, v_b, color);
            }
            return;
        }

        // Full 9-slice rounded rect (36 vertices, uniform subpixel AA on all edges & corners).
        let ix0 = x0 + r;
        let ix1 = x1 - r;
        let iy0 = y0 + r;
        let iy1 = y1 - r;

        // 4 corners
        self.quad(x0, y0, ix0, iy0, u_l, v_t, u_c, v_c, color);
        self.quad(ix1, y0, x1, iy0, u_c, v_t, u_r, v_c, color);
        self.quad(x0, iy1, ix0, y1, u_l, v_c, u_c, v_b, color);
        self.quad(ix1, iy1, x1, y1, u_c, v_c, u_r, v_b, color);

        // Top & bottom strips (sample vertical disc midline u_c so edge AA matches corners)
        if ix1 > ix0 {
            self.quad(ix0, y0, ix1, iy0, u_c, v_t, u_c, v_c, color);
            self.quad(ix0, iy1, ix1, y1, u_c, v_c, u_c, v_b, color);
        }
        // Left & right strips (sample horizontal disc midline v_c)
        if iy1 > iy0 {
            self.quad(x0, iy0, ix0, iy1, u_l, v_c, u_c, v_c, color);
            self.quad(ix1, iy0, x1, iy1, u_c, v_c, u_r, v_c, color);
        }
        // Solid center
        if ix1 > ix0 && iy1 > iy0 {
            self.quad(ix0, iy0, ix1, iy1, u_c, v_c, u_c, v_c, color);
        }
    }

    /// Hollow 8-quad rounded outline using Tile (2, 0) ring SDF (32 vertices, pure `RL_QUADS`).
    pub fn rounded_outline(
        &mut self,
        rect: rl::Rectangle,
        radius_px: f32,
        thick_px: f32,
        color: Rgba,
    ) {
        if color.a == 0 || rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let t = thick_px.max(1.0);
        let r = radius_px.min(rect.width * 0.5).min(rect.height * 0.5);
        if r <= 1.25 {
            // Crisp 4-quad rectangular border (16 vertices).
            let x0 = rect.x;
            let y0 = rect.y;
            let x1 = rect.x + rect.width;
            let y1 = rect.y + rect.height;
            let wu = Self::u(32.0);
            let wv = Self::v(32.0);
            self.quad(x0, y0, x1, (y0 + t).min(y1), wu, wv, wu, wv, color);
            self.quad(x0, (y1 - t).max(y0), x1, y1, wu, wv, wu, wv, color);
            self.quad(
                x0,
                y0 + t,
                (x0 + t).min(x1),
                (y1 - t).max(y0 + t),
                wu,
                wv,
                wu,
                wv,
                color,
            );
            self.quad(
                (x1 - t).max(x0),
                y0 + t,
                x1,
                (y1 - t).max(y0 + t),
                wu,
                wv,
                wu,
                wv,
                color,
            );
            return;
        }

        // Tile (2, 0) center (160, 32): ring from inner 23.0 to outer 28.5 (5.5px band in 29px tile).
        // Scale corner quad so the ring matches corner radius `r`.
        let u_l = Self::u(128.0 + 3.0);
        let u_c = Self::u(128.0 + 32.0);
        let u_r = Self::u(128.0 + 61.0);
        let v_t = Self::v(3.0);
        let v_c = Self::v(32.0);
        let v_b = Self::v(61.0);

        let x0 = rect.x;
        let y0 = rect.y;
        let x1 = rect.x + rect.width;
        let y1 = rect.y + rect.height;
        let ix0 = x0 + r;
        let ix1 = x1 - r;
        let iy0 = y0 + r;
        let iy1 = y1 - r;

        // 4 ring corners
        self.quad(x0, y0, ix0, iy0, u_l, v_t, u_c, v_c, color);
        self.quad(ix1, y0, x1, iy0, u_c, v_t, u_r, v_c, color);
        self.quad(x0, iy1, ix0, y1, u_l, v_c, u_c, v_b, color);
        self.quad(ix1, iy1, x1, y1, u_c, v_c, u_r, v_b, color);

        // 4 straight edge strips sampled from the ring's midlines (exact matching thickness!)
        if ix1 > ix0 {
            self.quad(ix0, y0, ix1, iy0, u_c, v_t, u_c, v_c, color);
            self.quad(ix0, iy1, ix1, y1, u_c, v_c, u_c, v_b, color);
        }
        if iy1 > iy0 {
            self.quad(x0, iy0, ix0, iy1, u_l, v_c, u_c, v_c, color);
            self.quad(ix1, iy0, x1, iy1, u_c, v_c, u_r, v_c, color);
        }
    }

    /// Unified ZyperOS panel helper (solid + optional exact-thickness border, pure `RL_QUADS`).
    pub fn panel(
        &mut self,
        rect: rl::Rectangle,
        corners: Corners,
        radius_px: f32,
        fill: Rgba,
        border: Option<(Rgba, f32)>,
    ) {
        let r = match corners {
            Corners::Square => 0.0,
            Corners::Rounded => radius_px.min(rect.width * 0.5).min(rect.height * 0.5),
        };
        match (fill.a, border) {
            (0, Some((bc, thick))) => {
                self.rounded_outline(rect, r, thick, bc);
            }
            (255, Some((bc, thick))) => {
                // Opaque fill + exact pixel-width border: outer rounded rect in border color,
                // then inner rounded rect inset by `thick` in fill color. Zero corner distortion!
                let t = thick.max(1.0);
                self.rounded_rect(rect, r, bc);
                let inner = rl::Rectangle {
                    x: rect.x + t,
                    y: rect.y + t,
                    width: (rect.width - t * 2.0).max(0.0),
                    height: (rect.height - t * 2.0).max(0.0),
                };
                self.rounded_rect(inner, (r - t).max(0.0), fill);
            }
            (_, Some((bc, thick))) => {
                self.rounded_rect(rect, r, fill);
                self.rounded_outline(rect, r, thick, bc);
            }
            (_, None) => {
                self.rounded_rect(rect, r, fill);
            }
        }
    }

    /// Fully-rounded pill badge (12v solid, 24v bordered).
    pub fn pill(&mut self, rect: rl::Rectangle, fill: Rgba, border: Option<(Rgba, f32)>) {
        let r = rect.width.min(rect.height) * 0.5;
        self.panel(rect, Corners::Rounded, r, fill, border);
    }

    /// Hollow 8-quad Gaussian drop shadow (32 vertices, zero overdraw under opaque card body).
    pub fn soft_shadow(
        &mut self,
        rect: rl::Rectangle,
        corners: Corners,
        radius_px: f32,
        lift: f32,
        dark: bool,
    ) {
        let spread = lift.max(4.0) * 1.15;
        let offset_y = lift * 0.55;
        let corner = match corners {
            Corners::Square => spread,
            Corners::Rounded => (radius_px + spread).min(rect.width * 0.5 + spread),
        };
        let x0 = rect.x - spread;
        let y0 = rect.y - spread * 0.45 + offset_y;
        let x1 = rect.x + rect.width + spread;
        let y1 = rect.y + rect.height + spread + offset_y;

        let ix0 = (x0 + corner).min((x0 + x1) * 0.5);
        let ix1 = (x1 - corner).max((x0 + x1) * 0.5);
        let iy0 = (y0 + corner).min((y0 + y1) * 0.5);
        let iy1 = (y1 - corner).max((y0 + y1) * 0.5);

        // Tile (1, 0) [64..128, 0..64]: Gaussian falloff centered at (96, 32).
        let u_l = Self::u(64.0 + 2.0);
        let u_c = Self::u(64.0 + 32.0);
        let u_r = Self::u(64.0 + 62.0);
        let v_t = Self::v(2.0);
        let v_c = Self::v(32.0);
        let v_b = Self::v(62.0);

        let col = Rgba::rgba(10, 12, 10, if dark { 118 } else { 52 });

        // Outer 8 shadow quads only (hollow interior skips center fill).
        self.quad(x0, y0, ix0, iy0, u_l, v_t, u_c, v_c, col);
        self.quad(ix1, y0, x1, iy0, u_c, v_t, u_r, v_c, col);
        self.quad(x0, iy1, ix0, y1, u_l, v_c, u_c, v_b, col);
        self.quad(ix1, iy1, x1, y1, u_c, v_c, u_r, v_b, col);
        if ix1 > ix0 {
            self.quad(ix0, y0, ix1, iy0, u_c, v_t, u_c, v_c, col);
            self.quad(ix0, iy1, ix1, y1, u_c, v_c, u_c, v_b, col);
        }
        if iy1 > iy0 {
            self.quad(x0, iy0, ix0, iy1, u_l, v_c, u_c, v_c, col);
            self.quad(ix1, iy0, x1, iy1, u_c, v_c, u_r, v_c, col);
        }
    }

    /// Anti-aliased solid circle (1 quad = 4 vertices, vs 144v `DrawCircleV`).
    pub fn circle(&mut self, cx: f32, cy: f32, radius: f32, color: Rgba) {
        if radius <= 0.5 {
            return;
        }
        let half = radius * (29.0 / 28.5);
        self.quad(
            cx - half,
            cy - half,
            cx + half,
            cy + half,
            Self::u(3.0),
            Self::v(3.0),
            Self::u(61.0),
            Self::v(61.0),
            color,
        );
    }

    /// Soft radial floor shadow ellipse (1 quad = 4 vertices, vs 144v `DrawEllipse`).
    pub fn oval_shadow(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, color: Rgba) {
        self.quad(
            cx - rx,
            cy - ry,
            cx + rx,
            cy + ry,
            Self::u(192.0 + 2.0),
            Self::v(64.0 + 2.0),
            Self::u(256.0 - 2.0),
            Self::v(128.0 - 2.0),
            color,
        );
    }

    /// Soft feathered specular sheen band (1 quad = 4 vertices, zero scissor).
    pub fn sheen(&mut self, rect: rl::Rectangle, color: Rgba) {
        self.quad(
            rect.x,
            rect.y,
            rect.x + rect.width,
            rect.y + rect.height,
            Self::u(192.0 + 2.0),
            Self::v(2.0),
            Self::u(256.0 - 2.0),
            Self::v(62.0),
            color,
        );
    }

    /// Smooth SDF Heart icon (1 quad = 4 vertices, vs 291v).
    pub fn heart(&mut self, cx: f32, cy: f32, size: f32, color: Rgba) {
        let half = size * 0.58;
        self.quad(
            cx - half,
            cy - half,
            cx + half,
            cy + half,
            Self::u(2.0),
            Self::v(64.0 + 2.0),
            Self::u(62.0),
            Self::v(128.0 - 2.0),
            color,
        );
    }

    /// Crisp anti-aliased Play triangle (1 quad = 4 vertices).
    pub fn play_tri(&mut self, cx: f32, cy: f32, size: f32, color: Rgba) {
        let half = size * 0.62;
        self.quad(
            cx - half,
            cy - half,
            cx + half,
            cy + half,
            Self::u(64.0 + 2.0),
            Self::v(64.0 + 2.0),
            Self::u(128.0 - 2.0),
            Self::v(128.0 - 2.0),
            color,
        );
    }

    /// Crisp anti-aliased Update Up-Arrow (1 quad = 4 vertices).
    pub fn up_arrow(&mut self, cx: f32, cy: f32, size: f32, color: Rgba) {
        let half = size * 0.62;
        self.quad(
            cx - half,
            cy - half,
            cx + half,
            cy + half,
            Self::u(128.0 + 2.0),
            Self::v(64.0 + 2.0),
            Self::u(192.0 - 2.0),
            Self::v(128.0 - 2.0),
            color,
        );
    }

    /// Crisp anti-aliased Speaker icon (with sound waves or mute X; 1 quad = 4 vertices).
    pub fn speaker(&mut self, cx: f32, cy: f32, size: f32, muted: bool, color: Rgba) {
        let half = size * 0.56;
        let u0 = if muted { 64.0 + 2.0 } else { 2.0 };
        let u1 = if muted { 128.0 - 2.0 } else { 62.0 };
        self.quad(
            cx - half,
            cy - half,
            cx + half,
            cy + half,
            Self::u(u0),
            Self::v(128.0 + 2.0),
            Self::u(u1),
            Self::v(192.0 - 2.0),
            color,
        );
    }
}

impl Default for ShapeAtlas {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ShapeAtlas {
    fn drop(&mut self) {
        self.unload();
    }
}

/// CPU-generates the 256×192 RGBA8 ShapeAtlas (pure white RGB, alpha encodes AA coverage).
fn build_atlas_rgba() -> Vec<u8> {
    let mut data = vec![0u8; (ATLAS_W * ATLAS_H * 4) as usize];

    let mut set = |x: i32, y: i32, alpha: f32| {
        let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        let idx = ((y * ATLAS_W + x) * 4) as usize;
        data[idx] = 255;
        data[idx + 1] = 255;
        data[idx + 2] = 255;
        data[idx + 3] = a;
    };

    for ty in 0..3 {
        for tx in 0..4 {
            let ox = tx * TILE;
            let oy = ty * TILE;
            for py in 0..TILE {
                for px in 0..TILE {
                    // Keep a 2px transparent gutter around every tile to stop bilinear bleed.
                    if !(2..TILE - 2).contains(&px) || !(2..TILE - 2).contains(&py) {
                        continue;
                    }
                    let lx = (px as f32 + 0.5) - 32.0;
                    let ly = (py as f32 + 0.5) - 32.0;
                    let dist = (lx * lx + ly * ly).sqrt();

                    let alpha = match (tx, ty) {
                        // (0, 0): Anti-aliased solid disc (r = 28.5)
                        (0, 0) => (28.5 + 0.5 - dist).clamp(0.0, 1.0),
                        // (1, 0): Soft Gaussian drop shadow
                        (1, 0) => {
                            let t = dist / 29.0;
                            if t >= 1.0 {
                                0.0
                            } else {
                                let g = (-3.8 * t * t).exp();
                                let edge = (1.0 - t).clamp(0.0, 1.0);
                                (g * edge.sqrt()).clamp(0.0, 1.0)
                            }
                        }
                        // (2, 0): Crisp AA rounded outline ring (outer 28.5, inner 23.0)
                        (2, 0) => {
                            let outer = (28.5 + 0.5 - dist).clamp(0.0, 1.0);
                            let inner = (dist - (23.0 - 0.5)).clamp(0.0, 1.0);
                            outer.min(inner)
                        }
                        // (3, 0): Soft feathered horizontal sheen band
                        (3, 0) => {
                            let ux = (px as f32 - 2.0) / 60.0;
                            let uy = (py as f32 - 2.0) / 60.0;
                            let hx = (ux * std::f32::consts::PI).sin().powi(2);
                            let vy = (uy * std::f32::consts::PI).sin().sqrt();
                            (hx * vy).clamp(0.0, 1.0)
                        }
                        // (0, 1): Smooth SDF Heart icon
                        (0, 1) => {
                            // Normalized coordinates in [-1.35, 1.35], y pointing up.
                            let x = (lx / 21.0).abs();
                            let y = -ly / 21.0 + 0.48;
                            let d = heart_sdf(x, y) * 21.0;
                            (0.6 - d).clamp(0.0, 1.0)
                        }
                        // (1, 1): Crisp AA Play triangle pointing right
                        (1, 1) => {
                            let d =
                                triangle_sdf(lx, ly, (-14.0, -18.0), (-14.0, 18.0), (19.0, 0.0));
                            (1.2 - d).clamp(0.0, 1.0)
                        }
                        // (2, 1): Crisp AA Update Up-Arrow
                        (2, 1) => {
                            let head =
                                triangle_sdf(lx, ly, (0.0, -21.0), (-17.0, 0.0), (17.0, 0.0));
                            let stem = box_sdf(lx, ly - 10.0, 6.2, 11.5);
                            let d = head.min(stem);
                            (1.0 - d).clamp(0.0, 1.0)
                        }
                        // (3, 1): Soft radial floor shadow oval
                        (3, 1) => {
                            let t = (dist / 29.0).clamp(0.0, 1.0);
                            let inv = 1.0 - t * t;
                            inv * inv
                        }
                        // (0, 2): Crisp SDF Speaker On (cabinet + cone + 2 acoustic wave arcs)
                        (0, 2) => {
                            let body = speaker_body_sdf(lx, ly);
                            let w1 = arc_sdf(lx + 1.0, ly, 12.5, 0.72, 2.3);
                            let w2 = arc_sdf(lx + 1.0, ly, 20.5, 0.76, 2.3);
                            let d = body.min(w1).min(w2);
                            (1.0 - d).clamp(0.0, 1.0)
                        }
                        // (1, 2): Crisp SDF Speaker Muted (cabinet + cone + X slash)
                        (1, 2) => {
                            let body = speaker_body_sdf(lx, ly);
                            let x1 = segment_sdf(lx, ly, (8.5, -8.5), (21.5, 8.5), 2.5);
                            let x2 = segment_sdf(lx, ly, (8.5, 8.5), (21.5, -8.5), 2.5);
                            let d = body.min(x1).min(x2);
                            (1.0 - d).clamp(0.0, 1.0)
                        }
                        _ => 0.0,
                    };
                    set(ox + px, oy + py, alpha);
                }
            }
        }
    }

    data
}

/// Analytical 2D Heart SDF (Inigo Quilez), symmetric for `x >= 0`, tip at `(0, 0)`.
fn heart_sdf(x: f32, y: f32) -> f32 {
    if y + x > 1.0 {
        let dx = x - 0.25;
        let dy = y - 0.75;
        (dx * dx + dy * dy).sqrt() - std::f32::consts::FRAC_1_SQRT_2 * 0.5
    } else {
        let dx1 = x;
        let dy1 = y - 1.0;
        let d1 = dx1 * dx1 + dy1 * dy1;
        let m = 0.5 * (x + y).max(0.0);
        let dx2 = x - m;
        let dy2 = y - m;
        let d2 = dx2 * dx2 + dy2 * dy2;
        d1.min(d2).sqrt() * (x - y).signum()
    }
}

fn box_sdf(px: f32, py: f32, bx: f32, by: f32) -> f32 {
    let dx = px.abs() - bx;
    let dy = py.abs() - by;
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    let inside = dx.max(dy).min(0.0);
    outside + inside
}

fn speaker_body_sdf(lx: f32, ly: f32) -> f32 {
    let cab = box_sdf(lx + 16.0, ly, 5.5, 7.8) - 1.5;
    let t1 = triangle_sdf(lx, ly, (-12.5, -8.0), (-12.5, 8.0), (1.0, -17.5));
    let t2 = triangle_sdf(lx, ly, (-12.5, 8.0), (1.0, 17.5), (1.0, -17.5));
    cab.min(t1.min(t2) - 0.8)
}

fn arc_sdf(px: f32, py: f32, r: f32, half_a: f32, half_thick: f32) -> f32 {
    let a = py.abs().atan2(px);
    let d = if a <= half_a {
        ((px * px + py * py).sqrt() - r).abs()
    } else {
        let ex = r * half_a.cos();
        let ey = r * half_a.sin();
        ((px - ex).powi(2) + (py.abs() - ey).powi(2)).sqrt()
    };
    d - half_thick
}

fn segment_sdf(px: f32, py: f32, a: (f32, f32), b: (f32, f32), half_thick: f32) -> f32 {
    let ex = b.0 - a.0;
    let ey = b.1 - a.1;
    let wx = px - a.0;
    let wy = py - a.1;
    let t = ((wx * ex + wy * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
    let dx = wx - ex * t;
    let dy = wy - ey * t;
    (dx * dx + dy * dy).sqrt() - half_thick
}

fn triangle_sdf(px: f32, py: f32, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32)) -> f32 {
    let edges = [(p0, p1), (p1, p2), (p2, p0)];
    let mut min_d2 = f32::MAX;
    let area_sign = ((p1.0 - p0.0) * (p2.1 - p0.1) - (p1.1 - p0.1) * (p2.0 - p0.0)).signum();
    let mut all_in = true;
    for (a, b) in edges {
        let ex = b.0 - a.0;
        let ey = b.1 - a.1;
        let wx = px - a.0;
        let wy = py - a.1;
        let t = ((wx * ex + wy * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
        let dx = wx - ex * t;
        let dy = wy - ey * t;
        min_d2 = min_d2.min(dx * dx + dy * dy);
        let cross = ex * wy - ey * wx;
        if cross * area_sign < 0.0 {
            all_in = false;
        }
    }
    let s_sign = if all_in { -1.0 } else { 1.0 };
    min_d2.sqrt() * s_sign
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atlas_has_opaque_white_center_and_clean_tile_gutters() {
        let rgba = build_atlas_rgba();
        assert_eq!(rgba.len(), (ATLAS_W * ATLAS_H * 4) as usize);

        let alpha_at = |x: i32, y: i32| rgba[((y * ATLAS_W + x) * 4 + 3) as usize];

        // Tile (0,0) center is 100% opaque white (reused for solid rects)
        assert_eq!(alpha_at(32, 32), 255);
        // Every tile gutter (x=0,1,62,63) is transparent so bilinear never bleeds
        for ty in 0..3 {
            for tx in 0..4 {
                let ox = tx * TILE;
                let oy = ty * TILE;
                assert_eq!(alpha_at(ox, oy + 32), 0);
                assert_eq!(alpha_at(ox + 63, oy + 32), 0);
                assert_eq!(alpha_at(ox + 32, oy), 0);
                assert_eq!(alpha_at(ox + 32, oy + 63), 0);
            }
        }
        // Ring tile (2,0) is hollow at its center and solid on its ring band
        assert_eq!(alpha_at(128 + 32, 32), 0);
        assert!(alpha_at(128 + 32 + 26, 32) > 200);
        // Heart, play triangle, up arrow, oval shadow, and speaker icons all have solid bodies
        assert!(alpha_at(32, 64 + 32) > 200);
        assert!(alpha_at(64 + 32, 64 + 32) > 200);
        assert!(alpha_at(128 + 32, 64 + 32) > 200);
        assert!(alpha_at(192 + 32, 64 + 32) > 200);
        assert!(alpha_at(24, 128 + 32) > 200);
        assert!(alpha_at(64 + 24, 128 + 32) > 200);
    }
}
