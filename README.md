# Shelf Launcher · 书架启动器

<p align="center">
  <img src="store/cover.png" alt="Shelf Launcher Cover" width="760" />
</p>

<p align="center">
  <img src="store/icon.png" alt="Shelf Launcher Icon" width="96" />
</p>

A complete, daily-drivable custom home screen launcher for **Gizlet OS (v0.19.0+)** built in Rust and raylib, bringing a calm pixel-art console shelf experience to Gizlet handhelds.

## Screenshots

| Spotlight (Light) | Spotlight (Dark) | Adaptive Home Grid | Shelf Covers |
| :---: | :---: | :---: | :---: |
| ![Spotlight Light](store/screenshots/01-spotlight-light.png) | ![Spotlight Dark](store/screenshots/02-spotlight-dark.png) | ![Home Grid](store/screenshots/03-home-grid.png) | ![Shelf Covers](store/screenshots/04-shelf-covers.png) |

| Split List (Dark) | Live Dual Theme Editor | 6-Tab Tools Hub | Welcome & ZyperOS QR |
| :---: | :---: | :---: | :---: |
| ![Shelf List](store/screenshots/05-shelf-list.png) | ![Theme Editor](store/screenshots/06-theme-preview.png) | ![Tools Hub](store/screenshots/07-tools-hub.png) | ![Welcome & QR](store/screenshots/08-about-zyperos.png) |

