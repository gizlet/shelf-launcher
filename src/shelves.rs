//! Organizes Gizlet OS installed apps into ZyperOS-style shelves with matching
//! console art keys, signature colors, sorting, and return-context focus recovery.
//!
//! SPDX-License-Identifier: GPL-3.0-only

use crate::config::{LauncherConfig, SortMode};
use crate::design::Rgba;
use crate::host::AppItem;

#[derive(Clone, Debug)]
pub struct Shelf {
    pub key: String,
    pub sprite_key: String,
    pub short_en: String,
    pub full_en: String,
    pub short_zh: String,
    pub full_zh: String,
    pub color: Rgba,
    pub apps: Vec<AppItem>,
}

impl Shelf {
    pub fn short_name(&self, zh: bool) -> &str {
        if zh { &self.short_zh } else { &self.short_en }
    }

    pub fn full_name(&self, zh: bool) -> &str {
        if zh { &self.full_zh } else { &self.full_en }
    }
}

struct PlatformMeta {
    key: &'static str,
    sprite: &'static str,
    short_en: &'static str,
    full_en: &'static str,
    short_zh: &'static str,
    full_zh: &'static str,
    color: Rgba,
}

const PLATFORMS: &[PlatformMeta] = &[
    PlatformMeta {
        key: "port",
        sprite: "PORTS",
        short_en: "Ports",
        full_en: "Ports",
        short_zh: "移植",
        full_zh: "移植游戏",
        color: Rgba::rgb(0x4b, 0x8e, 0xc8),
    },
    PlatformMeta {
        key: "nes",
        sprite: "NES",
        short_en: "NES",
        full_en: "Nintendo Entertainment System",
        short_zh: "NES",
        full_zh: "红白机 · NES",
        color: Rgba::rgb(0xc8, 0x3b, 0x3b),
    },
    PlatformMeta {
        key: "snes",
        sprite: "SNES",
        short_en: "SNES",
        full_en: "Super Nintendo",
        short_zh: "SNES",
        full_zh: "超级任天堂 · SNES",
        color: Rgba::rgb(0x6b, 0x52, 0xb8),
    },
    PlatformMeta {
        key: "gb",
        sprite: "GB",
        short_en: "GB",
        full_en: "Game Boy",
        short_zh: "GB",
        full_zh: "Game Boy",
        color: Rgba::rgb(0x5c, 0x7d, 0x3c),
    },
    PlatformMeta {
        key: "gbc",
        sprite: "GBC",
        short_en: "GBC",
        full_en: "Game Boy Color",
        short_zh: "GBC",
        full_zh: "Game Boy Color",
        color: Rgba::rgb(0x9a, 0x4b, 0xb8),
    },
    PlatformMeta {
        key: "gba",
        sprite: "GBA",
        short_en: "GBA",
        full_en: "Game Boy Advance",
        short_zh: "GBA",
        full_zh: "Game Boy Advance",
        color: Rgba::rgb(0x4e, 0x5c, 0xc4),
    },
    PlatformMeta {
        key: "pce",
        sprite: "PCE",
        short_en: "PCE",
        full_en: "PC Engine",
        short_zh: "PCE",
        full_zh: "PC Engine",
        color: Rgba::rgb(0xd4, 0x62, 0x2e),
    },
    PlatformMeta {
        key: "wswan",
        sprite: "WS",
        short_en: "WS",
        full_en: "WonderSwan",
        short_zh: "WS",
        full_zh: "WonderSwan",
        color: Rgba::rgb(0x3a, 0x86, 0x9c),
    },
    PlatformMeta {
        key: "psp",
        sprite: "PSP",
        short_en: "PSP",
        full_en: "PlayStation Portable",
        short_zh: "PSP",
        full_zh: "PlayStation Portable",
        color: Rgba::rgb(0x2e, 0x73, 0xb5),
    },
    PlatformMeta {
        key: "dc",
        sprite: "DC",
        short_en: "DC",
        full_en: "Dreamcast",
        short_zh: "DC",
        full_zh: "Dreamcast",
        color: Rgba::rgb(0xd8, 0x67, 0x24),
    },
    PlatformMeta {
        key: "naomi",
        sprite: "NAOMI",
        short_en: "NAOMI",
        full_en: "SEGA NAOMI",
        short_zh: "NAOMI",
        full_zh: "SEGA NAOMI",
        color: Rgba::rgb(0xd4, 0x4a, 0x42),
    },
    PlatformMeta {
        key: "atomiswave",
        sprite: "AW",
        short_en: "AW",
        full_en: "Atomiswave",
        short_zh: "AW",
        full_zh: "Atomiswave",
        color: Rgba::rgb(0x2e, 0x9c, 0x64),
    },
];

pub fn normalize_platform(raw: Option<&str>) -> &str {
    match raw {
        Some("port" | "portmaster") => "port",
        Some(other) if !other.is_empty() => other,
        _ => "native",
    }
}

