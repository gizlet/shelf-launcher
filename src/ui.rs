//! Complete ZyperOS-inspired UI renderer for Shelf Launcher (`v0.3.0`):
//! - Calibrated handheld `TypeRole` typography scale (crisp & effortless on 3.5" 640×480 R36S,
//!   720×720 R36S Plus, 1024×768 R36MAX2, and 1280×720 wide panels)
//! - Single-texture `ShapeAtlas` (`RL_QUADS`) + baked point-filtered QR textures (4v/QR)
//!   keeping every scene & modal well below the RK3326 / Mali-G31 3,500-vertex 60 FPS redline
//! - Zero per-card scissor flushes, zero corner bleed, hollow 4-strip modal scrims, opaque occlusion culling
//! - Complete feature suite: Spotlight/Gallery/Grid Home, Covers/Grid/List Shelves, A–Z Quick Search,
//!   Shelf Manager, 6-Tab Menu, Live Dual Theme Preview, Store Picks, External Files & .gzl Installer,
//!   Save Vault, Storage & Uninstall, Downloads Queue, Services, Permissions Inspector, Welcome + QR,
//!   Licenses, and Floating Volume/Brightness OSD HUD.
//!
//! SPDX-License-Identifier: GPL-3.0-only

use crate::audio::AudioEngine;
use crate::design::{
    Canvas, Corners, HighlightStyle, HomeGridRule, HomeLayout, Palette, Rgba, ShelfView, TypeRole,
    cyclic_delta, damp, ease_out_cubic, shelf_grid_cols,
};
use crate::fonts::{FontBank, Weight};
use crate::host::{ALL_PERMISSIONS, AppItem, HostClient, format_bytes};
use crate::i18n::{self, Lang, home_layout_name, item_count, pick, relative_time, shelf_view_name};
use crate::qr::QrCache;
use crate::shapes::{FrameStats, ShapeAtlas};
use crate::shelves::{Shelf, platform_label};
use crate::sprites::SpriteBank;
use crate::state::{
    AppState, MenuTab, MenuWidget, Modal, OsdHud, SEARCH_FILTERS, Screen, ThemeRowKind,
    format_clock, theme_row_label_value, unix_now,
};
use crate::store::StoreLoadState;
use raylib_sys as rl;

pub struct RenderContext<'a> {
    pub state: &'a mut AppState,
    pub host: &'a HostClient,
    pub audio: &'a AudioEngine,
    pub fonts: &'a mut FontBank,
    pub sprites: &'a mut SpriteBank,
    pub shapes: &'a mut ShapeAtlas,
    pub qr: &'a mut QrCache,
    pub dt: f32,
    pub capture_mode: bool,
}

pub fn render_frame(ctx: &mut RenderContext<'_>) -> FrameStats {
    let screen_w = unsafe { rl::GetScreenWidth() };
    let screen_h = unsafe { rl::GetScreenHeight() };
    let c = Canvas::fit_with_text(screen_w, screen_h, ctx.state.config.text_size);
    let pal = ctx.state.palette();
    let lang = ctx.state.lang();

    // Unified CJK line rendering (`DESIGN.md` §4) + resolution-matched 1:1 dual-tier atlas bake.
    ctx.fonts.set_cjk_primary(lang.is_zh());
    if ctx.state.glyphs_dirty {
        prelearn_glyphs(ctx.state, ctx.host, ctx.audio, ctx.fonts);
        ctx.state.glyphs_dirty = false;
    }
    ctx.fonts.sync_scale(c.scale);
    ctx.fonts.flush();

    // Advance animated sprite for focused shelf only (skipped while occluded by large modal).
    if matches!(ctx.state.modal, Modal::None | Modal::AppDetails { .. })
        && let Some(shelf) = ctx.state.current_shelf()
    {
        let key = shelf.sprite_key.clone();
        ctx.sprites.tick_focused(&key, ctx.dt);
    }

    ctx.shapes.stats.reset();
    ctx.fonts.reset_frame_stats();
    ctx.sprites.reset_frame_stats();

    unsafe {
        rl::BeginDrawing();
        rl::ClearBackground(pal.ground.into());
    }

    let full_modal = !matches!(ctx.state.modal, Modal::None | Modal::AppDetails { .. });

    draw_top_bar(
        &c,
        &pal,
        ctx.state,
        ctx.host,
        ctx.fonts,
        ctx.shapes,
        ctx.capture_mode,
    );

    // Opaque modal occlusion culling (`kb/gizlet/raylib-perf.html` §04.1):
    // skip drawing the occluded center screen & bottom footer behind full modals.
    if !full_modal {
        match ctx.state.screen {
            Screen::Home => draw_home(&c, &pal, ctx),
            Screen::Shelf => draw_shelf(&c, &pal, ctx),
        }

        // Home ⇄ Shelf / shelf-switch crossfade: one ground-colored quad (4 vertices) fading out
        // over ~150ms across the content band only, so top bar and footer stay rock-steady.
        if ctx.state.screen_t < 1.0 {
            let a = ((1.0 - ease_out_cubic(ctx.state.screen_t)) * 255.0).round() as u8;
            if a > 0 {
                ctx.shapes.rect(
                    c.rect(0.0, 60.0, c.w, c.h - 128.0),
                    pal.ground.with_alpha(a),
                );
            }
        }

        draw_footer(&c, &pal, ctx.state, ctx.host, ctx.fonts, ctx.shapes, lang);
    }

    // Modals over hollow 4-strip scrim_menu (zero alpha overdraw under opaque modal cards).
    match ctx.state.modal.clone() {
        Modal::None => {}
        Modal::SetupGuide { connect_error } => draw_setup_guide_modal(
            &c,
            &pal,
            connect_error.as_deref(),
            ctx.state,
            ctx.fonts,
            ctx.shapes,
        ),
        Modal::Welcome => draw_welcome_modal(
            &c,
            &pal,
            ctx.state,
            ctx.fonts,
            ctx.shapes,
            ctx.qr,
            ctx.sprites,
        ),
        Modal::Search { filter_idx, row } => {
            draw_search_modal(
                &c, &pal, filter_idx, row, ctx.state, ctx.dt, ctx.fonts, ctx.shapes,
            );
        }
        Modal::ShelfManager { row } => {
            draw_shelf_manager_modal(&c, &pal, row, ctx.state, ctx.dt, ctx.fonts, ctx.shapes);
        }
        Modal::AppDetails {
            app_id,
            row,
            confirm_uninstall,
        } => {
            draw_app_details_modal(&c, &pal, &app_id, row, confirm_uninstall, ctx);
        }
        Modal::Menu { tab, row } => {
            draw_menu_modal(
                &c, &pal, tab, row, ctx.state, ctx.dt, ctx.host, ctx.audio, ctx.fonts, ctx.shapes,
            );
        }
        Modal::ThemeEditor { row } => {
            draw_theme_editor_modal(&c, &pal, row, ctx.state, ctx.dt, ctx.fonts, ctx.shapes);
        }
        Modal::StorePicks { row } => {
            draw_store_picks_modal(&c, &pal, row, ctx.state, ctx.dt, ctx.fonts, ctx.shapes);
        }
        Modal::Files {
            vol_idx,
            path,
            row,
            confirm_rm,
        } => {
            draw_files_modal(
                &c, &pal, vol_idx, &path, row, confirm_rm, ctx.state, ctx.dt, ctx.host, ctx.fonts,
                ctx.shapes,
            );
        }
        Modal::Saves { row, confirm_clear } => {
            draw_saves_modal(
                &c,
                &pal,
                row,
                confirm_clear,
                ctx.state,
                ctx.dt,
                ctx.fonts,
                ctx.shapes,
            );
        }
        Modal::Storage {
            row,
            confirm_uninstall,
        } => {
            draw_storage_modal(
                &c,
                &pal,
                row,
                confirm_uninstall,
                ctx.state,
                ctx.dt,
                ctx.fonts,
                ctx.shapes,
            );
        }
        Modal::Downloads { row } => {
            draw_downloads_modal(&c, &pal, row, ctx.state, ctx.fonts, ctx.shapes);
        }
        Modal::Services { row } => {
            draw_services_modal(&c, &pal, row, ctx.state, ctx.dt, ctx.fonts, ctx.shapes);
        }
        Modal::Permissions { row } => {
            draw_permissions_modal(
                &c, &pal, row, ctx.state, ctx.dt, ctx.host, ctx.fonts, ctx.shapes,
            );
        }
        Modal::Licenses { page } => {
            draw_licenses_modal(&c, &pal, page, ctx.state, ctx.fonts, ctx.shapes);
        }
    }

    // Floating Volume / Brightness OSD HUD (`DESIGN.md` §11.6)
    if let Some(osd) = &ctx.state.osd {
        draw_osd_hud(
            &c,
            &pal,
            osd,
            ctx.state.config.corners,
            ctx.fonts,
            ctx.shapes,
        );
    }

    // Floating Song Pop-up / Status Toast
    if let Some(toast) = ctx.state.toast.as_ref().or(ctx.state.song_toast.as_ref()) {
        draw_toast(
            &c,
            &pal,
            &toast.text,
            toast.is_warning,
            ctx.state.config.corners,
            ctx.fonts,
            ctx.shapes,
        );
    }

    unsafe {
        rl::EndDrawing();
    }

    FrameStats {
        shape_quads: ctx.shapes.stats.shape_quads,
        text_quads: ctx.fonts.frame_glyph_quads(),
        sprite_quads: ctx.sprites.frame_sprite_quads(),
        scissor_calls: ctx.shapes.stats.scissor_calls + ctx.fonts.frame_scissor_calls(),
    }
}

fn prelearn_glyphs(state: &AppState, host: &HostClient, audio: &AudioEngine, fonts: &mut FontBank) {
    let lang = state.lang();
    let zh = lang.is_zh();
    for shelf in &state.shelves {
        fonts.learn(shelf.short_name(zh));
        fonts.learn(shelf.full_name(zh));
    }
    for app in &state.raw_apps {
        fonts.learn(app.display_name(zh));
    }
    for pick_item in &state.store.picks {
        fonts.learn(pick_item.display_name(lang));
        fonts.learn(pick_item.display_desc(lang));
    }
    for e in &state.ext_entries {
        fonts.learn(&e.name);
    }
    for s in &state.saves_list {
        fonts.learn(&s.name);
    }
    for d in &state.downloads {
        fonts.learn(&d.name);
    }
    for msg in [
        state.permission_warning.as_deref(),
        state.ext_error.as_deref(),
        state.saves_error.as_deref(),
        state.storage_error.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        fonts.learn(msg);
    }
    if let Some(t) = &state.toast {
        fonts.learn(&t.text);
    }
    if let Some(t) = &state.song_toast {
        fonts.learn(&t.text);
    }
    if let Some(o) = &state.osd {
        fonts.learn(&o.label);
    }
    if let Some(np) = &state.status.now_playing {
        fonts.learn(&np.title);
        fonts.learn(&np.artist);
    }
    if let Modal::SetupGuide { connect_error } = &state.modal {
        for line in i18n::setup_guide_lines(lang, connect_error.as_deref()) {
            fonts.learn(&line);
        }
    } else {
        for line in i18n::setup_guide_lines(lang, None) {
            fonts.learn(&line);
        }
    }
    for line in i18n::welcome_lines(lang) {
        fonts.learn(line);
    }
    for (title, body) in i18n::license_pages(lang) {
        fonts.learn(title);
        for line in body {
            fonts.learn(line);
        }
    }
    for tab in MenuTab::ALL {
        fonts.learn(tab.label(lang));
        for row in state.menu_rows(tab, host, audio) {
            fonts.learn(&row.label);
            fonts.learn(&row.value);
        }
    }
    for kind in ThemeRowKind::ALL {
        let (l, v) = theme_row_label_value(kind, &state.config, lang);
        fonts.learn(l);
        fonts.learn(v);
    }
    for (_, en, zh_l) in ALL_PERMISSIONS {
        fonts.learn(en);
        fonts.learn(zh_l);
    }
    // Pre-seed every Chinese & punctuation character used anywhere in the UI once.
    fonts.learn(i18n::ZH_UI_SEED);
}

// ---------------------------------------------------------------------------
// Shared Modal Chrome & Key Legend Helpers
// ---------------------------------------------------------------------------

struct ModalFrame {
    mx: f32,
    my: f32,
    mw: f32,
    mh: f32,
}

fn draw_modal_shell(
    c: &Canvas,
    pal: &Palette,
    corners: Corners,
    modal_t: f32,
    shapes: &mut ShapeAtlas,
    mw: f32,
    mh: f32,
) -> ModalFrame {
    let top_safe = 62.0;
    let bottom_safe = 20.0;
    let avail_h = (c.h - top_safe - bottom_safe).max(320.0);
    let mh = mh.min(avail_h);
    let mx = (c.w - mw) * 0.5;
    let ease = ease_out_cubic(modal_t);
    let rise = (1.0 - ease) * 18.0;
    let my = top_safe + (avail_h - mh) * 0.5 + rise;
    let panel = c.rect(mx, my, mw, mh);
    let modal_r = match corners {
        Corners::Square => 0.0,
        Corners::Rounded => c.s(22.0),
    };
    let scrim_col = pal
        .scrim_menu
        .with_alpha(((pal.scrim_menu.a as f32) * ease).round() as u8);
    shapes.scrim_around(c.screen_w, c.screen_h, panel, modal_r, scrim_col);
    shapes.soft_shadow(panel, corners, c.s(22.0), c.s(14.0), pal.dark);
    shapes.panel(
        panel,
        corners,
        c.s(22.0),
        pal.surface,
        Some((pal.edge, c.px(2.5))),
    );
    ModalFrame { mx, my, mw, mh }
}

/// Smoothly glides the active list row highlight pill across adjacent visible slots (0 extra vertices).
fn glide_row_slot(state: &mut AppState, target_slot: usize, dt: f32) -> f32 {
    glide_slot(
        &mut state.anim_row_slot,
        &mut state.anim_row_snap,
        target_slot,
        dt,
    )
}

/// Field-level variant of `glide_row_slot` so callers can glide while list data stays borrowed.
fn glide_slot(slot: &mut f32, snap: &mut bool, target_slot: usize, dt: f32) -> f32 {
    let tgt = target_slot as f32;
    if *snap || (*slot - tgt).abs() > 4.5 {
        *slot = tgt;
        *snap = false;
    } else {
        *slot = damp(*slot, tgt, 26.0, dt);
        if (*slot - tgt).abs() < 0.008 {
            *slot = tgt;
        }
    }
    *slot
}

/// Tactile ZyperOS-style pill toggle switch (2 ShapeAtlas pills = 16 vertices).
#[allow(clippy::too_many_arguments)]
fn draw_toggle_pill(
    c: &Canvas,
    pal: &Palette,
    shapes: &mut ShapeAtlas,
    right_ux: f32,
    center_py: f32,
    on: bool,
    selected: bool,
    enabled: bool,
) {
    let tw = 56.0;
    let th = 28.0;
    let tx = right_ux - tw;
    let ty_px = center_py - c.s(th * 0.5);
    let track_rect = rl::Rectangle {
        x: c.x(tx),
        y: ty_px.round(),
        width: c.s(tw).round(),
        height: c.s(th).round().max(12.0),
    };
    let (track_col, knob_col) = if selected {
        if on {
            (pal.on_accent, pal.accent)
        } else {
            (pal.on_accent.with_alpha(72), pal.on_accent)
        }
    } else if !enabled {
        (pal.track.with_alpha(120), pal.text_dim.with_alpha(140))
    } else if on {
        (pal.accent_ink, pal.surface)
    } else {
        (pal.track, pal.surface)
    };
    shapes.pill(track_rect, track_col, None);
    let pad = c.s(3.0).max(2.0);
    let knob_r = (track_rect.height * 0.5 - pad).max(4.0);
    let knob_cx = if on {
        track_rect.x + track_rect.width - pad - knob_r
    } else {
        track_rect.x + pad + knob_r
    };
    shapes.circle(
        knob_cx,
        track_rect.y + track_rect.height * 0.5,
        knob_r,
        knob_col,
    );
}

/// Compact inline percentage bar paired with value text for volume/brightness sliders.
#[allow(clippy::too_many_arguments)]
fn draw_inline_meter(
    c: &Canvas,
    pal: &Palette,
    shapes: &mut ShapeAtlas,
    bar_right_ux: f32,
    center_py: f32,
    percent: u8,
    selected: bool,
    enabled: bool,
) {
    let bw = 104.0;
    let bh = 10.0;
    let bx = bar_right_ux - bw;
    let by_px = (center_py - c.s(bh * 0.5)).round();
    let bh_px = c.s(bh).round().max(5.0);
    let track_col = if selected {
        pal.on_accent.with_alpha(64)
    } else {
        pal.track
    };
    let fill_col = if selected {
        pal.on_accent
    } else if !enabled {
        pal.text_dim
    } else {
        pal.accent_ink
    };
    shapes.pill(
        rl::Rectangle {
            x: c.x(bx),
            y: by_px,
            width: c.s(bw).round(),
            height: bh_px,
        },
        track_col,
        None,
    );
    let frac = (percent.min(100) as f32) / 100.0;
    if frac > 0.0 {
        let fw = (c.s(bw) * frac).max(bh_px).round();
        shapes.pill(
            rl::Rectangle {
                x: c.x(bx),
                y: by_px,
                width: fw,
                height: bh_px,
            },
            fill_col,
            None,
        );
    }
}

/// Draws a minimalist right-edge scroll track + proportional thumb when `total > visible`
/// (2 pills = at most 24 vertices; zero cost when the entire list fits on screen).
#[allow(clippy::too_many_arguments)]
fn draw_scrollbar(
    c: &Canvas,
    pal: &Palette,
    shapes: &mut ShapeAtlas,
    ux: f32,
    uy: f32,
    uh: f32,
    first: usize,
    visible: usize,
    total: usize,
) {
    if total <= visible || visible == 0 || uh <= 24.0 {
        return;
    }
    let w = 6.0;
    shapes.pill(c.rect(ux, uy, w, uh), pal.track, None);
    let frac = (visible as f32 / total as f32).clamp(0.14, 1.0);
    let thumb_h = (uh * frac).clamp(28.0, uh);
    let max_first = (total - visible).max(1) as f32;
    let pos = (first as f32 / max_first).clamp(0.0, 1.0);
    let thumb_y = uy + (uh - thumb_h) * pos;
    shapes.pill(c.rect(ux, thumb_y, w, thumb_h), pal.accent_ink, None);
}

/// Draws a circular or pill button badge + label, returning total logical width consumed.
#[allow(clippy::too_many_arguments)]
fn draw_key_hint(
    c: &Canvas,
    pal: &Palette,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
    ux: f32,
    uy: f32,
    glyph: &str,
    label: &str,
    is_pill: bool,
    accented: bool,
) -> f32 {
    let h = 34.0;
    let glyph_size = c.font(TypeRole::Badge);
    let label_size = c.font(TypeRole::Action);
    let glyph_w_u = if is_pill {
        (fonts.measure_mark(glyph, glyph_size, Weight::Bold) / c.scale + 20.0).max(52.0)
    } else {
        h
    };
    let badge_rect = c.rect(ux, uy, glyph_w_u, h);
    let badge_fill = if accented { pal.accent } else { pal.raised };
    let badge_fg = if accented {
        pal.on_accent
    } else {
        pal.text_soft
    };
    shapes.pill(badge_rect, badge_fill, Some((pal.edge, c.px(1.5))));
    fonts.draw_mark_centered(
        glyph,
        badge_rect.x + badge_rect.width * 0.5,
        badge_rect.y + (badge_rect.height - glyph_size) * 0.48,
        glyph_size,
        Weight::Bold,
        badge_fg,
    );

    let text_x = c.x(ux + glyph_w_u + 10.0);
    let text_y = c.y(uy) + (c.s(h) - label_size) * 0.48;
    let text_color = if accented { pal.text } else { pal.text_dim };
    fonts.draw(
        label,
        text_x,
        text_y,
        label_size,
        Weight::Regular,
        text_color,
    );

    let label_w_u = fonts.measure(label, label_size, Weight::Regular) / c.scale;
    glyph_w_u + 10.0 + label_w_u
}

fn measure_key_hint_u(
    c: &Canvas,
    fonts: &FontBank,
    glyph: &str,
    label: &str,
    is_pill: bool,
) -> f32 {
    let h = 34.0;
    let glyph_size = c.font(TypeRole::Badge);
    let label_size = c.font(TypeRole::Action);
    let glyph_w_u = if is_pill {
        (fonts.measure_mark(glyph, glyph_size, Weight::Bold) / c.scale + 20.0).max(52.0)
    } else {
        h
    };
    let label_w_u = fonts.measure(label, label_size, Weight::Regular) / c.scale;
    glyph_w_u + 10.0 + label_w_u
}

