//! Pure-Rust QR code encoder + baked point-filtered GPU texture cache (1 quad = 4 vertices)
//! for upstream ZyperOS website attribution (`kb/gizlet/raylib-perf.html` §04.5).
//!
//! SPDX-License-Identifier: GPL-3.0-only

use crate::design::Rgba;
use qrcode::{Color as QrColor, EcLevel, QrCode};
use raylib_sys as rl;
use std::collections::HashMap;
use std::ffi::c_void;

#[derive(Clone, Debug)]
pub struct QrMatrix {
    pub width: usize,
    pub dark: Vec<bool>,
}

impl QrMatrix {
    pub fn encode(data: &str) -> Option<Self> {
        let code = QrCode::with_error_correction_level(data.as_bytes(), EcLevel::M).ok()?;
        let width = code.width();
        let mut dark = Vec::with_capacity(width * width);
        for y in 0..width {
            for x in 0..width {
                dark.push(code[(x, y)] == QrColor::Dark);
            }
        }
        Some(Self { width, dark })
    }

    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        self.dark.get(y * self.width + x).copied().unwrap_or(false)
    }

    /// Generates an RGBA8 bitmap with a 2-module quiet zone for sharp point-filtered upload.
    pub fn to_rgba_with_quiet_zone(&self, fg: Rgba, bg: Rgba) -> (i32, Vec<u8>) {
        let quiet = 2usize;
        let side = self.width + quiet * 2;
        let mut pixels = vec![0u8; side * side * 4];
        for y in 0..side {
            for x in 0..side {
                let dark = x >= quiet
                    && y >= quiet
                    && x < quiet + self.width
                    && y < quiet + self.width
                    && self.is_dark(x - quiet, y - quiet);
                let c = if dark { fg } else { bg };
                let idx = (y * side + x) * 4;
                pixels[idx] = c.r;
                pixels[idx + 1] = c.g;
                pixels[idx + 2] = c.b;
                pixels[idx + 3] = c.a;
            }
        }
        (side as i32, pixels)
    }
}

/// Caches baked QR textures on the GPU so drawing a QR code takes exactly 4 vertices (1 quad).
#[derive(Default)]
pub struct QrCache {
    textures: HashMap<String, rl::Texture2D>,
}

impl QrCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Draws the QR code for `url` into `dest` using a single point-filtered quad.
    /// Returns true if a quad was drawn.
    pub fn draw(&mut self, url: &str, dest: rl::Rectangle) -> bool {
        let tex = match self.textures.get(url).copied() {
            Some(t) => t,
            None => {
                let Some(matrix) = QrMatrix::encode(url) else {
                    return false;
                };
                // High-contrast ink on warm paper always scans cleanly in both light & dark themes.
                let (side, mut pixels) = matrix.to_rgba_with_quiet_zone(
                    Rgba::rgb(0x11, 0x13, 0x10),
                    Rgba::rgb(0xfa, 0xfa, 0xf6),
                );
                let image = rl::Image {
                    data: pixels.as_mut_ptr() as *mut c_void,
                    width: side,
                    height: side,
                    mipmaps: 1,
                    format: rl::PixelFormat::PIXELFORMAT_UNCOMPRESSED_R8G8B8A8 as i32,
                };
                let tex = unsafe {
                    let t = rl::LoadTextureFromImage(image);
                    if t.id != 0 {
                        rl::SetTextureFilter(t, rl::TextureFilter::TEXTURE_FILTER_POINT as i32);
                        rl::SetTextureWrap(t, rl::TextureWrap::TEXTURE_WRAP_CLAMP as i32);
                    }
                    t
                };
                drop(pixels);
                if tex.id == 0 {
                    return false;
                }
                self.textures.insert(url.to_string(), tex);
                tex
            }
        };

        let src = rl::Rectangle {
            x: 0.0,
            y: 0.0,
            width: tex.width as f32,
            height: tex.height as f32,
        };
        unsafe {
            rl::DrawTexturePro(
                tex,
                src,
                dest,
                rl::Vector2 { x: 0.0, y: 0.0 },
                0.0,
                Rgba::rgb(255, 255, 255).into(),
            );
        }
        true
    }

    pub fn unload(&mut self) {
        for (_, tex) in self.textures.drain() {
            if tex.id != 0 {
                unsafe { rl::UnloadTexture(tex) };
            }
        }
    }
}

impl Drop for QrCache {
    fn drop(&mut self) {
        self.unload();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_zyperos_website_with_quiet_zone() {
        let qr = QrMatrix::encode("https://zyperos.com").expect("qr");
        assert!(qr.width >= 21);
        assert_eq!(qr.dark.len(), qr.width * qr.width);
        assert!(qr.is_dark(0, 0));
        let (side, rgba) =
            qr.to_rgba_with_quiet_zone(Rgba::rgb(0x11, 0x13, 0x10), Rgba::rgb(0xff, 0xff, 0xff));
        assert_eq!(side as usize, qr.width + 4);
        assert_eq!(rgba.len(), (side as usize) * (side as usize) * 4);
        // Quiet zone corner is light background.
        assert_eq!(&rgba[0..4], &[0xff, 0xff, 0xff, 0xff]);
    }
}
