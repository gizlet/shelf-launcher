//! Client for Gizlet OS's custom launcher host proxy (`GIZLET_HOST_SOCK`) plus
//! rich typed snapshots and a desktop `--demo` / `--capture` mock provider.
//!
//! SPDX-License-Identifier: GPL-3.0-only

use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Lines, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const ENV: &str = "GIZLET_HOST_SOCK";
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostError {
    pub code: String,
    pub message: String,
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

impl std::error::Error for HostError {}

impl HostError {
    fn gone() -> Self {
        Self {
            code: "io_error".into(),
            message: "the host proxy closed the connection".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProfileInfo {
    pub id: String,
    pub name: String,
    pub language: String,
    pub theme: String,
    pub swap_ab: bool,
    pub clock_24h: bool,
    pub battery_percent: bool,
    pub ui_sounds: bool,
}

impl ProfileInfo {
    pub fn from_hello(hello: &Value) -> Self {
        let p = &hello["profile"];
        let env_lang = std::env::var("GIZLET_LANG").unwrap_or_else(|_| "en".into());
        Self {
            id: p["id"].as_str().unwrap_or("default").into(),
            name: p["name"].as_str().unwrap_or("Player").into(),
            language: p["language"].as_str().unwrap_or(&env_lang).into(),
            theme: p["theme"].as_str().unwrap_or("light").into(),
            swap_ab: p["swap_ab"]
                .as_bool()
                .unwrap_or_else(|| std::env::var("GIZLET_SWAP_AB").as_deref() == Ok("1")),
            clock_24h: p["clock_24h"].as_bool().unwrap_or(true),
            battery_percent: p["battery_percent"].as_bool().unwrap_or(true),
            ui_sounds: p["ui_sounds"].as_bool().unwrap_or(true),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ReturnContext {
    pub reason: String,
    pub app_id: String,
    pub duration_secs: u64,
    pub exit_code: i64,
    pub backgrounded: bool,
}

impl ReturnContext {
    pub fn from_hello(hello: &Value) -> Option<Self> {
        let rc = hello.get("return_context")?;
        let app_id = rc["app_id"].as_str()?.to_string();
        if app_id.is_empty() {
            return None;
        }
        Some(Self {
            reason: rc["reason"].as_str().unwrap_or("app_exit").into(),
            app_id,
            duration_secs: rc["duration_secs"].as_u64().unwrap_or(0),
            exit_code: rc["exit_code"].as_i64().unwrap_or(0),
            backgrounded: rc["backgrounded"].as_bool().unwrap_or(false),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppItem {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub localized_name: String,
    pub category: String,
    pub platform: Option<String>,
    pub color: Option<String>,
    pub icon_path: Option<String>,
    pub version: String,
    pub installed_at: u64,
    pub last_played_at: Option<u64>,
    pub has_update: bool,
    pub running: bool,
    pub background_audio: bool,
    pub is_self: bool,
}

impl AppItem {
    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.to_string();
        let name = v["name"].as_str().unwrap_or(&id).to_string();
        let localized_name = v["localized_name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(&name)
            .to_string();
        let bg_audio = v["background"]
            .as_array()
            .is_some_and(|arr| arr.iter().any(|x| x == "audio"));
        Some(Self {
            id,
            kind: v["kind"].as_str().unwrap_or("app").to_string(),
            name,
            localized_name,
            category: v["category"].as_str().unwrap_or("app").to_string(),
            platform: v["platform"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|s| s.to_ascii_lowercase()),
            color: v["color"].as_str().map(str::to_string),
            icon_path: v["icon_path"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            version: v["version"].as_str().unwrap_or("0.0.0").to_string(),
            installed_at: v["installed_at"].as_u64().unwrap_or(0),
            last_played_at: v["last_played_at"].as_u64(),
            has_update: v["has_update"].as_bool().unwrap_or(false),
            running: v["running"].as_bool().unwrap_or(false),
            background_audio: bg_audio,
            is_self: v["is_self"].as_bool().unwrap_or(false),
        })
    }

    pub fn display_name(&self, zh: bool) -> &str {
        if zh && !self.localized_name.is_empty() {
            &self.localized_name
        } else if !self.name.is_empty() {
            &self.name
        } else {
            &self.id
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct NowPlaying {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub state: String,
    pub volume: u8,
}

impl NowPlaying {
    pub fn from_json(v: &Value) -> Option<Self> {
        if v.is_null() {
            return None;
        }
        let id = v["id"]
            .as_str()
            .or_else(|| v["app_id"].as_str())
            .unwrap_or("")
            .to_string();
        let title = v["title"].as_str().unwrap_or("").to_string();
        let state = v["state"].as_str().unwrap_or("").to_string();
        if id.is_empty() && title.is_empty() {
            return None;
        }
        Some(Self {
            id,
            title,
            artist: v["artist"].as_str().unwrap_or("").to_string(),
            state,
            volume: v["volume"].as_u64().unwrap_or(100).min(100) as u8,
        })
    }
}

#[derive(Clone, Debug)]
pub struct DeviceStatus {
    pub battery_percent: Option<u8>,
    pub battery_charging: bool,
    pub network_online: bool,
    pub network_kind: String,
    pub network_signal: u8,
    pub usb_sharing: bool,
    pub bluetooth_connected: u8,
    pub volume: u8,
    pub muted: bool,
    pub audio_output: String,
    pub brightness: u8,
    pub now_playing: Option<NowPlaying>,
    pub active_downloads: usize,
}

impl Default for DeviceStatus {
    fn default() -> Self {
        Self {
            battery_percent: Some(84),
            battery_charging: false,
            network_online: true,
            network_kind: "wifi".into(),
            network_signal: 78,
            usb_sharing: false,
            bluetooth_connected: 0,
            volume: 60,
            muted: false,
            audio_output: "speaker".into(),
            brightness: 70,
            now_playing: None,
            active_downloads: 0,
        }
    }
}

impl DeviceStatus {
    pub fn apply_status_json(&mut self, v: &Value) {
        if let Some(b) = v.get("battery") {
            if let Some(p) = b["percent"].as_u64() {
                self.battery_percent = Some(p.min(100) as u8);
            }
            if let Some(c) = b["charging"].as_bool() {
                self.battery_charging = c;
            }
        }
        if let Some(n) = v.get("network") {
            if let Some(o) = n["online"].as_bool() {
                self.network_online = o;
            }
            if let Some(k) = n["kind"].as_str() {
                self.network_kind = k.to_string();
            }
            if let Some(s) = n["signal"].as_u64() {
                self.network_signal = s.min(100) as u8;
            }
            if let Some(u) = n["usb_sharing"].as_bool() {
                self.usb_sharing = u;
            }
        }
        if let Some(bt) = v.get("bluetooth")
            && let Some(c) = bt["connected"].as_u64()
        {
            self.bluetooth_connected = c.min(99) as u8;
        }
        if let Some(a) = v.get("audio") {
            if let Some(vol) = a["volume"].as_u64() {
                self.volume = vol.min(100) as u8;
            }
            if let Some(m) = a["muted"].as_bool() {
                self.muted = m;
            }
            if let Some(out) = a["output"].as_str() {
                self.audio_output = out.to_string();
            }
        }
        if let Some(br) = v["brightness"].as_u64() {
            self.brightness = br.clamp(5, 100) as u8;
        }
        if let Some(np) = v.get("now_playing") {
            self.now_playing = NowPlaying::from_json(np);
        }
    }
}

enum Message {
    Answer {
        id: u64,
        result: Result<Value, HostError>,
    },
    Event {
        event: String,
        data: Value,
    },
    Closed,
}

pub enum HostClient {
    Live(Host),
    Demo(DemoHost),
}

/// Outcome of connecting to Gizlet OS's host proxy at graphical startup.
pub enum StartupHost {
    /// Connected to `GIZLET_HOST_SOCK` (`launcher`, `preview`, or `app` mode).
    Live(HostClient),
    /// Explicit `--demo` or `--capture` desktop showcase.
    Demo(HostClient),
    /// Launched on Gizlet OS (or desktop) without `GIZLET_HOST_SOCK` or after a socket error.
    /// Opens the graphical Setup Guide instead of exiting silently before `InitWindow`.
    NeedsSetup {
        client: HostClient,
        connect_error: Option<String>,
    },
}

impl HostClient {
    pub fn connect_or_demo(force_demo: bool) -> Result<Self, Box<dyn std::error::Error>> {
        if force_demo {
            return Ok(Self::Demo(DemoHost::new(None)));
        }
        match Host::from_env() {
            Some(Ok(h)) => Ok(Self::Live(h)),
            Some(Err(e)) => Err(Box::new(e)),
            None => Err(
                "no GIZLET_HOST_SOCK: choose Shelf Launcher as a profile's home launcher on Gizlet OS, run beside `gizlet host mock`, or pass `--demo`"
                    .into(),
            ),
        }
    }

    /// Connects to `GIZLET_HOST_SOCK` when available, or returns `StartupHost::NeedsSetup`
    /// with a safe local demo host so the launcher NEVER exits silently before opening a window.
    pub fn connect_or_setup(force_demo: bool, lang_override: Option<&str>) -> StartupHost {
        if force_demo {
            return StartupHost::Demo(Self::Demo(DemoHost::new(lang_override)));
        }
        match Host::from_env() {
            Some(Ok(h)) => StartupHost::Live(Self::Live(h)),
            Some(Err(e)) => StartupHost::NeedsSetup {
                client: Self::Demo(DemoHost::new(lang_override)),
                connect_error: Some(e.to_string()),
            },
            None => StartupHost::NeedsSetup {
                client: Self::Demo(DemoHost::new(lang_override)),
                connect_error: None,
            },
        }
    }

    pub fn is_demo(&self) -> bool {
        matches!(self, Self::Demo(_))
    }

    pub fn hello(&self) -> &Value {
        match self {
            Self::Live(h) => &h.hello,
            Self::Demo(d) => &d.hello,
        }
    }

    pub fn profile(&self) -> ProfileInfo {
        ProfileInfo::from_hello(self.hello())
    }

    pub fn return_context(&self) -> Option<ReturnContext> {
        ReturnContext::from_hello(self.hello())
    }

    pub fn mode(&self) -> &str {
        self.hello()["mode"].as_str().unwrap_or("launcher")
    }

    pub fn is_preview(&self) -> bool {
        self.mode() == "preview"
    }

    pub fn kids_mode(&self) -> bool {
        self.hello()["kids_mode"].as_bool().unwrap_or(false)
    }

    pub fn can(&self, permission: &str) -> bool {
        self.hello()["capabilities"]
            .as_array()
            .is_some_and(|all| all.iter().any(|p| p == permission))
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, HostError> {
        match self {
            Self::Live(h) => h.call(method, params),
            Self::Demo(d) => d.call(method, params),
        }
    }

    pub fn events(&mut self) -> Vec<(String, Value)> {
        match self {
            Self::Live(h) => h.events(),
            Self::Demo(_) => Vec::new(),
        }
    }
}

pub struct Host {
    pub hello: Value,
    writer: UnixStream,
    next: u64,
    incoming: Receiver<Message>,
    pending: Vec<(String, Value)>,
}

impl Host {
    pub fn from_env() -> Option<io::Result<Self>> {
        let path = std::env::var_os(ENV).filter(|p| !p.is_empty())?;
        Some(Self::connect(Path::new(&path)))
    }

    pub fn connect(path: &Path) -> io::Result<Self> {
        let stream = UnixStream::connect(path)?;
        let mut lines = BufReader::new(stream.try_clone()?).lines();
        let first = lines
            .next()
            .ok_or_else(|| io::Error::other("the host proxy closed before hello"))??;
        let hello: Value = serde_json::from_str(&first).map_err(io::Error::other)?;
        if hello["type"] != "hello" {
            return Err(io::Error::other(format!(
                "the host proxy sent unexpected greeting: {first}"
            )));
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || read_loop(lines, tx));
        Ok(Self {
            hello,
            writer: stream,
            next: 1,
            incoming: rx,
            pending: Vec::new(),
        })
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, HostError> {
        let id = self.next;
        self.next += 1;
        let line = json!({ "id": id, "method": method, "params": params });
        writeln!(self.writer, "{line}").map_err(|_| HostError::gone())?;
        let deadline = Instant::now() + ANSWER_TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.incoming.recv_timeout(left) {
                Ok(Message::Answer {
                    id: answered,
                    result,
                }) if answered == id => return result,
                Ok(Message::Answer { .. }) => {}
                Ok(Message::Event { event, data }) => self.pending.push((event, data)),
                Ok(Message::Closed) | Err(RecvTimeoutError::Disconnected) => {
                    return Err(HostError::gone());
                }
                Err(RecvTimeoutError::Timeout) => {
                    return Err(HostError {
                        code: "io_error".into(),
                        message: format!("{method} timed out"),
                    });
                }
            }
        }
    }

    pub fn events(&mut self) -> Vec<(String, Value)> {
        let mut out = std::mem::take(&mut self.pending);
        while let Ok(msg) = self.incoming.try_recv() {
            match msg {
                Message::Event { event, data } => out.push((event, data)),
                Message::Closed => out.push(("closed".into(), Value::Null)),
                Message::Answer { .. } => {}
            }
        }
        out
    }
}

fn read_loop(lines: Lines<BufReader<UnixStream>>, tx: Sender<Message>) {
    for line in lines {
        let Ok(text) = line else { break };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let msg = if value["type"] == "event" {
            let Some(event) = value["event"].as_str() else {
                continue;
            };
            Message::Event {
                event: event.to_string(),
                data: value["data"].clone(),
            }
        } else if let Some(id) = value["id"].as_u64() {
            let result = if value["ok"].as_bool().unwrap_or(false) {
                Ok(value["result"].clone())
            } else {
                Err(HostError {
                    code: value["error"]["code"]
                        .as_str()
                        .unwrap_or("internal")
                        .to_string(),
                    message: value["error"]["message"]
                        .as_str()
                        .unwrap_or("request failed")
                        .to_string(),
                })
            };
            Message::Answer { id, result }
        } else {
            continue;
        };
        if tx.send(msg).is_err() {
            return;
        }
    }
    let _ = tx.send(Message::Closed);
}

pub fn must_exit(answer: &Value) -> bool {
    matches!(
        answer["handoff"].as_str(),
        Some("exit_to_run" | "exit_to_resume" | "exit_to_system")
    )
}

/// Built-in realistic demo host for `--demo` and `--capture` on desktop.
pub struct DemoHost {
    pub hello: Value,
    apps: Vec<Value>,
    volume: u8,
    muted: bool,
    brightness: u8,
    playing: bool,
}

impl DemoHost {
    pub fn new(lang_override: Option<&str>) -> Self {
        let lang = lang_override
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| std::env::var("GIZLET_LANG").ok().filter(|s| !s.is_empty()))
            .unwrap_or_else(|| "en".into());
        let swap_ab = std::env::var("GIZLET_SWAP_AB").as_deref() == Ok("1");
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(1_797_400_000, |d| d.as_secs());
        let app = |id: &str,
                   name: &str,
                   zh: &str,
                   category: &str,
                   platform: &str,
                   color: &str,
                   played_ago: Option<u64>,
                   has_update: bool,
                   running: bool| {
            json!({
                "id": id,
                "kind": "app",
                "name": name,
                "localized_name": zh,
                "category": category,
                "platform": platform,
                "tags": [],
                "color": color,
                "icon_path": Value::Null,
                "version": "1.2.0",
                "installed_at": now.saturating_sub(259_200),
                "last_played_at": played_ago.map(|d| now.saturating_sub(d)),
                "has_update": has_update,
                "background": if running { json!(["audio"]) } else { json!([]) },
                "running": running,
                "is_self": false,
            })
        };
        let apps = vec![
            app(
                "io.gizlet.overeaten",
                "Overeaten",
                "吃吃吃",
                "game",
                "native",
                "#c8553d",
                Some(900),
                false,
                false,
            ),
            app(
                "io.gizlet.rustcraft",
                "Rustcraft",
                "方块世界",
                "game",
                "native",
                "#4e8c45",
                Some(3_400),
                true,
                false,
            ),
            app(
                "io.gizlet.hop-relay",
                "Hop Relay",
                "弹跳信使",
                "game",
                "native",
                "#2b6ca3",
                Some(14_400),
                false,
                false,
            ),
            app(
                "io.gizlet.lights-on",
                "Keep the Lights On",
                "别停电",
                "game",
                "native",
                "#d99226",
                Some(86_400),
                false,
                false,
            ),
            app(
                "io.gizlet.supertux",
                "SuperTux",
                "超级企鹅",
                "game",
                "native",
                "#3b82c4",
                None,
                false,
                false,
            ),
            app(
                "io.gizlet.port.celeste",
                "Celeste Classic",
                "蔚蓝经典版",
                "game",
                "port",
                "#6a4cc4",
                Some(5_400),
                false,
                false,
            ),
            app(
                "io.gizlet.port.stardew",
                "Pocket Valley",
                "口袋山谷",
                "game",
                "port",
                "#4f9a65",
                Some(42_000),
                false,
                false,
            ),
            app(
                "io.gizlet.gba.minish",
                "Emerald Quest",
                "碧玉物语",
                "game",
                "gba",
                "#4c5ec4",
                Some(2_100),
                false,
                false,
            ),
            app(
                "io.gizlet.gba.advance",
                "Tactics Pocket",
                "掌中战棋",
                "game",
                "gba",
                "#7c52b8",
                Some(172_800),
                false,
                false,
            ),
            app(
                "io.gizlet.gba.metroid",
                "Station Zero",
                "零号空间站",
                "game",
                "gba",
                "#c44d3b",
                None,
                false,
                false,
            ),
            app(
                "io.gizlet.snes.chrono",
                "Starlight Trigger",
                "星光扳机",
                "game",
                "snes",
                "#6854b0",
                Some(7_200),
                false,
                false,
            ),
            app(
                "io.gizlet.snes.world",
                "Island Hopper",
                "海岛跳跃",
                "game",
                "snes",
                "#3c7dc4",
                None,
                false,
                false,
            ),
            app(
                "io.gizlet.nes.boulder",
                "Micro Knight",
                "微型骑士",
                "game",
                "nes",
                "#c84646",
                Some(250_000),
                false,
                false,
            ),
            app(
                "io.gizlet.gb.island",
                "Monochrome Isle",
                "黑白孤岛",
                "game",
                "gb",
                "#5c7a38",
                None,
                false,
                false,
            ),
            app(
                "io.gizlet.psp.outpost",
                "Ridge Outrun",
                "山脊疾驰",
                "game",
                "psp",
                "#2f74a8",
                Some(18_000),
                false,
                false,
            ),
            app(
                "io.gizlet.dc.skies",
                "Azure Skies",
                "蔚蓝长空",
                "game",
                "dc",
                "#d66b28",
                None,
                false,
                false,
            ),
            app(
                "io.gizlet.live",
                "Gizlet Live",
                "Live 电台",
                "app",
                "native",
                "#2f7a68",
                Some(1_800),
                false,
                true,
            ),
            app(
                "io.gizlet.audiofilus",
                "Audiofilus",
                "发烧播放器",
                "app",
                "native",
                "#8b52a8",
                Some(48_000),
                false,
                false,
            ),
            app(
                "io.gizlet.hw-info",
                "HW Info",
                "硬件检测",
                "app",
                "native",
                "#284c66",
                None,
                false,
                false,
            ),
            app(
                "io.gizlet.models-viewer",
                "Models Viewer",
                "模型展馆",
                "app",
                "native",
                "#3a7d8c",
                None,
                true,
                false,
            ),
        ];
        let hello = json!({
            "type": "hello",
            "version": 1,
            "mode": "launcher",
            "kids_mode": false,
            "capabilities": ["apps.read", "apps.launch", "status.read", "system.open", "device.control"],
            "profile": {
                "id": "default",
                "name": "Player",
                "language": lang,
                "theme": "light",
                "swap_ab": swap_ab,
                "clock_24h": true,
                "battery_percent": true,
                "ui_sounds": true
            }
        });
        Self {
            hello,
            apps,
            volume: 65,
            muted: false,
            brightness: 75,
            playing: false,
        }
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, HostError> {
        match method {
            "apps.list" => Ok(json!({ "apps": self.apps })),
            "status.get" => Ok(json!({
                "battery": { "percent": 86, "charging": false },
                "network": { "online": true, "kind": "wifi", "signal": 82, "usb_sharing": false },
                "bluetooth": { "connected": 0 },
                "audio": { "volume": self.volume, "muted": self.muted, "output": "speaker" },
                "brightness": self.brightness,
                "now_playing": if self.playing {
                    json!({ "id": "io.gizlet.live", "title": "Night Drive FM", "artist": "Gizlet Live", "state": "playing", "volume": 80 })
                } else {
                    Value::Null
                }
            })),
            "downloads.list" => Ok(json!({ "jobs": [] })),
            "device.set_volume" => {
                if let Some(p) = params["percent"].as_u64() {
                    self.volume = p.min(100) as u8;
                }
                Ok(json!({ "volume": self.volume }))
            }
            "device.set_muted" => {
                if let Some(m) = params["muted"].as_bool() {
                    self.muted = m;
                }
                Ok(json!({ "muted": self.muted }))
            }
            "device.set_brightness" => {
                if let Some(p) = params["percent"].as_u64() {
                    self.brightness = p.clamp(5, 100) as u8;
                }
                Ok(json!({ "brightness": self.brightness }))
            }
            "media.command" => {
                if params["command"] == "stop" {
                    self.playing = false;
                }
                Ok(json!({ "ok": true }))
            }
            "apps.launch" | "apps.resume" | "system.open" | "power.sleep" => {
                // In desktop demo mode stay open and show a confirmation toast.
                Ok(json!({ "demo": true }))
            }
            _ => Err(HostError {
                code: "invalid_params".into(),
                message: format!("unknown demo method {method}"),
            }),
        }
    }
}

impl Default for DemoHost {
    fn default() -> Self {
        Self::new(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    #[test]
    fn host_protocol_round_trip_and_events() {
        let dir = std::env::temp_dir().join(format!("shelf-host-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("host.sock");
        let _ = std::fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock).unwrap();

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            writeln!(
                stream,
                r#"{{"type":"hello","version":1,"mode":"launcher","kids_mode":false,"capabilities":["apps.read","apps.launch","status.read","system.open","device.control"],"profile":{{"id":"p1","name":"Idy","language":"zh-CN","theme":"dark","swap_ab":true,"clock_24h":true,"battery_percent":true,"ui_sounds":true}},"return_context":{{"reason":"app_exit","app_id":"io.gizlet.overeaten","duration_secs":120,"exit_code":0,"backgrounded":false}}}}"#
            )
            .unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let req1: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
            assert_eq!(req1["method"], "apps.list");
            writeln!(
                stream,
                r#"{{"type":"event","event":"status.changed","data":{{"battery":{{"percent":77,"charging":true}},"audio":{{"volume":50,"muted":false,"output":"headphones"}},"brightness":80}}}}"#
            )
            .unwrap();
            writeln!(
                stream,
                r##"{{"id":{},"ok":true,"result":{{"apps":[{{"id":"io.gizlet.overeaten","kind":"app","name":"Overeaten","localized_name":"吃吃吃","category":"game","platform":"native","color":"#c8553d","version":"1.0.0","installed_at":10,"last_played_at":20,"has_update":false,"background":[],"running":false,"is_self":false}}]}}}}"##,
                req1["id"]
            )
            .unwrap();
            let req2: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
            assert_eq!(req2["method"], "apps.launch");
            writeln!(
                stream,
                r#"{{"id":{},"ok":true,"result":{{"handoff":"exit_to_run"}}}}"#,
                req2["id"]
            )
            .unwrap();
        });

        let mut client = HostClient::Live(Host::connect(&sock).unwrap());
        assert_eq!(client.mode(), "launcher");
        assert!(client.can("apps.launch"));
        assert!(!client.can("fs.external"));
        let profile = client.profile();
        assert_eq!(profile.language, "zh-CN");
        assert!(profile.swap_ab);
        let rc = client.return_context().unwrap();
        assert_eq!(rc.app_id, "io.gizlet.overeaten");

        let apps_resp = client.call("apps.list", json!({})).unwrap();
        let apps: Vec<AppItem> = apps_resp["apps"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(AppItem::from_json)
            .collect();
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].display_name(true), "吃吃吃");

        let mut status = DeviceStatus::default();
        for (ev, data) in client.events() {
            if ev == "status.changed" {
                status.apply_status_json(&data);
            }
        }
        assert_eq!(status.battery_percent, Some(77));
        assert!(status.battery_charging);
        assert_eq!(status.volume, 50);

        let launch_resp = client
            .call("apps.launch", json!({ "id": "io.gizlet.overeaten" }))
            .unwrap();
        assert!(must_exit(&launch_resp));

        server.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}