// ---------------------------------------------------------------------------
// Persistent Top Bar & Bottom Footer (`DESIGN.md` §§11.4, 11.12)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn draw_top_bar(
    c: &Canvas,
    pal: &Palette,
    state: &AppState,
    host: &HostClient,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
    capture_mode: bool,
) {
    let lang = state.lang();
    let clock = format_clock(state.profile.clock_24h, capture_mode);
    let top_y = 18.0;
    let clock_px = c.font(TypeRole::TopClock);

    // Top-left: crisp clock (`topbar-clock`) — always rendered in Lexend (`DESIGN.md` §4).
    fonts.draw_mark(
        &clock,
        c.x(32.0),
        c.y(top_y),
        clock_px,
        Weight::Bold,
        pal.text_soft,
    );

    // Contextual pill badges next to clock
    let mut badge_x = 32.0 + fonts.measure_mark(&clock, clock_px, Weight::Bold) / c.scale + 18.0;
    let max_badge_x = c.w * 0.62;
    if state.setup_mode && badge_x < max_badge_x {
        badge_x += draw_status_pill(
            c,
            pal,
            fonts,
            shapes,
            badge_x,
            top_y + 1.0,
            pick(lang, "Demo Mode", "演示模式"),
            pal.raised,
            pal.accent_ink,
        ) + 10.0;
    } else if host.is_preview() && badge_x < max_badge_x {
        badge_x += draw_status_pill(
            c,
            pal,
            fonts,
            shapes,
            badge_x,
            top_y + 1.0,
            pick(lang, "Preview · Read-only", "试用 · 只读"),
            pal.raised,
            pal.text_soft,
        ) + 10.0;
    } else if host.kids_mode() && badge_x < max_badge_x {
        badge_x += draw_status_pill(
            c,
            pal,
            fonts,
            shapes,
            badge_x,
            top_y + 1.0,
            pick(lang, "Kids Mode", "儿童模式"),
            pal.raised,
            pal.accent_ink,
        ) + 10.0;
    }
    if state.status.active_downloads > 0 && badge_x < max_badge_x {
        let dl_txt = if lang.is_zh() {
            format!("下载中 ({})", state.status.active_downloads)
        } else {
            format!("DL ({})", state.status.active_downloads)
        };
        badge_x += draw_status_pill(
            c,
            pal,
            fonts,
            shapes,
            badge_x,
            top_y + 1.0,
            &dl_txt,
            pal.raised,
            pal.accent_ink,
        ) + 10.0;
    }
    if let Some(np) = &state.status.now_playing
        && badge_x + 110.0 < max_badge_x
    {
        let np_txt = fonts.fit_ellipsis(
            &format!("NOW · {}", np.title),
            c.s((max_badge_x - badge_x - 24.0).max(90.0)),
            c.font(TypeRole::Badge),
            Weight::Regular,
        );
        let _ = draw_status_pill(
            c,
            pal,
            fonts,
            shapes,
            badge_x,
            top_y + 1.0,
            &np_txt,
            pal.surface,
            pal.accent_ink,
        );
    }

    // Top-right: Battery + Percentage + Network + Volume
    let mut rx = c.w - 32.0;

    // Battery icon (44 × 24 units) — pure ShapeAtlas quads
    let bat_w = 44.0;
    let bat_h = 24.0;
    let bat_y = top_y + 6.0;
    rx -= bat_w + 5.0;
    let pct = state.status.battery_percent.unwrap_or(100);
    let bat_col = if pct <= 15 && !state.status.battery_charging {
        pal.warning
    } else if state.status.battery_charging {
        pal.accent_ink
    } else {
        pal.text_soft
    };
    let bat_rect = c.rect(rx, bat_y, bat_w, bat_h);
    shapes.panel(
        bat_rect,
        Corners::Rounded,
        c.s(5.0),
        pal.ground,
        Some((bat_col, c.px(2.0))),
    );
    shapes.rounded_rect(
        c.rect(rx + bat_w + 1.0, bat_y + 6.5, 4.5, 11.0),
        c.s(2.0),
        bat_col,
    );
    let fill_w = ((bat_w - 8.0) * (pct as f32 / 100.0)).max(2.0);
    shapes.rounded_rect(
        c.rect(rx + 4.0, bat_y + 4.0, fill_w, bat_h - 8.0),
        c.s(2.5),
        bat_col,
    );

    let stat_px = c.font(TypeRole::TopStatus);
    if state.profile.battery_percent {
        rx -= 10.0;
        let pct_str = if state.status.battery_charging {
            format!("+{pct}%")
        } else {
            format!("{pct}%")
        };
        fonts.draw_right(
            &pct_str,
            c.x(rx),
            c.y(top_y + 4.0),
            stat_px,
            Weight::Regular,
            bat_col,
        );
        rx -= fonts.measure(&pct_str, stat_px, Weight::Regular) / c.scale + 18.0;
    } else {
        rx -= 18.0;
    }

    // Network indicator (3 crisp bars or offline dot)
    if state.status.network_online {
        let bars = if state.status.network_signal >= 70 {
            3
        } else if state.status.network_signal >= 35 {
            2
        } else {
            1
        };
        rx -= 26.0;
        for i in 0..3 {
            let bh = 8.0 + i as f32 * 6.0;
            let bx = rx + i as f32 * 9.0;
            let by = bat_y + bat_h - bh;
            let col = if i < bars { pal.text_soft } else { pal.track };
            shapes.rounded_rect(c.rect(bx, by, 5.5, bh), c.s(2.0), col);
        }
        rx -= 16.0;
    } else {
        rx -= 14.0;
        shapes.circle(c.x(rx + 6.0), c.y(bat_y + bat_h * 0.5), c.s(5.0), pal.track);
        rx -= 14.0;
    }

    // Crisp SDF Speaker icon + numeric volume (1 quad = 4 vertices, matching Wi-Fi & Battery craft)
    let spk_cy = c.y(bat_y + bat_h * 0.5);
    if state.status.muted {
        shapes.speaker(c.x(rx - 14.0), spk_cy, c.s(28.0), true, pal.warning);
    } else {
        let vol_num = format!("{}", state.status.volume);
        fonts.draw_right(
            &vol_num,
            c.x(rx),
            c.y(top_y + 4.0),
            stat_px,
            Weight::Regular,
            pal.text_dim,
        );
        let num_w = fonts.measure(&vol_num, stat_px, Weight::Regular) / c.scale;
        shapes.speaker(
            c.x(rx - num_w - 22.0),
            spk_cy,
            c.s(27.0),
            false,
            pal.text_soft,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_status_pill(
    c: &Canvas,
    pal: &Palette,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
    ux: f32,
    uy: f32,
    text: &str,
    fill: Rgba,
    fg: Rgba,
) -> f32 {
    let sz = c.font(TypeRole::Badge);
    let tw_u = fonts.measure(text, sz, Weight::Regular) / c.scale;
    let pw = tw_u + 24.0;
    let ph = 32.0;
    let rect = c.rect(ux, uy, pw, ph);
    shapes.pill(rect, fill, Some((pal.edge, c.px(1.5))));
    fonts.draw(
        text,
        c.x(ux + 12.0),
        rect.y + (rect.height - sz) * 0.48,
        sz,
        Weight::Regular,
        fg,
    );
    pw
}

fn draw_footer(
    c: &Canvas,
    pal: &Palette,
    state: &AppState,
    host: &HostClient,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
    lang: Lang,
) {
    let fy = c.h - 52.0;
    let (a_lbl, b_lbl) = if state.profile.swap_ab {
        ("B", "A")
    } else {
        ("A", "B")
    };
    let gap = 18.0;

    match state.screen {
        Screen::Home => {
            let mut x = 32.0;
            x += draw_key_hint(
                c,
                pal,
                fonts,
                shapes,
                x,
                fy,
                "SELECT",
                pick(lang, "Menu", "菜单"),
                true,
                false,
            ) + gap;
            let next_layout = home_layout_name(lang, state.config.home_layout.next());
            x += draw_key_hint(
                c,
                pal,
                fonts,
                shapes,
                x,
                fy,
                "START",
                next_layout,
                true,
                false,
            ) + gap;
            if state.installed_apps_count() > 0 {
                x += draw_key_hint(
                    c,
                    pal,
                    fonts,
                    shapes,
                    x,
                    fy,
                    "X",
                    pick(lang, "Search", "搜索"),
                    false,
                    false,
                ) + gap;
            }
            if state.setup_mode || host.is_preview() {
                let back_lbl = if state.setup_mode {
                    pick(lang, "Setup", "引导")
                } else {
                    pick(lang, "Exit", "退出")
                };
                x += draw_key_hint(c, pal, fonts, shapes, x, fy, b_lbl, back_lbl, false, false)
                    + gap;
            }

            let open_lbl = pick(lang, "Open", "打开");
            let open_w = measure_key_hint_u(c, fonts, a_lbl, open_lbl, false);
            let right_start = c.w - 32.0 - open_w;

            if !state.shelves.is_empty() && right_start - x >= 74.0 {
                let counter = format!("{} / {}", state.shelf_idx + 1, state.shelves.len());
                let cx = if x + 44.0 < c.w * 0.5 && c.w * 0.5 + 44.0 < right_start {
                    c.w * 0.5
                } else {
                    (x + right_start) * 0.5
                };
                let act_px = c.font(TypeRole::Action);
                fonts.draw_centered(
                    &counter,
                    c.x(cx),
                    c.y(fy) + (c.s(34.0) - act_px) * 0.48,
                    act_px,
                    Weight::Regular,
                    pal.text_dim,
                );
            }

            draw_key_hint(
                c,
                pal,
                fonts,
                shapes,
                right_start,
                fy,
                a_lbl,
                open_lbl,
                false,
                true,
            );
        }
        Screen::Shelf => {
            let mut x = 32.0;
            x += draw_key_hint(
                c,
                pal,
                fonts,
                shapes,
                x,
                fy,
                b_lbl,
                pick(lang, "Shelves", "书架"),
                false,
                false,
            ) + gap;
            let next_view = shelf_view_name(lang, state.current_shelf_view().next());
            x += draw_key_hint(
                c, pal, fonts, shapes, x, fy, "START", next_view, true, false,
            ) + gap;
            x += draw_key_hint(
                c,
                pal,
                fonts,
                shapes,
                x,
                fy,
                "X",
                pick(lang, "Details", "详情"),
                false,
                false,
            );

            let fav_lbl = pick(lang, "Fav", "收藏");
            let play_lbl = if state.current_app().is_some_and(|a| a.running) {
                pick(lang, "Resume", "恢复")
            } else {
                pick(lang, "Play", "启动")
            };
            let play_w = measure_key_hint_u(c, fonts, a_lbl, play_lbl, false);
            let fav_w = measure_key_hint_u(c, fonts, "Y", fav_lbl, false);
            let play_x = c.w - 32.0 - play_w;
            let fav_x = play_x - gap - fav_w;

            if let Some(shelf) = state.current_shelf()
                && fav_x - x >= 68.0
            {
                let counter = format!("{} / {}", state.item_idx + 1, shelf.apps.len());
                let cx = (x + fav_x) * 0.5;
                let act_px = c.font(TypeRole::Action);
                fonts.draw_centered(
                    &counter,
                    c.x(cx),
                    c.y(fy) + (c.s(34.0) - act_px) * 0.48,
                    act_px,
                    Weight::Regular,
                    pal.text_dim,
                );
            }

            draw_key_hint(
                c, pal, fonts, shapes, play_x, fy, a_lbl, play_lbl, false, true,
            );
            draw_key_hint(c, pal, fonts, shapes, fav_x, fy, "Y", fav_lbl, false, false);
        }
    }
}

// ---------------------------------------------------------------------------
// Home Screen: Spotlight / Gallery / Adaptive Grid (`DESIGN.md` §11.1)
// ---------------------------------------------------------------------------

fn draw_home(c: &Canvas, pal: &Palette, ctx: &mut RenderContext<'_>) {
    let lang = ctx.state.lang();
    if let Some(warn) = ctx.state.permission_warning.clone() {
        let bw = (c.w - 112.0).min(860.0);
        let bh = 250.0;
        let bx = (c.w - bw) * 0.5;
        let by = (c.h - bh) * 0.48;
        let box_rect = c.rect(bx, by, bw, bh);
        ctx.shapes.panel(
            box_rect,
            ctx.state.config.corners,
            c.s(20.0),
            pal.surface,
            Some((pal.warning, c.px(2.5))),
        );
        ctx.fonts.draw_centered(
            pick(lang, "Permission Needed", "需要应用权限"),
            c.x(c.w * 0.5),
            c.y(by + 34.0),
            c.font(TypeRole::ScreenTitle),
            Weight::Bold,
            pal.warning,
        );
        let body_px = c.font(TypeRole::Body);
        let body_u = c.font_u(TypeRole::Body);
        let lines = ctx
            .fonts
            .wrap_lines(&warn, c.s(bw - 72.0), body_px, Weight::Regular);
        for (i, line) in lines.iter().enumerate() {
            ctx.fonts.draw_centered(
                line,
                c.x(c.w * 0.5),
                c.y(by + 104.0 + i as f32 * (body_u + 10.0)),
                body_px,
                Weight::Regular,
                pal.text_soft,
            );
        }
        return;
    }

    if ctx.state.shelves.is_empty() {
        ctx.fonts.draw_centered(
            pick(lang, "No apps installed yet", "暂未安装应用"),
            c.x(c.w * 0.5),
            c.y(c.h * 0.42),
            c.font(TypeRole::ScreenTitle),
            Weight::Bold,
            pal.text_soft,
        );
        ctx.fonts.draw_centered(
            pick(
                lang,
                "Press SELECT > Tools > Store Picks to discover apps & games.",
                "按 SELECT > 工具 > 商店精选 发现更多游戏与应用。",
            ),
            c.x(c.w * 0.5),
            c.y(c.h * 0.52),
            c.font(TypeRole::Body),
            Weight::Regular,
            pal.text_dim,
        );
        return;
    }

    match ctx.state.config.home_layout {
        HomeLayout::Spotlight => draw_home_spotlight(c, pal, ctx),
        HomeLayout::Gallery => draw_home_gallery(c, pal, ctx),
        HomeLayout::Grid => draw_home_grid(c, pal, ctx),
    }
}

fn draw_home_spotlight(c: &Canvas, pal: &Palette, ctx: &mut RenderContext<'_>) {
    let lang = ctx.state.lang();
    let zh = lang.is_zh();
    let count = ctx.state.shelves.len();
    let idx = ctx.state.shelf_idx;
    let shelf = ctx.state.shelves[idx].clone();
    let sys_mark = pal.system_mark(shelf.color);

    let dock_y = c.h - 224.0;
    let hero_zone_top = 74.0;
    let hero_zone_h = (dock_y - hero_zone_top).max(360.0);
    let hero_cy = hero_zone_top + hero_zone_h * 0.48;

    let content_w = c.w.min(1180.0);
    let content_x0 = (c.w - content_w) * 0.5;
    let slide_u =
        (1.0 - ease_out_cubic(ctx.state.shelf_enter_t)) * 16.0 * ctx.state.shelf_slide_dir;
    let left_x = content_x0 + 76.0 + slide_u * 0.65;

    let title = shelf.short_name(zh);
    let title_role = if title.chars().count() > 8 {
        TypeRole::HeroTitleLong
    } else {
        TypeRole::HeroTitle
    };
    let title_u = c.font_u(title_role);
    let has_subtitle = shelf.full_name(zh) != title;
    let sub_u = c.font_u(TypeRole::Body);
    let cnt_u = c.font_u(TypeRole::SectionHead);
    let left_block_h =
        title_u + 14.0 + if has_subtitle { sub_u + 14.0 } else { 0.0 } + cnt_u + 24.0 + 52.0;
    let title_y = hero_cy - left_block_h * 0.5;

    ctx.shapes
        .pill(c.rect(left_x, title_y - 24.0, 62.0, 8.0), sys_mark, None);

    ctx.fonts.draw_marquee(
        title,
        c.x(left_x),
        c.y(title_y),
        c.s(content_w * 0.45),
        c.font(title_role),
        Weight::Bold,
        pal.text,
        ctx.state.focus_age,
    );

    let mut meta_y = title_y + title_u + 14.0;
    if has_subtitle {
        ctx.fonts.draw(
            shelf.full_name(zh),
            c.x(left_x),
            c.y(meta_y),
            c.font(TypeRole::Body),
            Weight::Regular,
            pal.text_dim,
        );
        meta_y += sub_u + 14.0;
    }

    let base_count = item_count(lang, shelf.apps.len(), shelf.key == "apps");
    let count_line = if (shelf.key == "recents" || shelf.key == "favorites")
        && let Some(lead) = shelf.apps.first()
    {
        format!("{base_count}  ·  {}", lead.display_name(zh))
    } else {
        base_count
    };
    let count_fit = ctx.fonts.fit_ellipsis(
        &count_line,
        c.s(content_w * 0.46),
        c.font(TypeRole::SectionHead),
        Weight::Regular,
    );
    ctx.fonts.draw(
        &count_fit,
        c.x(left_x),
        c.y(meta_y),
        c.font(TypeRole::SectionHead),
        Weight::Regular,
        pal.text_soft,
    );

    // Open CTA pill
    let cta_y = meta_y + cnt_u + 24.0;
    let a_glyph = if ctx.state.profile.swap_ab { "B" } else { "A" };
    let cta_txt = if shelf.key == "apps" {
        pick(lang, "Open apps", "打开应用")
    } else {
        pick(lang, "Open games", "打开作品")
    };
    let cta_px = c.font(TypeRole::Row);
    let cta_w = 66.0 + ctx.fonts.measure(cta_txt, cta_px, Weight::Bold) / c.scale;
    let cta_h = 52.0;
    let cta_rect = c.rect(left_x, cta_y, cta_w, cta_h);
    ctx.shapes.panel(
        cta_rect,
        ctx.state.config.corners,
        c.s(26.0),
        pal.surface,
        Some((pal.edge, c.px(2.0))),
    );
    let badge_r = c.rect(left_x + 10.0, cta_y + 9.0, 34.0, 34.0);
    ctx.shapes.pill(badge_r, pal.accent, None);
    let badge_px = c.font(TypeRole::Badge);
    ctx.fonts.draw_mark_centered(
        a_glyph,
        badge_r.x + badge_r.width * 0.5,
        badge_r.y + (badge_r.height - badge_px) * 0.48,
        badge_px,
        Weight::Bold,
        pal.on_accent,
    );
    ctx.fonts.draw(
        cta_txt,
        c.x(left_x + 54.0),
        cta_rect.y + (cta_rect.height - cta_px) * 0.48,
        cta_px,
        Weight::Bold,
        pal.text,
    );

    // Right hero animated 256×256 console illustration
    let hero_size = 312.0;
    let hero_x = content_x0 + content_w - 76.0 - hero_size + slide_u;
    let hero_y = hero_cy - hero_size * 0.5;
    ctx.shapes.oval_shadow(
        c.x(hero_x + hero_size * 0.5),
        c.y(hero_y + hero_size - 12.0),
        c.s(hero_size * 0.36),
        c.s(20.0),
        Rgba::rgba(17, 19, 16, if pal.dark { 110 } else { 48 }),
    );
    ctx.sprites.draw_animated(
        &shelf.sprite_key,
        c.rect(hero_x, hero_y, hero_size, hero_size),
        Rgba::rgb(255, 255, 255),
    );

    // Bottom 5-icon unframed dock (`DESIGN.md` §11.1) with smooth cyclic glide (`anim_shelf_pos`)
    let slot_w = 156.0;
    let center_x = c.w * 0.5;
    let dock_px = c.font(TypeRole::Action);
    let anim_pos = ctx.state.anim_shelf_pos;
    let wrap_ring = count > 4;
    let center_slot = anim_pos.round() as i32;
    let span: i32 = if wrap_ring { 3 } else { (count as i32).min(5) };

    for offset in -span..=span {
        let raw_i = center_slot + offset;
        if !wrap_ring && (raw_i < 0 || raw_i >= count as i32) {
            continue;
        }
        let s_idx = raw_i.rem_euclid(count as i32) as usize;
        let delta = if wrap_ring {
            cyclic_delta(anim_pos, s_idx as f32, count)
        } else {
            s_idx as f32 - anim_pos
        };
        if delta.abs() > 2.82 {
            continue;
        }
        // Smooth edge fade for sliding slots beyond ±2.15 so icons never pop at dock ends.
        let edge_fade = (1.0 - ((delta.abs() - 2.15) / 0.65).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        if edge_fade <= 0.02 {
            continue;
        }
        let s = &ctx.state.shelves[s_idx];
        let closeness = ease_out_cubic((1.0 - delta.abs().min(1.0)).max(0.0));
        let is_focus = s_idx == idx;
        let focus_sz = match ctx.state.config.highlight {
            HighlightStyle::Lift => 112.0,
            HighlightStyle::Bar => 104.0,
            HighlightStyle::Border => 100.0,
            HighlightStyle::None => 104.0,
        };
        let icon_sz = 84.0 + (focus_sz - 84.0) * closeness;
        let cx = center_x + delta * slot_w;
        let lift_y = if ctx.state.config.highlight == HighlightStyle::Lift {
            -10.0 * closeness
        } else {
            0.0
        };
        let ix = cx - icon_sz * 0.5;
        let iy = dock_y + (112.0 - icon_sz) * 0.5 + lift_y;

        if closeness > 0.35 {
            match ctx.state.config.highlight {
                HighlightStyle::Border => {
                    let ring = c.rect(ix - 12.0, iy - 12.0, icon_sz + 24.0, icon_sz + 24.0);
                    ctx.shapes.panel(
                        ring,
                        ctx.state.config.corners,
                        c.s(20.0),
                        pal.surface,
                        Some((
                            pal.accent_ink.with_alpha((255.0 * closeness) as u8),
                            c.px(3.5),
                        )),
                    );
                }
                HighlightStyle::Lift => {
                    let tile = c.rect(ix - 10.0, iy - 10.0, icon_sz + 20.0, icon_sz + 20.0);
                    ctx.shapes.soft_shadow(
                        tile,
                        ctx.state.config.corners,
                        c.s(18.0),
                        c.s(12.0 * closeness),
                        pal.dark,
                    );
                    ctx.shapes.panel(
                        tile,
                        ctx.state.config.corners,
                        c.s(18.0),
                        pal.surface,
                        Some((pal.hairline, c.px(1.5))),
                    );
                }
                HighlightStyle::Bar => {
                    let bw = 60.0 * (0.45 + 0.55 * closeness);
                    ctx.shapes.pill(
                        c.rect(cx - bw * 0.5, dock_y + 118.0, bw, 7.0),
                        pal.accent_ink.with_alpha((255.0 * closeness) as u8),
                        None,
                    );
                }
                HighlightStyle::None => {}
            }
        }

        let base_a = 165.0 + 90.0 * closeness;
        let tint = Rgba::rgba(255, 255, 255, (base_a * edge_fade).round() as u8);
        ctx.sprites
            .draw_still(&s.sprite_key, c.rect(ix, iy, icon_sz, icon_sz), tint);

        let wt = if is_focus {
            Weight::Bold
        } else {
            Weight::Regular
        };
        let lbl = ctx
            .fonts
            .fit_ellipsis(s.short_name(zh), c.s(slot_w - 14.0), dock_px, wt);
        let lbl_col = if is_focus { pal.text } else { pal.text_dim };
        ctx.fonts.draw_centered(
            &lbl,
            c.x(cx),
            c.y(dock_y + 132.0),
            dock_px,
            wt,
            lbl_col.with_alpha((lbl_col.a as f32 * edge_fade).round() as u8),
        );
    }
}

fn draw_home_gallery(c: &Canvas, pal: &Palette, ctx: &mut RenderContext<'_>) {
    let lang = ctx.state.lang();
    let zh = lang.is_zh();
    let count = ctx.state.shelves.len();
    let idx = ctx.state.shelf_idx;
    let center_x = c.w * 0.5;
    let anim_pos = ctx.state.anim_shelf_pos;
    let wrap_ring = count > 2;

    let hsz = 352.0;
    let nsz = 192.0;
    let total_block_h = hsz + 130.0;
    let zone_top = 74.0;
    let zone_h = (c.h - 142.0).max(total_block_h);
    let hy = zone_top + (zone_h - total_block_h) * 0.45;
    let neighbor_offset = (c.w * 0.33).clamp(320.0, 420.0);

    // Draw side items first, center focused item last for clean Z-ordering while gliding.
    let mut order: Vec<(usize, f32)> = (0..count)
        .filter_map(|i| {
            let delta = if wrap_ring {
                cyclic_delta(anim_pos, i as f32, count)
            } else {
                i as f32 - anim_pos
            };
            (delta.abs() <= 1.75).then_some((i, delta))
        })
        .collect();
    order.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));

    for (s_idx, delta) in order {
        let s = ctx.state.shelves[s_idx].clone();
        let closeness = ease_out_cubic((1.0 - delta.abs().min(1.0)).max(0.0));
        let edge_fade = (1.0 - ((delta.abs() - 1.15) / 0.55).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        if edge_fade <= 0.02 {
            continue;
        }
        let sz = nsz + (hsz - nsz) * closeness;
        let cx = center_x + delta * neighbor_offset;
        let x = cx - sz * 0.5;
        let y = hy + (hsz - sz) * 0.5;
        let is_focus = s_idx == idx;

        if closeness > 0.45 {
            match ctx.state.config.highlight {
                HighlightStyle::Border => {
                    let ring = c.rect(x - 14.0, y - 14.0, sz + 28.0, sz + 28.0);
                    ctx.shapes.panel(
                        ring,
                        ctx.state.config.corners,
                        c.s(28.0),
                        pal.surface,
                        Some((
                            pal.accent_ink.with_alpha((255.0 * closeness) as u8),
                            c.px(4.0),
                        )),
                    );
                }
                HighlightStyle::Lift => {
                    let card = c.rect(x - 14.0, y - 14.0, sz + 28.0, sz + 28.0);
                    ctx.shapes.soft_shadow(
                        card,
                        ctx.state.config.corners,
                        c.s(28.0),
                        c.s(14.0 * closeness),
                        pal.dark,
                    );
                    ctx.shapes.panel(
                        card,
                        ctx.state.config.corners,
                        c.s(28.0),
                        pal.surface,
                        Some((pal.hairline, c.px(1.5))),
                    );
                }
                HighlightStyle::Bar => {
                    ctx.shapes.pill(
                        c.rect(
                            cx - 42.0 * closeness,
                            hy + hsz + 10.0,
                            84.0 * closeness,
                            8.0,
                        ),
                        pal.accent_ink.with_alpha((255.0 * closeness) as u8),
                        None,
                    );
                }
                HighlightStyle::None => {}
            }
        }

        let alpha = ((130.0 + 125.0 * closeness) * edge_fade).round() as u8;
        let rect = c.rect(x, y, sz, sz);
        if is_focus {
            ctx.sprites
                .draw_animated(&s.sprite_key, rect, Rgba::rgba(255, 255, 255, alpha));
        } else {
            ctx.sprites
                .draw_still(&s.sprite_key, rect, Rgba::rgba(255, 255, 255, alpha));
            ctx.fonts.draw_centered(
                s.short_name(zh),
                c.x(cx),
                c.y(y + sz + 18.0),
                c.font(TypeRole::Action),
                Weight::Regular,
                pal.text_dim
                    .with_alpha(((pal.text_dim.a as f32) * edge_fade).round() as u8),
            );
        }
    }

    let shelf = &ctx.state.shelves[idx];
    ctx.fonts.draw_centered(
        shelf.full_name(zh),
        c.x(center_x),
        c.y(hy + hsz + 32.0),
        c.font(TypeRole::ScreenTitle),
        Weight::Bold,
        pal.text,
    );
    let cnt = item_count(lang, shelf.apps.len(), shelf.key == "apps");
    ctx.fonts.draw_centered(
        &cnt,
        c.x(center_x),
        c.y(hy + hsz + 88.0),
        c.font(TypeRole::Body),
        Weight::Regular,
        pal.text_soft,
    );
}

fn draw_home_grid(c: &Canvas, pal: &Palette, ctx: &mut RenderContext<'_>) {
    let lang = ctx.state.lang();
    let zh = lang.is_zh();
    let count = ctx.state.shelves.len();
    let rule = HomeGridRule::for_count(count, c.w);
    let cols = rule.cols.max(1);
    let total_rows = count.div_ceil(cols);

    let cell_w = rule.still_size + 28.0;
    let cell_h = rule.still_size + 52.0;
    let focus_row = ctx.state.shelf_idx / cols;
    let target_scroll = if focus_row >= rule.rows_visible {
        ((focus_row - rule.rows_visible + 1) as f32) * (cell_h + rule.gap)
    } else {
        0.0
    };
    ctx.state.anim_home_scroll = damp(ctx.state.anim_home_scroll, target_scroll, 14.0, ctx.dt);

    let area_top = 82.0;
    let area_h = c.h - 210.0;
    let content_h = (total_rows.min(rule.rows_visible) as f32) * cell_h
        + (total_rows.min(rule.rows_visible).saturating_sub(1) as f32) * rule.gap;
    let start_y = area_top + ((area_h - content_h) * 0.5).max(0.0);

    let needs_scissor = total_rows > rule.rows_visible || ctx.state.anim_home_scroll > 0.5;
    if needs_scissor {
        ctx.shapes.stats.scissor_calls += 1;
        unsafe {
            rl::BeginScissorMode(
                0,
                c.y(area_top - 16.0) as i32,
                c.screen_w as i32,
                c.s(area_h + 32.0) as i32,
            );
        }
    }

    let lbl_px = (rule.label_size * (1.0 + (c.text_scale - 1.0) * 0.45) * c.scale)
        .round()
        .max(18.0);
    for i in 0..count {
        let r = i / cols;
        let col = i % cols;
        let row_items = if r + 1 == total_rows && !count.is_multiple_of(cols) {
            count % cols
        } else {
            cols
        };
        let row_w = row_items as f32 * cell_w + (row_items.saturating_sub(1) as f32) * rule.gap;
        let row_x0 = (c.w - row_w) * 0.5;
        let ux = row_x0 + col as f32 * (cell_w + rule.gap);
        let uy = start_y + r as f32 * (cell_h + rule.gap) - ctx.state.anim_home_scroll;

        if uy + cell_h < area_top - 30.0 || uy > area_top + area_h + 30.0 {
            continue;
        }

        let is_focus = i == ctx.state.shelf_idx;
        let shelf = ctx.state.shelves[i].clone();
        let scale_boost = if is_focus {
            match ctx.state.config.highlight {
                HighlightStyle::Lift => 1.10,
                HighlightStyle::Bar => 1.06,
                HighlightStyle::Border => 1.03,
                HighlightStyle::None => 1.07,
            }
        } else {
            1.0
        };
        let s_size = rule.still_size * scale_boost;
        let card_rect = c.rect(ux, uy, cell_w, cell_h);

        if is_focus {
            match ctx.state.config.highlight {
                HighlightStyle::Border => {
                    ctx.shapes.soft_shadow(
                        card_rect,
                        ctx.state.config.corners,
                        c.s(18.0),
                        c.s(8.0),
                        pal.dark,
                    );
                    ctx.shapes.panel(
                        card_rect,
                        ctx.state.config.corners,
                        c.s(18.0),
                        pal.surface,
                        Some((pal.accent_ink, c.px(3.5))),
                    );
                }
                HighlightStyle::Lift => {
                    ctx.shapes.soft_shadow(
                        card_rect,
                        ctx.state.config.corners,
                        c.s(18.0),
                        c.s(14.0),
                        pal.dark,
                    );
                    ctx.shapes.panel(
                        card_rect,
                        ctx.state.config.corners,
                        c.s(18.0),
                        pal.surface,
                        Some((pal.hairline, c.px(1.5))),
                    );
                }
                HighlightStyle::Bar => {
                    ctx.shapes.soft_shadow(
                        card_rect,
                        ctx.state.config.corners,
                        c.s(18.0),
                        c.s(7.0),
                        pal.dark,
                    );
                    ctx.shapes.panel(
                        card_rect,
                        ctx.state.config.corners,
                        c.s(18.0),
                        pal.surface,
                        Some((pal.hairline, c.px(1.5))),
                    );
                    ctx.shapes.pill(
                        c.rect(ux + cell_w * 0.5 - 26.0, uy + cell_h - 10.0, 52.0, 6.0),
                        pal.accent_ink,
                        None,
                    );
                }
                HighlightStyle::None => {}
            }
        }

        let sx = ux + (cell_w - s_size) * 0.5;
        let sy = uy + 6.0 + (rule.still_size - s_size) * 0.5;
        let srect = c.rect(sx, sy, s_size, s_size);
        if is_focus {
            ctx.sprites
                .draw_animated(&shelf.sprite_key, srect, Rgba::rgb(255, 255, 255));
        } else {
            ctx.sprites
                .draw_still(&shelf.sprite_key, srect, Rgba::rgba(255, 255, 255, 180));
        }

        let wt = if is_focus {
            Weight::Bold
        } else {
            Weight::Regular
        };
        let lbl = ctx
            .fonts
            .fit_ellipsis(shelf.short_name(zh), c.s(cell_w - 14.0), lbl_px, wt);
        ctx.fonts.draw_centered(
            &lbl,
            c.x(ux + cell_w * 0.5),
            c.y(uy + rule.still_size + 10.0),
            lbl_px,
            wt,
            if is_focus { pal.text } else { pal.text_soft },
        );
    }

    if needs_scissor {
        unsafe {
            rl::EndScissorMode();
        }
    }

    let cur = &ctx.state.shelves[ctx.state.shelf_idx];
    let summary = format!(
        "{}  ·  {}",
        cur.full_name(zh),
        item_count(lang, cur.apps.len(), cur.key == "apps")
    );
    ctx.fonts.draw(
        &summary,
        c.x(40.0),
        c.y(c.h - 108.0),
        c.font(TypeRole::Row),
        Weight::Bold,
        pal.text,
    );
}

// ---------------------------------------------------------------------------
// Shelf Screen: Covers / Grid / List (`DESIGN.md` §§11.1, 11.39, 11.47)
// ---------------------------------------------------------------------------

fn draw_shelf(c: &Canvas, pal: &Palette, ctx: &mut RenderContext<'_>) {
    let Some(shelf) = ctx.state.current_shelf().cloned() else {
        return;
    };
    let lang = ctx.state.lang();
    let zh = lang.is_zh();
    let sys_mark = pal.system_mark(shelf.color);

    let hy = 66.0;
    ctx.sprites.draw_still(
        &shelf.sprite_key,
        c.rect(32.0, hy - 2.0, 48.0, 48.0),
        Rgba::rgb(255, 255, 255),
    );
    let head_px = c.font(TypeRole::ScreenTitle);
    ctx.fonts.draw(
        shelf.full_name(zh),
        c.x(92.0),
        c.y(hy),
        head_px,
        Weight::Bold,
        pal.text,
    );
    let title_w_u = ctx
        .fonts
        .measure(shelf.full_name(zh), head_px, Weight::Bold)
        / c.scale;
    ctx.shapes.pill(
        c.rect(
            92.0,
            hy + c.font_u(TypeRole::ScreenTitle) + 4.0,
            title_w_u.min(180.0),
            6.0,
        ),
        sys_mark,
        None,
    );

    let count_str = item_count(lang, shelf.apps.len(), shelf.key == "apps");
    ctx.fonts.draw_right(
        &count_str,
        c.x(c.w - 32.0),
        c.y(hy + 10.0),
        c.font(TypeRole::Body),
        Weight::Regular,
        pal.text_dim,
    );

    match ctx.state.current_shelf_view() {
        ShelfView::Covers => draw_shelf_covers(c, pal, &shelf, ctx),
        ShelfView::Grid => draw_shelf_grid(c, pal, &shelf, ctx),
        ShelfView::List => draw_shelf_list(c, pal, &shelf, ctx),
    }
}

fn draw_shelf_covers(c: &Canvas, pal: &Palette, shelf: &Shelf, ctx: &mut RenderContext<'_>) {
    let lang = ctx.state.lang();
    let zh = lang.is_zh();
    let count = shelf.apps.len();
    if count == 0 {
        return;
    }

    let center_x = c.w * 0.5;
    let base_w = 248.0;
    let base_h = 304.0;
    let focus_scale = match ctx.state.config.highlight {
        HighlightStyle::Lift => 1.15,
        HighlightStyle::Bar => 1.10,
        HighlightStyle::Border => 1.07,
        HighlightStyle::None => 1.10,
    };
    let stride = if c.w >= 1240.0 { 302.0 } else { 286.0 };
    let title_y = c.h - 186.0;
    let row_cy = 132.0 + (title_y - 132.0) * 0.46;

    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by_key(|&i| {
        let d = (i as f32 - ctx.state.anim_item_pos).abs();
        std::cmp::Reverse((d * 100.0) as i32)
    });

    for i in order {
        let delta = i as f32 - ctx.state.anim_item_pos;
        if delta.abs() > 3.2 {
            continue;
        }
        let is_focus = i == ctx.state.item_idx;
        let closeness = (1.0 - delta.abs().min(1.0)).max(0.0);
        let sc = 0.88 + (focus_scale - 0.88) * ease_out_cubic(closeness);
        let cw = base_w * sc;
        let ch = base_h * sc;
        let cx = center_x + delta * stride;
        if cx + cw * 0.5 < -16.0 || cx - cw * 0.5 > c.w + 16.0 {
            continue;
        }
        let lift_y = if is_focus && ctx.state.config.highlight == HighlightStyle::Lift {
            -12.0
        } else {
            0.0
        };
        let rect = c.rect(cx - cw * 0.5, row_cy - ch * 0.5 + lift_y, cw, ch);

        if is_focus {
            let shadow_lift = if ctx.state.config.highlight == HighlightStyle::Lift {
                18.0
            } else {
                10.0
            };
            ctx.shapes.soft_shadow(
                rect,
                ctx.state.config.corners,
                c.s(18.0),
                c.s(shadow_lift),
                pal.dark,
            );
            if ctx.state.config.highlight == HighlightStyle::Border {
                let ring = c.rect(
                    cx - cw * 0.5 - 8.0,
                    row_cy - ch * 0.5 + lift_y - 8.0,
                    cw + 16.0,
                    ch + 16.0,
                );
                ctx.shapes.panel(
                    ring,
                    ctx.state.config.corners,
                    c.s(22.0),
                    Rgba::rgba(0, 0, 0, 0),
                    Some((pal.accent_ink, c.px(4.0))),
                );
            }
        }

        let app = &shelf.apps[i];
        let dim = if is_focus { 0.0 } else { 0.22 };
        draw_cover_card(
            c,
            pal,
            shelf,
            app,
            rect,
            ctx.state.config.corners,
            ctx.state.config.favorites.contains(&app.id),
            is_focus,
            dim,
            if is_focus { ctx.state.sheen_t } else { 1.0 },
            ctx.fonts,
            ctx.sprites,
            ctx.shapes,
            zh,
        );
    }

    if ctx.state.config.highlight == HighlightStyle::Bar {
        ctx.shapes.pill(
            c.rect(center_x - 36.0, row_cy + base_h * 0.57 + 10.0, 72.0, 7.0),
            pal.accent_ink,
            None,
        );
    }

    let app = &shelf.apps[ctx.state.item_idx];
    let title = app.display_name(zh);
    let is_fav = ctx.state.config.favorites.contains(&app.id) && shelf.key != "favorites";
    let title_sz = c.font(TypeRole::ScreenTitle);
    let max_title_w = c.s(c.w - 140.0);
    let meas_w = ctx
        .fonts
        .measure(title, title_sz, Weight::Bold)
        .min(max_title_w);
    let heart_pad = if is_fav { c.s(38.0) } else { 0.0 };
    let start_x = c.x(center_x) - (meas_w + heart_pad) * 0.5;
    if is_fav {
        ctx.shapes.heart(
            start_x + c.s(15.0),
            c.y(title_y + 24.0),
            c.s(28.0),
            pal.favorite,
        );
    }
    ctx.fonts.draw_marquee(
        title,
        start_x + heart_pad,
        c.y(title_y),
        max_title_w,
        title_sz,
        Weight::Bold,
        pal.text,
        ctx.state.focus_age,
    );

    let now = unix_now();
    let plat = platform_label(app.platform.as_deref(), zh);
    let played = relative_time(lang, app.last_played_at, now);
    let mut sub = if shelf.key == "favorites" || shelf.key == "recents" || shelf.key == "all" {
        format!("{plat}  ·  {played}  ·  v{}", app.version)
    } else {
        format!("{played}  ·  v{}", app.version)
    };
    if app.has_update {
        sub.push_str(pick(lang, "  ·  Update available", "  ·  有可用更新"));
    }
    if app.running {
        sub.push_str(pick(lang, "  ·  Running", "  ·  后台运行中"));
    }
    ctx.fonts.draw_centered(
        &sub,
        c.x(center_x),
        c.y(title_y + 56.0),
        c.font(TypeRole::Body),
        Weight::Regular,
        pal.text_dim,
    );
}

fn draw_shelf_grid(c: &Canvas, pal: &Palette, shelf: &Shelf, ctx: &mut RenderContext<'_>) {
    let lang = ctx.state.lang();
    let zh = lang.is_zh();
    let count = shelf.apps.len();
    if count == 0 {
        return;
    }

    let cols = shelf_grid_cols(c.w);
    let margin_x = 44.0;
    let gap = 20.0;
    let card_w = (c.w - margin_x * 2.0 - gap * (cols as f32 - 1.0)) / cols as f32;
    let area_top = 148.0;
    let area_h = c.h - 304.0;
    let card_h = (card_w * 1.02).min((area_h - gap) * 0.495);

    let focus_row = ctx.state.item_idx / cols;
    let row_step = card_h + gap;
    let target_scroll = ((focus_row as f32 * row_step) - area_h * 0.35).max(0.0);
    let max_scroll = ((count.div_ceil(cols) as f32 * row_step) - area_h).max(0.0);
    ctx.state.anim_grid_scroll = damp(
        ctx.state.anim_grid_scroll,
        target_scroll.min(max_scroll),
        14.0,
        ctx.dt,
    );

    let needs_scissor = max_scroll > 0.5 || ctx.state.anim_grid_scroll > 0.5;
    if needs_scissor {
        ctx.shapes.stats.scissor_calls += 1;
        unsafe {
            rl::BeginScissorMode(
                0,
                c.y(area_top - 10.0) as i32,
                c.screen_w as i32,
                c.s(area_h + 20.0) as i32,
            );
        }
    }

    for (i, app) in shelf.apps.iter().enumerate() {
        let r = i / cols;
        let col = i % cols;
        let ux = margin_x + col as f32 * (card_w + gap);
        let uy = area_top + r as f32 * row_step - ctx.state.anim_grid_scroll;
        if uy + card_h < area_top - 16.0 || uy > area_top + area_h + 16.0 {
            continue;
        }
        let is_focus = i == ctx.state.item_idx;
        let boost = if is_focus { 4.0 } else { 0.0 };
        let rect = c.rect(
            ux - boost,
            uy - boost,
            card_w + boost * 2.0,
            card_h + boost * 2.0,
        );
        if is_focus {
            ctx.shapes.soft_shadow(
                rect,
                ctx.state.config.corners,
                c.s(14.0),
                c.s(10.0),
                pal.dark,
            );
            if matches!(
                ctx.state.config.highlight,
                HighlightStyle::Border | HighlightStyle::Bar
            ) {
                let ring = c.rect(
                    ux - boost - 6.0,
                    uy - boost - 6.0,
                    card_w + boost * 2.0 + 12.0,
                    card_h + boost * 2.0 + 12.0,
                );
                ctx.shapes.panel(
                    ring,
                    ctx.state.config.corners,
                    c.s(18.0),
                    Rgba::rgba(0, 0, 0, 0),
                    Some((pal.accent_ink, c.px(3.5))),
                );
            }
        }
        draw_cover_card(
            c,
            pal,
            shelf,
            app,
            rect,
            ctx.state.config.corners,
            ctx.state.config.favorites.contains(&app.id),
            is_focus,
            if is_focus { 0.0 } else { 0.14 },
            1.0,
            ctx.fonts,
            ctx.sprites,
            ctx.shapes,
            zh,
        );
    }

    if needs_scissor {
        unsafe {
            rl::EndScissorMode();
        }
    }

    let total_rows = count.div_ceil(cols);
    let vis_rows = ((area_h + gap) / row_step).floor().max(1.0) as usize;
    let first_row = (ctx.state.anim_grid_scroll / row_step).round().max(0.0) as usize;
    draw_scrollbar(
        c,
        pal,
        ctx.shapes,
        c.w - 22.0,
        area_top,
        area_h,
        first_row,
        vis_rows,
        total_rows,
    );

    let app = &shelf.apps[ctx.state.item_idx];
    let now = unix_now();
    ctx.fonts.draw_marquee(
        app.display_name(zh),
        c.x(44.0),
        c.y(c.h - 140.0),
        c.s(c.w - 88.0),
        c.font(TypeRole::ScreenTitle),
        Weight::Bold,
        pal.text,
        ctx.state.focus_age,
    );
    let sub = format!(
        "{}  ·  {}  ·  v{}",
        platform_label(app.platform.as_deref(), zh),
        relative_time(lang, app.last_played_at, now),
        app.version
    );
    ctx.fonts.draw(
        &sub,
        c.x(44.0),
        c.y(c.h - 90.0),
        c.font(TypeRole::Body),
        Weight::Regular,
        pal.text_dim,
    );
}

fn draw_shelf_list(c: &Canvas, pal: &Palette, shelf: &Shelf, ctx: &mut RenderContext<'_>) {
    let lang = ctx.state.lang();
    let zh = lang.is_zh();
    let count = shelf.apps.len();
    if count == 0 {
        return;
    }

    let list_x = 36.0;
    let list_w = (c.w * 0.55).min(690.0);
    let top_y = 138.0;
    let row_h = 64.0;
    let visible_rows = ((c.h - 210.0) / row_h).floor().max(4.0) as usize;
    let scroll_first = if ctx.state.item_idx >= visible_rows {
        ctx.state.item_idx - visible_rows + 1
    } else {
        0
    };
    let row_px = c.font(TypeRole::Row);
    let focus_slot = ctx.state.item_idx.saturating_sub(scroll_first);
    let anim_slot = glide_row_slot(ctx.state, focus_slot, ctx.dt);
    let hl_rect = c.rect(list_x, top_y + anim_slot * row_h, list_w, row_h - 6.0);
    ctx.shapes.panel(
        hl_rect,
        ctx.state.config.corners,
        c.s(14.0),
        pal.accent,
        None,
    );

    for slot in 0..visible_rows {
        let i = scroll_first + slot;
        if i >= count {
            break;
        }
        let app = &shelf.apps[i];
        let is_focus = i == ctx.state.item_idx;
        let ry = top_y + slot as f32 * row_h;
        let row_rect = c.rect(list_x, ry, list_w, row_h - 6.0);

        let fg = if is_focus {
            pal.on_accent
        } else {
            pal.text_soft
        };
        let mut tx = list_x + 18.0;
        if ctx.state.config.favorites.contains(&app.id) {
            ctx.shapes.heart(
                c.x(tx + 9.0),
                c.y(ry + (row_h - 6.0) * 0.5),
                c.s(20.0),
                if is_focus {
                    pal.on_accent
                } else {
                    pal.favorite
                },
            );
            tx += 28.0;
        }

        let badge_w = if app.has_update || app.running {
            42.0
        } else {
            18.0
        };
        let max_w = c.s(list_x + list_w - tx - badge_w);
        let name = app.display_name(zh);
        let text_y = row_rect.y + (row_rect.height - row_px) * 0.48;
        if is_focus {
            ctx.fonts.draw_marquee(
                name,
                c.x(tx),
                text_y,
                max_w,
                row_px,
                Weight::Bold,
                fg,
                ctx.state.focus_age,
            );
        } else {
            let fitted = ctx.fonts.fit_ellipsis(name, max_w, row_px, Weight::Regular);
            ctx.fonts
                .draw(&fitted, c.x(tx), text_y, row_px, Weight::Regular, fg);
        }

        if app.running {
            ctx.shapes.play_tri(
                c.x(list_x + list_w - 22.0),
                c.y(ry + (row_h - 6.0) * 0.5),
                c.s(18.0),
                if is_focus {
                    pal.on_accent
                } else {
                    pal.accent_ink
                },
            );
        } else if app.has_update {
            ctx.shapes.circle(
                c.x(list_x + list_w - 22.0),
                c.y(ry + (row_h - 6.0) * 0.5),
                c.s(6.0),
                if is_focus {
                    pal.on_accent
                } else {
                    pal.accent_ink
                },
            );
        }
    }

    draw_scrollbar(
        c,
        pal,
        ctx.shapes,
        list_x + list_w + 10.0,
        top_y + 4.0,
        visible_rows as f32 * row_h - 14.0,
        scroll_first,
        visible_rows,
        count,
    );

    let right_x = list_x + list_w + 32.0;
    let right_w = (c.w - right_x - 36.0).max(200.0);
    let card_sz = right_w.min(308.0);
    let card_h = card_sz * 1.06;
    let card_x = right_x + (right_w - card_sz) * 0.5;
    let avail_h = (c.h - top_y - 84.0).max(card_h + 84.0);
    let card_y = top_y + ((avail_h - (card_h + 82.0)) * 0.35).max(4.0);
    let app = &shelf.apps[ctx.state.item_idx];
    let card_rect = c.rect(card_x, card_y, card_sz, card_h);
    ctx.shapes.soft_shadow(
        card_rect,
        ctx.state.config.corners,
        c.s(18.0),
        c.s(12.0),
        pal.dark,
    );
    draw_cover_card(
        c,
        pal,
        shelf,
        app,
        card_rect,
        ctx.state.config.corners,
        ctx.state.config.favorites.contains(&app.id),
        true,
        0.0,
        ctx.state.sheen_t,
        ctx.fonts,
        ctx.sprites,
        ctx.shapes,
        zh,
    );

    let now = unix_now();
    let info_y = card_y + card_h + 20.0;
    ctx.fonts.draw_centered(
        &format!(
            "{}  ·  v{}",
            platform_label(app.platform.as_deref(), zh),
            app.version
        ),
        c.x(right_x + right_w * 0.5),
        c.y(info_y),
        c.font(TypeRole::Body),
        Weight::Bold,
        pal.text_soft,
    );
    ctx.fonts.draw_centered(
        &relative_time(lang, app.last_played_at, now),
        c.x(right_x + right_w * 0.5),
        c.y(info_y + 36.0),
        c.font(TypeRole::Action),
        Weight::Regular,
        pal.text_dim,
    );
    let status_pill: Option<(&str, Rgba)> = if app.running {
        Some((pick(lang, "Running", "后台运行中"), pal.accent_ink))
    } else if app.has_update {
        Some((pick(lang, "Update Available", "有可用更新"), pal.accent_ink))
    } else if ctx.state.config.favorites.contains(&app.id) {
        Some((pick(lang, "Favorited", "已收藏"), pal.favorite))
    } else {
        None
    };
    if let Some((txt, fg)) = status_pill
        && info_y + 104.0 < c.h - 56.0
    {
        let sz = c.font(TypeRole::Badge);
        let pw = ctx.fonts.measure(txt, sz, Weight::Regular) / c.scale + 24.0;
        let px = right_x + (right_w - pw) * 0.5;
        let _ = draw_status_pill(
            c,
            pal,
            ctx.fonts,
            ctx.shapes,
            px,
            info_y + 72.0,
            txt,
            pal.surface,
            fg,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_cover_card(
    c: &Canvas,
    pal: &Palette,
    shelf: &Shelf,
    app: &AppItem,
    rect: rl::Rectangle,
    corners: Corners,
    is_fav: bool,
    is_focus: bool,
    dim_toward_ground: f32,
    sheen_t: f32,
    fonts: &FontBank,
    sprites: &mut SpriteBank,
    shapes: &mut ShapeAtlas,
    zh: bool,
) {
    let base_col = app
        .color
        .as_deref()
        .and_then(Rgba::from_hex)
        .unwrap_or(shelf.color);
    let hash = stable_hash(&app.id);
    let accent2 = secondary_tint(base_col, hash);
    let card_bg = if dim_toward_ground > 0.0 {
        base_col.mix(pal.ground, dim_toward_ground)
    } else {
        base_col
    };
    let radius = c.s(16.0);

    shapes.panel(
        rect,
        corners,
        radius,
        card_bg,
        Some((pal.hairline, c.px(1.5))),
    );

    let safe_pad = (radius * 0.72).max(c.s(8.0));

    if let Some(icon_tex) = sprites.app_icon(app.icon_path.as_deref()) {
        let src = rl::Rectangle {
            x: 0.0,
            y: 0.0,
            width: icon_tex.width as f32,
            height: icon_tex.height as f32,
        };
        let inner_w = (rect.width - safe_pad * 2.0).max(16.0);
        let top_h = (rect.height * 0.64 - safe_pad).max(16.0);
        let icon_side = inner_w.min(top_h).max(16.0);
        let ix = rect.x + (rect.width - icon_side) * 0.5;
        let iy = rect.y + safe_pad + (top_h - icon_side) * 0.45;
        let dest = rl::Rectangle {
            x: ix,
            y: iy,
            width: icon_side,
            height: icon_side,
        };
        let tint = if dim_toward_ground > 0.0 {
            Rgba::rgb(225, 225, 225)
        } else {
            Rgba::rgb(255, 255, 255)
        };
        sprites.record_quad();
        unsafe {
            rl::DrawTexturePro(
                icon_tex,
                src,
                dest,
                rl::Vector2 { x: 0.0, y: 0.0 },
                0.0,
                tint.into(),
            );
        }
        draw_card_title_band(c, pal, app, rect, corners, radius, 0.36, fonts, shapes, zh);
    } else {
        let shape_kind = hash % 3;
        let shape_col = accent2.with_alpha(if dim_toward_ground > 0.0 { 72 } else { 112 });
        match shape_kind {
            0 => {
                let disc_r = (rect.width * 0.24).min(rect.height * 0.22);
                shapes.circle(
                    rect.x + rect.width * 0.34,
                    rect.y + rect.height * 0.28,
                    disc_r,
                    shape_col,
                );
            }
            1 => {
                shapes.rounded_rect(
                    rl::Rectangle {
                        x: rect.x + safe_pad,
                        y: rect.y + rect.height * 0.17,
                        width: (rect.width - safe_pad * 2.0).max(1.0),
                        height: rect.height * 0.12,
                    },
                    c.s(6.0),
                    shape_col,
                );
                shapes.rounded_rect(
                    rl::Rectangle {
                        x: rect.x + safe_pad,
                        y: rect.y + rect.height * 0.33,
                        width: ((rect.width - safe_pad * 2.0) * 0.62).max(1.0),
                        height: rect.height * 0.055,
                    },
                    c.s(4.0),
                    shape_col,
                );
            }
            _ => {
                let big_r = (rect.width * 0.23).min(rect.height * 0.21);
                shapes.circle(
                    rect.x + rect.width * 0.72,
                    rect.y + rect.height * 0.27,
                    big_r,
                    shape_col,
                );
                shapes.circle(
                    rect.x + rect.width * 0.30,
                    rect.y + rect.height * 0.34,
                    big_r * 0.48,
                    shape_col.with_alpha(shape_col.a / 2),
                );
            }
        }

        let wm_sz = rect.width * 0.42;
        sprites.draw_still(
            &shelf.sprite_key,
            rl::Rectangle {
                x: rect.x + rect.width - wm_sz - safe_pad * 0.8,
                y: rect.y + safe_pad * 0.8,
                width: wm_sz,
                height: wm_sz,
            },
            Rgba::rgba(255, 255, 255, 118),
        );

        draw_card_title_band(c, pal, app, rect, corners, radius, 0.46, fonts, shapes, zh);
    }

    if is_focus && sheen_t < 1.0 {
        let inset = safe_pad;
        let inner_w = (rect.width - inset * 2.0).max(1.0);
        let sw = inner_w * 0.36;
        let sx = rect.x + inset + (inner_w - sw) * ease_out_cubic(sheen_t);
        let alpha = ((1.0 - sheen_t) * 64.0) as u8;
        shapes.sheen(
            rl::Rectangle {
                x: sx,
                y: rect.y + inset,
                width: sw,
                height: (rect.height - inset * 2.0).max(1.0),
            },
            Rgba::rgba(255, 255, 255, alpha),
        );
    }

    let badge_d = (rect.width * 0.15).clamp(20.0, 36.0);
    let mut bx = rect.x + badge_d * 0.5 + rect.width * 0.055;
    let by = rect.y + badge_d * 0.5 + rect.width * 0.055;
    if app.running {
        draw_badge_disc(shapes, bx, by, badge_d, pal);
        shapes.play_tri(bx + 1.0, by, badge_d * 0.46, pal.accent_ink);
        bx += badge_d + 6.0;
    }
    if app.has_update {
        draw_badge_disc(shapes, bx, by, badge_d, pal);
        shapes.up_arrow(bx, by, badge_d * 0.48, pal.accent_ink);
        bx += badge_d + 6.0;
    }
    if is_fav && !is_focus {
        draw_badge_disc(shapes, bx, by, badge_d, pal);
        shapes.heart(bx, by, badge_d * 0.54, pal.favorite);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_card_title_band(
    c: &Canvas,
    pal: &Palette,
    app: &AppItem,
    rect: rl::Rectangle,
    corners: Corners,
    radius: f32,
    height_frac: f32,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
    zh: bool,
) {
    let inset = c.px(2.0);
    let band_h = rect.height * height_frac;
    let band_rect = rl::Rectangle {
        x: rect.x + inset,
        y: rect.y + rect.height - band_h - inset,
        width: (rect.width - inset * 2.0).max(1.0),
        height: band_h,
    };
    shapes.panel(
        band_rect,
        corners,
        (radius - inset).max(0.0),
        Rgba::rgba(14, 16, 15, 210),
        None,
    );

    let pad_x = rect.width * 0.085;
    let title_sz = (rect.width * 0.148).clamp(18.0, 34.0);
    let max_lines = if height_frac < 0.40 { 2 } else { 3 };
    let lines = fonts.wrap_lines(
        app.display_name(zh),
        rect.width - pad_x * 2.0,
        title_sz,
        Weight::Bold,
    );
    let shown = lines.len().min(max_lines);
    let line_step = title_sz * 1.14;
    let text_bottom = rect.y + rect.height - rect.height * 0.105;
    let start_y = text_bottom - shown as f32 * line_step;
    for (li, line) in lines.iter().take(shown).enumerate() {
        fonts.draw(
            line,
            rect.x + pad_x,
            start_y + li as f32 * line_step,
            title_sz,
            Weight::Bold,
            Rgba::rgb(245, 244, 238),
        );
    }
    shapes.pill(
        rl::Rectangle {
            x: rect.x + pad_x,
            y: text_bottom + 4.0,
            width: rect.width * 0.24,
            height: (rect.height * 0.018).max(3.0),
        },
        pal.accent,
        None,
    );
}

fn draw_badge_disc(shapes: &mut ShapeAtlas, cx: f32, cy: f32, diam: f32, pal: &Palette) {
    shapes.circle(
        cx,
        cy + 2.0,
        diam * 0.5,
        Rgba::rgba(17, 19, 16, if pal.dark { 110 } else { 60 }),
    );
    shapes.circle(cx, cy, diam * 0.5, pal.surface);
}

// ---------------------------------------------------------------------------
// Modals: Setup Guide, Welcome + QR, Search, Shelf Manager, 6-Tab Menu,
// Theme Editor, Store Picks, Files, Saves, Storage, Downloads, Services,
// Permissions, App Details, Licenses
// ---------------------------------------------------------------------------

fn draw_setup_guide_modal(
    c: &Canvas,
    pal: &Palette,
    connect_error: Option<&str>,
    state: &AppState,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
) {
    let lang = state.lang();
    let f = draw_modal_shell(
        c,
        pal,
        state.config.corners,
        state.modal_t,
        shapes,
        (c.w - 64.0).min(944.0),
        (c.h - 84.0).min(656.0),
    );

    shapes.pill(
        c.rect(f.mx + 32.0, f.my + 24.0, 68.0, 8.0),
        pal.accent_ink,
        None,
    );
    fonts.draw(
        pick(lang, "Enable Shelf Launcher", "启用书架启动器"),
        c.x(f.mx + 32.0),
        c.y(f.my + 42.0),
        c.font(TypeRole::ScreenTitle),
        Weight::Bold,
        pal.text,
    );
    fonts.draw(
        pick(
            lang,
            "Opened directly without Gizlet OS host launcher permissions",
            "当前以普通应用方式打开，尚未接入质子 OS 主屏代理",
        ),
        c.x(f.mx + 32.0),
        c.y(f.my + 96.0),
        c.font(TypeRole::Body),
        Weight::Bold,
        pal.accent_ink,
    );

    let card_y = f.my + 140.0;
    let card_h = f.mh - 236.0;
    shapes.panel(
        c.rect(f.mx + 32.0, card_y, f.mw - 64.0, card_h),
        state.config.corners,
        c.s(16.0),
        pal.ground,
        Some((pal.edge, c.px(1.5))),
    );

    let mut ty = card_y + 18.0;
    let wrap_w = c.s(f.mw - 104.0);
    let body_px = c.font(TypeRole::Body);
    let body_u = c.font_u(TypeRole::Body);
    let lines = i18n::setup_guide_lines(lang, connect_error);
    for (idx, para) in lines.iter().enumerate() {
        let is_step = (2..=4).contains(&idx);
        let is_err = idx >= 6;
        let col = if is_err {
            pal.warning
        } else if is_step {
            pal.text
        } else {
            pal.text_soft
        };
        let wt = if is_step || idx == 1 {
            Weight::Bold
        } else {
            Weight::Regular
        };
        for line in fonts.wrap_lines(para, wrap_w, body_px, wt) {
            if ty + body_u > card_y + card_h - 10.0 {
                break;
            }
            fonts.draw(&line, c.x(f.mx + 52.0), c.y(ty), body_px, wt, col);
            ty += body_u + 8.0;
        }
        ty += if is_step { 5.0 } else { 10.0 };
    }

    let (a_g, b_g) = if state.profile.swap_ab {
        ("B", "A")
    } else {
        ("A", "B")
    };
    let btn_y = f.my + f.mh - 78.0;
    let btn_h = 54.0;
    let btn_px = c.font(TypeRole::Row);

    let back_txt = format!(
        "({b_g})  {}",
        pick(lang, "Return to Launcher", "返回系统主屏")
    );
    let back_w = (fonts.measure(&back_txt, btn_px, Weight::Bold) / c.scale + 44.0).max(240.0);
    let back_rect = c.rect(f.mx + 32.0, btn_y, back_w, btn_h);
    shapes.panel(
        back_rect,
        state.config.corners,
        c.s(27.0),
        pal.raised,
        Some((pal.edge, c.px(2.0))),
    );
    fonts.draw_centered(
        &back_txt,
        back_rect.x + back_rect.width * 0.5,
        back_rect.y + (back_rect.height - btn_px) * 0.48,
        btn_px,
        Weight::Bold,
        pal.text,
    );

    let demo_txt = format!(
        "({a_g})  {}",
        pick(lang, "Try Interactive Demo", "体验演示模式")
    );
    let demo_w = (fonts.measure(&demo_txt, btn_px, Weight::Bold) / c.scale + 48.0).max(268.0);
    let demo_rect = c.rect(f.mx + f.mw - 32.0 - demo_w, btn_y, demo_w, btn_h);
    shapes.panel(demo_rect, state.config.corners, c.s(27.0), pal.accent, None);
    fonts.draw_centered(
        &demo_txt,
        demo_rect.x + demo_rect.width * 0.5,
        demo_rect.y + (demo_rect.height - btn_px) * 0.48,
        btn_px,
        Weight::Bold,
        pal.on_accent,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_welcome_modal(
    c: &Canvas,
    pal: &Palette,
    state: &AppState,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
    qr: &mut QrCache,
    sprites: &mut SpriteBank,
) {
    let lang = state.lang();
    let f = draw_modal_shell(
        c,
        pal,
        state.config.corners,
        state.modal_t,
        shapes,
        (c.w - 64.0).min(944.0),
        (c.h - 84.0).min(656.0),
    );

    shapes.pill(
        c.rect(f.mx + 32.0, f.my + 24.0, 68.0, 8.0),
        pal.accent_ink,
        None,
    );
    fonts.draw(
        pick(lang, "Welcome to Shelf Launcher", "欢迎使用书架启动器"),
        c.x(f.mx + 32.0),
        c.y(f.my + 42.0),
        c.font(TypeRole::ScreenTitle),
        Weight::Bold,
        pal.text,
    );
    fonts.draw(
        pick(
            lang,
            "Built with ZyperOS's GPL-3.0 Design System & Animated System Art",
            "基于 ZyperOS 开源 GPL-3.0 设计体系与动画主机像素素材构建",
        ),
        c.x(f.mx + 32.0),
        c.y(f.my + 96.0),
        c.font(TypeRole::Body),
        Weight::Bold,
        pal.accent_ink,
    );

    let card_y = f.my + 130.0;
    let card_h = f.mh - 220.0;
    shapes.panel(
        c.rect(f.mx + 32.0, card_y, f.mw - 64.0, card_h),
        state.config.corners,
        c.s(16.0),
        pal.ground,
        Some((pal.edge, c.px(1.5))),
    );

    // Right QR code card inside content panel (baked single-quad texture = 4 vertices!)
    let qr_box_w = 198.0;
    let qr_box_h = 236.0;
    let qr_box_x = f.mx + f.mw - 48.0 - qr_box_w;
    let qr_box_y = card_y + (card_h - qr_box_h).max(16.0) * 0.5;
    shapes.panel(
        c.rect(qr_box_x, qr_box_y, qr_box_w, qr_box_h),
        state.config.corners,
        c.s(14.0),
        pal.surface,
        Some((pal.edge, c.px(1.5))),
    );
    let qr_side = 166.0;
    let qr_rect = c.rect(
        qr_box_x + (qr_box_w - qr_side) * 0.5,
        qr_box_y + 15.0,
        qr_side,
        qr_side,
    );
    if qr.draw("https://zyperos.com", qr_rect) {
        sprites.record_quad();
    }
    fonts.draw_centered(
        "zyperos.com",
        c.x(qr_box_x + qr_box_w * 0.5),
        c.y(qr_box_y + 194.0),
        c.font(TypeRole::Action),
        Weight::Bold,
        pal.accent_ink,
    );

    // Left text column beside QR
    let text_w_u = (qr_box_x - (f.mx + 50.0) - 20.0).max(360.0);
    let wrap_w = c.s(text_w_u);
    let body_px = c.font(TypeRole::Body);
    let body_u = c.font_u(TypeRole::Body);
    let mut ty = card_y + 14.0;
    for (idx, para) in i18n::welcome_lines(lang).iter().enumerate() {
        let is_link = idx == 2 || idx == 3;
        let col = if is_link {
            pal.accent_ink
        } else {
            pal.text_soft
        };
        let wt = if is_link {
            Weight::Bold
        } else {
            Weight::Regular
        };
        for line in fonts.wrap_lines(para, wrap_w, body_px, wt) {
            if ty + body_u > card_y + card_h - 8.0 {
                break;
            }
            fonts.draw(&line, c.x(f.mx + 50.0), c.y(ty), body_px, wt, col);
            ty += body_u + 5.0;
        }
        ty += if is_link { 3.0 } else { 7.0 };
    }

    let a_g = if state.profile.swap_ab { "B" } else { "A" };
    let cta_lbl = pick(lang, "Get Started", "开始使用");
    let cta_px = c.font(TypeRole::Row);
    let cta_txt = format!("({a_g})  {cta_lbl}");
    let cta_w = (fonts.measure(&cta_txt, cta_px, Weight::Bold) / c.scale + 48.0).max(230.0);
    let cta_rect = c.rect(f.mx + f.mw - 32.0 - cta_w, f.my + f.mh - 78.0, cta_w, 54.0);
    shapes.panel(cta_rect, state.config.corners, c.s(27.0), pal.accent, None);
    fonts.draw_centered(
        &cta_txt,
        cta_rect.x + cta_rect.width * 0.5,
        cta_rect.y + (cta_rect.height - cta_px) * 0.48,
        cta_px,
        Weight::Bold,
        pal.on_accent,
    );

    let note_txt = pick(
        lang,
        "GPL-3.0-only · Scan QR or open Menu > About",
        "GPL-3.0-only · 扫码访问或在「关于」查看声明",
    );
    let note_px = c.font(TypeRole::Action);
    let note_fit = fonts.fit_ellipsis(note_txt, c.s(f.mw - 84.0 - cta_w), note_px, Weight::Regular);
    fonts.draw(
        &note_fit,
        c.x(f.mx + 32.0),
        cta_rect.y + (cta_rect.height - note_px) * 0.48,
        note_px,
        Weight::Regular,
        pal.text_dim,
    );
}

// ---------------------------------------------------------------------------
// Quick Search & A–Z Filter Modal (`Modal::Search`)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn draw_search_modal(
    c: &Canvas,
    pal: &Palette,
    filter_idx: usize,
    row: usize,
    state: &mut AppState,
    dt: f32,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
) {
    let lang = state.lang();
    let zh = lang.is_zh();
    let f = draw_modal_shell(
        c,
        pal,
        state.config.corners,
        state.modal_t,
        shapes,
        (c.w - 64.0).min(944.0),
        (c.h - 84.0).min(660.0),
    );

    let matches: Vec<AppItem> = state
        .search_matches(filter_idx)
        .into_iter()
        .cloned()
        .collect();
    fonts.draw(
        pick(lang, "Quick Search", "快速检索"),
        c.x(f.mx + 32.0),
        c.y(f.my + 22.0),
        c.font(TypeRole::ScreenTitle),
        Weight::Bold,
        pal.text,
    );
    let cnt_str = if matches.is_empty() {
        pick(lang, "0 matches", "0 个匹配").to_string()
    } else {
        let sel_n = row.min(matches.len() - 1) + 1;
        if lang.is_zh() {
            format!("{sel_n} / {}  ·  {} 个匹配", matches.len(), matches.len())
        } else {
            format!("{sel_n} / {}  ·  {} matches", matches.len(), matches.len())
        }
    };
    fonts.draw_right(
        &cnt_str,
        c.x(f.mx + f.mw - 32.0),
        c.y(f.my + 32.0),
        c.font(TypeRole::Body),
        Weight::Regular,
        pal.text_dim,
    );

    // Natural left-aligned sliding 12-slot A–Z letter ribbon with populated cues + `‹` / `›`.
    let rib_y = f.my + 80.0;
    let rib_h = 46.0;
    let rib_x = f.mx + 28.0;
    let rib_w = f.mw - 56.0;
    shapes.panel(
        c.rect(rib_x, rib_y, rib_w, rib_h),
        state.config.corners,
        c.s(14.0),
        pal.ground,
        Some((pal.edge, c.px(1.5))),
    );

    let total_f = SEARCH_FILTERS.len();
    let vis_slots = 12usize.min(total_f);
    let half = vis_slots / 2;
    let win_start = filter_idx
        .saturating_sub(half)
        .min(total_f.saturating_sub(vis_slots));
    let has_left = win_start > 0;
    let has_right = win_start + vis_slots < total_f;
    let arrow_pad = 24.0;
    let inner_x = rib_x + arrow_pad;
    let inner_w = rib_w - arrow_pad * 2.0;
    let slot_w = inner_w / vis_slots as f32;
    let act_px = c.font(TypeRole::Action);

    if has_left {
        fonts.draw_centered(
            "‹",
            c.x(rib_x + 12.0),
            c.y(rib_y) + (c.s(rib_h) - act_px) * 0.44,
            act_px,
            Weight::Bold,
            pal.text_dim,
        );
    }
    if has_right {
        fonts.draw_centered(
            "›",
            c.x(rib_x + rib_w - 12.0),
            c.y(rib_y) + (c.s(rib_h) - act_px) * 0.44,
            act_px,
            Weight::Bold,
            pal.text_dim,
        );
    }

    for s in 0..vis_slots {
        let idx = win_start + s;
        let is_cur = idx == filter_idx;
        let has_items = is_cur || state.search_slot_has_matches(idx);
        let sx = inner_x + s as f32 * slot_w;
        let label = match SEARCH_FILTERS[idx] {
            "All" => pick(lang, "All", "全部"),
            "Fav" => pick(lang, "Fav", "收藏"),
            other => other,
        };
        if is_cur {
            shapes.panel(
                c.rect(sx + 2.0, rib_y + 4.0, slot_w - 4.0, rib_h - 8.0),
                state.config.corners,
                c.s(10.0),
                pal.accent,
                None,
            );
        } else if has_items && idx >= 2 {
            // Subtle populated-letter dot cue so users spot letters with apps instantly.
            shapes.circle(
                c.x(sx + slot_w * 0.5),
                c.y(rib_y + rib_h - 5.5),
                c.s(2.4).max(1.5),
                pal.accent_ink.with_alpha(180),
            );
        }
        let col = if is_cur {
            pal.on_accent
        } else if has_items {
            pal.text_soft
        } else {
            pal.text_dim.with_alpha(105)
        };
        fonts.draw_centered(
            label,
            c.x(sx + slot_w * 0.5),
            c.y(rib_y) + (c.s(rib_h) - act_px) * 0.45,
            act_px,
            if is_cur {
                Weight::Bold
            } else {
                Weight::Regular
            },
            col,
        );
    }

    // Matching app list
    let list_y = rib_y + rib_h + 16.0;
    let row_h = 62.0;
    let max_vis = ((f.mh - 210.0) / row_h).floor().max(4.0) as usize;
    if matches.is_empty() {
        fonts.draw_centered(
            pick(lang, "No apps match this filter", "该筛选下暂无应用"),
            c.x(f.mx + f.mw * 0.5),
            c.y(list_y + 110.0),
            c.font(TypeRole::SectionHead),
            Weight::Regular,
            pal.text_dim,
        );
    } else {
        let sel_idx = row.min(matches.len() - 1);
        let first = if sel_idx >= max_vis {
            sel_idx - max_vis + 1
        } else {
            0
        };
        let sb_pad = if matches.len() > max_vis { 14.0 } else { 0.0 };
        let anim_slot = glide_row_slot(state, sel_idx.saturating_sub(first), dt);
        shapes.panel(
            c.rect(
                f.mx + 28.0,
                list_y + anim_slot * row_h,
                f.mw - 56.0 - sb_pad,
                row_h - 6.0,
            ),
            state.config.corners,
            c.s(14.0),
            pal.accent,
            None,
        );
        let row_px = c.font(TypeRole::Row);
        let meta_px = c.font(TypeRole::Action);
        for slot in 0..max_vis {
            let idx = first + slot;
            let Some(app) = matches.get(idx) else { break };
            let selected = idx == sel_idx;
            let ry = list_y + slot as f32 * row_h;
            let rrect = c.rect(f.mx + 28.0, ry, f.mw - 56.0 - sb_pad, row_h - 6.0);
            let fg = if selected {
                pal.on_accent
            } else {
                pal.text_soft
            };
            let mut tx = f.mx + 46.0;
            if state.config.favorites.contains(&app.id) {
                shapes.heart(
                    c.x(tx + 9.0),
                    rrect.y + rrect.height * 0.5,
                    c.s(20.0),
                    if selected {
                        pal.on_accent
                    } else {
                        pal.favorite
                    },
                );
                tx += 28.0;
            }
            let right_meta = format!(
                "{} · v{}",
                platform_label(app.platform.as_deref(), zh),
                app.version
            );
            let right_w = fonts.measure(&right_meta, meta_px, Weight::Regular) / c.scale + 24.0;
            let max_name_w = c.s((f.mx + f.mw - 46.0 - sb_pad - right_w - tx).max(120.0));
            let text_y = rrect.y + (rrect.height - row_px) * 0.48;
            if selected {
                fonts.draw_marquee(
                    app.display_name(zh),
                    c.x(tx),
                    text_y,
                    max_name_w,
                    row_px,
                    Weight::Bold,
                    fg,
                    state.focus_age,
                );
            } else {
                let fit =
                    fonts.fit_ellipsis(app.display_name(zh), max_name_w, row_px, Weight::Regular);
                fonts.draw(&fit, c.x(tx), text_y, row_px, Weight::Regular, fg);
            }
            fonts.draw_right(
                &right_meta,
                c.x(f.mx + f.mw - 46.0 - sb_pad),
                rrect.y + (rrect.height - meta_px) * 0.48,
                meta_px,
                Weight::Regular,
                if selected {
                    pal.on_accent
                } else {
                    pal.text_dim
                },
            );
        }
        draw_scrollbar(
            c,
            pal,
            shapes,
            f.mx + f.mw - 24.0,
            list_y + 4.0,
            max_vis as f32 * row_h - 14.0,
            first,
            max_vis,
            matches.len(),
        );
    }

    let (a_g, b_g) = if state.profile.swap_ab {
        ("B", "A")
    } else {
        ("A", "B")
    };
    let mfy = f.my + f.mh - 52.0;
    let mut hx = f.mx + 28.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        b_g,
        pick(lang, "Close", "关闭"),
        false,
        false,
    ) + 16.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        "< >",
        pick(lang, "Letter", "字母"),
        true,
        false,
    ) + 16.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        "L1/R1",
        pick(lang, "Jump", "快跳"),
        true,
        false,
    ) + 16.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        "Y",
        pick(lang, "Fav", "收藏"),
        false,
        false,
    ) + 16.0;
    let _ = draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        a_g,
        pick(lang, "Launch", "启动"),
        false,
        true,
    );
}

// ---------------------------------------------------------------------------
// Shelf Manager Modal (`Modal::ShelfManager`)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn draw_shelf_manager_modal(
    c: &Canvas,
    pal: &Palette,
    row: usize,
    state: &mut AppState,
    dt: f32,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
) {
    let lang = state.lang();
    let zh = lang.is_zh();
    let f = draw_modal_shell(
        c,
        pal,
        state.config.corners,
        state.modal_t,
        shapes,
        (c.w - 64.0).min(944.0),
        (c.h - 84.0).min(660.0),
    );

    fonts.draw(
        pick(lang, "Manage Shelves", "管理书架排序与显隐"),
        c.x(f.mx + 32.0),
        c.y(f.my + 22.0),
        c.font(TypeRole::ScreenTitle),
        Weight::Bold,
        pal.text,
    );
    shapes.rect(c.rect(f.mx + 28.0, f.my + 78.0, f.mw - 56.0, 2.0), pal.edge);

    let all = state.all_shelves_for_manager();
    let list_y = f.my + 92.0;
    let row_h = 62.0;
    let max_vis = ((f.mh - 166.0) / row_h).floor().max(4.0) as usize;
    let sel_idx = row.min(all.len().saturating_sub(1));
    let first = if sel_idx >= max_vis {
        sel_idx - max_vis + 1
    } else {
        0
    };
    if !all.is_empty() {
        fonts.draw_right(
            &format!("{} / {}", sel_idx + 1, all.len()),
            c.x(f.mx + f.mw - 32.0),
            c.y(f.my + 32.0),
            c.font(TypeRole::Body),
            Weight::Regular,
            pal.text_dim,
        );
    }
    let sb_pad = if all.len() > max_vis { 14.0 } else { 0.0 };
    if !all.is_empty() {
        let anim_slot = glide_row_slot(state, sel_idx.saturating_sub(first), dt);
        shapes.panel(
            c.rect(
                f.mx + 28.0,
                list_y + anim_slot * row_h,
                f.mw - 56.0 - sb_pad,
                row_h - 6.0,
            ),
            state.config.corners,
            c.s(14.0),
            pal.accent,
            None,
        );
    }
    let row_px = c.font(TypeRole::Row);
    let val_px = c.font(TypeRole::Body);

    for slot in 0..max_vis {
        let idx = first + slot;
        let Some(shelf) = all.get(idx) else { break };
        let selected = idx == sel_idx;
        let hidden = state.config.is_shelf_hidden(&shelf.key);
        let ry = list_y + slot as f32 * row_h;
        let rrect = c.rect(f.mx + 28.0, ry, f.mw - 56.0 - sb_pad, row_h - 6.0);
        let fg = if selected {
            pal.on_accent
        } else if hidden {
            pal.text_dim
        } else {
            pal.text_soft
        };
        let label = format!(
            "{}.  {}  ({})",
            idx + 1,
            shelf.full_name(zh),
            shelf.apps.len()
        );
        let fit = fonts.fit_ellipsis(&label, c.s(f.mw - 240.0 - sb_pad), row_px, Weight::Bold);
        fonts.draw(
            &fit,
            c.x(f.mx + 46.0),
            rrect.y + (rrect.height - row_px) * 0.48,
            row_px,
            if selected {
                Weight::Bold
            } else {
                Weight::Regular
            },
            fg,
        );
        let status = if hidden {
            pick(lang, "Hidden", "已隐藏")
        } else {
            pick(lang, "Shown", "显示")
        };
        fonts.draw_right(
            status,
            c.x(f.mx + f.mw - 46.0 - sb_pad),
            rrect.y + (rrect.height - val_px) * 0.48,
            val_px,
            Weight::Bold,
            if selected {
                pal.on_accent
            } else if hidden {
                pal.text_dim
            } else {
                pal.accent_ink
            },
        );
    }
    draw_scrollbar(
        c,
        pal,
        shapes,
        f.mx + f.mw - 24.0,
        list_y + 4.0,
        max_vis as f32 * row_h - 14.0,
        first,
        max_vis,
        all.len(),
    );

    let (a_g, b_g) = if state.profile.swap_ab {
        ("B", "A")
    } else {
        ("A", "B")
    };
    let mfy = f.my + f.mh - 52.0;
    let mut hx = f.mx + 28.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        b_g,
        pick(lang, "Back", "返回"),
        false,
        false,
    ) + 18.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        a_g,
        pick(lang, "Show/Hide", "显隐"),
        false,
        true,
    ) + 18.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        "< >",
        pick(lang, "Move", "排序"),
        true,
        false,
    ) + 18.0;
    let _ = draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        "Y",
        pick(lang, "Reset", "重置"),
        false,
        false,
    );
}

