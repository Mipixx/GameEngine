//! Synthesized sounds, generated as in-memory WAV buffers (same tones as Python version).

use macroquad::audio::{load_sound_from_bytes, play_sound_once, Sound};
use std::collections::HashMap;

const SAMPLE_RATE: u32 = 44100;

pub struct SoundBank {
    cache: HashMap<String, Sound>,
    pub enabled: bool,
}

impl SoundBank {
    pub fn new() -> Self {
        Self {
            cache: HashMap::new(),
            enabled: true,
        }
    }

    pub async fn play(&mut self, name: &str) {
        if !self.enabled {
            return;
        }
        if !self.cache.contains_key(name) {
            match generate_wav(name) {
                Some(bytes) => match load_sound_from_bytes(&bytes).await {
                    Ok(sound) => {
                        self.cache.insert(name.to_string(), sound);
                    }
                    Err(e) => {
                        eprintln!("[audio] failed to load '{name}': {e}");
                        return;
                    }
                },
                None => return,
            }
        }
        if let Some(sound) = self.cache.get(name) {
            play_sound_once(sound);
        }
    }

    /// Play a preloaded sound without awaiting (used from sync update hooks).
    pub fn blocking_play(&self, name: &str) {
        if !self.enabled {
            return;
        }
        if let Some(sound) = self.cache.get(name) {
            play_sound_once(sound);
        }
    }
}

fn generate_wav(name: &str) -> Option<Vec<u8>> {
    let freqs: &[f32] = match name {
        "beep" => &[660.0],
        "coin" => &[880.0, 1320.0],
        "hit" => &[160.0, 110.0],
        "jump" => &[440.0, 660.0],
        "chat" => &[990.0],
        _ => &[440.0],
    };
    let amp = if name == "hit" { 0.4 } else { 0.25 };
    let samples_per_tone = (SAMPLE_RATE as f32 * 0.07) as usize;
    let total = samples_per_tone * freqs.len();
    let data_len = total * 2;

    let mut wav = Vec::with_capacity(44 + data_len);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // byte rate
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(data_len as u32).to_le_bytes());

    for &freq in freqs {
        for i in 0..samples_per_tone {
            let t = i as f32 / SAMPLE_RATE as f32;
            let v = (32767.0 * amp * (2.0 * std::f32::consts::PI * freq * t).sin()) as i16;
            wav.extend_from_slice(&v.to_le_bytes());
        }
    }
    Some(wav)
}
