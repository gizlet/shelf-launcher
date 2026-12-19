# Assets and Third-Party Attribution

Every third-party asset bundled with **Shelf Launcher** (`io.gizlet.shelf-launcher`) is listed below with its upstream source, commit or URL, author, and license.

In strict compliance with ZyperOS's GPL-3.0 Section 7(e) trademark policy (`TRADEMARK.md`), **no ZyperOS logos, wordmarks, lockups, Zyper miniature schnauzer mascot sprites, boot/loading animations, or mascot sounds are included**.

## Animated System & Shelf Sprites (`assets/system-icons/`)

- **Upstream project**: [ZyperOS](https://zyperos.com/) — [`github.com/tarikbc/ZyperOS`](https://github.com/tarikbc/ZyperOS) at commit `9bcbbee037602b0324816dec2b98595084728886` (`res/system-icons/` and frame tables from `src/systemart_data.h`)
- **Author**: Tarik Caramanico (Copyright © 2026)
- **License**: **GNU GPL-3.0-only** (see [LICENSE](LICENSE) and [NOTICE](NOTICE))
- **Files included**: `AW`, `COLLECTIONS`, `DC`, `FAVORITES`, `FOLDER`, `GB`, `GBA`, `GBC`, `NAOMI`, `NES`, `PCE`, `PORTS`, `PSP`, `RECENTS`, `SNES`, `WS` (each `<KEY>.png` animated atlas and `<KEY>-still.png` 128×128 still).
- **Original sprites created for Shelf Launcher**: `NATIVE.png`, `NATIVE-still.png`, `APPS.png`, `APPS-still.png` — original pixel art by Gizlet Contributors, licensed under **GNU GPL-3.0-only**.

## Synthesized UI Sound Effects (`assets/sounds/`)

- **Upstream project**: [ZyperOS](https://zyperos.com/) — [`github.com/tarikbc/ZyperOS`](https://github.com/tarikbc/ZyperOS) at commit `9bcbbee037602b0324816dec2b98595084728886` (`res/sounds/{wood,glass,bubble}/`)
- **Author**: Tarik Caramanico (Copyright © 2026)
- **License**: **GNU GPL-3.0-only**
- **Files included**: `accept.wav`, `back.wav`, `deny.wav`, `edge.wav`, `move.wav`, `reward.wav` in each of `wood/`, `glass/`, and `bubble/` (mascot sounds `snore.wav` and `whoosh.wav` omitted).

## 8-Bit Menu Music (`assets/bgm/`)

All six chiptune tracks were normalized to -16 LUFS MP3 in ZyperOS (`res/bgm/`, commit `9bcbbee037602b0324816dec2b98595084728886`) from their original **CC0 1.0 Universal** (public domain) masters on OpenGameArt (full license in [licenses/CC0-1.0.txt](licenses/CC0-1.0.txt)):

| File | Track | Composer | Source | License |
| --- | --- | --- | --- | --- |
| `Bossa Nova.mp3` | Bossa Nova | Joth | <https://opengameart.org/content/bossa-nova> | CC0 1.0 |
| `The Arplands.mp3` | The Arplands | LordZintick | <https://opengameart.org/content/the-arplands> | CC0 1.0 |
| `Truth.mp3` | Truth | HydroGene | <https://opengameart.org/content/8-bit-truth> | CC0 1.0 |
| `Hush Hamlet.mp3` | Hush Hamlet | Zane Little Music | <https://opengameart.org/content/hush-hamlet> | CC0 1.0 |
| `Starfall Island.mp3` | Starfall Island | John Oestmann | <https://opengameart.org/content/minimalworldsii-game-boy-style-album> | CC0 1.0 |
| `Napping on a Cloud.mp3` | Napping on a Cloud | congusbongus | <https://opengameart.org/content/napping-on-a-cloud> | CC0 1.0 |

## Fonts (`assets/fonts/`)

- `menu.ttf`, `title.ttf` — **Lexend** Regular & SemiBold by The Lexend Project Authors (<https://github.com/googlefonts/lexend>), **SIL Open Font License 1.1** ([licenses/OFL-Lexend.txt](licenses/OFL-Lexend.txt)).
- `zh-menu.otf`, `zh-title.otf` — **Noto Sans SC** Regular & Bold subsets by Adobe & Google (<https://github.com/notofonts/noto-cjk>), subsetted in ZyperOS, **SIL Open Font License 1.1** ([licenses/OFL-NotoSansSC.txt](licenses/OFL-NotoSansSC.txt)).

## Store Art (`store/`)

- `store/icon.png` (512×512 opaque full-bleed Store & installed package icon), `store/pattern.png` (512×512 seamless transparent Store card/header motif tile), and `store/cover.png` (1920×1080 Store key art) — Original compositions created for Shelf Launcher (`store/generate_art.py`), incorporating selected GPL-3.0 console icons above; licensed under **GNU GPL-3.0-only**.
- `store/screenshots/*.png` — Direct 1024×768 captures rendered by Shelf Launcher's `--capture` mode.
