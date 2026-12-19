//! Shelf Launcher · 书架启动器 (`io.gizlet.shelf-launcher`)
//!
//! A complete pixel-art shelf home screen launcher for Gizlet OS (v0.19.0+),
//! built with ZyperOS's GPL-3.0 design system, animated console sprites,
//! synthesized UI sounds, and CC0 chiptune menu music.
//!
//! Modes:
//! - Default: connects to `GIZLET_HOST_SOCK` on Gizlet OS (or `gizlet host mock` on desktop).
//! - `--demo`: runs with a realistic built-in demo library on desktop.
//! - `--list`: prints host greeting, shelves, and installed apps without opening a window.
//! - `--capture <DIR>`: renders 7 authentic 1024×768 Store screenshots to `<DIR>` and exits.
//!
//! SPDX-License-Identifier: GPL-3.0-only

use gizlet_device_input::{Button, Input};
use raylib_sys as rl;
use serde_json::json;
use shelf_launcher::audio::{AudioEngine, OtherAudio};
use shelf_launcher::config::LauncherConfig;
use shelf_launcher::design::{Appearance, HomeLayout, ShelfView};
use shelf_launcher::fonts::FontBank;
use shelf_launcher::host::HostClient;
use shelf_launcher::sprites::SpriteBank;
use shelf_launcher::state::{AppState, Modal, Screen};
use shelf_launcher::ui::{RenderContext, render_frame};
use std::ffi::CString;
use std::path::{Path, PathBuf};

fn resolve_assets_dir() -> PathBuf {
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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let force_demo = args.iter().any(|a| a == "--demo");
    let list_only = args.iter().any(|a| a == "--list");
    let capture_dir = args
        .iter()
        .position(|a| a == "--capture")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from);

    let mut host = HostClient::connect_or_demo(force_demo || capture_dir.is_some())?;
    let config_path = if capture_dir.is_some() {
        std::env::temp_dir().join(format!("shelf-capture-cfg-{}.json", std::process::id()))
    } else {
        LauncherConfig::default_path()
    };

    let mut state = AppState::new(&mut host, config_path.clone(), capture_dir.is_some())?;

    if list_only {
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

    let assets_root = resolve_assets_dir();
    let (init_w, init_h) = if capture_dir.is_some() {
        (1024, 768)
    } else {
        (640, 480)
    };

    unsafe {
        if capture_dir.is_some() {
            rl::SetConfigFlags(
                rl::ConfigFlags::FLAG_WINDOW_HIDDEN as u32
                    | rl::ConfigFlags::FLAG_MSAA_4X_HINT as u32,
            );
        } else {
            rl::SetConfigFlags(
                rl::ConfigFlags::FLAG_WINDOW_RESIZABLE as u32
                    | rl::ConfigFlags::FLAG_VSYNC_HINT as u32,
            );
        }
        rl::InitWindow(init_w, init_h, c"Shelf Launcher".as_ptr());
        if !rl::IsWindowReady() {
            return Err("could not open display window".into());
        }
        rl::SetExitKey(0);
        rl::SetTargetFPS(60);
    }

    let other_audio = OtherAudio::start();
    let mut audio = AudioEngine::new(assets_root.clone(), capture_dir.is_none(), other_audio);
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

    if let Some(out_dir) = capture_dir {
        run_capture(
            &out_dir,
            &mut state,
            &host,
            &audio,
            &mut fonts,
            &mut sprites,
        )?;
        let _ = std::fs::remove_file(&config_path);
        sprites.unload();
        fonts.unload();
        audio.shutdown();
        unsafe { rl::CloseWindow() };
        return Ok(());
    }

    let mut input = Input::default();
    let mut prev_stick_dir = [false; 4];
    let mut last_time = unsafe { rl::GetTime() };

    while !state.should_exit && !unsafe { rl::WindowShouldClose() } {
        let now = unsafe { rl::GetTime() };
        let dt = ((now - last_time) as f32).clamp(0.001, 0.05);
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

        let mut rctx = RenderContext {
            state: &mut state,
            host: &host,
            audio: &audio,
            fonts: &mut fonts,
            sprites: &mut sprites,
            dt,
            capture_mode: false,
        };
        render_frame(&mut rctx);
    }

    state.save_config();
    sprites.unload();
    fonts.unload();
    audio.shutdown();
    unsafe { rl::CloseWindow() };
    Ok(())
}

