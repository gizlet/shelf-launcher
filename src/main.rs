//! Shelf Launcher · 书架启动器 (`io.gizlet.shelf-launcher`)
//!
//! A complete pixel-art shelf home screen launcher for Gizlet OS (v0.19.0+),
//! built with ZyperOS's GPL-3.0 design system, animated console sprites,
//! synthesized UI sounds, and CC0 chiptune menu music.
//!
//! Modes:
//! - Default: connects to `GIZLET_HOST_SOCK` on Gizlet OS (or `gizlet host mock` on desktop).
//!   If opened directly without host permissions/socket, opens cleanly to the interactive Setup Guide.
//! - `--demo`: runs with a realistic built-in demo library on desktop.
//! - `--list`: prints host greeting, shelves, and installed apps without opening a window.
//! - `--capture <DIR>`: renders 7 authentic 1024×768 Store screenshots to `<DIR>` and reports
//!   each scene's exact 2D vertex & scissor budget.
//! - `--width W --height H --lang LANG`: override desktop window size or language for testing.
//!
//! SPDX-License-Identifier: GPL-3.0-only

use gizlet_device_input::{Button, Input};
use raylib_sys as rl;
use shelf_launcher::audio::{AudioEngine, OtherAudio};
use shelf_launcher::config::LauncherConfig;
use shelf_launcher::design::{Appearance, HomeLayout, ShelfView, TextSize};
use shelf_launcher::fonts::FontBank;
use shelf_launcher::host::{HostClient, StartupHost};
use shelf_launcher::qr::QrCache;
use shelf_launcher::shapes::{FrameStats, ShapeAtlas};
use shelf_launcher::sprites::SpriteBank;
use shelf_launcher::state::{AppState, MenuTab, Modal, Screen};
use shelf_launcher::ui::{RenderContext, render_frame};
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::time::Instant;