Its design system, animated 256×256 console art, synthesized UI sounds, and CC0 8-bit menu music are derived from [**ZyperOS**](https://zyperos.com/) ([`github.com/tarikbc/ZyperOS`](https://github.com/tarikbc/ZyperOS), Copyright © 2026 Tarik Caramanico, **GNU GPL-3.0-only**). Shelf Launcher is an **independent Gizlet OS launcher** and is not affiliated with or endorsed by ZyperOS; all ZyperOS trademarks, logos, wordmarks, and the Zyper mascot artwork are excluded in strict compliance with ZyperOS's `TRADEMARK.md`.

## Features

- **Three Home Layouts (`START` cycles live):**
  - **Spotlight**: Hero title & game count on the left, animated pixel-art console on the right, and a smooth 5-icon dock along the bottom.
  - **Gallery**: Large centered animated console art flanked by neighboring shelves.
  - **Adaptive Grid**: Automatically sizes tiles (`256 → 176 → 136 → 122` logical units) to fit the exact number of shelves installed, with 64×64 pixel-art handheld & app-deck sprites matching the console set.
- **Three Shelf Views (`START` inside any shelf, saved per shelf):**
  - **Covers**: Horizontal cover carousel with real app icons, ZyperOS-style deterministic procedural fallback art, focus sheen sweep, favorite heart, and update/running badges.
  - **Grid**: 4-column responsive cover wall with smooth scrolling.
  - **List**: Classic two-column split with accent pill highlight on the left and large cover & metadata preview on the right.
- **Full Gizlet OS Host Proxy Integration (All 8 Permissions + Public Store API):**
  - Organizes installed apps into **Favorites**, **Recents**, **Gizlet Games**, **Apps**, and platform shelves (**Ports**, **NES**, **SNES**, **GB**, **GBC**, **GBA**, **PCE**, **WonderSwan**, **PSP**, **Dreamcast**, **NAOMI**, **Atomiswave**) with **custom shelf ordering & visibility** (`Menu → Library → Manage Shelves`) and **A–Z Quick Search** (`X` on Home).
  - **Tools Hub (`Menu → Tools`)**: Live public **Gizlet Store Picks** (zero permissions required), **External Files Browser & local `.gzl` installer** (`fs.external` / `packages.manage`), **Save Vault** export/import/clear (`saves.manage`), **Storage & Package Uninstaller** (`packages.manage`), **Downloads Queue** with cancel (`downloads.list` / `downloads.cancel`), and **Background Services** status (`apps.list({include_services: true})`).
  - Restores focus to the last launched app via `return_context`, resumes running background apps (`apps.resume`), honors `session.handoff`, respects **Kids Mode**, previews cleanly in read-only **Preview** mode, and includes a live **Host Permissions Inspector** (`Menu → About`).
  - Live device & media controls (`device.control`) for volume, mute, brightness, Now Playing (`play`/`pause`/`previous`/`next`/`stop`/`media.set_volume`) with floating **Volume / Brightness HUD OSD**, and shortcuts to Store, Store Search, Updates, Settings, Profiles, Services, Power, and System Home (`system.open`).
- **Theme, Sound, and Music (`SELECT` → Menu):**
  - **Light**, **Dark**, and **Auto** (configurable night hours) with a **live side-by-side Light/Dark preview** editor.
  - **10 Accent Colors**, **3 Light & 3 Dark Background Tones**, **Rounded / Square** corners, and **4 Focus Highlights** (`Bar`, `Border`, `Lift`, `None`).
  - **Wood / Glass / Bubble / Off** synthesized UI sounds and **6 CC0 8-bit menu tracks** that automatically yield on `/run/gizlet/app.sock` (`other-audio on/off`).
- **Built-in Upstream Welcome + Scannable QR & Licenses Viewer:**
  - Introduces Shelf Launcher and credits **ZyperOS** (`https://zyperos.com`, `https://github.com/tarikbc/ZyperOS`) with a baked point-filtered QR code (4 vertices) on first launch and anytime under **Menu → About**.
- **Handheld-Tuned Typography & Bilingual Fonts:** Full **English** and **Simplified Chinese (`zh-CN`)** support pairing Lexend marks with Gizlet OS's `GIZLET_FONT_DIR` (`GizletSans`) and bundled Noto Sans SC (SIL OFL 1.1), featuring resolution-matched dual-tier 1:1 atlas baking, unified CJK mixed-line rendering with kinsoku punctuation wrapping, minimalist scrollbars on long lists, and a live **Font Size** (`Standard` / `Large` / `Extra Large`) setting in `Menu → Display`.
- **Silky Motion & Tactile Controls (v0.3.0):**
  - Spotlight dock and Gallery glide along a shortest-path cyclic damper (wrap-around never spins backwards), hero art and title ease in with direction, modals rise and fade in, Home ⇄ Shelf crossfades, menu tab underlines and every list highlight pill glide between rows — all with zero extra draw calls.
  - On/off settings render as pill toggle switches, and volume/brightness rows as inline meters; the status bar shows a crisp vector speaker (with mute slash) next to Wi-Fi and battery.
- **Bilingual A–Z Quick Search:** Chinese titles match by Pinyin initial (built-in GB2312 Level-1 table, 3,800+ Hanzi) as well as by their English name, so `C` finds both `吃吃吃` and `Celeste`; letters with apps are marked, and `L1`/`R1` jump straight to the next populated letter.
- **Adaptive Idle Power Saving:** Full 60 FPS while you move or anything animates, 20 FPS on a calm Home screen (sprite animation stays smooth), and 12 FPS on static menus — any button wakes it back to 60 FPS instantly, easing battery drain and heat on RK3326 handhelds.
- **Screen Adaptation & RK3326 60 FPS Tuning:**
  - Opens at the handheld's native KMS/DRM resolution (`InitWindow(0, 0)`) and adapts smoothly across 640×480 (R36S), 720×720 (R36S Plus), 1024×768 (R36MAX2), and widescreen desktop windows.
  - Uses a single-texture 256×128 RGBA8 `ShapeAtlas` (`RL_QUADS`), zero per-card scissor flushes, opaque modal occlusion culling, and zero-allocation text draw/measure paths to keep every screen well under Mali-G31's 3,500-vertex 60 FPS redline (`SHELF_PROFILE=1` prints live telemetry).
- **Graceful First-Run Setup Guide:** If launched directly from the built-in Launcher before permissions or home-launcher mode are enabled (`GIZLET_HOST_SOCK` unset), opens an interactive Setup Guide with clear 3-step instructions, `(A)` Interactive Demo Mode, and `(B)` clean return.

## Why Gizlet OS Only (No Web Package)

Shelf Launcher is a custom home screen that communicates with Gizlet OS's root host proxy over a Unix domain socket (`GIZLET_HOST_SOCK`) and `/run/gizlet/app.sock`. Because browsers cannot host Gizlet OS sessions or Unix sockets, this project ships only the `aarch64-unknown-linux-gnu` Gizlet OS package (`--demo` is available for desktop development).

## Controls

| Button | Action |
| --- | --- |
| D-pad / Stick | Browse shelves, apps, and menu rows |
| A *(follows `swap_ab`)* | Open shelf, launch/resume app, or confirm |
| B *(follows `swap_ab`)* | Back to shelves or close menu |
| X | Quick A–Z Search on Home, App Details on Shelf, or Delete/Uninstall/Cancel in Tools |
| Y | Toggle favorite on a shelf, open Tools from Home, or secondary action in Tools |
| START | Cycle Home layout (`Spotlight` / `Gallery` / `Grid`) or Shelf view (`Covers` / `Grid` / `List`) |
| SELECT | Open 6-tab Menu (`Library`, `Display`, `Sound`, `Tools`, `System`, `About`) |
| L1 / R1 | Switch menu tabs, jump to the next populated search letter, switch external drives, or jump across a shelf |
| L2 / R2 | Skip 3 shelves on Home (one grid row in Grid), or switch to the previous/next shelf while inside a shelf |

> **Recovery:** Press **FN → Quit** at any time, or hold **SELECT** for 1 second during boot/return, to stay on Gizlet OS's built-in System Home.

## Development & Toolchains

Tested with Rust `1.88+`, Cargo, CMake, `libclang`, Python `3.11+`, and Zig `0.17.1` (for ARM64 cross-compilation).

### Commands

```bash
./scripts/dev.sh test                 # Run unit + Unix-socket host protocol tests
./scripts/dev.sh build                # Build desktop binary
./scripts/dev.sh run -- --demo        # Preview on desktop with built-in demo library
./scripts/dev.sh run -- --list        # Headless diagnostic dump (with GIZLET_HOST_SOCK or --demo)
```

### Testing Against `gizlet host mock`

Build `gizlet-cli` from `gizlet/os/launcher`, start the mock host proxy, and launch Shelf Launcher against it:

```bash
gizlet host mock --socket /tmp/gizlet-host.sock --mode launcher --grant all
GIZLET_HOST_SOCK=/tmp/gizlet-host.sock ./scripts/dev.sh run
```

### Capturing Store Screenshots & Art

```bash
./scripts/dev.sh run -- --capture store/screenshots
python3 store/generate_art.py
```

### Packaging for Gizlet OS (ARM64)

Set `GIZLET_RAYLIB_LIB` to a directory containing Gizlet Runtime 1's `libraylib.so` (built via `bazel build --config=r36s //runtime:raylib` in `gizlet/os`):

```bash
GIZLET_RAYLIB_LIB=/path/to/runtime-lib ./scripts/dev.sh package
```

## Key Files

| Path | Role |
| --- | --- |
| `src/design.rs` | ZyperOS color roles, WCAG contrast derivation, `TypeRole` handheld font scale, canvas fit, Home Grid rules |
| `src/host.rs` | `GIZLET_HOST_SOCK` JSON-lines protocol client for all 8 permissions, typed snapshots, `--demo` mock |
| `src/store.rs` | Non-blocking public Gizlet Store catalog client (`gizlet network site` + `curl`, zero permissions) |
| `src/qr.rs` | Pure-Rust QR matrix encoder + baked point-filtered GPU texture cache (4 vertices/QR) |
| `src/shelves.rs` | Dynamic platform/virtual shelf builder, custom shelf ordering/visibility, `return_context` focus restore |
| `src/config.rs` | Atomic `state.json` persistence in `GIZLET_SAVE_DIR` |
| `src/audio.rs` | `/run/gizlet/app.sock` `other-audio` listener, Wood/Glass/Bubble SFX, CC0 BGM |
| `src/shapes.rs` | Single-texture 256×192 `ShapeAtlas` (`RL_QUADS`, incl. SDF speaker icons) & per-frame 2D vertex/scissor telemetry |
| `src/pinyin.rs` | Zero-allocation GB2312 Pinyin-initial table for bilingual A–Z search |
| `src/sprites.rs` | ZyperOS 256×256 base+patch animated sprite-sheet compositor |
| `src/fonts.rs` | Dual Lexend + Noto Sans SC dynamic glyph atlas & marquee text renderer |
| `src/state.rs` | Input repeat controller, state machine, menu & host action dispatch |
| `src/ui.rs` | All Home, Shelf, Menu, live Theme Preview, Welcome, and Licenses views |
| `LICENSE`, `NOTICE`, `ASSETS.md` | Full GPL-3.0-only, Section 7 attribution, and asset provenance notices |

## License

**GNU General Public License v3.0 only (`GPL-3.0-only`)**. See [LICENSE](LICENSE), [NOTICE](NOTICE), and [ASSETS.md](ASSETS.md) for complete copyright, attribution, font (SIL OFL 1.1), and music (CC0 1.0) details.
