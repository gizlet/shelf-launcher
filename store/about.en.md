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
- **Smart Gizlet Library Shelves**
  - Automatically organizes installed Gizlet apps into **Favorites**, **Recents**, **Native Games**, **Apps**, and per-platform console shelves (**Ports**, **NES**, **SNES**, **Game Boy**, **GBA**, **PC Engine**, **WonderSwan**, **PSP**, **Dreamcast**, **NAOMI**, **Atomiswave**).
  - Returns focus right back to the app you just closed (`return_context`), supports resuming background apps, respects **Kids Mode**, and previews cleanly in read-only **Try it** mode.
- **Deep Appearance & Sound Customization (`SELECT` → Menu)**
  - **Light**, **Dark**, or **Auto** (scheduled day/night hours) with live side-by-side miniature previews.
  - **10 Accent Colors** (Lime, Green, Teal, Blue, Purple, Pink, Red, Orange, Yellow, Silver), **3 Background Tones** per mode, **Rounded / Square** corners, and **4 Focus Highlights** (Bar, Border, Lift, None).
  - **3 Synthesized Sound Packs** (Wood, Glass, Bubble, or Off) and **10 CC0 8-bit BGM tracks** that automatically pause when background music from another app is playing.
  - Quick device controls for volume, mute, brightness, Now Playing media playback, and one-press jumps to the Gizlet Store, Updates, Settings, Profiles, Services, and Power.

## How to Use as Your Home Screen

1. Install **Shelf Launcher** from the Gizlet Store on Gizlet OS **v0.19.0 or newer**.
2. Press **Y** on **Shelf Launcher** in the built-in Launcher to open its details.
3. Choose **Try it (read-only)** to preview, or **Set as home launcher** to make it your profile's home screen.
4. At any time, press **FN → Quit** or hold **SELECT** for 1 second during boot/return to go back to Gizlet OS's built-in System Home.

## Credits & Open-Source Attribution

Shelf Launcher is an **independent Gizlet OS custom launcher** and is **not** affiliated with or endorsed by ZyperOS.

- **Upstream Design System, Animated System Art & UI Sounds**: Derived from [**ZyperOS**](https://zyperos.com/) ([`github.com/tarikbc/ZyperOS`](https://github.com/tarikbc/ZyperOS)), Copyright © 2026 **Tarik Caramanico**, licensed under **GNU GPL-3.0-only** with Section 7 attribution and trademark notices preserved. All ZyperOS trademarks, logos, and the Zyper mascot artwork have been omitted in accordance with ZyperOS's `TRADEMARK.md`.
- **Fonts**: Lexend (The Lexend Project Authors) and Noto Sans SC (Adobe & Google), under **SIL Open Font License 1.1**.
- **8-Bit Menu Music**: 10 chiptune tracks from OpenGameArt (congusbongus, Zane Little Music, HydroGene, Spring Spring, TAD, John Oestmann, nene, LordZintick, Joth), all dedicated under **CC0 1.0**.
- **Source Code**: Licensed under **GNU GPL-3.0-only**. View full legal notices anytime inside the launcher under **Menu → About**.
