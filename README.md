# Shelf Launcher · 书架启动器

A complete, daily-drivable custom home screen launcher for **Gizlet OS (v0.19.0+)** built in Rust and raylib, bringing a calm pixel-art console shelf experience to Gizlet handhelds.

Its design system, animated 256×256 console art, synthesized UI sounds, and CC0 8-bit menu music are derived from [**ZyperOS**](https://zyperos.com/) ([`github.com/tarikbc/ZyperOS`](https://github.com/tarikbc/ZyperOS), Copyright © 2026 Tarik Caramanico, **GNU GPL-3.0-only**). Shelf Launcher is an **independent Gizlet OS launcher** and is not affiliated with or endorsed by ZyperOS; all ZyperOS trademarks, logos, wordmarks, and the Zyper mascot artwork are excluded in strict compliance with ZyperOS's `TRADEMARK.md`.

## Features

- **Three Home Layouts (`START` cycles live):**
  - **Spotlight**: Hero title & game count on the left, animated pixel-art console on the right, and a smooth 5-icon dock along the bottom.
  - **Gallery**: Large centered animated console art flanked by neighboring shelves.
  - **Adaptive Grid**: Automatically sizes tiles (`256 → 176 → 128 → 104` logical units) to fit the exact number of shelves installed.
- **Three Shelf Views (`START` inside any shelf, saved per shelf):**
  - **Covers**: Horizontal cover carousel with real app icons, ZyperOS-style deterministic procedural fallback art, focus sheen sweep, favorite heart, and update/running badges.
  - **Grid**: 4-column responsive cover wall with smooth scrolling.
  - **List**: Classic two-column split with accent pill highlight on the left and large cover & metadata preview on the right.
- **Full Gizlet OS Host Proxy Integration (`GIZLET_HOST_SOCK`):**
  - Organizes installed apps into **Favorites**, **Recents**, **Gizlet Games**, **Apps**, and platform shelves (**Ports**, **NES**, **SNES**, **GB**, **GBC**, **GBA**, **PCE**, **WonderSwan**, **PSP**, **Dreamcast**, **NAOMI**, **Atomiswave**).
  - Restores focus to the last launched app via `return_context`, resumes running background apps (`apps.resume`), honors `session.handoff`, respects **Kids Mode**, and runs cleanly in read-only **Preview** mode.
  - Live device controls (`device.control`) for volume, mute, brightness, Now Playing playback, and sleep, plus shortcuts to Store, Updates, Settings, Profiles, Services, Power, and System Home (`system.open`).
- **Theme, Sound, and Music (`SELECT` → Menu):**
  - **Light**, **Dark**, and **Auto** (configurable night hours) with a **live side-by-side Light/Dark preview** editor.
  - **10 Accent Colors**, **3 Light & 3 Dark Background Tones**, **Rounded / Square** corners, and **4 Focus Highlights** (`Bar`, `Border`, `Lift`, `None`).
  - **Wood / Glass / Bubble / Off** synthesized UI sounds and **6 CC0 8-bit menu tracks** that automatically yield on `/run/gizlet/app.sock` (`other-audio on/off`).
- **Built-in Upstream Welcome & Licenses Viewer:**
  - Introduces Shelf Launcher and credits **ZyperOS** (`https://zyperos.com`, `https://github.com/tarikbc/ZyperOS`) on first launch and anytime under **Menu → About**.
- **Bilingual UI:** Full **English** and **Simplified Chinese (`zh-CN`)** support using bundled Lexend + Noto Sans SC (SIL OFL 1.1) with `GIZLET_FONT_DIR` fallback.

## Why Gizlet OS Only (No Web Package)

Shelf Launcher is a custom home screen that communicates with Gizlet OS's root host proxy over a Unix domain socket (`GIZLET_HOST_SOCK`) and `/run/gizlet/app.sock`. Because browsers cannot host Gizlet OS sessions or Unix sockets, this project ships only the `aarch64-unknown-linux-gnu` Gizlet OS package (`--demo` is available for desktop development).

## Controls

| Button | Action |
| --- | --- |
| D-pad / Stick | Browse shelves, apps, and menu rows |
| A *(follows `swap_ab`)* | Open shelf, launch/resume app, or confirm |
| B *(follows `swap_ab`)* | Back to shelves or close menu |
| X | Open app quick details modal |
| Y | Toggle favorite on a shelf, or jump to Store from Home |
| START | Cycle Home layout (`Spotlight` / `Gallery` / `Grid`) or Shelf view (`Covers` / `Grid` / `List`) |
| SELECT | Open 5-tab Menu (`Library`, `Display`, `Sound`, `System`, `About`) |
| L1 / R1 | Switch menu tabs or jump across a shelf |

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
| `src/design.rs` | ZyperOS color roles, WCAG contrast derivation, canvas fit, Home Grid rules |
| `src/host.rs` | `GIZLET_HOST_SOCK` JSON-lines protocol client, typed snapshots, `--demo` mock |
| `src/shelves.rs` | Dynamic platform/virtual shelf builder, sorting, `return_context` focus restore |
| `src/config.rs` | Atomic `state.json` persistence in `GIZLET_SAVE_DIR` |
| `src/audio.rs` | `/run/gizlet/app.sock` `other-audio` listener, Wood/Glass/Bubble SFX, CC0 BGM |
| `src/sprites.rs` | ZyperOS 256×256 base+patch animated sprite-sheet compositor |
| `src/fonts.rs` | Dual Lexend + Noto Sans SC dynamic glyph atlas & marquee text renderer |
| `src/state.rs` | Input repeat controller, state machine, menu & host action dispatch |
| `src/ui.rs` | All Home, Shelf, Menu, live Theme Preview, Welcome, and Licenses views |
| `LICENSE`, `NOTICE`, `ASSETS.md` | Full GPL-3.0-only, Section 7 attribution, and asset provenance notices |

## License

**GNU General Public License v3.0 only (`GPL-3.0-only`)**. See [LICENSE](LICENSE), [NOTICE](NOTICE), and [ASSETS.md](ASSETS.md) for complete copyright, attribution, font (SIL OFL 1.1), and music (CC0 1.0) details.