pub fn platform_label(raw: Option<&str>, zh: bool) -> &'static str {
    let key = normalize_platform(raw);
    if key == "native" {
        return if zh { "原生" } else { "Native" };
    }
    for meta in PLATFORMS {
        if meta.key == key {
            return if zh { meta.short_zh } else { meta.short_en };
        }
    }
    if zh { "其他" } else { "Other" }
}

/// Builds every non-empty shelf in the user's preferred order (including hidden shelves,
/// for use inside the Shelf Manager modal).
pub fn build_all_shelves(raw_apps: &[AppItem], cfg: &LauncherConfig, zh: bool) -> Vec<Shelf> {
    let visible: Vec<AppItem> = raw_apps
        .iter()
        .filter(|a| a.kind == "app" && !a.is_self)
        .cloned()
        .collect();

    let mut shelves = Vec::new();

    // 1. Favorites virtual shelf (only when at least 1 installed app is favorited).
    let mut favs: Vec<AppItem> = visible
        .iter()
        .filter(|a| cfg.favorites.contains(&a.id))
        .cloned()
        .collect();
    if !favs.is_empty() {
        sort_apps(&mut favs, cfg.sort_mode, false, cfg, zh);
        shelves.push(Shelf {
            key: "favorites".into(),
            sprite_key: "FAVORITES".into(),
            short_en: "Favorites".into(),
            full_en: "Favorites".into(),
            short_zh: "收藏".into(),
            full_zh: "我的收藏".into(),
            color: Rgba::rgb(0xc2, 0x55, 0x7a),
            apps: favs,
        });
    }

    // 2. Recents virtual shelf (up to 16 recently played apps).
    let mut recents: Vec<AppItem> = visible
        .iter()
        .filter(|a| a.last_played_at.is_some())
        .cloned()
        .collect();
    recents.sort_by(|a, b| {
        b.last_played_at
            .unwrap_or(0)
            .cmp(&a.last_played_at.unwrap_or(0))
            .then_with(|| a.display_name(zh).cmp(b.display_name(zh)))
    });
    recents.truncate(16);
    if !recents.is_empty() {
        shelves.push(Shelf {
            key: "recents".into(),
            sprite_key: "RECENTS".into(),
            short_en: "Recents".into(),
            full_en: "Recently Played".into(),
            short_zh: "最近".into(),
            full_zh: "最近游玩".into(),
            color: Rgba::rgb(0x47, 0x6b, 0x00),
            apps: recents,
        });
    }

    // 3. Gizlet Native Games shelf.
    let mut native_games: Vec<AppItem> = visible
        .iter()
        .filter(|a| a.category == "game" && normalize_platform(a.platform.as_deref()) == "native")
        .cloned()
        .collect();
    if !native_games.is_empty() {
        sort_apps(
            &mut native_games,
            cfg.sort_mode,
            cfg.favorites_first,
            cfg,
            zh,
        );
        shelves.push(Shelf {
            key: "native".into(),
            sprite_key: "NATIVE".into(),
            short_en: "Games".into(),
            full_en: "Gizlet Games".into(),
            short_zh: "原生游戏".into(),
            full_zh: "质子原生游戏".into(),
            color: Rgba::rgb(0x47, 0x6b, 0x00),
            apps: native_games,
        });
    }

    // 4. Platform-specific shelves (Ports, NES, SNES, GB, GBA, PCE, WS, PSP, DC, NAOMI, AW).
    for meta in PLATFORMS {
        let mut group: Vec<AppItem> = visible
            .iter()
            .filter(|a| normalize_platform(a.platform.as_deref()) == meta.key)
            .cloned()
            .collect();
        if !group.is_empty() {
            sort_apps(&mut group, cfg.sort_mode, cfg.favorites_first, cfg, zh);
            shelves.push(Shelf {
                key: meta.key.into(),
                sprite_key: meta.sprite.into(),
                short_en: meta.short_en.into(),
                full_en: meta.full_en.into(),
                short_zh: meta.short_zh.into(),
                full_zh: meta.full_zh.into(),
                color: meta.color,
                apps: group,
            });
        }
    }

    // 5. Apps (utilities, media players, developer tools, etc.).
    let mut apps_shelf: Vec<AppItem> = visible
        .iter()
        .filter(|a| a.category != "game" && normalize_platform(a.platform.as_deref()) == "native")
        .cloned()
        .collect();
    if !apps_shelf.is_empty() {
        sort_apps(&mut apps_shelf, cfg.sort_mode, cfg.favorites_first, cfg, zh);
        shelves.push(Shelf {
            key: "apps".into(),
            sprite_key: "APPS".into(),
            short_en: "Apps".into(),
            full_en: "Apps & Tools".into(),
            short_zh: "应用".into(),
            full_zh: "应用与工具".into(),
            color: Rgba::rgb(0x2c, 0x64, 0xc4),
            apps: apps_shelf,
        });
    }

    // 6. Optional "All" shelf (or fallback when library is completely empty/unusual).
    if cfg.show_all_shelf || shelves.is_empty() {
        let mut all = visible;
        sort_apps(&mut all, cfg.sort_mode, cfg.favorites_first, cfg, zh);
        shelves.push(Shelf {
            key: "all".into(),
            sprite_key: "COLLECTIONS".into(),
            short_en: "All".into(),
            full_en: "All Library".into(),
            short_zh: "全部".into(),
            full_zh: "全部内容".into(),
            color: Rgba::rgb(0x47, 0x6b, 0x00),
            apps: all,
        });
    }

    // Apply custom user shelf order when configured.
    if !cfg.shelf_order.is_empty() {
        let mut ordered = Vec::with_capacity(shelves.len());
        for wanted in &cfg.shelf_order {
            if let Some(pos) = shelves.iter().position(|s| &s.key == wanted) {
                ordered.push(shelves.remove(pos));
            }
        }
        ordered.extend(shelves);
        shelves = ordered;
    }

    shelves
}