// ---------------------------------------------------------------------------
// 6-Tab Menu Modal (`Modal::Menu`)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn draw_menu_modal(
    c: &Canvas,
    pal: &Palette,
    tab: MenuTab,
    row: usize,
    state: &mut AppState,
    dt: f32,
    host: &HostClient,
    audio: &AudioEngine,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
) {
    let lang = state.lang();
    let f = draw_modal_shell(
        c,
        pal,
        state.config.corners,
        state.modal_t,
        shapes,
        (c.w - 64.0).min(944.0),
        (c.h - 84.0).min(660.0),
    );

    // Tab bar with L1 / R1 pill glyphs (always Lexend per `DESIGN.md` §4)
    let tab_y = f.my + 22.0;
    let badge_px = c.font(TypeRole::Badge);
    let l1_r = c.rect(f.mx + 24.0, tab_y + 2.0, 50.0, 34.0);
    shapes.pill(l1_r, pal.raised, Some((pal.edge, c.px(1.5))));
    fonts.draw_mark_centered(
        "L1",
        l1_r.x + l1_r.width * 0.5,
        l1_r.y + (l1_r.height - badge_px) * 0.48,
        badge_px,
        Weight::Bold,
        pal.text_soft,
    );
    let r1_r = c.rect(f.mx + f.mw - 74.0, tab_y + 2.0, 50.0, 34.0);
    shapes.pill(r1_r, pal.raised, Some((pal.edge, c.px(1.5))));
    fonts.draw_mark_centered(
        "R1",
        r1_r.x + r1_r.width * 0.5,
        r1_r.y + (r1_r.height - badge_px) * 0.48,
        badge_px,
        Weight::Bold,
        pal.text_soft,
    );

    let tabs_x0 = f.mx + 84.0;
    let tabs_w = f.mw - 168.0;
    let slot_w = tabs_w / MenuTab::ALL.len() as f32;
    let tab_px = c.font(TypeRole::Action);
    for (ti, t) in MenuTab::ALL.iter().enumerate() {
        let active = *t == tab;
        let tcx = tabs_x0 + (ti as f32 + 0.5) * slot_w;
        fonts.draw_centered(
            t.label(lang),
            c.x(tcx),
            c.y(tab_y + 3.0),
            tab_px,
            if active {
                Weight::Bold
            } else {
                Weight::Regular
            },
            if active { pal.text } else { pal.text_dim },
        );
    }
    // Gliding active tab underline pill (`anim_menu_tab`)
    let bar_cx = tabs_x0 + (state.anim_menu_tab + 0.5) * slot_w;
    shapes.pill(
        c.rect(bar_cx - 28.0, tab_y + 42.0, 56.0, 6.0),
        pal.accent_ink,
        None,
    );

    shapes.rect(
        c.rect(f.mx + 24.0, tab_y + 56.0, f.mw - 48.0, 2.0),
        pal.edge,
    );

    let rows = state.menu_rows(tab, host, audio);
    let list_y = tab_y + 70.0;
    let row_h = 64.0;
    let max_vis = ((f.mh - 160.0) / row_h).floor().max(4.0) as usize;
    let sel_row = row.min(rows.len().saturating_sub(1));
    let first = if sel_row >= max_vis {
        sel_row - max_vis + 1
    } else {
        0
    };
    let sb_pad = if rows.len() > max_vis { 14.0 } else { 0.0 };
    if let Some(sel_item) = rows.get(sel_row) {
        let anim_slot = glide_row_slot(state, sel_row.saturating_sub(first), dt);
        let fill = if sel_item.destructive {
            pal.warning
        } else {
            pal.accent
        };
        shapes.panel(
            c.rect(
                f.mx + 24.0,
                list_y + anim_slot * row_h,
                f.mw - 48.0 - sb_pad,
                row_h - 6.0,
            ),
            state.config.corners,
            c.s(14.0),
            fill,
            None,
        );
    }
    let row_px = c.font(TypeRole::Row);
    let val_px = c.font(TypeRole::Body);

    for slot in 0..max_vis {
        let idx = first + slot;
        let Some(item) = rows.get(idx) else { break };
        let selected = idx == sel_row;
        let ry = list_y + slot as f32 * row_h;
        let rrect = c.rect(f.mx + 24.0, ry, f.mw - 48.0 - sb_pad, row_h - 6.0);
        let fg = if selected {
            if item.destructive {
                Rgba::rgb(245, 244, 238)
            } else {
                pal.on_accent
            }
        } else if !item.enabled {
            pal.text_dim
        } else if item.destructive {
            pal.warning
        } else {
            pal.text_soft
        };
        let val_fg = if selected {
            fg
        } else if !item.enabled {
            pal.text_dim
        } else {
            pal.text
        };

        let right_edge_u = f.mx + f.mw - 44.0 - sb_pad;
        let widget = item.widget(state);
        let right_reserve_u = match widget {
            MenuWidget::Toggle(on) => {
                draw_toggle_pill(
                    c,
                    pal,
                    shapes,
                    right_edge_u,
                    rrect.y + rrect.height * 0.5,
                    on,
                    selected,
                    item.enabled,
                );
                72.0
            }
            MenuWidget::Meter(pct) => {
                let pct_txt = format!("{pct}%");
                let pct_w = (fonts.measure(&pct_txt, val_px, Weight::Bold) / c.scale).max(58.0);
                fonts.draw_right(
                    &pct_txt,
                    c.x(right_edge_u),
                    rrect.y + (rrect.height - val_px) * 0.48,
                    val_px,
                    Weight::Bold,
                    val_fg,
                );
                draw_inline_meter(
                    c,
                    pal,
                    shapes,
                    right_edge_u - pct_w - 14.0,
                    rrect.y + rrect.height * 0.5,
                    pct,
                    selected,
                    item.enabled,
                );
                pct_w + 132.0
            }
            MenuWidget::Text => {
                let val_fit =
                    fonts.fit_ellipsis(&item.value, c.s(f.mw * 0.42), val_px, Weight::Bold);
                let val_w_u = fonts.measure(&val_fit, val_px, Weight::Bold) / c.scale;
                fonts.draw_right(
                    &val_fit,
                    c.x(right_edge_u),
                    rrect.y + (rrect.height - val_px) * 0.48,
                    val_px,
                    Weight::Bold,
                    val_fg,
                );
                val_w_u
            }
        };

        let lbl_fit = fonts.fit_ellipsis(
            &item.label,
            c.s((f.mw - 108.0 - sb_pad - right_reserve_u).max(160.0)),
            row_px,
            if selected {
                Weight::Bold
            } else {
                Weight::Regular
            },
        );
        fonts.draw(
            &lbl_fit,
            c.x(f.mx + 44.0),
            rrect.y + (rrect.height - row_px) * 0.48,
            row_px,
            if selected {
                Weight::Bold
            } else {
                Weight::Regular
            },
            fg,
        );
    }
    draw_scrollbar(
        c,
        pal,
        shapes,
        f.mx + f.mw - 20.0,
        list_y + 4.0,
        max_vis as f32 * row_h - 14.0,
        first,
        max_vis,
        rows.len(),
    );

    let mfy = f.my + f.mh - 52.0;
    let (a_g, b_g) = if state.profile.swap_ab {
        ("B", "A")
    } else {
        ("A", "B")
    };
    let mut hx = f.mx + 28.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        b_g,
        pick(lang, "Close", "关闭"),
        false,
        false,
    ) + 20.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        a_g,
        pick(lang, "Select", "确认"),
        false,
        true,
    ) + 20.0;
    let _ = draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        "< >",
        pick(lang, "Adjust", "调节"),
        true,
        false,
    );
    if !rows.is_empty() {
        let act_px = c.font(TypeRole::Action);
        fonts.draw_right(
            &format!("{} / {}", row.min(rows.len() - 1) + 1, rows.len()),
            c.x(f.mx + f.mw - 28.0),
            c.y(mfy) + (c.s(34.0) - act_px) * 0.48,
            act_px,
            Weight::Regular,
            pal.text_dim,
        );
    }
}

