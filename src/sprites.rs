//! Animated 256×256 ZyperOS system sprite engine + cached app cover texture bank.
//!
//! Each ZyperOS atlas PNG holds the full 256×256 base pose at `(0, 0)`, followed
//! below `y = 256` by cropped `(rw × rh)` patches for each moving frame tile.
//! Only the currently focused shelf keeps an animated texture composited via
//! `rl::UpdateTextureRec`; all neighboring shelves draw their lightweight 128×128 still.
//!
//! SPDX-License-Identifier: GPL-3.0-only

use crate::design::Rgba;
use raylib_sys as rl;
use serde::Deserialize;
use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::CString;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Deserialize)]
pub struct AtlasMeta {
    pub key: String,
    pub cell: u32,
    pub cols: u32,
    pub rows: u32,
    pub rx: u32,
    pub ry: u32,
    pub rw: u32,
    pub rh: u32,
    pub duration_ms: u32,
    pub frames: Vec<[u32; 2]>, // [tile, ms]
}

struct ActiveAnim {
    key: String,
    meta: AtlasMeta,
    atlas_img: rl::Image,
    texture: rl::Texture2D,
    patch_buf: Vec<u8>,
    elapsed_ms: f32,
    last_tile: Option<u32>,
}

impl ActiveAnim {
    fn load(icons_dir: &Path, meta: AtlasMeta) -> Option<Self> {
        let path = icons_dir.join(format!("{}.png", meta.key));
        let cpath = CString::new(path.to_string_lossy().as_bytes()).ok()?;
        let mut atlas_img = unsafe { rl::LoadImage(cpath.as_ptr()) };
        if atlas_img.data.is_null()
            || atlas_img.width < meta.cell as i32
            || atlas_img.height < meta.cell as i32
        {
            if !atlas_img.data.is_null() {
                unsafe { rl::UnloadImage(atlas_img) };
            }
            return None;
        }
        unsafe {
            rl::ImageFormat(
                &mut atlas_img,
                rl::PixelFormat::PIXELFORMAT_UNCOMPRESSED_R8G8B8A8 as i32,
            );
        }
        let cell_img = unsafe {
            rl::ImageFromImage(
                atlas_img,
                rl::Rectangle {
                    x: 0.0,
                    y: 0.0,
                    width: meta.cell as f32,
                    height: meta.cell as f32,
                },
            )
        };
        let texture = unsafe { rl::LoadTextureFromImage(cell_img) };
        unsafe { rl::UnloadImage(cell_img) };
        if texture.id == 0 {
            unsafe { rl::UnloadImage(atlas_img) };
            return None;
        }
        unsafe {
            rl::SetTextureFilter(texture, rl::TextureFilter::TEXTURE_FILTER_POINT as i32);
        }
        let patch_bytes = (meta.rw * meta.rh * 4) as usize;
        Some(Self {
            key: meta.key.clone(),
            meta,
            atlas_img,
            texture,
            patch_buf: vec![0u8; patch_bytes],
            elapsed_ms: 0.0,
            last_tile: None,
        })
    }

    fn advance(&mut self, dt_secs: f32) {
        if self.meta.rw == 0
            || self.meta.rh == 0
            || self.meta.frames.len() <= 1
            || self.meta.duration_ms == 0
        {
            return;
        }
        self.elapsed_ms = (self.elapsed_ms + dt_secs * 1000.0) % (self.meta.duration_ms as f32);
        let mut acc = 0.0f32;
        let mut tile = self.meta.frames[0][0];
        for &[t, ms] in &self.meta.frames {
            acc += ms as f32;
            if self.elapsed_ms < acc {
                tile = t;
                break;
            }
        }
        if self.last_tile == Some(tile) {
            return;
        }
        self.apply_tile(tile);
        self.last_tile = Some(tile);
    }

    fn apply_tile(&mut self, tile: u32) {
        if self.meta.cols == 0 || self.meta.rw == 0 || self.meta.rh == 0 {
            return;
        }
        let tx = (tile % self.meta.cols) * self.meta.rw;
        let ty = self.meta.cell + (tile / self.meta.cols) * self.meta.rh;
        let aw = self.atlas_img.width as u32;
        let ah = self.atlas_img.height as u32;
        if tx + self.meta.rw > aw || ty + self.meta.rh > ah {
            return;
        }
        let src_ptr = self.atlas_img.data as *const u8;
        let row_bytes = (self.meta.rw * 4) as usize;
        for row in 0..self.meta.rh {
            let src_off = (((ty + row) * aw + tx) * 4) as usize;
            let dst_off = (row * self.meta.rw * 4) as usize;
            unsafe {
                std::ptr::copy_nonoverlapping(
                    src_ptr.add(src_off),
                    self.patch_buf.as_mut_ptr().add(dst_off),
                    row_bytes,
                );
            }
        }
        let rec = rl::Rectangle {
            x: self.meta.rx as f32,
            y: self.meta.ry as f32,
            width: self.meta.rw as f32,
            height: self.meta.rh as f32,
        };
        unsafe {
            rl::UpdateTextureRec(
                self.texture,
                rec,
                self.patch_buf.as_ptr() as *const std::ffi::c_void,
            );
        }
    }

