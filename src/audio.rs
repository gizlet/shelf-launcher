//! Audio subsystem:
//! 1. Listens on `/run/gizlet/app.sock` (`GIZLET_APP_SOCKET`) for `other-audio on/off`
//!    so launcher BGM yields automatically when a background music app plays.
//! 2. Plays ZyperOS's synthesized Wood / Glass / Bubble UI cues (with -6 dB attenuation
//!    on held-direction repeats) and streams CC0 8-bit menu music.
//!
//! SPDX-License-Identifier: GPL-3.0-only

use crate::design::SoundVoice;
use raylib_sys as rl;
use serde::Deserialize;
use std::ffi::CString;
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Tracks whether Gizlet OS reports another app/service playing audio in the background.
#[derive(Clone, Default)]
pub struct OtherAudio(Arc<AtomicBool>);

impl OtherAudio {
    pub fn start() -> Self {
        let other = Self::default();
        let flag = other.0.clone();
        let path = std::env::var_os("GIZLET_APP_SOCKET")
            .filter(|p| !p.is_empty())
            .map_or_else(|| PathBuf::from("/run/gizlet/app.sock"), PathBuf::from);
        std::thread::spawn(move || {
            let Ok(stream) = UnixStream::connect(path) else {
                return;
            };
            for line in BufReader::new(stream).lines() {
                match line.as_deref() {
                    Ok("other-audio on") => flag.store(true, Ordering::Relaxed),
                    Ok("other-audio off") => flag.store(false, Ordering::Relaxed),
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        });
        other
    }

    pub fn playing(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    Move,
    Edge,
    Accept,
    Back,
    Deny,
    Reward,
}

impl Cue {
    fn file_name(self) -> &'static str {
        match self {
            Self::Move => "move.wav",
            Self::Edge => "edge.wav",
            Self::Accept => "accept.wav",
            Self::Back => "back.wav",
            Self::Deny => "deny.wav",
            Self::Reward => "reward.wav",
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct TrackMeta {
    pub file: String,
    pub title: String,
    pub artist: String,
}

struct LoadedVoice {
    voice: SoundVoice,
    cues: [Option<rl::Sound>; 6],
}

pub struct AudioEngine {
    assets_root: PathBuf,
    ready: bool,
    loaded_voice: Option<LoadedVoice>,
    pub tracks: Vec<TrackMeta>,
    current_track: Option<usize>,
    music: Option<rl::Music>,
    bgm_enabled: bool,
    bgm_volume: u8,
    paused_for_other: bool,
    pub other_audio: OtherAudio,
}

impl AudioEngine {
    pub fn new(assets_root: PathBuf, enable_device: bool, other_audio: OtherAudio) -> Self {
        let tracks = load_tracks(&assets_root);
        let ready = if enable_device {
            unsafe {
                rl::InitAudioDevice();
                rl::IsAudioDeviceReady()
            }
        } else {
            false
        };
        Self {
            assets_root,
            ready,
            loaded_voice: None,
            tracks,
            current_track: None,
            music: None,
            bgm_enabled: false,
            bgm_volume: 45,
            paused_for_other: false,
            other_audio,
        }
    }

    pub fn set_voice(&mut self, voice: SoundVoice) {
        if !self.ready {
            return;
        }
        if self.loaded_voice.as_ref().is_some_and(|v| v.voice == voice) {
            return;
        }
        self.unload_voice();
        let Some(dir_name) = voice.dir_name() else {
            return;
        };
        let base = self.assets_root.join("sounds").join(dir_name);
        let all = [
            Cue::Move,
            Cue::Edge,
            Cue::Accept,
            Cue::Back,
            Cue::Deny,
            Cue::Reward,
        ];
        let mut cues = [None; 6];
        for (i, cue) in all.iter().enumerate() {
            let path = base.join(cue.file_name());
            if let Ok(cpath) = CString::new(path.to_string_lossy().as_bytes()) {
                let snd = unsafe { rl::LoadSound(cpath.as_ptr()) };
                if snd.frameCount > 0 {
                    cues[i] = Some(snd);
                }
            }
        }
        self.loaded_voice = Some(LoadedVoice { voice, cues });
    }

    pub fn play(&self, cue: Cue, held_repeat: bool) {
        if !self.ready {
            return;
        }
        let Some(loaded) = &self.loaded_voice else {
            return;
        };
        let idx = cue as usize;
        if let Some(snd) = loaded.cues[idx] {
            unsafe {
                rl::SetSoundVolume(snd, if held_repeat { 0.45 } else { 0.90 });
                rl::PlaySound(snd);
            }
        }
    }

    pub fn configure_bgm(&mut self, enabled: bool, volume: u8, track_idx: usize) -> Option<String> {
        self.bgm_enabled = enabled;
        self.bgm_volume = volume.min(100);
        if !self.ready || self.tracks.is_empty() {
            return None;
        }
        if !enabled {
            self.stop_music();
            return None;
        }
        let idx = track_idx % self.tracks.len();
        let changed = self.current_track != Some(idx) || self.music.is_none();
        if changed {
            self.load_track(idx);
        }
        self.apply_music_state();
        if changed {
            let t = &self.tracks[idx];
            Some(format!("BGM · {} — {}", t.title, t.artist))
        } else {
            None
        }
    }

    pub fn track_label(&self, idx: usize) -> String {
        if self.tracks.is_empty() {
            return "—".into();
        }
        let t = &self.tracks[idx % self.tracks.len()];
        format!("{} · {}", t.title, t.artist)
    }

    pub fn update(&mut self, external_playing: bool) -> Option<String> {
        if !self.ready {
            return None;
        }
        let yield_audio = external_playing || self.other_audio.playing();
        if yield_audio != self.paused_for_other {
            self.paused_for_other = yield_audio;
            self.apply_music_state();
        }
        let music = self.music?;
        if !self.bgm_enabled || self.paused_for_other {
            return None;
        }
        unsafe {
            rl::UpdateMusicStream(music);
            let len = rl::GetMusicTimeLength(music);
            let played = rl::GetMusicTimePlayed(music);
            if len > 1.0 && played >= len - 0.15 && self.tracks.len() > 1 {
                let next = (self.current_track.unwrap_or(0) + 1) % self.tracks.len();
                self.load_track(next);
                self.apply_music_state();
                let t = &self.tracks[next];
                return Some(format!("BGM · {} — {}", t.title, t.artist));
            }
        }
        None
    }

    fn load_track(&mut self, idx: usize) {
        self.stop_music();
        let path = self.assets_root.join("bgm").join(&self.tracks[idx].file);
        if let Ok(cpath) = CString::new(path.to_string_lossy().as_bytes()) {
            let mut music = unsafe { rl::LoadMusicStream(cpath.as_ptr()) };
            if music.frameCount > 0 {
                music.looping = self.tracks.len() <= 1;
                unsafe {
                    rl::SetMusicVolume(music, (self.bgm_volume as f32 / 100.0) * 0.55);
                    rl::PlayMusicStream(music);
                }
                self.music = Some(music);
                self.current_track = Some(idx);
            }
        }
    }

    fn apply_music_state(&self) {
        let Some(music) = self.music else {
            return;
        };
        unsafe {
            rl::SetMusicVolume(music, (self.bgm_volume as f32 / 100.0) * 0.55);
            if !self.bgm_enabled || self.paused_for_other {
                rl::PauseMusicStream(music);
            } else {
                rl::ResumeMusicStream(music);
            }
        }
    }

    fn stop_music(&mut self) {
        if let Some(music) = self.music.take() {
            unsafe {
                rl::StopMusicStream(music);
                rl::UnloadMusicStream(music);
            }
        }
        self.current_track = None;
    }

    fn unload_voice(&mut self) {
        if let Some(loaded) = self.loaded_voice.take() {
            for snd in loaded.cues.into_iter().flatten() {
                unsafe { rl::UnloadSound(snd) };
            }
        }
    }

    pub fn shutdown(&mut self) {
        self.stop_music();
        self.unload_voice();
        if self.ready {
            unsafe { rl::CloseAudioDevice() };
            self.ready = false;
        }
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn load_tracks(assets_root: &Path) -> Vec<TrackMeta> {
    let path = assets_root.join("bgm/tracks.json");
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}