// ---------------------------------------------------------------------------
// Store Picks Modal (`Modal::StorePicks`)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn draw_store_picks_modal(
    c: &Canvas,
    pal: &Palette,
    row: usize,
    state: &mut AppState,
    dt: f32,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
) {
    let lang = state.lang();
    let f = draw_modal_shell(
        c,
        pal,
        state.config.corners,
        state.modal_t,
        shapes,
        (c.w - 64.0).min(944.0),
        (c.h - 84.0).min(660.0),
    );

    fonts.draw(
        pick(lang, "Gizlet Store Picks", "质子商店精选"),
        c.x(f.mx + 32.0),
        c.y(f.my + 22.0),
        c.font(TypeRole::ScreenTitle),
        Weight::Bold,
        pal.text,
    );
    let store_sub =
        if matches!(state.store.state, StoreLoadState::Ready) && !state.store.picks.is_empty() {
            format!(
                "{} / {}  ·  {}",
                row.min(state.store.picks.len() - 1) + 1,
                state.store.picks.len(),
                pick(lang, "Public Catalog", "公开商店目录")
            )
        } else {
            pick(lang, "Public Catalog", "公开商店目录").to_string()
        };
    fonts.draw_right(
        &store_sub,
        c.x(f.mx + f.mw - 32.0),
        c.y(f.my + 32.0),
        c.font(TypeRole::Action),
        Weight::Regular,
        pal.text_dim,
    );
    shapes.rect(c.rect(f.mx + 28.0, f.my + 78.0, f.mw - 56.0, 2.0), pal.edge);

    match &state.store.state {
        StoreLoadState::Idle | StoreLoadState::Loading => {
            fonts.draw_centered(
                pick(
                    lang,
                    "Loading Gizlet Store catalog…",
                    "正在加载质子商店目录…",
                ),
                c.x(f.mx + f.mw * 0.5),
                c.y(f.my + f.mh * 0.46),
                c.font(TypeRole::SectionHead),
                Weight::Regular,
                pal.text_soft,
            );
        }
        StoreLoadState::Error(err) => {
            fonts.draw_centered(
                pick(lang, "Unable to reach Gizlet Store", "无法连接质子商店"),
                c.x(f.mx + f.mw * 0.5),
                c.y(f.my + f.mh * 0.40),
                c.font(TypeRole::SectionHead),
                Weight::Bold,
                pal.warning,
            );
            fonts.draw_centered(
                &fonts.fit_ellipsis(
                    err,
                    c.s(f.mw - 100.0),
                    c.font(TypeRole::Body),
                    Weight::Regular,
                ),
                c.x(f.mx + f.mw * 0.5),
                c.y(f.my + f.mh * 0.50),
                c.font(TypeRole::Body),
                Weight::Regular,
                pal.text_dim,
            );
        }
        StoreLoadState::Ready => {
            let picks = &state.store.picks;
            if picks.is_empty() {
                fonts.draw_centered(
                    pick(lang, "No Store entries found", "暂无商店推荐"),
                    c.x(f.mx + f.mw * 0.5),
                    c.y(f.my + f.mh * 0.46),
                    c.font(TypeRole::SectionHead),
                    Weight::Regular,
                    pal.text_dim,
                );
            } else {
                let sel = row.min(picks.len() - 1);
                let list_y = f.my + 92.0;
                let row_h = 62.0;
                let max_vis = ((f.mh - 266.0) / row_h).floor().max(3.0) as usize;
                let first = if sel >= max_vis { sel - max_vis + 1 } else { 0 };
                let sb_pad = if picks.len() > max_vis { 14.0 } else { 0.0 };
                let row_px = c.font(TypeRole::Row);
                let val_px = c.font(TypeRole::Action);

                let anim_slot = glide_slot(
                    &mut state.anim_row_slot,
                    &mut state.anim_row_snap,
                    sel - first,
                    dt,
                );
                shapes.panel(
                    c.rect(
                        f.mx + 28.0,
                        list_y + anim_slot * row_h,
                        f.mw - 56.0 - sb_pad,
                        row_h - 6.0,
                    ),
                    state.config.corners,
                    c.s(14.0),
                    pal.accent,
                    None,
                );

                for slot in 0..max_vis {
                    let idx = first + slot;
                    let Some(item) = picks.get(idx) else { break };
                    let selected = idx == sel;
                    let ry = list_y + slot as f32 * row_h;
                    let rrect = c.rect(f.mx + 28.0, ry, f.mw - 56.0 - sb_pad, row_h - 6.0);
                    let swatch = item
                        .color
                        .as_deref()
                        .and_then(Rgba::from_hex)
                        .unwrap_or(pal.accent_ink);
                    shapes.circle(
                        c.x(f.mx + 50.0),
                        rrect.y + rrect.height * 0.5,
                        c.s(9.0),
                        if selected { pal.on_accent } else { swatch },
                    );
                    let fg = if selected {
                        pal.on_accent
                    } else {
                        pal.text_soft
                    };
                    let meta = format!("{} · v{}", item.category, item.version);
                    let mw_u = fonts.measure(&meta, val_px, Weight::Regular) / c.scale + 24.0;
                    let name_fit = fonts.fit_ellipsis(
                        item.display_name(lang),
                        c.s((f.mw - 130.0 - sb_pad - mw_u).max(160.0)),
                        row_px,
                        if selected {
                            Weight::Bold
                        } else {
                            Weight::Regular
                        },
                    );
                    fonts.draw(
                        &name_fit,
                        c.x(f.mx + 72.0),
                        rrect.y + (rrect.height - row_px) * 0.48,
                        row_px,
                        if selected {
                            Weight::Bold
                        } else {
                            Weight::Regular
                        },
                        fg,
                    );
                    fonts.draw_right(
                        &meta,
                        c.x(f.mx + f.mw - 46.0 - sb_pad),
                        rrect.y + (rrect.height - val_px) * 0.48,
                        val_px,
                        Weight::Regular,
                        if selected {
                            pal.on_accent
                        } else {
                            pal.text_dim
                        },
                    );
                }
                draw_scrollbar(
                    c,
                    pal,
                    shapes,
                    f.mx + f.mw - 24.0,
                    list_y + 4.0,
                    max_vis as f32 * row_h - 14.0,
                    first,
                    max_vis,
                    picks.len(),
                );

                // Selected pick description box above footer
                let desc_y = f.my + f.mh - 166.0;
                shapes.panel(
                    c.rect(f.mx + 28.0, desc_y, f.mw - 56.0, 96.0),
                    state.config.corners,
                    c.s(14.0),
                    pal.ground,
                    Some((pal.edge, c.px(1.5))),
                );
                let cur = &picks[sel];
                let body_px = c.font(TypeRole::Body);
                let body_u = c.font_u(TypeRole::Body);
                let desc_lines = fonts.wrap_lines(
                    cur.display_desc(lang),
                    c.s(f.mw - 96.0),
                    body_px,
                    Weight::Regular,
                );
                for (li, line) in desc_lines.iter().take(2).enumerate() {
                    fonts.draw(
                        line,
                        c.x(f.mx + 46.0),
                        c.y(desc_y + 14.0 + li as f32 * (body_u + 8.0)),
                        body_px,
                        Weight::Regular,
                        pal.text_soft,
                    );
                }
            }
        }
    }

    let (a_g, b_g) = if state.profile.swap_ab {
        ("B", "A")
    } else {
        ("A", "B")
    };
    let mfy = f.my + f.mh - 52.0;
    let mut hx = f.mx + 28.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        b_g,
        pick(lang, "Back", "返回"),
        false,
        false,
    ) + 20.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        "X",
        pick(lang, "Refresh", "刷新"),
        false,
        false,
    ) + 20.0;
    let _ = draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        a_g,
        pick(lang, "Open in Store", "在商店查看"),
        false,
        true,
    );
}