fn run_capture(
    out_dir: &Path,
    state: &mut AppState,
    host: &HostClient,
    audio: &AudioEngine,
    fonts: &mut FontBank,
    sprites: &mut SpriteBank,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(out_dir)?;

    // Seed favorites so Favorites shelf and hearts appear authentically.
    state.config.favorites.insert("io.gizlet.overeaten".into());
    state.config.favorites.insert("io.gizlet.gba.minish".into());
    state
        .config
        .favorites
        .insert("io.gizlet.port.celeste".into());
    state.rebuild_shelves_preserving_focus();

    let snap = |name: &str,
                state: &mut AppState,
                fonts: &mut FontBank,
                sprites: &mut SpriteBank|
     -> Result<(), Box<dyn std::error::Error>> {
        // Warm up 4 frames so smooth damp/sprites settle cleanly.
        for _ in 0..4 {
            let mut rctx = RenderContext {
                state,
                host,
                audio,
                fonts,
                sprites,
                dt: 0.05,
                capture_mode: true,
            };
            render_frame(&mut rctx);
        }
        let path = out_dir.join(name);
        let cpath = CString::new(path.to_string_lossy().as_bytes())?;
        unsafe { rl::TakeScreenshot(cpath.as_ptr()) };
        if !path.is_file() {
            return Err(format!("failed to write screenshot {}", path.display()).into());
        }
        Ok(())
    };

    // 1. Light Home Spotlight (focused on GBA or Native)
    state.config.appearance = Appearance::Light;
    state.config.home_layout = HomeLayout::Spotlight;
    state.screen = Screen::Home;
    state.modal = Modal::None;
    if let Some(i) = state.shelves.iter().position(|s| s.key == "gba") {
        state.shelf_idx = i;
        state.anim_shelf_pos = i as f32;
    }
    snap("01-spotlight-light.png", state, fonts, sprites)?;

    // 2. Dark Home Spotlight (focused on Native Games)
    state.config.appearance = Appearance::Dark;
    if let Some(i) = state.shelves.iter().position(|s| s.key == "native") {
        state.shelf_idx = i;
        state.anim_shelf_pos = i as f32;
    }
    snap("02-spotlight-dark.png", state, fonts, sprites)?;

    // 3. Adaptive Home Grid (Light Warm)
    state.config.appearance = Appearance::Light;
    state.config.home_layout = HomeLayout::Grid;
    if let Some(i) = state.shelves.iter().position(|s| s.key == "snes") {
        state.shelf_idx = i;
    }
    snap("03-home-grid.png", state, fonts, sprites)?;

    // 4. Shelf Covers Carousel (Native Games, Light)
    state.screen = Screen::Shelf;
    if let Some(i) = state.shelves.iter().position(|s| s.key == "native") {
        state.shelf_idx = i;
        state.config.set_shelf_view("native", ShelfView::Covers);
    }
    state.item_idx = 1;
    state.anim_item_pos = 1.0;
    state.sheen_t = 1.0;
    snap("04-shelf-covers.png", state, fonts, sprites)?;

    // 5. Shelf Split List View (Dark)
    state.config.appearance = Appearance::Dark;
    if let Some(i) = state.shelves.iter().position(|s| s.key == "native") {
        state.shelf_idx = i;
        state.config.set_shelf_view("native", ShelfView::List);
    }
    state.item_idx = 0;
    state.sheen_t = 1.0;
    snap("05-shelf-list.png", state, fonts, sprites)?;

    // 6. Theme Editor with Live Dual Light/Dark Previews
    state.config.appearance = Appearance::Light;
    state.screen = Screen::Home;
    state.config.home_layout = HomeLayout::Spotlight;
    state.modal = Modal::ThemeEditor { row: 1 };
    snap("06-theme-preview.png", state, fonts, sprites)?;

    // 7. Welcome / ZyperOS Upstream Attribution Card
    state.modal = Modal::Welcome;
    snap("07-about-zyperos.png", state, fonts, sprites)?;

    let _ = json!({ "captured": 7 });
    println!("Captured 7 screenshots into {}", out_dir.display());
    Ok(())
}
