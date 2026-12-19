//! Complete ZyperOS-inspired UI renderer for Shelf Launcher:
//! - Persistent top status bar & crisp bottom key legend
//! - Spotlight, Gallery, and Adaptive Grid Home screens with animated 256×256 console sprites
//! - Covers carousel, Grid, and split List game shelves with deterministic fallback covers & focus sheen
//! - 5-tab Settings overlay, Live Dual Light/Dark Theme Preview, App Details, Welcome & Licenses modals
//!
//! SPDX-License-Identifier: GPL-3.0-only

use crate::audio::AudioEngine;
use crate::design::{
    Canvas, Corners, HighlightStyle, HomeGridRule, HomeLayout, Palette, Rgba, ShelfView, damp,
    ease_out_cubic,
};
use crate::fonts::{FontBank, Weight};
use crate::host::{AppItem, HostClient};
use crate::i18n::{self, Lang, home_layout_name, item_count, pick, relative_time, shelf_view_name};
use crate::shelves::{Shelf, platform_label};
use crate::sprites::SpriteBank;
use crate::state::{
    AppState, MenuTab, Modal, Screen, ThemeRowKind, format_clock, theme_row_label_value, unix_now,
};
use raylib_sys as rl;

pub struct RenderContext<'a> {
    pub state: &'a mut AppState,
    pub host: &'a HostClient,
    pub audio: &'a AudioEngine,
    pub fonts: &'a mut FontBank,
    pub sprites: &'a mut SpriteBank,
    pub dt: f32,
    pub capture_mode: bool,
}

pub fn render_frame(ctx: &mut RenderContext<'_>) {
    let screen_w = unsafe { rl::GetScreenWidth() };
    let screen_h = unsafe { rl::GetScreenHeight() };
    let c = Canvas::fit(screen_w, screen_h);
    let pal = ctx.state.palette();
    let lang = ctx.state.lang();

    // Pre-learn all visible glyphs BEFORE BeginDrawing so texture atlases never mutate mid-frame.
    prelearn_glyphs(ctx.state, ctx.host, ctx.audio, ctx.fonts);
    ctx.fonts.flush();

    // Advance animated sprite for focused shelf only.
    if let Some(shelf) = ctx.state.current_shelf() {
        let key = shelf.sprite_key.clone();
        ctx.sprites.tick_focused(&key, ctx.dt);
    }

    unsafe {
        rl::BeginDrawing();
        rl::ClearBackground(pal.ground.into());
    }

    draw_top_bar(&c, &pal, ctx.state, ctx.host, ctx.fonts, ctx.capture_mode);

    match ctx.state.screen {
        Screen::Home => draw_home(&c, &pal, ctx),
        Screen::Shelf => draw_shelf(&c, &pal, ctx),
    }

    draw_footer(&c, &pal, ctx.state, ctx.fonts, lang);

    // Modals over dimmed scrim_menu
    match ctx.state.modal.clone() {
        Modal::None => {}
        Modal::Welcome => draw_welcome_modal(&c, &pal, ctx.state, ctx.fonts),
        Modal::AppDetails { app_id, row } => {
            draw_app_details_modal(&c, &pal, &app_id, row, ctx);
        }
        Modal::Menu { tab, row } => {
            draw_menu_modal(
                &c, &pal, tab, row, ctx.state, ctx.host, ctx.audio, ctx.fonts,
            );
        }
        Modal::ThemeEditor { row } => {
            draw_theme_editor_modal(&c, &pal, row, ctx.state, ctx.fonts);
        }
        Modal::Licenses { page } => {
            draw_licenses_modal(&c, &pal, page, ctx.state, ctx.fonts);
        }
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
        );
    }

    unsafe {
        rl::EndDrawing();
    }
}