// ---------------------------------------------------------------------------
// External Files & .gzl Installer Modal (`Modal::Files`, `fs.external`)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn draw_files_modal(
    c: &Canvas,
    pal: &Palette,
    vol_idx: usize,
    path: &[String],
    row: usize,
    confirm_rm: bool,
    state: &mut AppState,
    dt: f32,
    host: &HostClient,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
) {
    let lang = state.lang();
    let f = draw_modal_shell(
        c,
        pal,
        state.config.corners,
        state.modal_t,
        shapes,
        (c.w - 64.0).min(944.0),
        (c.h - 84.0).min(660.0),
    );

    fonts.draw(
        pick(lang, "External Files", "外置存储管理"),
        c.x(f.mx + 32.0),
        c.y(f.my + 22.0),
        c.font(TypeRole::ScreenTitle),
        Weight::Bold,
        pal.text,
    );

    if let Some(vol) = state.ext_volumes.get(vol_idx) {
        let free_str = vol.free_bytes.map(format_bytes).unwrap_or_default();
        let vol_label = if free_str.is_empty() {
            vol.id.to_uppercase()
        } else {
            format!(
                "{} · {} {}",
                vol.id.to_uppercase(),
                free_str,
                pick(lang, "free", "可用")
            )
        };
        fonts.draw_right(
            &vol_label,
            c.x(f.mx + f.mw - 32.0),
            c.y(f.my + 32.0),
            c.font(TypeRole::Body),
            Weight::Bold,
            pal.accent_ink,
        );
    }

    // Breadcrumb & volume bar
    let bar_y = f.my + 76.0;
    shapes.panel(
        c.rect(f.mx + 28.0, bar_y, f.mw - 56.0, 42.0),
        state.config.corners,
        c.s(12.0),
        pal.ground,
        Some((pal.edge, c.px(1.5))),
    );
    let crumb = if let Some(vol) = state.ext_volumes.get(vol_idx) {
        if path.is_empty() {
            format!("{}/", vol.id)
        } else {
            format!("{}/{}/", vol.id, path.join("/"))
        }
    } else {
        pick(
            lang,
            "No removable storage mounted",
            "未检测到外置存储卡或 U 盘",
        )
        .into()
    };
    let act_px = c.font(TypeRole::Action);
    fonts.draw(
        &fonts.fit_ellipsis(&crumb, c.s(f.mw - 100.0), act_px, Weight::Bold),
        c.x(f.mx + 44.0),
        c.y(bar_y) + (c.s(42.0) - act_px) * 0.48,
        act_px,
        Weight::Bold,
        pal.text_soft,
    );

    let list_y = bar_y + 54.0;
    if let Some(err) = &state.ext_error {
        draw_modal_notice(c, pal, &f, list_y, err, true, fonts);
    } else if state.ext_volumes.is_empty() {
        draw_modal_notice(
            c,
            pal,
            &f,
            list_y,
            pick(
                lang,
                "Insert a TF2 SD card or USB drive to browse files and install .gzl packages.",
                "插入 TF2 存储卡或 U 盘后，即可查看目录或直接安装本地 .gzl 安装包。",
            ),
            false,
            fonts,
        );
    } else if state.ext_entries.is_empty() {
        draw_modal_notice(
            c,
            pal,
            &f,
            list_y,
            pick(
                lang,
                "Folder is empty · Press Y to create NewFolder",
                "当前文件夹为空 · 按 Y 可新建文件夹",
            ),
            false,
            fonts,
        );
    } else {
        let row_h = 62.0;
        let max_vis = ((f.mh - 208.0) / row_h).floor().max(4.0) as usize;
        let sel = row.min(state.ext_entries.len() - 1);
        let first = if sel >= max_vis { sel - max_vis + 1 } else { 0 };
        let sb_pad = if state.ext_entries.len() > max_vis {
            14.0
        } else {
            0.0
        };
        let row_px = c.font(TypeRole::Row);
        let val_px = c.font(TypeRole::Action);

        let fill = if confirm_rm { pal.warning } else { pal.accent };
        let anim_slot = glide_slot(
            &mut state.anim_row_slot,
            &mut state.anim_row_snap,
            sel - first,
            dt,
        );
        shapes.panel(
            c.rect(
                f.mx + 28.0,
                list_y + anim_slot * row_h,
                f.mw - 56.0 - sb_pad,
                row_h - 6.0,
            ),
            state.config.corners,
            c.s(14.0),
            fill,
            None,
        );

        for slot in 0..max_vis {
            let idx = first + slot;
            let Some(entry) = state.ext_entries.get(idx) else {
                break;
            };
            let selected = idx == sel;
            let ry = list_y + slot as f32 * row_h;
            let rrect = c.rect(f.mx + 28.0, ry, f.mw - 56.0 - sb_pad, row_h - 6.0);
            let fg = if selected {
                if confirm_rm {
                    Rgba::rgb(245, 244, 238)
                } else {
                    pal.on_accent
                }
            } else {
                pal.text_soft
            };
            let prefix = if entry.is_dir() {
                "[DIR]  "
            } else if entry.is_gzl() {
                "[GZL]  "
            } else {
                ""
            };
            let right_txt = if entry.is_dir() {
                "›".into()
            } else if entry.is_gzl() {
                let sz = entry.size.map(format_bytes).unwrap_or_default();
                format!("{} · {sz}", pick(lang, "Install", "安装"))
            } else {
                entry
                    .size
                    .map(format_bytes)
                    .unwrap_or_else(|| entry.kind.clone())
            };
            let rw_u = fonts.measure(&right_txt, val_px, Weight::Bold) / c.scale + 24.0;
            let title = format!("{prefix}{}", entry.name);
            let fit = fonts.fit_ellipsis(
                &title,
                c.s((f.mw - 108.0 - sb_pad - rw_u).max(160.0)),
                row_px,
                if selected {
                    Weight::Bold
                } else {
                    Weight::Regular
                },
            );
            fonts.draw(
                &fit,
                c.x(f.mx + 46.0),
                rrect.y + (rrect.height - row_px) * 0.48,
                row_px,
                if selected {
                    Weight::Bold
                } else {
                    Weight::Regular
                },
                fg,
            );
            fonts.draw_right(
                &right_txt,
                c.x(f.mx + f.mw - 46.0 - sb_pad),
                rrect.y + (rrect.height - val_px) * 0.48,
                val_px,
                Weight::Bold,
                if selected {
                    fg
                } else if entry.is_gzl() {
                    pal.accent_ink
                } else {
                    pal.text_dim
                },
            );
        }
        draw_scrollbar(
            c,
            pal,
            shapes,
            f.mx + f.mw - 24.0,
            list_y + 4.0,
            max_vis as f32 * row_h - 14.0,
            first,
            max_vis,
            state.ext_entries.len(),
        );
    }

    let (a_g, b_g) = if state.profile.swap_ab {
        ("B", "A")
    } else {
        ("A", "B")
    };
    let mfy = f.my + f.mh - 52.0;
    let mut hx = f.mx + 28.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        b_g,
        pick(lang, "Back", "返回"),
        false,
        false,
    ) + 16.0;
    if state.ext_volumes.len() > 1 {
        hx += draw_key_hint(
            c,
            pal,
            fonts,
            shapes,
            hx,
            mfy,
            "L1/R1",
            pick(lang, "Drive", "切盘"),
            true,
            false,
        ) + 16.0;
    }
    if host.can("fs.external") {
        hx += draw_key_hint(
            c,
            pal,
            fonts,
            shapes,
            hx,
            mfy,
            "Y",
            pick(lang, "Mkdir", "新建"),
            false,
            false,
        ) + 16.0;
        hx += draw_key_hint(
            c,
            pal,
            fonts,
            shapes,
            hx,
            mfy,
            "X",
            pick(lang, "Del", "删除"),
            false,
            false,
        ) + 16.0;
    }
    let _ = draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        a_g,
        pick(lang, "Open/Install", "打开/安装"),
        false,
        true,
    );
}

