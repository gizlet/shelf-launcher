//! Public Gizlet Store catalog client (requires zero host permissions).
//!
//! Resolves the active Store origin via `gizlet network site` (falling back to
//! `GIZLET_MIRROR` or `https://gizlet.io`) and fetches listed apps off the
//! render thread with `curl` so the launcher carries no TLS stack of its own.
//!
//! SPDX-License-Identifier: GPL-3.0-only

use crate::i18n::Lang;
use serde_json::Value;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorePick {
    pub repo: String,
    pub name: String,
    pub zh_name: Option<String>,
    pub description: String,
    pub zh_description: Option<String>,
    pub category: String,
    pub platform: String,
    pub color: Option<String>,
    pub version: String,
}

impl StorePick {
    pub fn display_name(&self, lang: Lang) -> &str {
        if lang.is_zh() {
            self.zh_name.as_deref().unwrap_or(&self.name)
        } else {
            &self.name
        }
    }

    pub fn display_desc(&self, lang: Lang) -> &str {
        if lang.is_zh() {
            self.zh_description.as_deref().unwrap_or(&self.description)
        } else {
            &self.description
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreLoadState {
    Idle,
    Loading,
    Ready,
    Error(String),
}

/// Non-blocking Store catalog cache updated on a background thread.
pub struct StoreCatalog {
    pub state: StoreLoadState,
    pub picks: Vec<StorePick>,
    pending: Option<Receiver<Result<Vec<StorePick>, String>>>,
}

impl StoreCatalog {
    pub fn new(demo_mode: bool) -> Self {
        if demo_mode {
            Self {
                state: StoreLoadState::Ready,
                picks: sample_picks(),
                pending: None,
            }
        } else {
            Self {
                state: StoreLoadState::Idle,
                picks: Vec::new(),
                pending: None,
            }
        }
    }

    pub fn ensure_fetch(&mut self, force: bool, demo_mode: bool) {
        if demo_mode {
            self.picks = sample_picks();
            self.state = StoreLoadState::Ready;
            return;
        }
        if !force && matches!(self.state, StoreLoadState::Loading | StoreLoadState::Ready) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.state = StoreLoadState::Loading;
        std::thread::spawn(move || {
            let _ = tx.send(fetch_picks(16));
        });
    }

    /// Polls background fetch completion. Returns `true` when state changed (glyphs may be dirty).
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        match rx.try_recv() {
            Ok(Ok(picks)) => {
                self.picks = picks;
                self.state = StoreLoadState::Ready;
                self.pending = None;
                true
            }
            Ok(Err(err)) => {
                self.state = StoreLoadState::Error(err);
                self.pending = None;
                true
            }
            Err(TryRecvError::Disconnected) => {
                self.state = StoreLoadState::Error("store fetch worker stopped".into());
                self.pending = None;
                true
            }
            Err(TryRecvError::Empty) => false,
        }
    }
}

pub fn site() -> String {
    Command::new("gizlet")
        .args(["network", "site"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|text| text.trim().to_string())
        .filter(|origin| origin.starts_with("https://") || origin.starts_with("http://"))
        .or_else(|| {
            std::env::var("GIZLET_MIRROR")
                .ok()
                .filter(|origin| !origin.is_empty())
        })
        .unwrap_or_else(|| "https://gizlet.io".into())
}

pub fn fetch_picks(limit: usize) -> Result<Vec<StorePick>, String> {
    let url = format!(
        "{}/api/v1/gizlets?kind=app&sort=score&limit={limit}",
        site()
    );
    let out = Command::new("curl")
        .args(["-fsSL", "--connect-timeout", "5", "--max-time", "12", &url])
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if msg.is_empty() {
            "unable to reach Gizlet Store".into()
        } else {
            msg
        });
    }
    let catalog: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    Ok(parse(&catalog))
}

pub fn sample_picks() -> Vec<StorePick> {
    vec![
        StorePick {
            repo: "github.com/gizlet/overeaten".into(),
            name: "Overeaten".into(),
            zh_name: Some("吃吃吃".into()),
            description: "3D sushi buffet action game built in Rust and raylib.".into(),
            zh_description: Some("Rust + raylib 打造的 3D 自助寿司大胃王游戏。".into()),
            category: "game".into(),
            platform: "native".into(),
            color: Some("#c8553d".into()),
            version: "1.4.0".into(),
        },
        StorePick {
            repo: "github.com/gizlet/rustcraft".into(),
            name: "Rustcraft".into(),
            zh_name: Some("方块世界".into()),
            description: "Infinite voxel sandbox with six biomes and crafting.".into(),
            zh_description: Some("无限体素生存沙盒，含六大生物群系与合成系统。".into()),
            category: "game".into(),
            platform: "native".into(),
            color: Some("#4b8b5b".into()),
            version: "0.9.2".into(),
        },
        StorePick {
            repo: "github.com/gizlet/live".into(),
            name: "Gizlet Live".into(),
            zh_name: Some("Live 电台".into()),
            description: "Live TV streams and background radio for handhelds.".into(),
            zh_description: Some("支持后台播放的掌机电视与电台客户端。".into()),
            category: "app".into(),
            platform: "native".into(),
            color: Some("#2f7a68".into()),
            version: "0.9.1".into(),
        },
        StorePick {
            repo: "github.com/gizlet/lights-on".into(),
            name: "Keep the Lights On".into(),
            zh_name: Some("别停电".into()),
            description: "Tactical power grid survival puzzle for handheld play.".into(),
            zh_description: Some("掌机电网调度策略生存解谜游戏。".into()),
            category: "game".into(),
            platform: "native".into(),
            color: Some("#d99226".into()),
            version: "1.1.0".into(),
        },
        StorePick {
            repo: "github.com/gizlet/rayui-gallery".into(),
            name: "rayui gallery".into(),
            zh_name: Some("rayui 组件库".into()),
            description: "Interactive showcase of rayui components and tokens.".into(),
            zh_description: Some("展示 rayui 全部组件与设计规范的示例应用。".into()),
            category: "app".into(),
            platform: "native".into(),
            color: Some("#3488d8".into()),
            version: "0.2.3".into(),
        },
        StorePick {
            repo: "github.com/gizlet/hw-info".into(),
            name: "HW Info".into(),
            zh_name: Some("硬件检测".into()),
            description: "Inspect panel, battery, buttons, and sensor telemetry.".into(),
            zh_description: Some("查看屏幕、电池、按键与传感器状态的硬件工具。".into()),
            category: "app".into(),
            platform: "native".into(),
            color: Some("#284c66".into()),
            version: "1.0.2".into(),
        },
    ]
}

fn parse(catalog: &Value) -> Vec<StorePick> {
    let gizlets = catalog["gizlets"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    gizlets
        .iter()
        .filter_map(|g| {
            let repo = g["repo"].as_str()?.to_string();
            let name = g["name"].as_str()?.to_string();
            let zh_name = g["names"]["zh-CN"].as_str().map(str::to_string);
            let description = g["description"].as_str().unwrap_or_default().to_string();
            let zh_description = g["descriptions"]["zh-CN"].as_str().map(str::to_string);
            let category = g["category"].as_str().unwrap_or("app").to_string();
            let platform = g["platform"].as_str().unwrap_or("native").to_string();
            let color = g["color"].as_str().map(str::to_string);
            let version = g["version"].as_str().unwrap_or_default().to_string();
            Some(StorePick {
                repo,
                name,
                zh_name,
                description,
                zh_description,
                category,
                platform,
                color,
                version,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_store_catalog_entries() {
        let catalog = serde_json::json!({
            "gizlets": [
                {
                    "repo": "github.com/gizlet/overeaten",
                    "name": "Overeaten",
                    "names": { "zh-CN": "吃吃吃" },
                    "description": "Buffet action",
                    "descriptions": { "zh-CN": "自助餐动作游戏" },
                    "category": "game",
                    "platform": "native",
                    "color": "#c8553d",
                    "version": "1.0.0"
                },
                { "repo": "github.com/x/incomplete" }
            ]
        });
        let picks = parse(&catalog);
        assert_eq!(picks.len(), 1);
        assert_eq!(picks[0].display_name(Lang::Zh), "吃吃吃");
        assert_eq!(picks[0].display_desc(Lang::En), "Buffet action");
    }
}