fn prelearn_glyphs(state: &AppState, host: &HostClient, audio: &AudioEngine, fonts: &mut FontBank) {
    let lang = state.lang();
    let zh = lang.is_zh();
    for shelf in &state.shelves {
        fonts.learn(shelf.short_name(zh));
        fonts.learn(shelf.full_name(zh));
        for app in &shelf.apps {
            fonts.learn(app.display_name(zh));
        }
    }
    if let Some(msg) = &state.permission_warning {
        fonts.learn(msg);
    }
    if let Some(t) = &state.toast {
        fonts.learn(&t.text);
    }
    if let Some(t) = &state.song_toast {
        fonts.learn(&t.text);
    }
    if let Some(np) = &state.status.now_playing {
        fonts.learn(&np.title);
        fonts.learn(&np.artist);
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
    // Common bilingual UI labels
    fonts.learn("书架启动器 · 聚光灯画廊网格封面列表收藏最近原生游戏应用移植打开启动恢复详情设置主题配色声音系统关于欢迎来源致谢开源协议返回关闭切换确认取消试用模式只读儿童模式已静音更新下载中个款作品小时分钟天前昨天刚刚尚未游玩上游项目官网源码按住秒回到系统内置主屏");
}

// ---------------------------------------------------------------------------
// Primitive helpers
// ---------------------------------------------------------------------------

fn draw_panel(
    rect: rl::Rectangle,
    corners: Corners,
    radius_px: f32,
    fill: Rgba,
    border: Option<(Rgba, f32)>,
) {
    let r = corners.roundness(radius_px, rect.width, rect.height);
    unsafe {
        if r > 0.001 {
            rl::DrawRectangleRounded(rect, r, 10, fill.into());
            if let Some((bc, thick)) = border {
                rl::DrawRectangleRoundedLinesEx(rect, r, 10, thick, bc.into());
            }
        } else {
            rl::DrawRectangleRec(rect, fill.into());
            if let Some((bc, thick)) = border {
                rl::DrawRectangleLinesEx(rect, thick, bc.into());
            }
        }
    }
}

fn draw_pill(rect: rl::Rectangle, fill: Rgba, border: Option<(Rgba, f32)>) {
    unsafe {
        rl::DrawRectangleRounded(rect, 1.0, 12, fill.into());
        if let Some((bc, thick)) = border {
            rl::DrawRectangleRoundedLinesEx(rect, 1.0, 12, thick, bc.into());
        }
    }
}

fn draw_soft_shadow(rect: rl::Rectangle, corners: Corners, radius_px: f32, lift: f32, dark: bool) {
    let base_a: u8 = if dark { 76 } else { 32 };
    for step in [2.0f32, 1.0] {
        let spread = lift * 0.45 * step;
        let sr = rl::Rectangle {
            x: rect.x - spread * 0.5,
            y: rect.y + lift * 0.55 * step,
            width: rect.width + spread,
            height: rect.height + spread * 0.7,
        };
        let a = (base_a as f32 / step) as u8;
        draw_panel(
            sr,
            corners,
            radius_px + spread * 0.4,
            Rgba::rgba(10, 12, 10, a),
            None,
        );
    }
}

fn draw_heart(cx: f32, cy: f32, size: f32, color: Rgba) {
    let r = size * 0.28;
    let c: rl::Color = color.into();
    unsafe {
        rl::DrawCircleV(
            rl::Vector2 {
                x: cx - r * 0.85,
                y: cy - r * 0.35,
            },
            r,
            c,
        );
        rl::DrawCircleV(
            rl::Vector2 {
                x: cx + r * 0.85,
                y: cy - r * 0.35,
            },
            r,
            c,
        );
        rl::DrawTriangle(
            rl::Vector2 {
                x: cx - r * 1.78,
                y: cy - r * 0.1,
            },
            rl::Vector2 {
                x: cx,
                y: cy + r * 1.85,
            },
            rl::Vector2 {
                x: cx + r * 1.78,
                y: cy - r * 0.1,
            },
            c,
        );
    }
}

/// Draws a circular or pill button badge + label, returning total width consumed.
#[allow(clippy::too_many_arguments)]
fn draw_key_hint(
    c: &Canvas,
    pal: &Palette,
    fonts: &FontBank,
    ux: f32,
    uy: f32,
    glyph: &str,
    label: &str,
    is_pill: bool,
    accented: bool,
) -> f32 {
    let h = 28.0;
    let glyph_size = c.s(18.0);
    let label_size = c.s(22.0);
    let glyph_w_u = if is_pill {
        (fonts.measure(glyph, glyph_size, Weight::Bold) / c.scale + 18.0).max(46.0)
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
    draw_pill(badge_rect, badge_fill, Some((pal.edge, c.px(1.5))));
    fonts.draw_centered(
        glyph,
        badge_rect.x + badge_rect.width * 0.5,
        badge_rect.y + (badge_rect.height - glyph_size) * 0.45,
        glyph_size,
        Weight::Bold,
        badge_fg,
    );

    let text_x = c.x(ux + glyph_w_u + 10.0);
    let text_y = c.y(uy) + (c.s(h) - label_size) * 0.45;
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

// ---------------------------------------------------------------------------
// Persistent Top Bar & Bottom Footer (`DESIGN.md` §§11.4, 11.12)
// ---------------------------------------------------------------------------

fn draw_top_bar(
    c: &Canvas,
    pal: &Palette,
    state: &AppState,
    host: &HostClient,
    fonts: &FontBank,
    capture_mode: bool,
) {
    let lang = state.lang();
    let clock = format_clock(state.profile.clock_24h, capture_mode);
    let top_y = 22.0;

    // Top-left: crisp clock
    fonts.draw(
        &clock,
        c.x(36.0),
        c.y(top_y),
        c.s(28.0),
        Weight::Bold,
        pal.text_soft,
    );

    // Contextual pill badges next to clock (Preview / Kids / Downloads / Now Playing)
    let mut badge_x = 36.0 + fonts.measure(&clock, c.s(28.0), Weight::Bold) / c.scale + 20.0;
    if host.is_preview() {
        badge_x += draw_status_pill(
            c,
            pal,
            fonts,
            badge_x,
            top_y + 1.0,
            pick(lang, "Preview · Read-only", "试用模式 · 只读"),
            pal.raised,
            pal.text_soft,
        ) + 12.0;
    } else if host.kids_mode() {
        badge_x += draw_status_pill(
            c,
            pal,
            fonts,
            badge_x,
            top_y + 1.0,
            pick(lang, "Kids Mode", "儿童模式"),
            pal.raised,
            pal.accent_ink,
        ) + 12.0;
    }
    if state.status.active_downloads > 0 {
        let dl_txt = if lang.is_zh() {
            format!("下载中 ({})", state.status.active_downloads)
        } else {
            format!("Downloading ({})", state.status.active_downloads)
        };
        badge_x += draw_status_pill(
            c,
            pal,
            fonts,
            badge_x,
            top_y + 1.0,
            &dl_txt,
            pal.raised,
            pal.accent_ink,
        ) + 12.0;
    }
    if let Some(np) = &state.status.now_playing {
        let np_txt = fonts.fit_ellipsis(
            &format!("NOW · {}", np.title),
            c.s(220.0),
            c.s(20.0),
            Weight::Regular,
        );
        let _ = draw_status_pill(
            c,
            pal,
            fonts,
            badge_x,
            top_y + 1.0,
            &np_txt,
            pal.surface,
            pal.accent_ink,
        );
    }

    // Top-right: Battery + Percentage + Network + Volume
    let mut rx = c.w - 36.0;

    // Battery icon (38 x 20 units)
    let bat_w = 38.0;
    let bat_h = 20.0;
    let bat_y = top_y + 5.0;
    rx -= bat_w + 4.0;
    let pct = state.status.battery_percent.unwrap_or(100);
    let bat_col = if pct <= 15 && !state.status.battery_charging {
        pal.warning
    } else if state.status.battery_charging {
        pal.accent_ink
    } else {
        pal.text_soft
    };
    let bat_rect = c.rect(rx, bat_y, bat_w, bat_h);
    unsafe {
        rl::DrawRectangleRoundedLinesEx(bat_rect, 0.35, 6, c.px(2.2), bat_col.into());
        // Battery terminal nub
        rl::DrawRectangleRounded(
            c.rect(rx + bat_w + 1.0, bat_y + 5.5, 4.0, 9.0),
            0.5,
            4,
            bat_col.into(),
        );
        // Inner charge fill
        let fill_w = ((bat_w - 8.0) * (pct as f32 / 100.0)).max(2.0);
        rl::DrawRectangleRounded(
            c.rect(rx + 4.0, bat_y + 4.0, fill_w, bat_h - 8.0),
            0.25,
            4,
            bat_col.into(),
        );
    }

    if state.profile.battery_percent {
        rx -= 10.0;
        let pct_str = if state.status.battery_charging {
            format!("+{pct}%")
        } else {
            format!("{pct}%")
        };
        let sz = c.s(24.0);
        fonts.draw_right(
            &pct_str,
            c.x(rx),
            c.y(top_y + 2.0),
            sz,
            Weight::Regular,
            bat_col,
        );
        rx -= fonts.measure(&pct_str, sz, Weight::Regular) / c.scale + 18.0;
    } else {
        rx -= 18.0;
    }

    // Network indicator (3 crisp bars or USB/offline dot)
    if state.status.network_online {
        let bars = if state.status.network_signal >= 70 {
            3
        } else if state.status.network_signal >= 35 {
            2
        } else {
            1
        };
        rx -= 24.0;
        for i in 0..3 {
            let bh = 7.0 + i as f32 * 5.0;
            let bx = rx + i as f32 * 8.0;
            let by = bat_y + bat_h - bh;
            let col = if i < bars { pal.text_soft } else { pal.track };
            unsafe {
                rl::DrawRectangleRounded(c.rect(bx, by, 5.0, bh), 0.4, 4, col.into());
            }
        }
        rx -= 16.0;
    } else {
        rx -= 14.0;
        unsafe {
            rl::DrawCircleV(
                rl::Vector2 {
                    x: c.x(rx + 6.0),
                    y: c.y(bat_y + bat_h * 0.5),
                },
                c.s(4.5),
                pal.track.into(),
            );
        }
        rx -= 14.0;
    }

    // Volume indicator (muted or subtle level)
    let vol_txt = if state.status.muted {
        pick(lang, "MUTE", "静音").to_string()
    } else {
        format!("VOL {}", state.status.volume)
    };
    let vsz = c.s(20.0);
    fonts.draw_right(
        &vol_txt,
        c.x(rx),
        c.y(top_y + 4.0),
        vsz,
        Weight::Regular,
        if state.status.muted {
            pal.warning
        } else {
            pal.text_dim
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_status_pill(
    c: &Canvas,
    pal: &Palette,
    fonts: &FontBank,
    ux: f32,
    uy: f32,
    text: &str,
    fill: Rgba,
    fg: Rgba,
) -> f32 {
    let sz = c.s(20.0);
    let tw_u = fonts.measure(text, sz, Weight::Regular) / c.scale;
    let pw = tw_u + 24.0;
    let ph = 28.0;
    draw_pill(c.rect(ux, uy, pw, ph), fill, Some((pal.edge, c.px(1.5))));
    fonts.draw(text, c.x(ux + 12.0), c.y(uy + 4.0), sz, Weight::Regular, fg);
    pw
}

fn draw_footer(c: &Canvas, pal: &Palette, state: &AppState, fonts: &FontBank, lang: Lang) {
    let fy = c.h - 48.0;
    let (a_lbl, b_lbl) = if state.profile.swap_ab {
        ("B", "A")
    } else {
        ("A", "B")
    };

    // Subtle divider hair above footer? ZyperOS keeps ground open with clean spacing.
    match state.screen {
        Screen::Home => {
            let mut x = 36.0;
            x += draw_key_hint(
                c,
                pal,
                fonts,
                x,
                fy,
                "SELECT",
                pick(lang, "Menu", "菜单"),
                true,
                false,
            ) + 26.0;
            let next_layout = home_layout_name(lang, state.config.home_layout.next());
            let _ = draw_key_hint(c, pal, fonts, x, fy, "START", next_layout, true, false);

            if !state.shelves.is_empty() {
                let counter = format!("{} / {}", state.shelf_idx + 1, state.shelves.len());
                fonts.draw_centered(
                    &counter,
                    c.x(c.w * 0.5),
                    c.y(fy + 3.0),
                    c.s(22.0),
                    Weight::Regular,
                    pal.text_dim,
                );
            }

            let open_lbl = pick(lang, "Open", "打开");
            let open_w =
                28.0 + 10.0 + fonts.measure(open_lbl, c.s(22.0), Weight::Regular) / c.scale;
            draw_key_hint(
                c,
                pal,
                fonts,
                c.w - 36.0 - open_w,
                fy,
                a_lbl,
                open_lbl,
                false,
                true,
            );
        }
        Screen::Shelf => {
            let mut x = 36.0;
            x += draw_key_hint(
                c,
                pal,
                fonts,
                x,
                fy,
                b_lbl,
                pick(lang, "Shelves", "书架"),
                false,
                false,
            ) + 24.0;
            let next_view = shelf_view_name(lang, state.current_shelf_view().next());
            x += draw_key_hint(c, pal, fonts, x, fy, "START", next_view, true, false) + 24.0;
            let _ = draw_key_hint(
                c,
                pal,
                fonts,
                x,
                fy,
                "X",
                pick(lang, "Details", "详情"),
                false,
                false,
            );

            if let Some(shelf) = state.current_shelf() {
                let counter = format!("{} / {}", state.item_idx + 1, shelf.apps.len());
                fonts.draw_centered(
                    &counter,
                    c.x(c.w * 0.56),
                    c.y(fy + 3.0),
                    c.s(22.0),
                    Weight::Regular,
                    pal.text_dim,
                );
            }

            let fav_lbl = pick(lang, "Favorite", "收藏");
            let play_lbl = if state.current_app().is_some_and(|a| a.running) {
                pick(lang, "Resume", "恢复")
            } else {
                pick(lang, "Play", "启动")
            };
            let play_w =
                28.0 + 10.0 + fonts.measure(play_lbl, c.s(22.0), Weight::Regular) / c.scale;
            let fav_w = 28.0 + 10.0 + fonts.measure(fav_lbl, c.s(22.0), Weight::Regular) / c.scale;
            draw_key_hint(
                c,
                pal,
                fonts,
                c.w - 36.0 - play_w,
                fy,
                a_lbl,
                play_lbl,
                false,
                true,
            );
            draw_key_hint(
                c,
                pal,
                fonts,
                c.w - 36.0 - play_w - 22.0 - fav_w,
                fy,
                "Y",
                fav_lbl,
                false,
                false,
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Home Screen: Spotlight / Gallery / Adaptive Grid (`DESIGN.md` §11.1)
// ---------------------------------------------------------------------------

fn draw_home(c: &Canvas, pal: &Palette, ctx: &mut RenderContext<'_>) {
    let lang = ctx.state.lang();
    if let Some(warn) = ctx.state.permission_warning.clone() {
        let box_rect = c.rect(112.0, 260.0, c.w - 224.0, 210.0);
        draw_panel(
            box_rect,
            ctx.state.config.corners,
            c.s(20.0),
            pal.surface,
            Some((pal.warning, c.px(2.5))),
        );
        ctx.fonts.draw_centered(
            pick(lang, "Permission Needed", "需要应用权限"),
            c.x(c.w * 0.5),
            c.y(296.0),
            c.s(34.0),
            Weight::Bold,
            pal.warning,
        );
        let lines = ctx
            .fonts
            .wrap_lines(&warn, c.s(c.w - 300.0), c.s(24.0), Weight::Regular);
        for (i, line) in lines.iter().enumerate() {
            ctx.fonts.draw_centered(
                line,
                c.x(c.w * 0.5),
                c.y(352.0 + i as f32 * 34.0),
                c.s(24.0),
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
            c.y(c.h * 0.44),
            c.s(36.0),
            Weight::Bold,
            pal.text_soft,
        );
        ctx.fonts.draw_centered(
            pick(
                lang,
                "Press SELECT > System > Gizlet Store to install games and apps.",
                "按 SELECT > 系统 > 质子商店 安装游戏与应用。",
            ),
            c.x(c.w * 0.5),
            c.y(c.h * 0.52),
            c.s(24.0),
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

    // Left hero typography block
    let left_x = 84.0;
    let title_y = 178.0;
    // Signature system accent rule above title
    draw_pill(c.rect(left_x, title_y - 24.0, 56.0, 7.0), sys_mark, None);

    let title = shelf.short_name(zh);
    let title_sz = if title.chars().count() > 8 {
        56.0
    } else {
        72.0
    };
    ctx.fonts.draw_marquee(
        title,
        c.x(left_x),
        c.y(title_y),
        c.s(c.w * 0.44),
        c.s(title_sz),
        Weight::Bold,
        pal.text,
        ctx.state.focus_age,
    );

    // Full subtitle if distinct from short name
    let mut meta_y = title_y + title_sz + 14.0;
    if shelf.full_name(zh) != title {
        ctx.fonts.draw(
            shelf.full_name(zh),
            c.x(left_x),
            c.y(meta_y),
            c.s(26.0),
            Weight::Regular,
            pal.text_dim,
        );
        meta_y += 38.0;
    }

    let count_str = item_count(lang, shelf.apps.len(), shelf.key == "apps");
    ctx.fonts.draw(
        &count_str,
        c.x(left_x),
        c.y(meta_y),
        c.s(30.0),
        Weight::Regular,
        pal.text_soft,
    );

    // Open CTA pill
    let cta_y = meta_y + 52.0;
    let a_glyph = if ctx.state.profile.swap_ab { "B" } else { "A" };
    let cta_txt = if shelf.key == "apps" {
        pick(lang, "Open apps", "打开应用")
    } else {
        pick(lang, "Open games", "浏览作品")
    };
    let cta_w = 56.0 + ctx.fonts.measure(cta_txt, c.s(24.0), Weight::Bold) / c.scale;
    let cta_rect = c.rect(left_x, cta_y, cta_w, 46.0);
    draw_panel(
        cta_rect,
        ctx.state.config.corners,
        c.s(23.0),
        pal.surface,
        Some((pal.edge, c.px(2.0))),
    );
    draw_pill(
        c.rect(left_x + 9.0, cta_y + 9.0, 28.0, 28.0),
        pal.accent,
        None,
    );
    ctx.fonts.draw_centered(
        a_glyph,
        c.x(left_x + 23.0),
        c.y(cta_y + 13.0),
        c.s(18.0),
        Weight::Bold,
        pal.on_accent,
    );
    ctx.fonts.draw(
        cta_txt,
        c.x(left_x + 46.0),
        c.y(cta_y + 10.0),
        c.s(24.0),
        Weight::Bold,
        pal.text,
    );

    // Right hero animated 256×256 console illustration
    let hero_size = 312.0;
    let hero_x = c.w - 84.0 - hero_size;
    let hero_y = 122.0;
    // Soft ambient radial shadow under console
    unsafe {
        rl::DrawEllipse(
            c.x(hero_x + hero_size * 0.5) as i32,
            c.y(hero_y + hero_size - 16.0) as i32,
            c.s(hero_size * 0.34),
            c.s(18.0),
            Rgba::rgba(17, 19, 16, if pal.dark { 90 } else { 36 }).into(),
        );
    }
    ctx.sprites.draw_animated(
        &shelf.sprite_key,
        c.rect(hero_x, hero_y, hero_size, hero_size),
        Rgba::rgb(255, 255, 255),
    );

    // Bottom 5-icon unframed dock (`DESIGN.md` §11.1)
    let dock_y = c.h - 216.0;
    let slot_w = 148.0;
    let visible_slots: i32 = 5.min(count as i32);
    let half = visible_slots / 2;
    let center_x = c.w * 0.5;

    for offset in -half..=half {
        let s_idx = ((idx as i32 + offset).rem_euclid(count as i32)) as usize;
        // Avoid duplicates when count < 5
        if count < 5 && (idx as i32 + offset < 0 || idx as i32 + offset >= count as i32) {
            continue;
        }
        let s = &ctx.state.shelves[s_idx];
        let is_focus = offset == 0;
        let icon_sz = if is_focus {
            match ctx.state.config.highlight {
                HighlightStyle::Lift => 116.0,
                HighlightStyle::Bar => 108.0,
                HighlightStyle::Border => 104.0,
                HighlightStyle::None => 108.0,
            }
        } else {
            86.0
        };
        let cx = center_x + offset as f32 * slot_w;
        let lift_y = if is_focus && ctx.state.config.highlight == HighlightStyle::Lift {
            -10.0
        } else {
            0.0
        };
        let ix = cx - icon_sz * 0.5;
        let iy = dock_y + (116.0 - icon_sz) * 0.5 + lift_y;

        if is_focus {
            match ctx.state.config.highlight {
                HighlightStyle::Border => {
                    let ring = c.rect(ix - 12.0, iy - 12.0, icon_sz + 24.0, icon_sz + 24.0);
                    draw_panel(
                        ring,
                        ctx.state.config.corners,
                        c.s(20.0),
                        pal.surface,
                        Some((pal.accent_ink, c.px(3.5))),
                    );
                }
                HighlightStyle::Lift => {
                    let tile = c.rect(ix - 10.0, iy - 10.0, icon_sz + 20.0, icon_sz + 20.0);
                    draw_soft_shadow(
                        tile,
                        ctx.state.config.corners,
                        c.s(18.0),
                        c.s(12.0),
                        pal.dark,
                    );
                    draw_panel(
                        tile,
                        ctx.state.config.corners,
                        c.s(18.0),
                        pal.surface,
                        Some((pal.hairline, c.px(1.5))),
                    );
                }
                HighlightStyle::Bar => {
                    draw_pill(
                        c.rect(cx - 28.0, dock_y + 124.0, 56.0, 7.0),
                        pal.accent_ink,
                        None,
                    );
                }
                HighlightStyle::None => {}
            }
        }

        let tint = if is_focus {
            Rgba::rgb(255, 255, 255)
        } else {
            Rgba::rgba(255, 255, 255, 165)
        };
        ctx.sprites
            .draw_still(&s.sprite_key, c.rect(ix, iy, icon_sz, icon_sz), tint);

        let lbl = ctx.fonts.fit_ellipsis(
            s.short_name(zh),
            c.s(slot_w - 14.0),
            c.s(20.0),
            if is_focus {
                Weight::Bold
            } else {
                Weight::Regular
            },
        );
        ctx.fonts.draw_centered(
            &lbl,
            c.x(cx),
            c.y(dock_y + 136.0),
            c.s(20.0),
            if is_focus {
                Weight::Bold
            } else {
                Weight::Regular
            },
            if is_focus { pal.text } else { pal.text_dim },
        );
    }
}

fn draw_home_gallery(c: &Canvas, pal: &Palette, ctx: &mut RenderContext<'_>) {
    let lang = ctx.state.lang();
    let zh = lang.is_zh();
    let count = ctx.state.shelves.len();
    let idx = ctx.state.shelf_idx;
    let center_x = c.w * 0.5;

    // Neighbor sprites (left & right)
    if count > 1 {
        for dir in [-1i32, 1i32] {
            if count == 2 && dir == -1 {
                continue;
            }
            let n_idx = ((idx as i32 + dir).rem_euclid(count as i32)) as usize;
            let ns = &ctx.state.shelves[n_idx];
            let nsz = 196.0;
            let nx = center_x + dir as f32 * 340.0 - nsz * 0.5;
            let ny = 192.0;
            ctx.sprites.draw_still(
                &ns.sprite_key,
                c.rect(nx, ny, nsz, nsz),
                Rgba::rgba(255, 255, 255, 130),
            );
            ctx.fonts.draw_centered(
                ns.short_name(zh),
                c.x(nx + nsz * 0.5),
                c.y(ny + nsz + 18.0),
                c.s(24.0),
                Weight::Regular,
                pal.text_dim,
            );
        }
    }

    // Center hero animated sprite (360u)
    let shelf = ctx.state.shelves[idx].clone();
    let hsz = 360.0;
    let hx = center_x - hsz * 0.5;
    let hy = 104.0;
    match ctx.state.config.highlight {
        HighlightStyle::Border => {
            let ring = c.rect(hx - 14.0, hy - 14.0, hsz + 28.0, hsz + 28.0);
            draw_panel(
                ring,
                ctx.state.config.corners,
                c.s(28.0),
                pal.surface,
                Some((pal.accent_ink, c.px(4.0))),
            );
        }
        HighlightStyle::Lift => {
            let card = c.rect(hx - 14.0, hy - 14.0, hsz + 28.0, hsz + 28.0);
            draw_soft_shadow(
                card,
                ctx.state.config.corners,
                c.s(28.0),
                c.s(14.0),
                pal.dark,
            );
            draw_panel(
                card,
                ctx.state.config.corners,
                c.s(28.0),
                pal.surface,
                Some((pal.hairline, c.px(1.5))),
            );
        }
        HighlightStyle::Bar => {
            draw_pill(
                c.rect(center_x - 42.0, hy + hsz + 12.0, 84.0, 8.0),
                pal.accent_ink,
                None,
            );
        }
        HighlightStyle::None => {}
    }

    ctx.sprites.draw_animated(
        &shelf.sprite_key,
        c.rect(hx, hy, hsz, hsz),
        Rgba::rgb(255, 255, 255),
    );

    ctx.fonts.draw_centered(
        shelf.full_name(zh),
        c.x(center_x),
        c.y(hy + hsz + 34.0),
        c.s(42.0),
        Weight::Bold,
        pal.text,
    );
    let cnt = item_count(lang, shelf.apps.len(), shelf.key == "apps");
    ctx.fonts.draw_centered(
        &cnt,
        c.x(center_x),
        c.y(hy + hsz + 88.0),
        c.s(26.0),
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

    let cell_w = rule.still_size + 36.0;
    let cell_h = rule.still_size + 52.0;
    let focus_row = ctx.state.shelf_idx / cols;
    let target_scroll = if focus_row >= rule.rows_visible {
        ((focus_row - rule.rows_visible + 1) as f32) * (cell_h + rule.gap)
    } else {
        0.0
    };
    ctx.state.anim_home_scroll = damp(ctx.state.anim_home_scroll, target_scroll, 14.0, ctx.dt);

    let area_top = 86.0;
    let area_h = c.h - 210.0;
    let content_h = (total_rows.min(rule.rows_visible) as f32) * cell_h
        + (total_rows.min(rule.rows_visible).saturating_sub(1) as f32) * rule.gap;
    let start_y = area_top + ((area_h - content_h) * 0.5).max(0.0);

    unsafe {
        rl::BeginScissorMode(
            0,
            c.y(area_top - 16.0) as i32,
            c.screen_w as i32,
            c.s(area_h + 32.0) as i32,
        );
    }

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
                    draw_soft_shadow(
                        card_rect,
                        ctx.state.config.corners,
                        c.s(18.0),
                        c.s(8.0),
                        pal.dark,
                    );
                    draw_panel(
                        card_rect,
                        ctx.state.config.corners,
                        c.s(18.0),
                        pal.surface,
                        Some((pal.accent_ink, c.px(3.5))),
                    );
                }
                HighlightStyle::Lift => {
                    draw_soft_shadow(
                        card_rect,
                        ctx.state.config.corners,
                        c.s(18.0),
                        c.s(14.0),
                        pal.dark,
                    );
                    draw_panel(
                        card_rect,
                        ctx.state.config.corners,
                        c.s(18.0),
                        pal.surface,
                        Some((pal.hairline, c.px(1.5))),
                    );
                }
                HighlightStyle::Bar => {
                    draw_soft_shadow(
                        card_rect,
                        ctx.state.config.corners,
                        c.s(18.0),
                        c.s(7.0),
                        pal.dark,
                    );
                    draw_panel(
                        card_rect,
                        ctx.state.config.corners,
                        c.s(18.0),
                        pal.surface,
                        Some((pal.hairline, c.px(1.5))),
                    );
                    draw_pill(
                        c.rect(ux + cell_w * 0.5 - 26.0, uy + cell_h - 10.0, 52.0, 6.0),
                        pal.accent_ink,
                        None,
                    );
                }
                HighlightStyle::None => {}
            }
        }

        let sx = ux + (cell_w - s_size) * 0.5;
        let sy = uy + 8.0 + (rule.still_size - s_size) * 0.5;
        let srect = c.rect(sx, sy, s_size, s_size);
        if is_focus {
            ctx.sprites
                .draw_animated(&shelf.sprite_key, srect, Rgba::rgb(255, 255, 255));
        } else {
            ctx.sprites
                .draw_still(&shelf.sprite_key, srect, Rgba::rgba(255, 255, 255, 180));
        }

        let lbl = ctx.fonts.fit_ellipsis(
            shelf.short_name(zh),
            c.s(cell_w - 14.0),
            c.s(rule.label_size),
            if is_focus {
                Weight::Bold
            } else {
                Weight::Regular
            },
        );
        ctx.fonts.draw_centered(
            &lbl,
            c.x(ux + cell_w * 0.5),
            c.y(uy + rule.still_size + 12.0),
            c.s(rule.label_size),
            if is_focus {
                Weight::Bold
            } else {
                Weight::Regular
            },
            if is_focus { pal.text } else { pal.text_soft },
        );
    }

    unsafe {
        rl::EndScissorMode();
    }

    // Selected shelf caption bar above footer
    let cur = &ctx.state.shelves[ctx.state.shelf_idx];
    let summary = format!(
        "{}  ·  {}",
        cur.full_name(zh),
        item_count(lang, cur.apps.len(), cur.key == "apps")
    );
    ctx.fonts.draw(
        &summary,
        c.x(48.0),
        c.y(c.h - 102.0),
        c.s(28.0),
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

    // Shelf header bar: small still sprite + full shelf name + item count
    let hy = 68.0;
    ctx.sprites.draw_still(
        &shelf.sprite_key,
        c.rect(36.0, hy - 4.0, 44.0, 44.0),
        Rgba::rgb(255, 255, 255),
    );
    ctx.fonts.draw(
        shelf.full_name(zh),
        c.x(92.0),
        c.y(hy),
        c.s(34.0),
        Weight::Bold,
        pal.text,
    );
    let title_w_u = ctx
        .fonts
        .measure(shelf.full_name(zh), c.s(34.0), Weight::Bold)
        / c.scale;
    draw_pill(
        c.rect(92.0, hy + 40.0, title_w_u.min(180.0), 5.0),
        sys_mark,
        None,
    );

    let count_str = item_count(lang, shelf.apps.len(), shelf.key == "apps");
    ctx.fonts.draw_right(
        &count_str,
        c.x(c.w - 36.0),
        c.y(hy + 6.0),
        c.s(24.0),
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
    let base_h = 310.0;
    let focus_scale = match ctx.state.config.highlight {
        HighlightStyle::Lift => 1.15,
        HighlightStyle::Bar => 1.10,
        HighlightStyle::Border => 1.07,
        HighlightStyle::None => 1.10,
    };
    let stride = 286.0;
    let row_cy = 320.0;

    // Draw outer cards first, then focused card last so shadows/rings sit cleanly on top.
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
            draw_soft_shadow(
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
                draw_panel(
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
            zh,
        );
    }

    if ctx.state.config.highlight == HighlightStyle::Bar {
        draw_pill(
            c.rect(center_x - 36.0, row_cy + base_h * 0.57 + 8.0, 72.0, 7.0),
            pal.accent_ink,
            None,
        );
    }

    // Focused game title, favorite heart, and metadata line below carousel (`DESIGN.md` §11.1)
    let app = &shelf.apps[ctx.state.item_idx];
    let title = app.display_name(zh);
    let is_fav = ctx.state.config.favorites.contains(&app.id) && shelf.key != "favorites";
    let title_y = c.h - 178.0;
    let title_sz = c.s(42.0);
    let max_title_w = c.s(c.w - 160.0);
    let meas_w = ctx
        .fonts
        .measure(title, title_sz, Weight::Bold)
        .min(max_title_w);
    let heart_pad = if is_fav { c.s(36.0) } else { 0.0 };
    let start_x = c.x(center_x) - (meas_w + heart_pad) * 0.5;
    if is_fav {
        draw_heart(
            start_x + c.s(14.0),
            c.y(title_y + 22.0),
            c.s(24.0),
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
        c.y(title_y + 52.0),
        c.s(24.0),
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

    let cols = 4usize;
    let margin_x = 48.0;
    let gap = 22.0;
    let card_w = (c.w - margin_x * 2.0 - gap * (cols as f32 - 1.0)) / cols as f32;
    let card_h = card_w * 1.05;
    let area_top = 132.0;
    let area_h = c.h - 270.0;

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

    unsafe {
        rl::BeginScissorMode(
            0,
            c.y(area_top - 10.0) as i32,
            c.screen_w as i32,
            c.s(area_h + 20.0) as i32,
        );
    }

    for (i, app) in shelf.apps.iter().enumerate() {
        let r = i / cols;
        let col = i % cols;
        let ux = margin_x + col as f32 * (card_w + gap);
        let uy = area_top + r as f32 * row_step - ctx.state.anim_grid_scroll;
        if uy + card_h < area_top - 20.0 || uy > area_top + area_h + 20.0 {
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
            draw_soft_shadow(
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
                draw_panel(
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
            zh,
        );
    }

    unsafe {
        rl::EndScissorMode();
    }

    let app = &shelf.apps[ctx.state.item_idx];
    let now = unix_now();
    ctx.fonts.draw_marquee(
        app.display_name(zh),
        c.x(48.0),
        c.y(c.h - 122.0),
        c.s(c.w - 96.0),
        c.s(32.0),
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
        c.x(48.0),
        c.y(c.h - 84.0),
        c.s(22.0),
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

    // Two-column split (`DESIGN.md` §11.39): left scrollable list, right large preview card.
    let list_x = 40.0;
    let list_w = c.w * 0.54;
    let top_y = 138.0;
    let row_h = 56.0;
    let visible_rows = ((c.h - 216.0) / row_h).floor().max(4.0) as usize;
    let scroll_first = if ctx.state.item_idx >= visible_rows {
        ctx.state.item_idx - visible_rows + 1
    } else {
        0
    };

    for slot in 0..visible_rows {
        let i = scroll_first + slot;
        if i >= count {
            break;
        }
        let app = &shelf.apps[i];
        let is_focus = i == ctx.state.item_idx;
        let ry = top_y + slot as f32 * row_h;
        let row_rect = c.rect(list_x, ry, list_w, row_h - 6.0);

        if is_focus {
            draw_panel(
                row_rect,
                ctx.state.config.corners,
                c.s(14.0),
                pal.accent,
                None,
            );
        }

        let fg = if is_focus {
            pal.on_accent
        } else {
            pal.text_soft
        };
        let mut tx = list_x + 18.0;
        if ctx.state.config.favorites.contains(&app.id) {
            draw_heart(
                c.x(tx + 8.0),
                c.y(ry + (row_h - 6.0) * 0.5),
                c.s(16.0),
                if is_focus {
                    pal.on_accent
                } else {
                    pal.favorite
                },
            );
            tx += 26.0;
        }

        let badge_w = if app.has_update || app.running {
            72.0
        } else {
            18.0
        };
        let max_w = c.s(list_x + list_w - tx - badge_w);
        let name = app.display_name(zh);
        if is_focus {
            ctx.fonts.draw_marquee(
                name,
                c.x(tx),
                c.y(ry + 11.0),
                max_w,
                c.s(26.0),
                Weight::Bold,
                fg,
                ctx.state.focus_age,
            );
        } else {
            let fitted = ctx
                .fonts
                .fit_ellipsis(name, max_w, c.s(26.0), Weight::Regular);
            ctx.fonts.draw(
                &fitted,
                c.x(tx),
                c.y(ry + 11.0),
                c.s(26.0),
                Weight::Regular,
                fg,
            );
        }

        if app.running {
            draw_play_tri(
                c.x(list_x + list_w - 22.0),
                c.y(ry + (row_h - 6.0) * 0.5),
                c.s(13.0),
                if is_focus {
                    pal.on_accent
                } else {
                    pal.accent_ink
                },
            );
        } else if app.has_update {
            unsafe {
                rl::DrawCircleV(
                    rl::Vector2 {
                        x: c.x(list_x + list_w - 22.0),
                        y: c.y(ry + (row_h - 6.0) * 0.5),
                    },
                    c.s(5.5),
                    if is_focus {
                        pal.on_accent
                    } else {
                        pal.accent_ink
                    }
                    .into(),
                );
            }
        }
    }

    // Right preview panel
    let right_x = list_x + list_w + 36.0;
    let right_w = c.w - right_x - 40.0;
    let card_sz = right_w.min(310.0);
    let card_x = right_x + (right_w - card_sz) * 0.5;
    let card_y = top_y + 4.0;
    let app = &shelf.apps[ctx.state.item_idx];
    let card_rect = c.rect(card_x, card_y, card_sz, card_sz * 1.06);
    draw_soft_shadow(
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
        zh,
    );

    let now = unix_now();
    let info_y = card_y + card_sz * 1.06 + 22.0;
    ctx.fonts.draw_centered(
        &format!(
            "{}  ·  v{}",
            platform_label(app.platform.as_deref(), zh),
            app.version
        ),
        c.x(right_x + right_w * 0.5),
        c.y(info_y),
        c.s(22.0),
        Weight::Bold,
        pal.text_soft,
    );
    ctx.fonts.draw_centered(
        &relative_time(lang, app.last_played_at, now),
        c.x(right_x + right_w * 0.5),
        c.y(info_y + 32.0),
        c.s(21.0),
        Weight::Regular,
        pal.text_dim,
    );
}

/// Draws a cover card: real `icon_path` framed cleanly, OR a deterministic ZyperOS-style
/// procedural cover with era accents, faint console watermark, and bold legible title (`DESIGN.md` §11.1).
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

    draw_panel(rect, corners, radius, card_bg, None);

    // Clip decorative layers cleanly inside card bounds
    unsafe {
        rl::BeginScissorMode(
            rect.x.floor() as i32,
            rect.y.floor() as i32,
            rect.width.ceil() as i32,
            rect.height.ceil() as i32,
        );
    }

    if let Some(icon_tex) = sprites.app_icon(app.icon_path.as_deref()) {
        // Real installed app icon drawn cleanly edge-to-edge on card
        let src = rl::Rectangle {
            x: 0.0,
            y: 0.0,
            width: icon_tex.width as f32,
            height: icon_tex.height as f32,
        };
        let tint = if dim_toward_ground > 0.0 {
            Rgba::rgb(220, 220, 220)
        } else {
            Rgba::rgb(255, 255, 255)
        };
        unsafe {
            rl::DrawTexturePro(
                icon_tex,
                src,
                rect,
                rl::Vector2 { x: 0.0, y: 0.0 },
                0.0,
                tint.into(),
            );
        }
    } else {
        // ZyperOS deterministic procedural cover (`DESIGN.md` §11.1):
        // geometric band/disc + faint console watermark + high-contrast title band.
        let shape_kind = hash % 3;
        let shape_col = accent2.with_alpha(if dim_toward_ground > 0.0 { 70 } else { 110 });
        unsafe {
            match shape_kind {
                0 => {
                    // Sunset disc
                    rl::DrawCircleV(
                        rl::Vector2 {
                            x: rect.x + rect.width * 0.72,
                            y: rect.y + rect.height * 0.28,
                        },
                        rect.width * 0.34,
                        shape_col.into(),
                    );
                }
                1 => {
                    // Two crisp diagonal/horizontal bands
                    rl::DrawRectangleRec(
                        rl::Rectangle {
                            x: rect.x,
                            y: rect.y + rect.height * 0.16,
                            width: rect.width,
                            height: rect.height * 0.14,
                        },
                        shape_col.into(),
                    );
                    rl::DrawRectangleRec(
                        rl::Rectangle {
                            x: rect.x,
                            y: rect.y + rect.height * 0.35,
                            width: rect.width,
                            height: rect.height * 0.06,
                        },
                        shape_col.into(),
                    );
                }
                _ => {
                    // Corner quarter-circle + stripe
                    rl::DrawCircleV(
                        rl::Vector2 {
                            x: rect.x + rect.width,
                            y: rect.y,
                        },
                        rect.width * 0.56,
                        shape_col.into(),
                    );
                }
            }
        }

        // Faint console watermark in top-right corner
        let wm_sz = rect.width * 0.44;
        sprites.draw_still(
            &shelf.sprite_key,
            rl::Rectangle {
                x: rect.x + rect.width - wm_sz - rect.width * 0.06,
                y: rect.y + rect.height * 0.06,
                width: wm_sz,
                height: wm_sz,
            },
            Rgba::rgba(255, 255, 255, 115),
        );

        // Dark rounded lower overlay inside the card (keeps corners 100% crisp with zero bleed)
        let inset = c.px(2.0);
        let band_h = rect.height * 0.46;
        let band_rect = rl::Rectangle {
            x: rect.x + inset,
            y: rect.y + rect.height - band_h - inset,
            width: (rect.width - inset * 2.0).max(1.0),
            height: band_h,
        };
        draw_panel(
            band_rect,
            corners,
            (radius - inset).max(0.0),
            Rgba::rgba(14, 16, 15, 198),
            None,
        );

        // Crisp hard-left cover typography (`DESIGN.md` §11.1)
        let pad_x = rect.width * 0.09;
        let title_sz = (rect.width * 0.135).clamp(16.0, 34.0);
        let lines = fonts.wrap_lines(
            app.display_name(zh),
            rect.width - pad_x * 2.0,
            title_sz,
            Weight::Bold,
        );
        let shown = lines.len().min(3);
        let line_step = title_sz * 1.15;
        let text_bottom = rect.y + rect.height - rect.height * 0.11;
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
        // System signature color rule under title
        unsafe {
            rl::DrawRectangleRounded(
                rl::Rectangle {
                    x: rect.x + pad_x,
                    y: text_bottom + 4.0,
                    width: rect.width * 0.24,
                    height: (rect.height * 0.018).max(3.0),
                },
                1.0,
                4,
                pal.accent.into(),
            );
        }
    }

    // One-shot focus sheen sweep (`DESIGN.md` §11.1), inset cleanly inside rounded corners
    if is_focus && sheen_t < 1.0 {
        let sx = rect.x - rect.width * 0.3 + (rect.width * 1.6) * ease_out_cubic(sheen_t);
        let alpha = ((1.0 - sheen_t) * 52.0) as u8;
        let pad = radius * 0.65;
        let sw = (rect.width * 0.18).min((rect.x + rect.width - pad - sx).max(0.0));
        if sw > 1.0 {
            unsafe {
                rl::DrawRectangleRounded(
                    rl::Rectangle {
                        x: sx.max(rect.x + pad),
                        y: rect.y + pad,
                        width: sw,
                        height: (rect.height - pad * 2.0).max(1.0),
                    },
                    0.5,
                    6,
                    Rgba::rgba(255, 255, 255, alpha).into(),
                );
            }
        }
    }

    unsafe {
        rl::EndScissorMode();
    }

    // 1px hairline border (`DESIGN.md` §3.5)
    draw_panel(
        rect,
        corners,
        radius,
        Rgba::rgba(0, 0, 0, 0),
        Some((pal.hairline, c.px(1.5))),
    );

    // Art badges at top-left (`DESIGN.md` §11.1 `artbadge`): vector running / update / favorite discs
    let badge_d = (rect.width * 0.15).clamp(20.0, 36.0);
    let mut bx = rect.x + badge_d * 0.5 + rect.width * 0.05;
    let by = rect.y + badge_d * 0.5 + rect.width * 0.05;
    if app.running {
        draw_badge_disc(bx, by, badge_d, pal);
        draw_play_tri(bx + 1.0, by, badge_d * 0.44, pal.accent_ink);
        bx += badge_d + 6.0;
    }
    if app.has_update {
        draw_badge_disc(bx, by, badge_d, pal);
        draw_up_arrow(bx, by, badge_d * 0.48, pal.accent_ink);
        bx += badge_d + 6.0;
    }
    if is_fav && !is_focus {
        draw_badge_disc(bx, by, badge_d, pal);
        draw_heart(bx, by, badge_d * 0.52, pal.favorite);
    }
}

fn draw_badge_disc(cx: f32, cy: f32, diam: f32, pal: &Palette) {
    unsafe {
        rl::DrawCircleV(
            rl::Vector2 { x: cx, y: cy + 2.0 },
            diam * 0.5,
            Rgba::rgba(17, 19, 16, if pal.dark { 110 } else { 60 }).into(),
        );
        rl::DrawCircleV(rl::Vector2 { x: cx, y: cy }, diam * 0.5, pal.surface.into());
    }
}

fn draw_play_tri(cx: f32, cy: f32, size: f32, color: Rgba) {
    let half_h = size * 0.52;
    let half_w = size * 0.46;
    unsafe {
        rl::DrawTriangle(
            rl::Vector2 {
                x: cx - half_w * 0.75,
                y: cy - half_h,
            },
            rl::Vector2 {
                x: cx - half_w * 0.75,
                y: cy + half_h,
            },
            rl::Vector2 {
                x: cx + half_w,
                y: cy,
            },
            color.into(),
        );
    }
}

fn draw_up_arrow(cx: f32, cy: f32, size: f32, color: Rgba) {
    let c: rl::Color = color.into();
    let head = size * 0.45;
    let stem_w = (size * 0.24).max(2.0);
    let stem_h = size * 0.52;
    unsafe {
        rl::DrawTriangle(
            rl::Vector2 {
                x: cx,
                y: cy - size * 0.55,
            },
            rl::Vector2 {
                x: cx - head,
                y: cy - size * 0.02,
            },
            rl::Vector2 {
                x: cx + head,
                y: cy - size * 0.02,
            },
            c,
        );
        rl::DrawRectangleRec(
            rl::Rectangle {
                x: cx - stem_w * 0.5,
                y: cy - size * 0.08,
                width: stem_w,
                height: stem_h,
            },
            c,
        );
    }
}

// ---------------------------------------------------------------------------
// Modals: 5-Tab Menu, Live Dual Theme Preview, App Details, Welcome, Licenses
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn draw_menu_modal(
    c: &Canvas,
    pal: &Palette,
    tab: MenuTab,
    row: usize,
    state: &AppState,
    host: &HostClient,
    audio: &AudioEngine,
    fonts: &FontBank,
) {
    let lang = state.lang();
    unsafe {
        rl::DrawRectangle(
            0,
            0,
            c.screen_w as i32,
            c.screen_h as i32,
            pal.scrim_menu.into(),
        );
    }

    let mw = (c.w - 144.0).min(860.0);
    let mh = (c.h - 144.0).min(596.0);
    let mx = (c.w - mw) * 0.5;
    let my = (c.h - mh) * 0.5;
    let panel = c.rect(mx, my, mw, mh);

    draw_soft_shadow(panel, state.config.corners, c.s(22.0), c.s(14.0), pal.dark);
    draw_panel(
        panel,
        state.config.corners,
        c.s(22.0),
        pal.surface,
        Some((pal.edge, c.px(2.5))),
    );

    // Tab bar with L1 / R1 pill glyphs
    let tab_y = my + 24.0;
    draw_pill(
        c.rect(mx + 24.0, tab_y + 4.0, 44.0, 28.0),
        pal.raised,
        Some((pal.edge, c.px(1.5))),
    );
    fonts.draw_centered(
        "L1",
        c.x(mx + 46.0),
        c.y(tab_y + 8.0),
        c.s(18.0),
        Weight::Bold,
        pal.text_soft,
    );
    draw_pill(
        c.rect(mx + mw - 68.0, tab_y + 4.0, 44.0, 28.0),
        pal.raised,
        Some((pal.edge, c.px(1.5))),
    );
    fonts.draw_centered(
        "R1",
        c.x(mx + mw - 46.0),
        c.y(tab_y + 8.0),
        c.s(18.0),
        Weight::Bold,
        pal.text_soft,
    );

    let tabs_x0 = mx + 82.0;
    let tabs_w = mw - 164.0;
    let slot_w = tabs_w / MenuTab::ALL.len() as f32;
    for (ti, t) in MenuTab::ALL.iter().enumerate() {
        let active = *t == tab;
        let tcx = tabs_x0 + (ti as f32 + 0.5) * slot_w;
        fonts.draw_centered(
            t.label(lang),
            c.x(tcx),
            c.y(tab_y + 2.0),
            c.s(24.0),
            if active {
                Weight::Bold
            } else {
                Weight::Regular
            },
            if active { pal.text } else { pal.text_dim },
        );
        if active {
            draw_pill(
                c.rect(tcx - 32.0, tab_y + 38.0, 64.0, 6.0),
                pal.accent_ink,
                None,
            );
        }
    }

    // Divider line
    unsafe {
        rl::DrawRectangleRec(
            c.rect(mx + 24.0, tab_y + 52.0, mw - 48.0, 2.0),
            pal.edge.into(),
        );
    }

    // Rows
    let rows = state.menu_rows(tab, host, audio);
    let list_y = tab_y + 68.0;
    let row_h = 56.0;
    let max_vis = ((mh - 160.0) / row_h).floor().max(4.0) as usize;
    let first = if row >= max_vis { row - max_vis + 1 } else { 0 };

    for slot in 0..max_vis {
        let idx = first + slot;
        let Some(item) = rows.get(idx) else { break };
        let selected = idx == row;
        let ry = list_y + slot as f32 * row_h;
        let rrect = c.rect(mx + 24.0, ry, mw - 48.0, row_h - 6.0);
        if selected {
            let fill = if item.destructive {
                pal.warning
            } else {
                pal.accent
            };
            draw_panel(rrect, state.config.corners, c.s(14.0), fill, None);
        }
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

        fonts.draw(
            &item.label,
            c.x(mx + 44.0),
            c.y(ry + 11.0),
            c.s(25.0),
            if selected {
                Weight::Bold
            } else {
                Weight::Regular
            },
            fg,
        );
        let val_fit = fonts.fit_ellipsis(&item.value, c.s(mw * 0.44), c.s(24.0), Weight::Bold);
        fonts.draw_right(
            &val_fit,
            c.x(mx + mw - 44.0),
            c.y(ry + 11.0),
            c.s(24.0),
            Weight::Bold,
            val_fg,
        );
    }

    // Modal footer hint
    let mfy = my + mh - 46.0;
    let (a_g, b_g) = if state.profile.swap_ab {
        ("B", "A")
    } else {
        ("A", "B")
    };
    let mut hx = mx + 28.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        hx,
        mfy,
        b_g,
        pick(lang, "Close", "关闭"),
        false,
        false,
    ) + 22.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        hx,
        mfy,
        a_g,
        pick(lang, "Select / Change", "选择 / 切换"),
        false,
        true,
    ) + 22.0;
    let _ = draw_key_hint(
        c,
        pal,
        fonts,
        hx,
        mfy,
        "< >",
        pick(lang, "Adjust", "调节"),
        true,
        false,
    );
}

/// Live side-by-side Light & Dark miniature UI preview Theme editor (`MENU > Display > Theme`).
fn draw_theme_editor_modal(
    c: &Canvas,
    pal: &Palette,
    row: usize,
    state: &AppState,
    fonts: &FontBank,
) {
    let lang = state.lang();
    unsafe {
        rl::DrawRectangle(
            0,
            0,
            c.screen_w as i32,
            c.screen_h as i32,
            pal.scrim_menu.into(),
        );
    }

    let mw = (c.w - 112.0).min(900.0);
    let mh = (c.h - 92.0).min(660.0);
    let mx = (c.w - mw) * 0.5;
    let my = (c.h - mh) * 0.5;
    let panel = c.rect(mx, my, mw, mh);

    draw_soft_shadow(panel, state.config.corners, c.s(22.0), c.s(14.0), pal.dark);
    draw_panel(
        panel,
        state.config.corners,
        c.s(22.0),
        pal.surface,
        Some((pal.edge, c.px(2.5))),
    );

    fonts.draw(
        pick(lang, "Theme & Appearance", "主题与外观预览"),
        c.x(mx + 32.0),
        c.y(my + 22.0),
        c.s(30.0),
        Weight::Bold,
        pal.text,
    );

    // Side-by-side Live Light & Dark miniature previews!
    let prev_y = my + 68.0;
    let prev_gap = 24.0;
    let prev_w = (mw - 64.0 - prev_gap) * 0.5;
    let prev_h = 186.0;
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
        mx + 32.0,
        prev_y,
        prev_w,
        prev_h,
        &light_pal,
        state.config.corners,
        state.config.highlight,
        pick(lang, "Light · Warm", "浅色预览"),
        fonts,
    );
    draw_mini_preview(
        c,
        mx + 32.0 + prev_w + prev_gap,
        prev_y,
        prev_w,
        prev_h,
        &dark_pal,
        state.config.corners,
        state.config.highlight,
        pick(lang, "Dark · Night", "深色预览"),
        fonts,
    );

    // 6 Theme option rows below previews
    let list_y = prev_y + prev_h + 22.0;
    let row_h = 52.0;
    for (i, &kind) in ThemeRowKind::ALL.iter().enumerate() {
        let selected = i == row;
        let ry = list_y + i as f32 * row_h;
        let rrect = c.rect(mx + 24.0, ry, mw - 48.0, row_h - 6.0);
        if selected {
            draw_panel(rrect, state.config.corners, c.s(13.0), pal.accent, None);
        }
        let (lbl, val) = theme_row_label_value(kind, &state.config, lang);
        let fg = if selected {
            pal.on_accent
        } else {
            pal.text_soft
        };
        let val_fg = if selected { pal.on_accent } else { pal.text };
        fonts.draw(
            lbl,
            c.x(mx + 42.0),
            c.y(ry + 10.0),
            c.s(24.0),
            if selected {
                Weight::Bold
            } else {
                Weight::Regular
            },
            fg,
        );

        // Draw live color swatch beside Accent / Tone values
        let mut right_edge = mx + mw - 42.0;
        if kind == ThemeRowKind::Accent {
            let sw_rect = c.rect(right_edge - 24.0, ry + 11.0, 24.0, 24.0);
            draw_pill(
                sw_rect,
                state.config.accent.fill(),
                Some((pal.ink, c.px(1.5))),
            );
            right_edge -= 34.0;
        }
        fonts.draw_right(
            val,
            c.x(right_edge),
            c.y(ry + 10.0),
            c.s(24.0),
            Weight::Bold,
            val_fg,
        );
    }

    let mfy = my + mh - 44.0;
    let b_g = if state.profile.swap_ab { "A" } else { "B" };
    let mut hx = mx + 28.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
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
    fonts: &FontBank,
) {
    let frame = c.rect(ux, uy, uw, uh);
    draw_panel(
        frame,
        corners,
        c.s(14.0),
        p.ground,
        Some((p.edge, c.px(2.0))),
    );

    // Mini status bar
    fonts.draw(
        "10:08",
        c.x(ux + 16.0),
        c.y(uy + 12.0),
        c.s(15.0),
        Weight::Bold,
        p.text_soft,
    );
    fonts.draw_right(
        caption,
        c.x(ux + uw - 16.0),
        c.y(uy + 12.0),
        c.s(15.0),
        Weight::Regular,
        p.text_dim,
    );

    // Three miniature cover cards showing current highlight style
    let card_w = 72.0;
    let card_h = 84.0;
    let gap = 16.0;
    let total_w = card_w * 3.0 + gap * 2.0;
    let start_x = ux + (uw - total_w) * 0.5;
    let cy = uy + 46.0;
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
            draw_panel(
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
            draw_soft_shadow(r, corners, c.s(9.0), c.s(8.0), p.dark);
        }
        draw_panel(
            r,
            corners,
            c.s(9.0),
            if focus { col } else { col.mix(p.ground, 0.25) },
            Some((p.hairline, c.px(1.0))),
        );
        if focus && highlight == HighlightStyle::Bar {
            draw_pill(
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

    // Mini accent pill row at bottom of preview
    let pill = c.rect(ux + 16.0, uy + uh - 36.0, uw - 32.0, 24.0);
    draw_panel(pill, corners, c.s(8.0), p.accent, None);
    fonts.draw(
        "Focused Selection",
        c.x(ux + 28.0),
        c.y(uy + uh - 32.0),
        c.s(15.0),
        Weight::Bold,
        p.on_accent,
    );
}

fn draw_app_details_modal(
    c: &Canvas,
    pal: &Palette,
    app_id: &str,
    row: usize,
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

    unsafe {
        rl::DrawRectangle(
            0,
            0,
            c.screen_w as i32,
            c.screen_h as i32,
            pal.scrim_menu.into(),
        );
    }

    let mw = 780.0;
    let mh = 456.0;
    let mx = (c.w - mw) * 0.5;
    let my = (c.h - mh) * 0.5;
    let panel = c.rect(mx, my, mw, mh);
    draw_soft_shadow(
        panel,
        ctx.state.config.corners,
        c.s(22.0),
        c.s(14.0),
        pal.dark,
    );
    draw_panel(
        panel,
        ctx.state.config.corners,
        c.s(22.0),
        pal.surface,
        Some((pal.edge, c.px(2.5))),
    );

    // Left cover
    let cover_rect = c.rect(mx + 32.0, my + 32.0, 224.0, 260.0);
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
        zh,
    );

    // Right metadata + actions
    let rx = mx + 284.0;
    let rw = mw - 316.0;
    ctx.fonts.draw_marquee(
        app.display_name(zh),
        c.x(rx),
        c.y(my + 32.0),
        c.s(rw),
        c.s(34.0),
        Weight::Bold,
        pal.text,
        ctx.state.focus_age,
    );
    ctx.fonts.draw(
        &app.id,
        c.x(rx),
        c.y(my + 76.0),
        c.s(19.0),
        Weight::Regular,
        pal.text_dim,
    );
    let meta = format!(
        "{}  ·  v{}  ·  {}",
        platform_label(app.platform.as_deref(), zh),
        app.version,
        relative_time(lang, app.last_played_at, unix_now())
    );
    ctx.fonts.draw(
        &meta,
        c.x(rx),
        c.y(my + 106.0),
        c.s(21.0),
        Weight::Regular,
        pal.text_soft,
    );

    let actions = ctx.state.app_detail_actions(&app, ctx.host);
    let ay0 = my + 158.0;
    let rh = 54.0;
    for (i, (label, _)) in actions.iter().enumerate() {
        let sel = i == row;
        let ry = ay0 + i as f32 * rh;
        if sel {
            draw_panel(
                c.rect(rx, ry, rw, rh - 6.0),
                ctx.state.config.corners,
                c.s(12.0),
                pal.accent,
                None,
            );
        }
        ctx.fonts.draw(
            label,
            c.x(rx + 18.0),
            c.y(ry + 11.0),
            c.s(24.0),
            if sel { Weight::Bold } else { Weight::Regular },
            if sel { pal.on_accent } else { pal.text_soft },
        );
    }

    // Bottom hint
    let b_g = if ctx.state.profile.swap_ab { "A" } else { "B" };
    draw_key_hint(
        c,
        pal,
        ctx.fonts,
        mx + 32.0,
        my + mh - 46.0,
        b_g,
        pick(lang, "Close", "关闭"),
        false,
        false,
    );
}

fn draw_welcome_modal(c: &Canvas, pal: &Palette, state: &AppState, fonts: &FontBank) {
    let lang = state.lang();
    unsafe {
        rl::DrawRectangle(
            0,
            0,
            c.screen_w as i32,
            c.screen_h as i32,
            pal.scrim_menu.into(),
        );
    }

    let mw = (c.w - 120.0).min(880.0);
    let mh = (c.h - 116.0).min(610.0);
    let mx = (c.w - mw) * 0.5;
    let my = (c.h - mh) * 0.5;
    let panel = c.rect(mx, my, mw, mh);

    draw_soft_shadow(panel, state.config.corners, c.s(24.0), c.s(16.0), pal.dark);
    draw_panel(
        panel,
        state.config.corners,
        c.s(24.0),
        pal.surface,
        Some((pal.edge, c.px(2.5))),
    );

    // Top lime pill accent badge
    draw_pill(
        c.rect(mx + 36.0, my + 30.0, 68.0, 8.0),
        pal.accent_ink,
        None,
    );
    fonts.draw(
        pick(lang, "Welcome to Shelf Launcher", "欢迎使用书架启动器"),
        c.x(mx + 36.0),
        c.y(my + 50.0),
        c.s(38.0),
        Weight::Bold,
        pal.text,
    );
    fonts.draw(
        pick(
            lang,
            "Built with ZyperOS's GPL-3.0 Design System & Animated System Art",
            "基于 ZyperOS 开源 GPL-3.0 设计体系与动画主机像素素材构建",
        ),
        c.x(mx + 36.0),
        c.y(my + 98.0),
        c.s(22.0),
        Weight::Bold,
        pal.accent_ink,
    );

    // Highlighted upstream credit box (`https://zyperos.com` + `github.com/tarikbc/ZyperOS`)
    let card_y = my + 144.0;
    let card_h = 342.0;
    draw_panel(
        c.rect(mx + 36.0, card_y, mw - 72.0, card_h),
        state.config.corners,
        c.s(16.0),
        pal.ground,
        Some((pal.edge, c.px(1.5))),
    );

    let mut ty = card_y + 20.0;
    let wrap_w = c.s(mw - 120.0);
    for (idx, para) in i18n::welcome_lines(lang).iter().enumerate() {
        let is_link = idx == 2 || idx == 3;
        let sz = if is_link { 22.0 } else { 21.0 };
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
        let wrapped = fonts.wrap_lines(para, wrap_w, c.s(sz), wt);
        for line in wrapped {
            fonts.draw(&line, c.x(mx + 58.0), c.y(ty), c.s(sz), wt, col);
            ty += sz + 7.0;
        }
        ty += if is_link { 4.0 } else { 10.0 };
    }

    // Bottom CTA button
    let a_g = if state.profile.swap_ab { "B" } else { "A" };
    let cta_lbl = pick(lang, "Get Started", "开始使用");
    let cta_w = 240.0;
    let cta_rect = c.rect(mx + mw - 36.0 - cta_w, my + mh - 76.0, cta_w, 48.0);
    draw_panel(cta_rect, state.config.corners, c.s(24.0), pal.accent, None);
    fonts.draw_centered(
        &format!("({a_g})  {cta_lbl}"),
        cta_rect.x + cta_rect.width * 0.5,
        cta_rect.y + c.s(11.0),
        c.s(24.0),
        Weight::Bold,
        pal.on_accent,
    );

    fonts.draw(
        pick(
            lang,
            "GPL-3.0-only · View full NOTICE anytime in Menu > About",
            "GPL-3.0-only · 可随时在 菜单 > 关于 查看完整协议",
        ),
        c.x(mx + 36.0),
        c.y(my + mh - 62.0),
        c.s(19.0),
        Weight::Regular,
        pal.text_dim,
    );
}

fn draw_licenses_modal(c: &Canvas, pal: &Palette, page: usize, state: &AppState, fonts: &FontBank) {
    let lang = state.lang();
    let pages = i18n::license_pages(lang);
    let page = page.min(pages.len().saturating_sub(1));
    let (heading, lines) = &pages[page];

    unsafe {
        rl::DrawRectangle(
            0,
            0,
            c.screen_w as i32,
            c.screen_h as i32,
            pal.scrim_menu.into(),
        );
    }

    let mw = (c.w - 112.0).min(890.0);
    let mh = (c.h - 104.0).min(636.0);
    let mx = (c.w - mw) * 0.5;
    let my = (c.h - mh) * 0.5;
    let panel = c.rect(mx, my, mw, mh);

    draw_soft_shadow(panel, state.config.corners, c.s(22.0), c.s(14.0), pal.dark);
    draw_panel(
        panel,
        state.config.corners,
        c.s(22.0),
        pal.surface,
        Some((pal.edge, c.px(2.5))),
    );

    fonts.draw(
        heading,
        c.x(mx + 34.0),
        c.y(my + 26.0),
        c.s(30.0),
        Weight::Bold,
        pal.text,
    );
    fonts.draw_right(
        &format!("{} / {}", page + 1, pages.len()),
        c.x(mx + mw - 34.0),
        c.y(my + 30.0),
        c.s(22.0),
        Weight::Regular,
        pal.text_dim,
    );
    unsafe {
        rl::DrawRectangleRec(
            c.rect(mx + 24.0, my + 72.0, mw - 48.0, 2.0),
            pal.edge.into(),
        );
    }

    let mut ty = my + 90.0;
    let wrap_w = c.s(mw - 72.0);
    for para in lines {
        if para.is_empty() {
            ty += 12.0;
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
        for wline in fonts.wrap_lines(para, wrap_w, c.s(21.0), wt) {
            fonts.draw(&wline, c.x(mx + 36.0), c.y(ty), c.s(21.0), wt, col);
            ty += 28.0;
        }
    }

    let b_g = if state.profile.swap_ab { "A" } else { "B" };
    let mut hx = mx + 32.0;
    hx += draw_key_hint(
        c,
        pal,
        fonts,
        hx,
        my + mh - 48.0,
        b_g,
        pick(lang, "Back", "返回"),
        false,
        false,
    ) + 22.0;
    let _ = draw_key_hint(
        c,
        pal,
        fonts,
        hx,
        my + mh - 48.0,
        "L1 / R1",
        pick(lang, "Page", "翻页"),
        true,
        true,
    );
}

fn draw_toast(
    c: &Canvas,
    pal: &Palette,
    text: &str,
    is_warning: bool,
    corners: Corners,
    fonts: &FontBank,
) {
    let sz = c.s(22.0);
    let tw_u = (fonts.measure(text, sz, Weight::Bold) / c.scale).min(c.w - 160.0);
    let pw = tw_u + 44.0;
    let ph = 42.0;
    let px = (c.w - pw) * 0.5;
    let py = 66.0;
    let rect = c.rect(px, py, pw, ph);
    draw_soft_shadow(rect, corners, c.s(21.0), c.s(8.0), pal.dark);
    draw_panel(
        rect,
        corners,
        c.s(21.0),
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
        rect.y + c.s(9.0),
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