// ---------------------------------------------------------------------------
// Save Vault Modal (`Modal::Saves`, `saves.manage`)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn draw_saves_modal(
    c: &Canvas,
    pal: &Palette,
    row: usize,
    confirm_clear: bool,
    state: &mut AppState,
    dt: f32,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
) {
    let lang = state.lang();
    let f = draw_modal_shell(
        c,
        pal,
        state.config.corners,
        state.modal_t,
        shapes,
        (c.w - 64.0).min(944.0),
        (c.h - 84.0).min(660.0),
    );

    fonts.draw(
        pick(lang, "Save Vault", "存档保险箱"),
        c.x(f.mx + 32.0),
        c.y(f.my + 22.0),
        c.font(TypeRole::ScreenTitle),
        Weight::Bold,
        pal.text,
    );
    let saves_sub = if state.saves_list.is_empty() {
        "/home/backups/*.zip".to_string()
    } else {
        format!(
            "{} / {}  ·  /home/backups/*.zip",
            row.min(state.saves_list.len() - 1) + 1,
            state.saves_list.len()
        )
    };
    fonts.draw_right(
        &saves_sub,
        c.x(f.mx + f.mw - 32.0),
        c.y(f.my + 32.0),
        c.font(TypeRole::Action),
        Weight::Regular,
        pal.text_dim,
    );
    shapes.rect(c.rect(f.mx + 28.0, f.my + 78.0, f.mw - 56.0, 2.0), pal.edge);

    let list_y = f.my + 92.0;
    if let Some(err) = &state.saves_error {
        draw_modal_notice(c, pal, &f, list_y, err, true, fonts);
    } else if state.saves_list.is_empty() {
        draw_modal_notice(
            c,
            pal,
            &f,
            list_y,
            pick(
                lang,
                "No app save data found in this profile.",
                "当前档案下暂无应用存档。",
            ),
            false,
            fonts,
        );
    } else {
        let row_h = 62.0;
        let max_vis = ((f.mh - 166.0) / row_h).floor().max(4.0) as usize;
        let sel = row.min(state.saves_list.len() - 1);
        let first = if sel >= max_vis { sel - max_vis + 1 } else { 0 };
        let sb_pad = if state.saves_list.len() > max_vis {
            14.0
        } else {
            0.0
        };
        let row_px = c.font(TypeRole::Row);
        let val_px = c.font(TypeRole::Action);

        let fill = if confirm_clear {
            pal.warning
        } else {
            pal.accent
        };
        let anim_slot = glide_slot(
            &mut state.anim_row_slot,
            &mut state.anim_row_snap,
            sel - first,
            dt,
        );
        shapes.panel(
            c.rect(
                f.mx + 28.0,
                list_y + anim_slot * row_h,
                f.mw - 56.0 - sb_pad,
                row_h - 6.0,
            ),
            state.config.corners,
            c.s(14.0),
            fill,
            None,
        );

        for slot in 0..max_vis {
            let idx = first + slot;
            let Some(entry) = state.saves_list.get(idx) else {
                break;
            };
            let selected = idx == sel;
            let ry = list_y + slot as f32 * row_h;
            let rrect = c.rect(f.mx + 28.0, ry, f.mw - 56.0 - sb_pad, row_h - 6.0);
            let fg = if selected {
                if confirm_clear {
                    Rgba::rgb(245, 244, 238)
                } else {
                    pal.on_accent
                }
            } else {
                pal.text_soft
            };
            let right_txt = if lang.is_zh() {
                format!("{} · {} 个文件", format_bytes(entry.bytes), entry.files)
            } else {
                format!("{} · {} files", format_bytes(entry.bytes), entry.files)
            };
            let rw_u = fonts.measure(&right_txt, val_px, Weight::Bold) / c.scale + 24.0;
            let display_name = state
                .raw_apps
                .iter()
                .find(|a| a.id == entry.app_id)
                .map(|a| a.display_name(lang.is_zh()))
                .unwrap_or(&entry.name);
            let fit = fonts.fit_ellipsis(
                display_name,
                c.s((f.mw - 108.0 - sb_pad - rw_u).max(160.0)),
                row_px,
                if selected {
                    Weight::Bold
                } else {
                    Weight::Regular
                },
            );
            fonts.draw(
                &fit,
                c.x(f.mx + 46.0),
                rrect.y + (rrect.height - row_px) * 0.48,
                row_px,
                if selected {
                    Weight::Bold
                } else {
                    Weight::Regular
                },
                fg,
            );
            fonts.draw_right(
                &right_txt,
                c.x(f.mx + f.mw - 46.0 - sb_pad),
                rrect.y + (rrect.height - val_px) * 0.48,
                val_px,
                Weight::Bold,
                if selected { fg } else { pal.text_dim },
            );
        }
        draw_scrollbar(
            c,
            pal,
            shapes,
            f.mx + f.mw - 24.0,
            list_y + 4.0,
            max_vis as f32 * row_h - 14.0,
            first,
            max_vis,
            state.saves_list.len(),
        );
    }

    let (a_g, b_g) = if state.profile.swap_ab {
        ("B", "A")
    } else {
        ("A", "B")
    };
    let mfy = f.my + f.mh - 52.0;
    let mut hx = f.mx + 28.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        b_g,
        pick(lang, "Back", "返回"),
        false,
        false,
    ) + 18.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        a_g,
        pick(lang, "Export", "备份"),
        false,
        true,
    ) + 18.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        "Y",
        pick(lang, "Restore", "恢复"),
        false,
        false,
    ) + 18.0;
    let _ = draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        "X",
        pick(lang, "Clear", "清空"),
        false,
        false,
    );
}