    fn unload(self) {
        unsafe {
            rl::UnloadTexture(self.texture);
            rl::UnloadImage(self.atlas_img);
        }
    }
}

pub struct SpriteBank {
    icons_dir: PathBuf,
    catalogue: HashMap<String, AtlasMeta>,
    stills: HashMap<String, rl::Texture2D>,
    active: Option<ActiveAnim>,
    app_icons: HashMap<String, Option<rl::Texture2D>>,
    frame_quads: Cell<u32>,
}

impl SpriteBank {
    pub fn new(assets_root: &Path) -> Self {
        let icons_dir = assets_root.join("system-icons");
        let catalogue = std::fs::read_to_string(icons_dir.join("atlas.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<HashMap<String, AtlasMeta>>(&s).ok())
            .unwrap_or_default();
        Self {
            icons_dir,
            catalogue,
            stills: HashMap::new(),
            active: None,
            app_icons: HashMap::new(),
            frame_quads: Cell::new(0),
        }
    }

    pub fn reset_frame_stats(&self) {
        self.frame_quads.set(0);
    }

    pub fn frame_sprite_quads(&self) -> u32 {
        self.frame_quads.get()
    }

    pub fn record_quad(&self) {
        self.frame_quads
            .set(self.frame_quads.get().saturating_add(1));
    }

    /// Ensures the focused shelf's animated sprite is loaded and advances its timeline.
    pub fn tick_focused(&mut self, sprite_key: &str, dt_secs: f32) {
        let need_load = self.active.as_ref().is_none_or(|a| a.key != sprite_key);
        if need_load {
            if let Some(old) = self.active.take() {
                old.unload();
            }
            if let Some(meta) = self.catalogue.get(sprite_key).cloned()
                && let Some(mut anim) = ActiveAnim::load(&self.icons_dir, meta)
            {
                anim.advance(0.0);
                self.active = Some(anim);
            }
        }
        if let Some(anim) = &mut self.active {
            anim.advance(dt_secs);
        }
    }

    pub fn draw_animated(&mut self, sprite_key: &str, dest: rl::Rectangle, tint: Rgba) {
        if let Some(anim) = &self.active
            && anim.key == sprite_key
        {
            let src = rl::Rectangle {
                x: 0.0,
                y: 0.0,
                width: anim.texture.width as f32,
                height: anim.texture.height as f32,
            };
            self.record_quad();
            unsafe {
                rl::DrawTexturePro(
                    anim.texture,
                    src,
                    dest,
                    rl::Vector2 { x: 0.0, y: 0.0 },
                    0.0,
                    tint.into(),
                );
            }
            return;
        }
        self.draw_still(sprite_key, dest, tint);
    }

    pub fn draw_still(&mut self, sprite_key: &str, dest: rl::Rectangle, tint: Rgba) {
        let tex = if let Some(&t) = self.stills.get(sprite_key) {
            Some(t)
        } else {
            let path = self.icons_dir.join(format!("{sprite_key}-still.png"));
            let loaded = CString::new(path.to_string_lossy().as_bytes())
                .ok()
                .map(|c| unsafe { rl::LoadTexture(c.as_ptr()) })
                .filter(|t| t.id != 0);
            if let Some(t) = loaded {
                unsafe {
                    rl::SetTextureFilter(t, rl::TextureFilter::TEXTURE_FILTER_BILINEAR as i32);
                }
                self.stills.insert(sprite_key.to_string(), t);
                Some(t)
            } else {
                None
            }
        };
        if let Some(t) = tex {
            let src = rl::Rectangle {
                x: 0.0,
                y: 0.0,
                width: t.width as f32,
                height: t.height as f32,
            };
            self.record_quad();
            unsafe {
                rl::DrawTexturePro(
                    t,
                    src,
                    dest,
                    rl::Vector2 { x: 0.0, y: 0.0 },
                    0.0,
                    tint.into(),
                );
            }
        }
    }

    pub fn app_icon(&mut self, icon_path: Option<&str>) -> Option<rl::Texture2D> {
        let path = icon_path?;
        if let Some(&cached) = self.app_icons.get(path) {
            return cached;
        }
        let tex = CString::new(path.as_bytes())
            .ok()
            .map(|c| unsafe { rl::LoadTexture(c.as_ptr()) })
            .filter(|t| t.id != 0);
        if let Some(t) = tex {
            unsafe {
                rl::SetTextureFilter(t, rl::TextureFilter::TEXTURE_FILTER_BILINEAR as i32);
            }
        }
        self.app_icons.insert(path.to_string(), tex);
        tex
    }

    pub fn unload(&mut self) {
        if let Some(anim) = self.active.take() {
            anim.unload();
        }
        for (_, tex) in self.stills.drain() {
            unsafe { rl::UnloadTexture(tex) };
        }
        for (_, tex) in self.app_icons.drain() {
            if let Some(t) = tex {
                unsafe { rl::UnloadTexture(t) };
            }
        }
    }
}

impl Drop for SpriteBank {
    fn drop(&mut self) {
        self.unload();
    }
}