fn resolve_assets_dir() -> PathBuf {
    if let Some(app_dir) = std::env::var_os("GIZLET_APP_DIR").filter(|p| !p.is_empty()) {
        let packaged = PathBuf::from(app_dir).join("assets");
        if packaged.is_dir() {
            return packaged;
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        // Inside installed .gzl package: bin/shelf-launcher -> ../assets
        if let Some(root) = parent.parent() {
            let packaged = root.join("assets");
            if packaged.is_dir() {
                return packaged;
            }
        }
        let beside = parent.join("assets");
        if beside.is_dir() {
            return beside;
        }
    }
    PathBuf::from("assets")
}

struct CliArgs {
    force_demo: bool,
    list_only: bool,
    capture_dir: Option<PathBuf>,
    capture_setup: bool,
    width: Option<i32>,
    height: Option<i32>,
    lang: Option<String>,
}

fn parse_args() -> CliArgs {
    let mut out = CliArgs {
        force_demo: false,
        list_only: false,
        capture_dir: None,
        capture_setup: false,
        width: None,
        height: None,
        lang: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--demo" => out.force_demo = true,
            "--list" => out.list_only = true,
            "--capture-setup" => out.capture_setup = true,
            "--capture" => {
                if let Some(v) = it.next() {
                    out.capture_dir = Some(PathBuf::from(v));
                }
            }
            "--width" => {
                if let Some(v) = it.next().and_then(|s| s.parse().ok()) {
                    out.width = Some(v);
                }
            }
            "--height" => {
                if let Some(v) = it.next().and_then(|s| s.parse().ok()) {
                    out.height = Some(v);
                }
            }
            "--lang" => {
                if let Some(v) = it.next() {
                    out.lang = Some(v);
                }
            }
            _ => {}
        }
    }
    out
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse_args();

    if args.list_only {
        let mut host = HostClient::connect_or_demo(args.force_demo)?;
        let state = AppState::new(&mut host, LauncherConfig::default_path(), true, None)?;
        println!(
            "mode={} kids={} profile={} lang={}",
            host.mode(),
            host.kids_mode(),
            state.profile.name,
            state.profile.language
        );
        for shelf in &state.shelves {
            println!(
                "shelf [{}] {} ({}):",
                shelf.key,
                shelf.full_en,
                shelf.apps.len()
            );
            for app in &shelf.apps {
                println!("  - {} ({}, {})", app.name, app.id, app.version);
            }
        }
        return Ok(());
    }

    let is_capture = args.capture_dir.is_some();
    let (mut host, setup_connect_error) =
        match HostClient::connect_or_setup(args.force_demo || is_capture, args.lang.as_deref()) {
            StartupHost::Live(client) => (client, None),
            StartupHost::Demo(client) => (client, None),
            StartupHost::NeedsSetup {
                client,
                connect_error,
            } => (client, Some(connect_error)),
        };

    let config_path = if is_capture {
        std::env::temp_dir().join(format!("shelf-capture-cfg-{}.json", std::process::id()))
    } else {
        LauncherConfig::default_path()
    };

    let mut state = AppState::new(
        &mut host,
        config_path.clone(),
        is_capture,
        setup_connect_error,
    )?;
    let assets_root = resolve_assets_dir();

    const KMS: bool = cfg!(all(target_os = "linux", feature = "gizlet-os"));
    let hidden = is_capture || std::env::var_os("GIZLET_HIDDEN").is_some_and(|v| v == "1");
    let (init_w, init_h) = if KMS {
        (0, 0)
    } else if is_capture {
        (args.width.unwrap_or(1024), args.height.unwrap_or(768))
    } else {
        (args.width.unwrap_or(960), args.height.unwrap_or(720))
    };

    unsafe {
        let mut flags = rl::ConfigFlags::FLAG_VSYNC_HINT as u32;
        if !KMS {
            if hidden {
                flags |= rl::ConfigFlags::FLAG_WINDOW_HIDDEN as u32;
                #[cfg(all(target_os = "macos", not(feature = "gizlet-os")))]
                {
                    unsafe extern "C" {
                        fn glfwInitHint(hint: std::ffi::c_int, value: std::ffi::c_int);
                    }
                    // GLFW_COCOA_MENUBAR off: headless captures never show a Dock icon or steal focus.
                    glfwInitHint(0x0005_1002, 0);
                }
            } else {
                flags |= rl::ConfigFlags::FLAG_WINDOW_RESIZABLE as u32
                    | rl::ConfigFlags::FLAG_WINDOW_HIGHDPI as u32;
            }
        }
        rl::SetTraceLogLevel(if KMS {
            rl::TraceLogLevel::LOG_INFO as i32
        } else {
            rl::TraceLogLevel::LOG_ERROR as i32
        });
        rl::SetConfigFlags(flags);
        rl::InitWindow(init_w, init_h, c"Shelf Launcher".as_ptr());
        if !rl::IsWindowReady() || rl::rlGetShaderIdDefault() == 0 {
            return Err("could not open display window".into());
        }
        if KMS {
            rl::SetTraceLogLevel(rl::TraceLogLevel::LOG_ERROR as i32);
        } else if !hidden {
            rl::SetWindowMinSize(480, 360);
        }
        rl::SetExitKey(0);
        rl::SetTargetFPS(60);
    }

    let other_audio = if is_capture {
        OtherAudio::default()
    } else {
        OtherAudio::start()
    };
    let mut audio = AudioEngine::new(assets_root.clone(), !is_capture, other_audio);
    if state.profile.ui_sounds {
        audio.set_voice(state.config.sound_voice);
    }
    if let Some(msg) = audio.configure_bgm(
        state.config.bgm_enabled,
        state.config.bgm_volume,
        state.config.bgm_track,
    ) && state.modal == Modal::None
    {
        state.show_song_toast(msg);
    }

    let mut fonts = FontBank::new(&assets_root);
    let mut sprites = SpriteBank::new(&assets_root);
    let mut shapes = ShapeAtlas::new();
    let mut qr = QrCache::new();

    if let Some(out_dir) = args.capture_dir {
        let res = run_capture(
            &out_dir,
            args.capture_setup,
            &mut state,
            &mut host,
            &audio,
            &mut fonts,
            &mut sprites,
            &mut shapes,
            &mut qr,
        );
        let _ = std::fs::remove_file(&config_path);
        qr.unload();
        shapes.unload();
        sprites.unload();
        fonts.unload();
        unsafe { rl::CloseWindow() };
        audio.shutdown();
        return res;
    }

    let profile_enabled = std::env::var_os("SHELF_PROFILE").is_some_and(|v| v == "1");
    let mut prof_frames = 0u32;
    let mut prof_sum_ms = 0.0f64;
    let mut prof_worst_ms = 0.0f64;
    let mut prof_peak_verts = 0u32;

    let mut input = Input::default();
    let mut prev_stick_dir = [false; 4];
    let mut last_time = unsafe { rl::GetTime() };
    let mut current_fps: i32 = 60;

    while !state.should_exit && !unsafe { rl::WindowShouldClose() } {
        let frame_start = Instant::now();
        let now = unsafe { rl::GetTime() };
        let dt = ((now - last_time) as f32).clamp(0.001, 0.12);
        last_time = now;

        let frame = input.read(now);
        let mut presses = frame.presses;
        let mut held = frame.mapped.buttons;

        // Left analog stick doubles as D-pad navigation with clean edge detection.
        let (sx, sy) = frame.mapped.sticks[0];
        let stick_dir = [sy < -0.55, sy > 0.55, sx < -0.55, sx > 0.55];
        let dir_buttons = [Button::Up, Button::Down, Button::Left, Button::Right];
        for i in 0..4 {
            if stick_dir[i] {
                held[dir_buttons[i] as usize] = true;
                if !prev_stick_dir[i] {
                    presses[dir_buttons[i] as usize] = true;
                }
            }
        }
        prev_stick_dir = stick_dir;

        let screen_w = unsafe { rl::GetScreenWidth() };
        let screen_h = unsafe { rl::GetScreenHeight() };
        let canvas = shelf_launcher::design::Canvas::fit(screen_w, screen_h);

        state.handle_input(&presses, &held, dt, canvas.w, &mut host, &mut audio);
        state.tick(dt, &mut host, &mut audio);

        if state.should_exit {
            break;
        }

        // Adaptive idle power-saving frame rate (60 FPS active -> 20 FPS calm Home -> 12 FPS static).
        let desired_fps = state.target_fps();
        if desired_fps != current_fps {
            unsafe { rl::SetTargetFPS(desired_fps) };
            current_fps = desired_fps;
        }

        let mut rctx = RenderContext {
            state: &mut state,
            host: &host,
            audio: &audio,
            fonts: &mut fonts,
            sprites: &mut sprites,
            shapes: &mut shapes,
            qr: &mut qr,
            dt,
            capture_mode: false,
        };
        let stats = render_frame(&mut rctx);

        if profile_enabled {
            let ms = frame_start.elapsed().as_secs_f64() * 1000.0;
            prof_frames += 1;
            prof_sum_ms += ms;
            prof_worst_ms = prof_worst_ms.max(ms);
            prof_peak_verts = prof_peak_verts.max(stats.total_vertices());
            if prof_frames >= 60 {
                eprintln!(
                    "[profile] {}x{} avg={:.2}ms worst={:.2}ms peak_verts={} (shape_q={} text_q={} sprite_q={} scissors={})",
                    screen_w,
                    screen_h,
                    prof_sum_ms / prof_frames as f64,
                    prof_worst_ms,
                    prof_peak_verts,
                    stats.shape_quads,
                    stats.text_quads,
                    stats.sprite_quads,
                    stats.scissor_calls,
                );
                prof_frames = 0;
                prof_sum_ms = 0.0;
                prof_worst_ms = 0.0;
                prof_peak_verts = 0;
            }
        }
    }

    state.save_config();
    qr.unload();
    shapes.unload();
    sprites.unload();
    fonts.unload();
    unsafe { rl::CloseWindow() };
    audio.shutdown();
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_capture(
    out_dir: &Path,
    include_extra_checks: bool,
    state: &mut AppState,
    host: &mut HostClient,
    audio: &AudioEngine,
    fonts: &mut FontBank,
    sprites: &mut SpriteBank,
    shapes: &mut ShapeAtlas,
    qr: &mut QrCache,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(out_dir)?;

    // Seed favorites & pre-load tools data so all screens capture authentically.
    state.config.favorites.insert("io.gizlet.overeaten".into());
    state.config.favorites.insert("io.gizlet.gba.minish".into());
    state
        .config
        .favorites
        .insert("io.gizlet.port.celeste".into());
    state.rebuild_shelves_preserving_focus();
    state.load_external_volumes(host);
    state.load_saves(host);
    state.load_storage(host);

    let snap = |name: &str,
                state: &mut AppState,
                host: &HostClient,
                fonts: &mut FontBank,
                sprites: &mut SpriteBank,
                shapes: &mut ShapeAtlas,
                qr: &mut QrCache|
     -> Result<FrameStats, Box<dyn std::error::Error>> {
        state.glyphs_dirty = true;
        state.snap_animations();
        let mut last_stats = FrameStats::default();
        // Warm up 4 frames so smooth damp/sprites settle cleanly.
        for _ in 0..4 {
            state.snap_animations();
            let mut rctx = RenderContext {
                state,
                host,
                audio,
                fonts,
                sprites,
                shapes,
                qr,
                dt: 0.05,
                capture_mode: true,
            };
            last_stats = render_frame(&mut rctx);
        }
        let path = out_dir.join(name);
        let cpath = CString::new(path.to_string_lossy().as_bytes())?;
        unsafe {
            let img = rl::LoadImageFromScreen();
            let ok = rl::ExportImage(img, cpath.as_ptr());
            rl::UnloadImage(img);
            if !ok || !path.is_file() {
                return Err(format!("failed to write screenshot {}", path.display()).into());
            }
        }
        println!(
            "  {:<28} verts={:<5} (shape_q={:<3} text_q={:<3} sprite_q={:<2} scissors={})",
            name,
            last_stats.total_vertices(),
            last_stats.shape_quads,
            last_stats.text_quads,
            last_stats.sprite_quads,
            last_stats.scissor_calls,
        );
        Ok(last_stats)
    };

    let mut worst_verts = 0u32;

    // 1. Light Home Spotlight (focused on GBA)
    state.config.appearance = Appearance::Light;
    state.config.home_layout = HomeLayout::Spotlight;
    state.screen = Screen::Home;
    state.modal = Modal::None;
    if let Some(i) = state.shelves.iter().position(|s| s.key == "gba") {
        state.shelf_idx = i;
        state.anim_shelf_pos = i as f32;
    }
    worst_verts = worst_verts.max(
        snap(
            "01-spotlight-light.png",
            state,
            host,
            fonts,
            sprites,
            shapes,
            qr,
        )?
        .total_vertices(),
    );

    // 2. Dark Home Spotlight (focused on Native Games)
    state.config.appearance = Appearance::Dark;
    if let Some(i) = state.shelves.iter().position(|s| s.key == "native") {
        state.shelf_idx = i;
        state.anim_shelf_pos = i as f32;
    }
    worst_verts = worst_verts.max(
        snap(
            "02-spotlight-dark.png",
            state,
            host,
            fonts,
            sprites,
            shapes,
            qr,
        )?
        .total_vertices(),
    );

    // 3. Adaptive Home Grid (Light Warm)
    state.config.appearance = Appearance::Light;
    state.config.home_layout = HomeLayout::Grid;
    if let Some(i) = state.shelves.iter().position(|s| s.key == "snes") {
        state.shelf_idx = i;
    }
    worst_verts = worst_verts
        .max(snap("03-home-grid.png", state, host, fonts, sprites, shapes, qr)?.total_vertices());

    // 4. Shelf Covers Carousel (Native Games, Light)
    state.screen = Screen::Shelf;
    if let Some(i) = state.shelves.iter().position(|s| s.key == "native") {
        state.shelf_idx = i;
        state.config.set_shelf_view("native", ShelfView::Covers);
    }
    state.item_idx = 1;
    state.anim_item_pos = 1.0;
    state.sheen_t = 1.0;
    worst_verts = worst_verts.max(
        snap(
            "04-shelf-covers.png",
            state,
            host,
            fonts,
            sprites,
            shapes,
            qr,
        )?
        .total_vertices(),
    );

    // 5. Shelf Split List View (Dark)
    state.config.appearance = Appearance::Dark;
    if let Some(i) = state.shelves.iter().position(|s| s.key == "native") {
        state.shelf_idx = i;
        state.config.set_shelf_view("native", ShelfView::List);
    }
    state.item_idx = 0;
    state.sheen_t = 1.0;
    worst_verts = worst_verts
        .max(snap("05-shelf-list.png", state, host, fonts, sprites, shapes, qr)?.total_vertices());

    // 6. Theme Editor with Live Dual Light/Dark Previews
    state.config.appearance = Appearance::Light;
    state.screen = Screen::Home;
    state.config.home_layout = HomeLayout::Spotlight;
    state.modal = Modal::ThemeEditor { row: 1 };
    worst_verts = worst_verts.max(
        snap(
            "06-theme-preview.png",
            state,
            host,
            fonts,
            sprites,
            shapes,
            qr,
        )?
        .total_vertices(),
    );

    // 7. Complete 6-Tab Tools Hub (Store Picks, External Files, Save Vault, Storage, Downloads, Services)
    state.modal = Modal::Menu {
        tab: MenuTab::Tools,
        row: 0,
    };
    worst_verts = worst_verts
        .max(snap("07-tools-hub.png", state, host, fonts, sprites, shapes, qr)?.total_vertices());

    // 8. Welcome / ZyperOS Upstream Attribution Card with Scannable QR Code
    state.modal = Modal::Welcome;
    worst_verts = worst_verts.max(
        snap(
            "08-about-zyperos.png",
            state,
            host,
            fonts,
            sprites,
            shapes,
            qr,
        )?
        .total_vertices(),
    );

    if include_extra_checks {
        // Extra verification shots for multi-resolution typography & feature audit.
        state.modal = Modal::SetupGuide {
            connect_error: None,
        };
        worst_verts = worst_verts.max(
            snap(
                "extra-setup-guide.png",
                state,
                host,
                fonts,
                sprites,
                shapes,
                qr,
            )?
            .total_vertices(),
        );
        state.modal = Modal::Search {
            filter_idx: 0,
            row: 1,
        };
        worst_verts = worst_verts.max(
            snap("extra-search.png", state, host, fonts, sprites, shapes, qr)?.total_vertices(),
        );
        state.modal = Modal::Files {
            vol_idx: 0,
            path: Vec::new(),
            row: 3,
            confirm_rm: false,
        };
        worst_verts = worst_verts.max(
            snap("extra-files.png", state, host, fonts, sprites, shapes, qr)?.total_vertices(),
        );
        state.modal = Modal::Saves {
            row: 0,
            confirm_clear: false,
        };
        worst_verts = worst_verts.max(
            snap("extra-saves.png", state, host, fonts, sprites, shapes, qr)?.total_vertices(),
        );
        state.modal = Modal::Storage {
            row: 0,
            confirm_uninstall: false,
        };
        worst_verts = worst_verts.max(
            snap("extra-storage.png", state, host, fonts, sprites, shapes, qr)?.total_vertices(),
        );
        state.modal = Modal::StorePicks { row: 0 };
        worst_verts = worst_verts.max(
            snap(
                "extra-store-picks.png",
                state,
                host,
                fonts,
                sprites,
                shapes,
                qr,
            )?
            .total_vertices(),
        );
        state.modal = Modal::Permissions { row: 0 };
        worst_verts = worst_verts.max(
            snap(
                "extra-permissions.png",
                state,
                host,
                fonts,
                sprites,
                shapes,
                qr,
            )?
            .total_vertices(),
        );
        state.modal = Modal::ShelfManager { row: 0 };
        worst_verts = worst_verts.max(
            snap(
                "extra-shelf-mgr.png",
                state,
                host,
                fonts,
                sprites,
                shapes,
                qr,
            )?
            .total_vertices(),
        );
        state.modal = Modal::None;
        state.screen = Screen::Shelf;
        if let Some(i) = state.shelves.iter().position(|s| s.key == "native") {
            state.shelf_idx = i;
            state.config.set_shelf_view("native", ShelfView::Grid);
        }
        state.item_idx = 0;
        worst_verts = worst_verts.max(
            snap(
                "extra-shelf-grid.png",
                state,
                host,
                fonts,
                sprites,
                shapes,
                qr,
            )?
            .total_vertices(),
        );
        // Verify ExtraLarge font size preset in Display settings tab (zero clipping/overflow).
        let prev_text_size = state.config.text_size;
        state.config.text_size = TextSize::ExtraLarge;
        state.screen = Screen::Home;
        state.modal = Modal::Menu {
            tab: MenuTab::Display,
            row: 2,
        };
        worst_verts = worst_verts.max(
            snap(
                "extra-menu-display-xl.png",
                state,
                host,
                fonts,
                sprites,
                shapes,
                qr,
            )?
            .total_vertices(),
        );
        state.config.text_size = prev_text_size;
        // Verify Sound tab toggles & inline meter sliders + bilingual Pinyin 'C' Quick Search.
        state.modal = Modal::Menu {
            tab: MenuTab::Sound,
            row: 0,
        };
        worst_verts = worst_verts.max(
            snap(
                "extra-menu-sound.png",
                state,
                host,
                fonts,
                sprites,
                shapes,
                qr,
            )?
            .total_vertices(),
        );
        state.modal = Modal::Search {
            filter_idx: 4, // 'C' — matches Chinese "吃吃吃" (Chi) + "Celeste / 蔚蓝经典版"!
            row: 0,
        };
        worst_verts = worst_verts.max(
            snap(
                "extra-search-c.png",
                state,
                host,
                fonts,
                sprites,
                shapes,
                qr,
            )?
            .total_vertices(),
        );
    }

    println!(
        "Captured screenshots into {} (peak 2D vertex count = {} / 3500 RK3326 60 FPS redline)",
        out_dir.display(),
        worst_verts
    );
    Ok(())
}