// ---------------------------------------------------------------------------
// Storage & Package Manager Modal (`Modal::Storage`, `packages.manage`)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn draw_storage_modal(
    c: &Canvas,
    pal: &Palette,
    row: usize,
    confirm_uninstall: bool,
    state: &mut AppState,
    dt: f32,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
) {
    let lang = state.lang();
    let f = draw_modal_shell(
        c,
        pal,
        state.config.corners,
        state.modal_t,
        shapes,
        (c.w - 64.0).min(944.0),
        (c.h - 84.0).min(660.0),
    );

    fonts.draw(
        pick(lang, "Storage & Packages", "存储空间与卸载管理"),
        c.x(f.mx + 32.0),
        c.y(f.my + 22.0),
        c.font(TypeRole::ScreenTitle),
        Weight::Bold,
        pal.text,
    );
    if let Some(info) = &state.storage_info
        && !info.apps.is_empty()
    {
        fonts.draw_right(
            &format!("{} / {}", row.min(info.apps.len() - 1) + 1, info.apps.len()),
            c.x(f.mx + f.mw - 32.0),
            c.y(f.my + 32.0),
            c.font(TypeRole::Body),
            Weight::Regular,
            pal.text_dim,
        );
    }
    shapes.rect(c.rect(f.mx + 28.0, f.my + 78.0, f.mw - 56.0, 2.0), pal.edge);

    if let Some(err) = &state.storage_error {
        draw_modal_notice(c, pal, &f, f.my + 96.0, err, true, fonts);
    } else if let Some(info) = &state.storage_info {
        // Storage usage bar card
        let bar_y = f.my + 92.0;
        let bar_h = 84.0;
        shapes.panel(
            c.rect(f.mx + 28.0, bar_y, f.mw - 56.0, bar_h),
            state.config.corners,
            c.s(14.0),
            pal.ground,
            Some((pal.edge, c.px(1.5))),
        );
        let total = info.data_total.unwrap_or(0);
        let free = info.data_free.unwrap_or(0);
        let used = total.saturating_sub(free);
        let ratio = if total > 0 {
            (used as f32 / total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let rt_bytes: u64 = info.runtimes.iter().map(|r| r.bytes).sum();
        let summary_l = if lang.is_zh() {
            format!(
                "系统数据区：可用 {} / 总计 {}",
                format_bytes(free),
                format_bytes(total)
            )
        } else {
            format!(
                "Data: {} free / {} total",
                format_bytes(free),
                format_bytes(total)
            )
        };
        let summary_r = if rt_bytes > 0 {
            format!(
                "{} {}",
                pick(lang, "Runtimes", "运行时"),
                format_bytes(rt_bytes)
            )
        } else {
            format!("{} apps", info.apps.len())
        };
        let act_px = c.font(TypeRole::Action);
        fonts.draw(
            &summary_l,
            c.x(f.mx + 46.0),
            c.y(bar_y + 14.0),
            act_px,
            Weight::Bold,
            pal.text,
        );
        fonts.draw_right(
            &summary_r,
            c.x(f.mx + f.mw - 46.0),
            c.y(bar_y + 14.0),
            act_px,
            Weight::Regular,
            pal.text_dim,
        );
        // Progress track & fill
        let track_w = f.mw - 92.0;
        shapes.pill(
            c.rect(f.mx + 46.0, bar_y + 54.0, track_w, 14.0),
            pal.track,
            None,
        );
        shapes.pill(
            c.rect(f.mx + 46.0, bar_y + 54.0, (track_w * ratio).max(16.0), 14.0),
            if ratio > 0.88 {
                pal.warning
            } else {
                pal.accent_ink
            },
            None,
        );

        let list_y = bar_y + bar_h + 14.0;
        let row_h = 60.0;
        let max_vis = ((f.mh - 262.0) / row_h).floor().max(3.0) as usize;
        if !info.apps.is_empty() {
            let sel = row.min(info.apps.len() - 1);
            let first = if sel >= max_vis { sel - max_vis + 1 } else { 0 };
            let sb_pad = if info.apps.len() > max_vis { 14.0 } else { 0.0 };
            let row_px = c.font(TypeRole::Row);
            let val_px = c.font(TypeRole::Body);
            let fill = if confirm_uninstall {
                pal.warning
            } else {
                pal.accent
            };
            let anim_slot = glide_slot(
                &mut state.anim_row_slot,
                &mut state.anim_row_snap,
                sel - first,
                dt,
            );
            shapes.panel(
                c.rect(
                    f.mx + 28.0,
                    list_y + anim_slot * row_h,
                    f.mw - 56.0 - sb_pad,
                    row_h - 6.0,
                ),
                state.config.corners,
                c.s(14.0),
                fill,
                None,
            );

            for slot in 0..max_vis {
                let idx = first + slot;
                let Some(pkg) = info.apps.get(idx) else { break };
                let selected = idx == sel;
                let ry = list_y + slot as f32 * row_h;
                let rrect = c.rect(f.mx + 28.0, ry, f.mw - 56.0 - sb_pad, row_h - 6.0);
                let fg = if selected {
                    if confirm_uninstall {
                        Rgba::rgb(245, 244, 238)
                    } else {
                        pal.on_accent
                    }
                } else {
                    pal.text_soft
                };
                let name = state.app_display_name(&pkg.id);
                let sz = format_bytes(pkg.bytes);
                let fit = fonts.fit_ellipsis(
                    &name,
                    c.s(f.mw - 240.0 - sb_pad),
                    row_px,
                    if selected {
                        Weight::Bold
                    } else {
                        Weight::Regular
                    },
                );
                fonts.draw(
                    &fit,
                    c.x(f.mx + 46.0),
                    rrect.y + (rrect.height - row_px) * 0.48,
                    row_px,
                    if selected {
                        Weight::Bold
                    } else {
                        Weight::Regular
                    },
                    fg,
                );
                fonts.draw_right(
                    &sz,
                    c.x(f.mx + f.mw - 46.0 - sb_pad),
                    rrect.y + (rrect.height - val_px) * 0.48,
                    val_px,
                    Weight::Bold,
                    if selected { fg } else { pal.text_dim },
                );
            }
            draw_scrollbar(
                c,
                pal,
                shapes,
                f.mx + f.mw - 24.0,
                list_y + 4.0,
                max_vis as f32 * row_h - 14.0,
                first,
                max_vis,
                info.apps.len(),
            );
        }
    }

    let (a_g, b_g) = if state.profile.swap_ab {
        ("B", "A")
    } else {
        ("A", "B")
    };
    let mfy = f.my + f.mh - 52.0;
    let mut hx = f.mx + 28.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        b_g,
        pick(lang, "Back", "返回"),
        false,
        false,
    ) + 18.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        a_g,
        pick(lang, "Details", "详情"),
        false,
        true,
    ) + 18.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        "X",
        pick(lang, "Uninstall", "卸载"),
        false,
        false,
    ) + 18.0;
    let _ = draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        "Y",
        pick(lang, "Refresh", "刷新"),
        false,
        false,
    );
}

// ---------------------------------------------------------------------------
// Downloads Queue Modal (`Modal::Downloads`)
// ---------------------------------------------------------------------------

fn draw_downloads_modal(
    c: &Canvas,
    pal: &Palette,
    row: usize,
    state: &AppState,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
) {
    let lang = state.lang();
    let f = draw_modal_shell(
        c,
        pal,
        state.config.corners,
        state.modal_t,
        shapes,
        (c.w - 64.0).min(944.0),
        (c.h - 84.0).min(660.0),
    );

    fonts.draw(
        pick(lang, "Downloads Queue", "下载队列"),
        c.x(f.mx + 32.0),
        c.y(f.my + 22.0),
        c.font(TypeRole::ScreenTitle),
        Weight::Bold,
        pal.text,
    );
    shapes.rect(c.rect(f.mx + 28.0, f.my + 78.0, f.mw - 56.0, 2.0), pal.edge);

    let list_y = f.my + 96.0;
    if state.downloads.is_empty() {
        draw_modal_notice(
            c,
            pal,
            &f,
            list_y,
            pick(
                lang,
                "No active Store downloads right now. Press A to open Gizlet Store.",
                "当前没有正在进行的商店下载任务。按 A 可打开质子商店。",
            ),
            false,
            fonts,
        );
    } else {
        let row_h = 74.0;
        let max_vis = ((f.mh - 172.0) / row_h).floor().max(3.0) as usize;
        let sel = row.min(state.downloads.len() - 1);
        let first = if sel >= max_vis { sel - max_vis + 1 } else { 0 };
        let sb_pad = if state.downloads.len() > max_vis {
            14.0
        } else {
            0.0
        };
        let row_px = c.font(TypeRole::Row);
        let act_px = c.font(TypeRole::Action);

        for slot in 0..max_vis {
            let idx = first + slot;
            let Some(job) = state.downloads.get(idx) else {
                break;
            };
            let selected = idx == sel;
            let ry = list_y + slot as f32 * row_h;
            let rrect = c.rect(f.mx + 28.0, ry, f.mw - 56.0 - sb_pad, row_h - 8.0);
            if selected {
                shapes.panel(rrect, state.config.corners, c.s(14.0), pal.accent, None);
            } else {
                shapes.panel(
                    rrect,
                    state.config.corners,
                    c.s(14.0),
                    pal.ground,
                    Some((pal.edge, c.px(1.5))),
                );
            }
            let fg = if selected { pal.on_accent } else { pal.text };
            fonts.draw(
                &fonts.fit_ellipsis(&job.name, c.s(f.mw - 260.0 - sb_pad), row_px, Weight::Bold),
                c.x(f.mx + 46.0),
                c.y(ry + 10.0),
                row_px,
                Weight::Bold,
                fg,
            );
            let status_txt = match (job.stage.as_deref(), job.percent()) {
                (Some("downloading"), Some(p)) => {
                    format!("{} {p}%", pick(lang, "Downloading", "下载中"))
                }
                (Some("unpacking"), Some(p)) => {
                    format!("{} {p}%", pick(lang, "Unpacking", "解压中"))
                }
                (Some("installing"), _) => pick(lang, "Installing…", "安装中…").into(),
                _ if job.active => pick(lang, "Active", "进行中").into(),
                _ => pick(lang, "Queued", "排队中").into(),
            };
            fonts.draw_right(
                &status_txt,
                c.x(f.mx + f.mw - 46.0 - sb_pad),
                c.y(ry + 14.0),
                act_px,
                Weight::Bold,
                fg,
            );
            if let Some(pct) = job.percent() {
                let tw = f.mw - 92.0 - sb_pad;
                shapes.pill(
                    c.rect(f.mx + 46.0, ry + 48.0, tw, 8.0),
                    if selected {
                        pal.on_accent.with_alpha(60)
                    } else {
                        pal.track
                    },
                    None,
                );
                shapes.pill(
                    c.rect(
                        f.mx + 46.0,
                        ry + 48.0,
                        (tw * pct as f32 / 100.0).max(8.0),
                        8.0,
                    ),
                    if selected {
                        pal.on_accent
                    } else {
                        pal.accent_ink
                    },
                    None,
                );
            }
        }
        draw_scrollbar(
            c,
            pal,
            shapes,
            f.mx + f.mw - 24.0,
            list_y + 4.0,
            max_vis as f32 * row_h - 14.0,
            first,
            max_vis,
            state.downloads.len(),
        );
    }

    let (a_g, b_g) = if state.profile.swap_ab {
        ("B", "A")
    } else {
        ("A", "B")
    };
    let mfy = f.my + f.mh - 52.0;
    let mut hx = f.mx + 28.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        b_g,
        pick(lang, "Back", "返回"),
        false,
        false,
    ) + 18.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        "Y",
        pick(lang, "Refresh", "刷新"),
        false,
        false,
    ) + 18.0;
    if !state.downloads.is_empty() {
        let _ = draw_key_hint(
            c,
            pal,
            fonts,
            shapes,
            hx,
            mfy,
            "X",
            pick(lang, "Cancel Job", "取消下载"),
            false,
            true,
        );
    } else {
        let _ = draw_key_hint(
            c,
            pal,
            fonts,
            shapes,
            hx,
            mfy,
            a_g,
            pick(lang, "Open Store", "打开商店"),
            false,
            true,
        );
    }
}

// ---------------------------------------------------------------------------
// Background Services Modal (`Modal::Services`)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn draw_services_modal(
    c: &Canvas,
    pal: &Palette,
    row: usize,
    state: &mut AppState,
    dt: f32,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
) {
    let lang = state.lang();
    let zh = lang.is_zh();
    let f = draw_modal_shell(
        c,
        pal,
        state.config.corners,
        state.modal_t,
        shapes,
        (c.w - 64.0).min(944.0),
        (c.h - 84.0).min(660.0),
    );

    fonts.draw(
        pick(lang, "Background Services", "后台服务状态"),
        c.x(f.mx + 32.0),
        c.y(f.my + 22.0),
        c.font(TypeRole::ScreenTitle),
        Weight::Bold,
        pal.text,
    );
    shapes.rect(c.rect(f.mx + 28.0, f.my + 78.0, f.mw - 56.0, 2.0), pal.edge);

    let svcs: Vec<AppItem> = state.installed_services().into_iter().cloned().collect();
    let list_y = f.my + 94.0;
    if svcs.is_empty() {
        draw_modal_notice(
            c,
            pal,
            &f,
            list_y,
            pick(
                lang,
                "No background services installed.",
                "暂未安装后台服务。",
            ),
            false,
            fonts,
        );
    } else {
        let row_h = 62.0;
        let max_vis = ((f.mh - 166.0) / row_h).floor().max(4.0) as usize;
        let sel = row.min(svcs.len() - 1);
        let first = if sel >= max_vis { sel - max_vis + 1 } else { 0 };
        let sb_pad = if svcs.len() > max_vis { 14.0 } else { 0.0 };
        let row_px = c.font(TypeRole::Row);
        let val_px = c.font(TypeRole::Body);
        let anim_slot = glide_slot(
            &mut state.anim_row_slot,
            &mut state.anim_row_snap,
            sel - first,
            dt,
        );
        shapes.panel(
            c.rect(
                f.mx + 28.0,
                list_y + anim_slot * row_h,
                f.mw - 56.0 - sb_pad,
                row_h - 6.0,
            ),
            state.config.corners,
            c.s(14.0),
            pal.accent,
            None,
        );

        for slot in 0..max_vis {
            let idx = first + slot;
            let Some(svc) = svcs.get(idx) else { break };
            let selected = idx == sel;
            let ry = list_y + slot as f32 * row_h;
            let rrect = c.rect(f.mx + 28.0, ry, f.mw - 56.0 - sb_pad, row_h - 6.0);
            let fg = if selected {
                pal.on_accent
            } else {
                pal.text_soft
            };
            let title = format!("{}  v{}", svc.display_name(zh), svc.version);
            fonts.draw(
                &fonts.fit_ellipsis(&title, c.s(f.mw - 250.0 - sb_pad), row_px, Weight::Bold),
                c.x(f.mx + 46.0),
                rrect.y + (rrect.height - row_px) * 0.48,
                row_px,
                if selected {
                    Weight::Bold
                } else {
                    Weight::Regular
                },
                fg,
            );
            let status = if svc.running {
                pick(lang, "Running ›", "运行中 ›")
            } else {
                pick(lang, "Stopped ›", "已停止 ›")
            };
            fonts.draw_right(
                status,
                c.x(f.mx + f.mw - 46.0 - sb_pad),
                rrect.y + (rrect.height - val_px) * 0.48,
                val_px,
                Weight::Bold,
                if selected {
                    pal.on_accent
                } else if svc.running {
                    pal.accent_ink
                } else {
                    pal.text_dim
                },
            );
        }
        draw_scrollbar(
            c,
            pal,
            shapes,
            f.mx + f.mw - 24.0,
            list_y + 4.0,
            max_vis as f32 * row_h - 14.0,
            first,
            max_vis,
            svcs.len(),
        );
    }

    let (a_g, b_g) = if state.profile.swap_ab {
        ("B", "A")
    } else {
        ("A", "B")
    };
    let mfy = f.my + f.mh - 52.0;
    let mut hx = f.mx + 28.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        b_g,
        pick(lang, "Back", "返回"),
        false,
        false,
    ) + 18.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        "Y",
        pick(lang, "System Services", "系统服务页"),
        false,
        false,
    ) + 18.0;
    let _ = draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        a_g,
        pick(lang, "Service Details", "服务详情"),
        false,
        true,
    );
}