/// Builds visible shelves on Home, applying both custom order and `hidden_shelves`
/// (falling back to all shelves if every shelf was hidden).
pub fn build_shelves(raw_apps: &[AppItem], cfg: &LauncherConfig, zh: bool) -> Vec<Shelf> {
    let all = build_all_shelves(raw_apps, cfg, zh);
    if cfg.hidden_shelves.is_empty() {
        return all;
    }
    let filtered: Vec<Shelf> = all
        .iter()
        .filter(|s| !cfg.hidden_shelves.contains(&s.key))
        .cloned()
        .collect();
    if filtered.is_empty() { all } else { filtered }
}

fn sort_apps(
    apps: &mut [AppItem],
    mode: SortMode,
    favorites_first: bool,
    cfg: &LauncherConfig,
    zh: bool,
) {
    apps.sort_by(|a, b| {
        if favorites_first {
            let fa = cfg.favorites.contains(&a.id);
            let fb = cfg.favorites.contains(&b.id);
            if fa != fb {
                return fb.cmp(&fa);
            }
        }
        match mode {
            SortMode::Name => a
                .display_name(zh)
                .to_lowercase()
                .cmp(&b.display_name(zh).to_lowercase())
                .then_with(|| a.id.cmp(&b.id)),
            SortMode::Recent => b
                .last_played_at
                .unwrap_or(0)
                .cmp(&a.last_played_at.unwrap_or(0))
                .then_with(|| a.display_name(zh).cmp(b.display_name(zh))),
            SortMode::Installed => b
                .installed_at
                .cmp(&a.installed_at)
                .then_with(|| a.display_name(zh).cmp(b.display_name(zh))),
        }
    });
}

/// Finds the best `(shelf_index, app_index)` to focus when returning from an app.
pub fn locate_return_focus(
    shelves: &[Shelf],
    app_id: &str,
    preferred_shelf_key: Option<&str>,
) -> Option<(usize, usize)> {
    if let Some(pref) = preferred_shelf_key
        && let Some((si, shelf)) = shelves.iter().enumerate().find(|(_, s)| s.key == pref)
        && let Some(ai) = shelf.apps.iter().position(|a| a.id == app_id)
    {
        return Some((si, ai));
    }
    // Prefer a non-virtual platform/native shelf first, then Recents/Favorites.
    for (si, shelf) in shelves.iter().enumerate() {
        if shelf.key != "recents"
            && shelf.key != "favorites"
            && let Some(ai) = shelf.apps.iter().position(|a| a.id == app_id)
        {
            return Some((si, ai));
        }
    }
    for (si, shelf) in shelves.iter().enumerate() {
        if let Some(ai) = shelf.apps.iter().position(|a| a.id == app_id) {
            return Some((si, ai));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::DemoHost;

    #[test]
    fn groups_demo_library_into_expected_shelves() {
        let mut demo = DemoHost::default();
        let resp = demo.call("apps.list", serde_json::json!({})).unwrap();
        let apps: Vec<AppItem> = resp["apps"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(AppItem::from_json)
            .collect();
        let mut cfg = LauncherConfig::default();
        cfg.toggle_favorite("io.gizlet.overeaten");

        let shelves = build_shelves(&apps, &cfg, false);
        let keys: Vec<&str> = shelves.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(
            keys,
            vec![
                "favorites",
                "recents",
                "native",
                "port",
                "nes",
                "snes",
                "gb",
                "gba",
                "psp",
                "dc",
                "apps"
            ]
        );
        assert_eq!(shelves[0].apps[0].id, "io.gizlet.overeaten");

        let loc = locate_return_focus(&shelves, "io.gizlet.gba.minish", Some("gba"));
        let (si, ai) = loc.unwrap();
        assert_eq!(shelves[si].key, "gba");
        assert_eq!(shelves[si].apps[ai].id, "io.gizlet.gba.minish");
    }
}
