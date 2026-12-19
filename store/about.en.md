# Shelf Launcher

A calm, tactile pixel-art home screen for **Gizlet OS (v0.19.0+)** built with the open-source design system, animated console sprites, synthesized interface sounds, and CC0 chiptune music from **ZyperOS**.

## Features

- **Three Home Screen Layouts (`START` to switch instantly)**
  - **Spotlight**: Hero animated pixel-art console on the right, title & count on the left, and a smooth 5-icon dock below.
  - **Gallery**: Large centered animated console art flanked by neighboring shelves.
  - **Adaptive Grid**: Automatically sizes tiles to match how many shelves you have (1–3 large tiles up to dense 6-column grids).
- **Three Shelf Views (`START` inside any shelf)**
  - **Covers**: Horizontal cover carousel with deterministic fallback artwork, favorite hearts, update dots, and subtle focus sheen.
  - **Grid**: Multi-column cover wall with smooth scrolling and instant focus gliding.
  - **List**: Classic two-column split with accent pill highlight on the left and a large cover & metadata card on the right.
- **Smart Gizlet Library Shelves & Quick Search**
  - Automatically organizes installed Gizlet apps into **Favorites**, **Recents**, **Native Games**, **Apps**, and per-platform console shelves (**Ports**, **NES**, **SNES**, **Game Boy**, **GBA**, **PC Engine**, **WonderSwan**, **PSP**, **Dreamcast**, **NAOMI**, **Atomiswave**).
  - Press **`X`** on Home for **A–Z Quick Search & Filter** (`All`, `Fav`, `A–Z`, `#`) across your entire library, or customize shelf visibility & display order in **Menu → Library → Manage Shelves**.
  - Returns focus right back to the app you just closed (`return_context`), supports resuming background apps, respects **Kids Mode**, and previews cleanly in read-only **Try it** mode.
- **Complete 6-Tab Tools Hub & All 8 Gizlet OS Host Permissions (`SELECT` → Tools)**
  - **Store Picks & Discover**: Browse live public Gizlet Store recommendations (zero permissions required) and jump straight to `store/detail`.
  - **External Files & `.gzl` Installer (`fs.external` / `packages.manage`)**: Switch between TF1/TF2/USB volumes (`L1/R1`), browse folders, create folders, delete with two-step confirmation, and install local `.gzl` packages directly.
  - **Save Vault (`saves.manage`)**: View per-app save sizes, back up saves to `/home/backups/*.zip`, restore backups, or clear saves with hardware confirmation.
  - **Storage & Packages (`packages.manage`)**: Inspect Data/TF1 free space and runtime sizes, sort apps by size, and uninstall packages with live library refresh.
  - **Downloads Queue & Background Services**: Monitor active Store downloads with progress bars & cancel support, and view installed background services (`Running` / `Stopped`) with direct `service_detail` access.
  - **Host Permissions Inspector (`Menu → About`)**: Check live grant status for all 8 permissions and jump directly to Gizlet OS App Details to toggle them.
- **Deep Appearance, Sound & Media Customization (`SELECT` → Display / Sound)**
  - **Light**, **Dark**, or **Auto** (scheduled day/night hours) with live side-by-side miniature previews.
  - **10 Accent Colors**, **3 Background Tones** per mode, **Rounded / Square** corners, and **4 Focus Highlights** (`Bar`, `Border`, `Lift`, `None`).
  - **3 Synthesized Sound Packs** (`Wood`, `Glass`, `Bubble`, or `Off`), **6 CC0 8-bit BGM tracks** that automatically yield when another app plays audio, full **Now Playing** media controls (`Play/Pause`, `Prev/Next/Stop`, `Media Volume`), and a floating **Volume / Brightness HUD OSD**.
- **Silky Motion, Smart Search & Battery-Friendly (new in 0.3)**
  - Gliding dock, carousel and list highlights, rising modals, and soft screen crossfades make every D-pad press feel connected.
  - Quick Search understands Chinese titles by Pinyin initial (`C` finds both **吃吃吃** and **Celeste**); `L1`/`R1` jump to the next letter that has apps, `L2`/`R2` hop between shelves.
  - Pill toggle switches, inline volume/brightness meters, and a crisp speaker icon in the status bar.
  - Adaptive frame rate: 60 FPS while you navigate, down to 20/12 FPS when idle, instantly back to 60 on any button.
- **Handheld-Tuned Typography & Smooth 60 FPS Rendering**
  - Resolution-matched dual-tier 1:1 font baking, unified CJK line rendering with kinsoku punctuation wrapping, and a live **Font Size** setting (**Standard / Large / Extra Large** in `Menu → Display`) tuned for crisp, effortless legibility on 3.5" **640×480** (R36S), **720×720** (R36S Plus), **1024×768** (R36MAX2), and **1280×720** displays in both English and Simplified Chinese.
  - Uses a single-texture `ShapeAtlas` (`RL_QUADS`), baked point-filtered QR textures (4 vertices), minimalist list scrollbars, zero per-card scissor flushes, opaque modal occlusion culling, and Gizlet OS shared CJK fonts (`GIZLET_FONT_DIR`) to stay well within Mali-G31's 60 FPS vertex budget.

## How to Use as Your Home Screen

1. Install **Shelf Launcher** from the Gizlet Store on Gizlet OS **v0.19.0 or newer**.
2. Press **Y** on **Shelf Launcher** in the built-in Launcher to open its details.
3. Choose **Try it (read-only)** to preview, or **Set as home launcher** to make it your profile's home screen.
   *(If you open Shelf Launcher directly before setting it up, it displays a built-in Setup Guide where you can return with **B** or explore Interactive Demo Mode with **A**.)*
4. At any time, press **FN → Quit** or hold **SELECT** for 1 second during boot/return to go back to Gizlet OS's built-in System Home.

## Credits & Open-Source Attribution

Shelf Launcher is an **independent Gizlet OS custom launcher** and is **not** affiliated with or endorsed by ZyperOS.

- **Upstream Design System, Animated System Art & UI Sounds**: Derived from [**ZyperOS**](https://zyperos.com/) ([`github.com/tarikbc/ZyperOS`](https://github.com/tarikbc/ZyperOS)), Copyright © 2026 **Tarik Caramanico**, licensed under **GNU GPL-3.0-only** with Section 7 attribution and trademark notices preserved. All ZyperOS trademarks, logos, and the Zyper mascot artwork have been omitted in accordance with ZyperOS's `TRADEMARK.md`.
- **Fonts**: Lexend (The Lexend Project Authors) and Noto Sans SC (Adobe & Google), under **SIL Open Font License 1.1**.
- **8-Bit Menu Music**: 6 chiptune tracks from OpenGameArt (Joth, LordZintick, HydroGene, Zane Little Music, John Oestmann, congusbongus), all dedicated under **CC0 1.0**.
- **Source Code**: Licensed under **GNU GPL-3.0-only**. View full legal notices anytime inside the launcher under **Menu → About**.