// ---------------------------------------------------------------------------
// Permissions Status Modal (`Modal::Permissions`)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn draw_permissions_modal(
    c: &Canvas,
    pal: &Palette,
    row: usize,
    state: &mut AppState,
    dt: f32,
    host: &HostClient,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
) {
    let lang = state.lang();
    let f = draw_modal_shell(
        c,
        pal,
        state.config.corners,
        state.modal_t,
        shapes,
        (c.w - 64.0).min(944.0),
        (c.h - 84.0).min(660.0),
    );

    fonts.draw(
        pick(lang, "Host Proxy Permissions", "主机代理权限状态"),
        c.x(f.mx + 32.0),
        c.y(f.my + 22.0),
        c.font(TypeRole::ScreenTitle),
        Weight::Bold,
        pal.text,
    );
    let sel = row.min(ALL_PERMISSIONS.len() - 1);
    let mode_lbl = format!(
        "{} / {}  ·  {} · {}",
        sel + 1,
        ALL_PERMISSIONS.len(),
        host.mode(),
        state.profile.name
    );
    fonts.draw_right(
        &mode_lbl,
        c.x(f.mx + f.mw - 32.0),
        c.y(f.my + 32.0),
        c.font(TypeRole::Action),
        Weight::Regular,
        pal.text_dim,
    );
    shapes.rect(c.rect(f.mx + 28.0, f.my + 78.0, f.mw - 56.0, 2.0), pal.edge);

    let list_y = f.my + 90.0;
    let row_h = 60.0;
    let max_vis = ((f.mh - 160.0) / row_h).floor().max(4.0) as usize;
    let first = if sel >= max_vis { sel - max_vis + 1 } else { 0 };
    let sb_pad = if ALL_PERMISSIONS.len() > max_vis {
        14.0
    } else {
        0.0
    };
    let row_px = c.font(TypeRole::Row);
    let val_px = c.font(TypeRole::Action);

    let anim_slot = glide_slot(
        &mut state.anim_row_slot,
        &mut state.anim_row_snap,
        sel - first,
        dt,
    );
    shapes.panel(
        c.rect(
            f.mx + 28.0,
            list_y + anim_slot * row_h,
            f.mw - 56.0 - sb_pad,
            row_h - 6.0,
        ),
        state.config.corners,
        c.s(14.0),
        pal.accent,
        None,
    );

    for slot in 0..max_vis {
        let idx = first + slot;
        let Some(&(perm, en_lbl, zh_lbl)) = ALL_PERMISSIONS.get(idx) else {
            break;
        };
        let selected = idx == sel;
        let granted = host.can(perm);
        let ry = list_y + slot as f32 * row_h;
        let rrect = c.rect(f.mx + 28.0, ry, f.mw - 56.0 - sb_pad, row_h - 6.0);
        let fg = if selected {
            pal.on_accent
        } else {
            pal.text_soft
        };
        let label = format!("{}  ({perm})", pick(lang, en_lbl, zh_lbl));
        fonts.draw(
            &fonts.fit_ellipsis(&label, c.s(f.mw - 240.0 - sb_pad), row_px, Weight::Regular),
            c.x(f.mx + 44.0),
            rrect.y + (rrect.height - row_px) * 0.48,
            row_px,
            if selected {
                Weight::Bold
            } else {
                Weight::Regular
            },
            fg,
        );
        let badge = if granted {
            pick(lang, "Granted", "已授权")
        } else if host.kids_mode() {
            pick(lang, "Kids Lock", "儿童限制")
        } else {
            pick(lang, "Off", "未开启")
        };
        fonts.draw_right(
            badge,
            c.x(f.mx + f.mw - 44.0 - sb_pad),
            rrect.y + (rrect.height - val_px) * 0.48,
            val_px,
            Weight::Bold,
            if selected {
                pal.on_accent
            } else if granted {
                pal.accent_ink
            } else {
                pal.warning
            },
        );
    }
    draw_scrollbar(
        c,
        pal,
        shapes,
        f.mx + f.mw - 24.0,
        list_y + 4.0,
        max_vis as f32 * row_h - 14.0,
        first,
        max_vis,
        ALL_PERMISSIONS.len(),
    );

    let (a_g, b_g) = if state.profile.swap_ab {
        ("B", "A")
    } else {
        ("A", "B")
    };
    let mfy = f.my + f.mh - 52.0;
    let mut hx = f.mx + 28.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        b_g,
        pick(lang, "Back", "返回"),
        false,
        false,
    ) + 20.0;
    let _ = draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        a_g,
        pick(lang, "Configure in System Details", "前往系统详情配置权限"),
        false,
        true,
    );
}

fn draw_modal_notice(
    c: &Canvas,
    pal: &Palette,
    f: &ModalFrame,
    start_y: f32,
    text: &str,
    is_warning: bool,
    fonts: &FontBank,
) {
    let body_px = c.font(TypeRole::Body);
    let body_u = c.font_u(TypeRole::Body);
    let lines = fonts.wrap_lines(text, c.s(f.mw - 120.0), body_px, Weight::Regular);
    let total_h = lines.len() as f32 * (body_u + 10.0);
    let y0 = start_y + ((f.mh - (start_y - f.my) - 70.0 - total_h) * 0.45).max(20.0);
    for (i, line) in lines.iter().enumerate() {
        fonts.draw_centered(
            line,
            c.x(f.mx + f.mw * 0.5),
            c.y(y0 + i as f32 * (body_u + 10.0)),
            body_px,
            if is_warning {
                Weight::Bold
            } else {
                Weight::Regular
            },
            if is_warning {
                pal.warning
            } else {
                pal.text_soft
            },
        );
    }
}

// ---------------------------------------------------------------------------
// Live Dual Theme Preview Editor (`Modal::ThemeEditor`)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn draw_theme_editor_modal(
    c: &Canvas,
    pal: &Palette,
    row: usize,
    state: &mut AppState,
    dt: f32,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
) {
    let lang = state.lang();
    let f = draw_modal_shell(
        c,
        pal,
        state.config.corners,
        state.modal_t,
        shapes,
        (c.w - 64.0).min(944.0),
        (c.h - 82.0).min(684.0),
    );

    fonts.draw(
        pick(lang, "Theme & Appearance", "主题与外观预览"),
        c.x(f.mx + 32.0),
        c.y(f.my + 18.0),
        c.font(TypeRole::ScreenTitle),
        Weight::Bold,
        pal.text,
    );

    let prev_y = f.my + 68.0;
    let prev_gap = 22.0;
    let prev_w = (f.mw - 64.0 - prev_gap) * 0.5;
    let prev_h = 164.0;
    let light_pal = Palette::compute(
        false,
        state.config.accent,
        state.config.light_tone,
        state.config.dark_tone,
    );
    let dark_pal = Palette::compute(
        true,
        state.config.accent,
        state.config.light_tone,
        state.config.dark_tone,
    );
    draw_mini_preview(
        c,
        f.mx + 32.0,
        prev_y,
        prev_w,
        prev_h,
        &light_pal,
        state.config.corners,
        state.config.highlight,
        pick(lang, "Light Preview", "浅色预览"),
        lang,
        fonts,
        shapes,
    );
    draw_mini_preview(
        c,
        f.mx + 32.0 + prev_w + prev_gap,
        prev_y,
        prev_w,
        prev_h,
        &dark_pal,
        state.config.corners,
        state.config.highlight,
        pick(lang, "Dark Preview", "深色预览"),
        lang,
        fonts,
        shapes,
    );

    let list_y = prev_y + prev_h + 12.0;
    let row_h = 58.0;
    let row_px = c.font(TypeRole::Row);
    let val_px = c.font(TypeRole::Body);
    let anim_slot = glide_slot(
        &mut state.anim_row_slot,
        &mut state.anim_row_snap,
        row.min(ThemeRowKind::ALL.len() - 1),
        dt,
    );
    shapes.panel(
        c.rect(
            f.mx + 24.0,
            list_y + anim_slot * row_h,
            f.mw - 48.0,
            row_h - 6.0,
        ),
        state.config.corners,
        c.s(13.0),
        pal.accent,
        None,
    );

    for (i, &kind) in ThemeRowKind::ALL.iter().enumerate() {
        let selected = i == row;
        let ry = list_y + i as f32 * row_h;
        let rrect = c.rect(f.mx + 24.0, ry, f.mw - 48.0, row_h - 6.0);
        let (lbl, val) = theme_row_label_value(kind, &state.config, lang);
        let fg = if selected {
            pal.on_accent
        } else {
            pal.text_soft
        };
        let val_fg = if selected { pal.on_accent } else { pal.text };
        fonts.draw(
            lbl,
            c.x(f.mx + 42.0),
            rrect.y + (rrect.height - row_px) * 0.48,
            row_px,
            if selected {
                Weight::Bold
            } else {
                Weight::Regular
            },
            fg,
        );

        let mut right_edge = f.mx + f.mw - 42.0;
        if kind == ThemeRowKind::Accent {
            let sw_rect = c.rect(right_edge - 26.0, ry + 12.0, 26.0, 26.0);
            shapes.pill(
                sw_rect,
                state.config.accent.fill(),
                Some((pal.ink, c.px(1.5))),
            );
            right_edge -= 36.0;
        }
        fonts.draw_right(
            val,
            c.x(right_edge),
            rrect.y + (rrect.height - val_px) * 0.48,
            val_px,
            Weight::Bold,
            val_fg,
        );
    }

    let mfy = f.my + f.mh - 50.0;
    let b_g = if state.profile.swap_ab { "A" } else { "B" };
    let mut hx = f.mx + 28.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        b_g,
        pick(lang, "Back", "返回"),
        false,
        false,
    ) + 22.0;
    let _ = draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        mfy,
        "< >",
        pick(lang, "Change", "切换"),
        true,
        true,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_mini_preview(
    c: &Canvas,
    ux: f32,
    uy: f32,
    uw: f32,
    uh: f32,
    p: &Palette,
    corners: Corners,
    highlight: HighlightStyle,
    caption: &str,
    lang: Lang,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
) {
    let frame = c.rect(ux, uy, uw, uh);
    shapes.panel(
        frame,
        corners,
        c.s(14.0),
        p.ground,
        Some((p.edge, c.px(2.0))),
    );

    let mini_px = c.font(TypeRole::Mini);
    fonts.draw_mark(
        "10:08",
        c.x(ux + 16.0),
        c.y(uy + 10.0),
        mini_px,
        Weight::Bold,
        p.text_soft,
    );
    fonts.draw_right(
        caption,
        c.x(ux + uw - 16.0),
        c.y(uy + 10.0),
        mini_px,
        Weight::Regular,
        p.text_dim,
    );

    let card_w = 68.0;
    let card_h = 66.0;
    let gap = 16.0;
    let total_w = card_w * 3.0 + gap * 2.0;
    let start_x = ux + (uw - total_w) * 0.5;
    let cy = uy + 37.0;
    let sample_colors = [
        Rgba::rgb(0x4e, 0x5c, 0xc4),
        Rgba::rgb(0xc8, 0x55, 0x3d),
        Rgba::rgb(0x2f, 0x7a, 0x68),
    ];

    for (i, &col) in sample_colors.iter().enumerate() {
        let focus = i == 1;
        let boost = if focus { 5.0 } else { 0.0 };
        let cx = start_x + i as f32 * (card_w + gap) - boost * 0.5;
        let y =
            cy - if focus && highlight == HighlightStyle::Lift {
                6.0
            } else {
                0.0
            } - boost * 0.5;
        let r = c.rect(cx, y, card_w + boost, card_h + boost);
        if focus && highlight == HighlightStyle::Border {
            shapes.panel(
                c.rect(
                    cx - 5.0,
                    y - 5.0,
                    card_w + boost + 10.0,
                    card_h + boost + 10.0,
                ),
                corners,
                c.s(11.0),
                Rgba::rgba(0, 0, 0, 0),
                Some((p.accent_ink, c.px(2.5))),
            );
        }
        if focus && highlight == HighlightStyle::Lift {
            shapes.soft_shadow(r, corners, c.s(9.0), c.s(8.0), p.dark);
        }
        shapes.panel(
            r,
            corners,
            c.s(9.0),
            if focus { col } else { col.mix(p.ground, 0.25) },
            Some((p.hairline, c.px(1.0))),
        );
        if focus && highlight == HighlightStyle::Bar {
            shapes.pill(
                c.rect(
                    cx + (card_w + boost) * 0.5 - 16.0,
                    y + card_h + boost + 6.0,
                    32.0,
                    4.5,
                ),
                p.accent_ink,
                None,
            );
        }
    }

    let pill = c.rect(ux + 16.0, uy + uh - 36.0, uw - 32.0, 26.0);
    shapes.panel(pill, corners, c.s(9.0), p.accent, None);
    fonts.draw(
        pick(lang, "Focused Selection", "当前选中项"),
        c.x(ux + 28.0),
        pill.y + (pill.height - mini_px) * 0.48,
        mini_px,
        Weight::Bold,
        p.on_accent,
    );
}

// ---------------------------------------------------------------------------
// App Details Modal (`Modal::AppDetails`)
// ---------------------------------------------------------------------------

fn draw_app_details_modal(
    c: &Canvas,
    pal: &Palette,
    app_id: &str,
    row: usize,
    confirm_uninstall: bool,
    ctx: &mut RenderContext<'_>,
) {
    let Some(app) = ctx.state.raw_apps.iter().find(|a| a.id == app_id).cloned() else {
        return;
    };
    let Some(shelf) = ctx.state.current_shelf().cloned() else {
        return;
    };
    let lang = ctx.state.lang();
    let zh = lang.is_zh();

    let f = draw_modal_shell(
        c,
        pal,
        ctx.state.config.corners,
        ctx.state.modal_t,
        ctx.shapes,
        (c.w - 84.0).min(880.0),
        (c.h - 104.0).min(568.0),
    );

    let cover_rect = c.rect(f.mx + 30.0, f.my + 30.0, 224.0, 260.0);
    draw_cover_card(
        c,
        pal,
        &shelf,
        &app,
        cover_rect,
        ctx.state.config.corners,
        ctx.state.config.favorites.contains(&app.id),
        true,
        0.0,
        1.0,
        ctx.fonts,
        ctx.sprites,
        ctx.shapes,
        zh,
    );

    let rx = f.mx + 280.0;
    let rw = f.mw - 310.0;
    ctx.fonts.draw_marquee(
        app.display_name(zh),
        c.x(rx),
        c.y(f.my + 28.0),
        c.s(rw),
        c.font(TypeRole::ScreenTitle),
        Weight::Bold,
        pal.text,
        ctx.state.focus_age,
    );
    ctx.fonts.draw(
        &ctx.fonts
            .fit_ellipsis(&app.id, c.s(rw), c.font(TypeRole::Action), Weight::Regular),
        c.x(rx),
        c.y(f.my + 80.0),
        c.font(TypeRole::Action),
        Weight::Regular,
        pal.text_dim,
    );
    let size_part = ctx
        .state
        .storage_info
        .as_ref()
        .and_then(|s| s.app_bytes(&app.id))
        .map(|b| format!(" · {}", format_bytes(b)))
        .unwrap_or_default();
    let meta = format!(
        "{} · v{} · {}{size_part}",
        platform_label(app.platform.as_deref(), zh),
        app.version,
        relative_time(lang, app.last_played_at, unix_now())
    );
    ctx.fonts.draw(
        &ctx.fonts
            .fit_ellipsis(&meta, c.s(rw), c.font(TypeRole::Action), Weight::Regular),
        c.x(rx),
        c.y(f.my + 114.0),
        c.font(TypeRole::Action),
        Weight::Regular,
        pal.text_soft,
    );

    let actions = ctx.state.app_detail_actions(&app, ctx.host);
    let ay0 = f.my + 158.0;
    let rh = 56.0;
    let row_px = c.font(TypeRole::Body);
    for (i, (label, action_id, destructive)) in actions.iter().enumerate() {
        let sel = i == row;
        let ry = ay0 + i as f32 * rh;
        if ry + rh > f.my + f.mh - 56.0 {
            break;
        }
        let rrect = c.rect(rx, ry, rw, rh - 6.0);
        if sel {
            let fill = if *destructive {
                pal.warning
            } else {
                pal.accent
            };
            ctx.shapes
                .panel(rrect, ctx.state.config.corners, c.s(12.0), fill, None);
        }
        let display_lbl = if *action_id == "uninstall" && confirm_uninstall && sel {
            pick(lang, "Confirm Uninstall?", "再次按 A 确认卸载？")
        } else {
            label.as_str()
        };
        let fg = if sel {
            if *destructive {
                Rgba::rgb(245, 244, 238)
            } else {
                pal.on_accent
            }
        } else if *destructive {
            pal.warning
        } else {
            pal.text_soft
        };
        ctx.fonts.draw(
            display_lbl,
            c.x(rx + 18.0),
            rrect.y + (rrect.height - row_px) * 0.48,
            row_px,
            if sel { Weight::Bold } else { Weight::Regular },
            fg,
        );
    }

    let b_g = if ctx.state.profile.swap_ab { "A" } else { "B" };
    draw_key_hint(
        c,
        pal,
        ctx.fonts,
        ctx.shapes,
        f.mx + 30.0,
        f.my + f.mh - 50.0,
        b_g,
        pick(lang, "Close", "关闭"),
        false,
        false,
    );
}

// ---------------------------------------------------------------------------
// Licenses & Attributions Modal (`Modal::Licenses`)
// ---------------------------------------------------------------------------

fn draw_licenses_modal(
    c: &Canvas,
    pal: &Palette,
    page: usize,
    state: &AppState,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
) {
    let lang = state.lang();
    let pages = i18n::license_pages(lang);
    let page = page.min(pages.len().saturating_sub(1));
    let (heading, lines) = &pages[page];

    let f = draw_modal_shell(
        c,
        pal,
        state.config.corners,
        state.modal_t,
        shapes,
        (c.w - 64.0).min(944.0),
        (c.h - 84.0).min(660.0),
    );

    fonts.draw(
        heading,
        c.x(f.mx + 32.0),
        c.y(f.my + 22.0),
        c.font(TypeRole::ScreenTitle),
        Weight::Bold,
        pal.text,
    );
    fonts.draw_right(
        &format!("{} / {}", page + 1, pages.len()),
        c.x(f.mx + f.mw - 32.0),
        c.y(f.my + 32.0),
        c.font(TypeRole::Body),
        Weight::Regular,
        pal.text_dim,
    );
    shapes.rect(c.rect(f.mx + 24.0, f.my + 78.0, f.mw - 48.0, 2.0), pal.edge);

    let mut ty = f.my + 94.0;
    let wrap_w = c.s(f.mw - 68.0);
    let body_px = c.font(TypeRole::Body);
    let body_u = c.font_u(TypeRole::Body);
    for para in lines {
        if para.is_empty() {
            ty += 10.0;
            continue;
        }
        let is_url = para.contains("https://");
        let col = if is_url {
            pal.accent_ink
        } else {
            pal.text_soft
        };
        let wt = if is_url {
            Weight::Bold
        } else {
            Weight::Regular
        };
        for wline in fonts.wrap_lines(para, wrap_w, body_px, wt) {
            if ty + body_u > f.my + f.mh - 64.0 {
                break;
            }
            fonts.draw(&wline, c.x(f.mx + 34.0), c.y(ty), body_px, wt, col);
            ty += body_u + 7.0;
        }
    }

    let b_g = if state.profile.swap_ab { "A" } else { "B" };
    let mut hx = f.mx + 28.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        f.my + f.mh - 52.0,
        b_g,
        pick(lang, "Back", "返回"),
        false,
        false,
    ) + 22.0;
    let _ = draw_key_hint(
        c,
        pal,
        fonts,
        shapes,
        hx,
        f.my + f.mh - 52.0,
        "L1 / R1",
        pick(lang, "Page", "翻页"),
        true,
        true,
    );
}

// ---------------------------------------------------------------------------
// Floating Volume / Brightness OSD HUD & Toast
// ---------------------------------------------------------------------------

fn draw_osd_hud(
    c: &Canvas,
    pal: &Palette,
    osd: &OsdHud,
    corners: Corners,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
) {
    let pw = 360.0;
    let ph = 54.0;
    let px = (c.w - pw) * 0.5;
    let py = 68.0;
    let rect = c.rect(px, py, pw, ph);
    shapes.soft_shadow(rect, corners, c.s(27.0), c.s(10.0), pal.dark);
    shapes.panel(
        rect,
        corners,
        c.s(27.0),
        pal.surface,
        Some((pal.accent_ink, c.px(2.0))),
    );
    let act_px = c.font(TypeRole::Action);
    fonts.draw(
        &osd.label,
        c.x(px + 22.0),
        rect.y + (rect.height - act_px) * 0.48,
        act_px,
        Weight::Bold,
        pal.text,
    );
    let val_str = if osd.muted {
        "MUTE".into()
    } else {
        format!("{}%", osd.percent)
    };
    fonts.draw_right(
        &val_str,
        c.x(px + pw - 22.0),
        rect.y + (rect.height - act_px) * 0.48,
        act_px,
        Weight::Bold,
        if osd.muted {
            pal.warning
        } else {
            pal.accent_ink
        },
    );
    let bar_x = px + 132.0;
    let bar_w = pw - 228.0;
    shapes.pill(c.rect(bar_x, py + 21.0, bar_w, 12.0), pal.track, None);
    let fill_w = if osd.muted {
        0.0
    } else {
        (bar_w * osd.percent as f32 / 100.0).max(10.0)
    };
    if fill_w > 0.0 {
        shapes.pill(c.rect(bar_x, py + 21.0, fill_w, 12.0), pal.accent_ink, None);
    }
}

fn draw_toast(
    c: &Canvas,
    pal: &Palette,
    text: &str,
    is_warning: bool,
    corners: Corners,
    fonts: &FontBank,
    shapes: &mut ShapeAtlas,
) {
    let sz = c.font(TypeRole::Action);
    let tw_u = (fonts.measure(text, sz, Weight::Bold) / c.scale).min(c.w - 120.0);
    let pw = tw_u + 48.0;
    let ph = 48.0;
    let px = (c.w - pw) * 0.5;
    let py = 68.0;
    let rect = c.rect(px, py, pw, ph);
    shapes.soft_shadow(rect, corners, c.s(24.0), c.s(8.0), pal.dark);
    shapes.panel(
        rect,
        corners,
        c.s(24.0),
        if is_warning { pal.warning } else { pal.surface },
        Some((
            if is_warning {
                pal.warning
            } else {
                pal.accent_ink
            },
            c.px(2.0),
        )),
    );
    let fitted = fonts.fit_ellipsis(text, c.s(pw - 32.0), sz, Weight::Bold);
    fonts.draw_centered(
        &fitted,
        rect.x + rect.width * 0.5,
        rect.y + (rect.height - sz) * 0.48,
        sz,
        Weight::Bold,
        if is_warning {
            Rgba::rgb(245, 244, 238)
        } else {
            pal.text
        },
    );
}

fn stable_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn secondary_tint(base: Rgba, hash: u64) -> Rgba {
    let hues = [
        Rgba::rgb(0xff, 0xd8, 0x4d),
        Rgba::rgb(0xbe, 0xf2, 0x3c),
        Rgba::rgb(0x3f, 0xd4, 0xc0),
        Rgba::rgb(0xff, 0x94, 0xc8),
        Rgba::rgb(0x74, 0xb0, 0xff),
        Rgba::rgb(0xff, 0xa0, 0x4d),
    ];
    base.mix(hues[(hash as usize) % hues.len()], 0.45)
}
