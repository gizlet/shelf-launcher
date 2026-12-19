# Shelf Launcher

Shelf Launcher (`io.gizlet.shelf-launcher`) is a complete custom home screen launcher for Gizlet OS (v0.19.0+), built in Rust and raylib using ZyperOS's GPL-3.0 design system, animated console sprites, UI sounds, and CC0 chiptune menu music. Setup, controls, and key files are in [README.md](README.md).

## Commands

Run these from the repository root. `./scripts/dev.sh test` must pass before each commit. Also run `./scripts/dev.sh package` after changing the build, packaging, assets, or `gizlet.toml`.

| Command | Does |
| --- | --- |
| `./scripts/dev.sh run` | Builds and runs Shelf Launcher on desktop against `GIZLET_HOST_SOCK` (or `--demo` / `--capture`) |
| `./scripts/dev.sh build` | Compiles the desktop binary with `cargo build --locked` |
| `./scripts/dev.sh test` | Runs all Rust unit and mock host-proxy integration tests (`cargo test --locked --lib`) |
| `./scripts/dev.sh package` | Cross-compiles for `aarch64-unknown-linux-gnu` with `--features gizlet-os` and writes the `.gzl` package to `dist/` |

## Gizlet & license rules

- `gizlet.toml` describes the app for the Store and devices, as the [format specification](https://github.com/gizlet/gizlet/blob/main/docs/gizlet-toml.md) defines. Keep `id`, `permissions`, package targets, and the save layout compatible with released versions.
- Every push to `main` publishes the development release `<version>-dev.<run number>` through CI, to the Store's dev channel. The tag `v<version>` on a commit in `main` publishes the stable release; after it, open a pull request that raises `version`. Keep `version` plain, without a `-` or `+` suffix.
- Design for the R36S's D-pad, A, B, X, Y, L1, R1, START, and SELECT on every screen, with keyboard equivalents on desktop. Lay out from the screen's actual size via the responsive logical canvas (never hard-coded pixel positions) so 640×480, 720×720, 1024×768, and 1280×720 all render crisply. Confirm and back follow `profile.swap_ab` / `GIZLET_SWAP_AB`.
- Read keyboard and controllers exclusively through `gizlet-device-input`. Do not add a separate key mapping table.
- Custom launchers never run games directly: call `apps.launch`, `apps.resume`, or `system.open` over `GIZLET_HOST_SOCK`, save state, close the window cleanly, and exit with status 0. Exit cleanly on `session.handoff` or socket close; exit non-zero only on genuine fatal startup errors.
- Listen on `/run/gizlet/app.sock` (`GIZLET_APP_SOCKET`) for `other-audio on/off` and pause launcher BGM while background audio is active.
- Keep user preferences and favorites under `GIZLET_SAVE_DIR` (falling back to `$HOME/.config/io.gizlet.shelf-launcher` on desktop). Choose localized text from `hello.profile.language` / `GIZLET_LANG`.
- **GPL-3.0-only & ZyperOS Trademark compliance**: Preserve `LICENSE`, `NOTICE` (with Gizlet's §5(a) modification statement below Tarik Caramanico's notice), `ASSETS.md`, `licenses/`, and the in-app About / Credits / Licenses screens. Never import or use the Zyper miniature schnauzer mascot artwork, ZyperOS logos/wordmarks, or represent this app as an official ZyperOS product.
- Keep `README.md` and this file current when commands, controls, structure, or rules change.

Started with [gizlet/skill](https://github.com/gizlet/skill) at 159db63. Use its migration guide to adopt newer conventions.
