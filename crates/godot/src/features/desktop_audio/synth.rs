use std::f32::consts::TAU;

use ::client::prediction::MiningFeedback;
use ::client::presentation::WorldUiView;
use ::client::presentation::frame::{FamilyRecords, PresentationFrame};
use domain::BlockPos;

use crate::features::camera::extract_camera_pose;
use crate::features::frame_admitted;

pub(crate) const SAMPLE_RATE: i32 = 22_050;
pub(crate) const POOL_2D_SIZE: usize = 8;
pub(crate) const POOL_3D_SIZE: usize = 8;
pub(crate) const MAX_SPATIAL_DISTANCE: f32 = 32.0;

const CUE_UI_CLICK: u16 = 0;
const CUE_MINING_BREAK: u16 = 1;
const CUE_EAT_BITE: u16 = 2;
const CUE_DAMAGE_THUD: u16 = 3;
const CUE_WATER_SPLASH: u16 = 4;
const CUE_COMBAT_HIT: u16 = 5;
const CUE_SNOW_STEP: u16 = 6;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum SoundEffect {
    UiClick = 0,
    MiningBreak = 1,
    EatBite = 2,
    DamageThud = 3,
    WaterSplash = 4,
    CombatHit = 5,
    SnowStep = 6,
    BubblePop = 7,
}

impl SoundEffect {
    pub(crate) const ALL: [Self; 8] = [
        Self::UiClick,
        Self::MiningBreak,
        Self::EatBite,
        Self::DamageThud,
        Self::WaterSplash,
        Self::CombatHit,
        Self::SnowStep,
        Self::BubblePop,
    ];

    pub(crate) fn from_cue_id(cue_id: u16) -> Option<Self> {
        match cue_id {
            CUE_UI_CLICK => Some(Self::UiClick),
            CUE_MINING_BREAK => Some(Self::MiningBreak),
            CUE_EAT_BITE => Some(Self::EatBite),
            CUE_DAMAGE_THUD => Some(Self::DamageThud),
            CUE_WATER_SPLASH => Some(Self::WaterSplash),
            CUE_COMBAT_HIT => Some(Self::CombatHit),
            CUE_SNOW_STEP => Some(Self::SnowStep),
            _ => None,
        }
    }

    pub(crate) fn index(self) -> usize {
        self as usize
    }
}

/// Deterministic 22050 Hz mono 16-bit PCM synthesizer for all registered cues and bubble pop.
pub(crate) fn synthesize_pcm(effect: SoundEffect) -> Vec<i16> {
    let sr = SAMPLE_RATE as f32;
    let duration_sec = match effect {
        SoundEffect::UiClick => 0.045,
        SoundEffect::MiningBreak => 0.145,
        SoundEffect::EatBite => 0.135,
        SoundEffect::DamageThud => 0.165,
        SoundEffect::WaterSplash => 0.220,
        SoundEffect::CombatHit => 0.110,
        SoundEffect::SnowStep => 0.095,
        SoundEffect::BubblePop => 0.055,
    };
    let count = (duration_sec * sr).round() as usize;
    let mut samples = Vec::with_capacity(count);
    let mut rng =
        0xA0D1_0000_0000_0001u64 ^ (effect.index() as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut phase = 0.0f32;
    let mut low_pass = 0.0f32;
    let mut prev_noise = 0.0f32;

    for i in 0..count {
        let t = i as f32 / sr;
        let u = i as f32 / (count.saturating_sub(1).max(1) as f32);
        let noise = next_signed(&mut rng);
        let sample = match effect {
            SoundEffect::UiClick => {
                let freq = 920.0 - 240.0 * u;
                phase += TAU * freq / sr;
                let attack = (t / 0.002).min(1.0);
                let env = attack * (-t * 68.0).exp();
                let click = if i < 24 { noise * 0.28 } else { 0.0 };
                (phase.sin() * 0.65 + (phase * 2.0).sin() * 0.22 + click) * env * 0.65
            }
            SoundEffect::MiningBreak => {
                let freq = 155.0 - 85.0 * u;
                phase += TAU * freq / sr;
                low_pass = low_pass * 0.72 + noise * 0.28;
                let grain = ((t * 58.0 * TAU).sin() * 0.5 + 0.5).powi(2);
                let env = (t / 0.004).min(1.0) * (-t * 18.0).exp();
                (phase.sin() * 0.45 + low_pass * (0.55 + 0.75 * grain)) * env * 0.85
            }
            SoundEffect::EatBite => {
                let freq = 280.0 - 70.0 * u;
                phase += TAU * freq / sr;
                low_pass = low_pass * 0.60 + noise * 0.40;
                let bite_a = gaussian(u, 0.24, 0.13);
                let bite_b = gaussian(u, 0.72, 0.14);
                let env = (bite_a + 0.85 * bite_b).min(1.0);
                (low_pass * 0.75 + phase.sin() * 0.28) * env * 0.78
            }
            SoundEffect::DamageThud => {
                let freq = 195.0 - 140.0 * u.sqrt();
                phase += TAU * freq / sr;
                low_pass = low_pass * 0.80 + noise * 0.20;
                let attack = (t / 0.003).min(1.0);
                let env = attack * (-t * 16.0).exp();
                let slap = if t < 0.018 { noise * 0.45 } else { 0.0 };
                (phase.sin() * 0.78 + low_pass * 0.35 + slap) * env * 0.90
            }
            SoundEffect::WaterSplash => {
                let bubble_freq = 540.0 + 780.0 * (u * 2.5).sin().abs();
                phase += TAU * bubble_freq / sr;
                low_pass = low_pass * 0.65 + noise * 0.35;
                let high_pass = noise - prev_noise * 0.75;
                prev_noise = noise;
                let attack = (t / 0.012).min(1.0);
                let env = attack * (-t * 11.5).exp();
                (high_pass * 0.50 + low_pass * 0.42 + phase.sin() * 0.20) * env * 0.78
            }
            SoundEffect::CombatHit => {
                let freq = 340.0 - 220.0 * u;
                phase += TAU * freq / sr;
                let high_pass = noise - prev_noise * 0.60;
                prev_noise = noise;
                let attack = (t / 0.0015).min(1.0);
                let env = attack * (-t * 28.0).exp();
                let crack = (-t * 90.0).exp() * high_pass * 0.65;
                (phase.sin() * 0.62 + crack) * env * 0.88
            }
            SoundEffect::SnowStep => {
                let high_pass = noise - prev_noise * 0.82;
                prev_noise = noise;
                low_pass = low_pass * 0.48 + high_pass * 0.52;
                let bell = (u * std::f32::consts::PI).sin().powi(2);
                let crunch = 0.65 + 0.35 * (t * 42.0 * TAU).sin().abs();
                low_pass * bell * crunch * 0.52
            }
            SoundEffect::BubblePop => {
                let freq = 380.0 + 770.0 * u * u;
                phase += TAU * freq / sr;
                let bell = (u * std::f32::consts::PI).sin();
                let env = bell * (-t * 22.0).exp();
                phase.sin() * env * 0.72
            }
        };
        let clamped = if sample.is_finite() {
            sample.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        samples.push((clamped * 32_767.0).round() as i16);
    }

    samples
}

/// Encodes signed 16-bit mono PCM samples into little-endian bytes for `AudioStreamWav`.
pub(crate) fn pcm_to_le_bytes(samples: &[i16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for &sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

/// Computes Horizon-style linear distance attenuation for spatial sounds.
pub(crate) fn linear_attenuation_gain(
    listener: [f32; 3],
    source: [f32; 3],
    base_gain: f32,
    max_distance: f32,
) -> f32 {
    if !base_gain.is_finite()
        || base_gain <= 0.0
        || !max_distance.is_finite()
        || max_distance <= 0.0
    {
        return 0.0;
    }
    let dx = source[0] - listener[0];
    let dy = source[1] - listener[1];
    let dz = source[2] - listener[2];
    let dist_sq = dx * dx + dy * dy + dz * dz;
    if !dist_sq.is_finite() {
        return 0.0;
    }
    let dist = dist_sq.sqrt();
    let falloff = (1.0 - dist / max_distance).clamp(0.0, 1.0);
    (base_gain * falloff).clamp(0.0, 2.0)
}

/// Converts a linear gain factor into Godot decibels.
pub(crate) fn linear_to_db(gain: f32) -> f32 {
    if !gain.is_finite() || gain <= 1e-4 {
        return -80.0;
    }
    (20.0 * gain.clamp(1e-4, 2.0).log10()).clamp(-80.0, 6.0)
}

/// Fixed-size voice pool allocator: prefers idle voices, steals oldest active voice when full.
#[derive(Clone, Debug)]
pub(crate) struct VoiceAllocator<const N: usize> {
    stamps: [u64; N],
    clock: u64,
}

impl<const N: usize> Default for VoiceAllocator<N> {
    fn default() -> Self {
        Self {
            stamps: [0; N],
            clock: 0,
        }
    }
}

impl<const N: usize> VoiceAllocator<N> {
    pub(crate) fn allocate(&mut self, is_playing: [bool; N]) -> usize {
        self.clock = self.clock.wrapping_add(1);
        for (idx, playing) in is_playing.iter().enumerate() {
            if !*playing {
                self.stamps[idx] = self.clock;
                return idx;
            }
        }
        let mut oldest_idx = 0;
        let mut oldest_stamp = u64::MAX;
        for (idx, &stamp) in self.stamps.iter().enumerate() {
            if stamp < oldest_stamp {
                oldest_stamp = stamp;
                oldest_idx = idx;
            }
        }
        self.stamps[oldest_idx] = self.clock;
        oldest_idx
    }

    pub(crate) fn reset(&mut self) {
        self.stamps = [0; N];
        self.clock = 0;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PlaybackCommand {
    pub(crate) effect: SoundEffect,
    pub(crate) position: Option<[f32; 3]>,
    pub(crate) gain: f32,
    pub(crate) pitch: f32,
}

/// Extracts server cues and synthesizes local mining-break and damage cues from frames.
#[derive(Default)]
pub(crate) struct AudioFrameTracker {
    last_frame_index: Option<u64>,
    last_broken_target: Option<BlockPos>,
    last_health: Option<u8>,
    listener_position: Option<[f32; 3]>,
}

impl AudioFrameTracker {
    pub(crate) fn reset(&mut self) {
        self.last_frame_index = None;
        self.last_broken_target = None;
        self.last_health = None;
        self.listener_position = None;
    }

    pub(crate) fn listener_position(&self) -> Option<[f32; 3]> {
        self.listener_position
    }

    pub(crate) fn ingest_frame(&mut self, frame: &PresentationFrame) -> Vec<PlaybackCommand> {
        if !frame_admitted(frame) {
            self.reset();
            return Vec::new();
        }
        if self.last_frame_index == Some(frame.frame_index()) {
            return Vec::new();
        }
        self.last_frame_index = Some(frame.frame_index());

        let mut commands = Vec::new();
        let mut saw_mining_cue = false;
        let mut saw_damage_cue = false;
        let mut broken_target = None;
        let mut latest_health = None;

        for family in frame.families() {
            match family.records() {
                FamilyRecords::AudioCues(cues) => {
                    for cue in cues {
                        let raw_id = cue.cue_id().get();
                        if raw_id == CUE_MINING_BREAK {
                            saw_mining_cue = true;
                        } else if raw_id == CUE_DAMAGE_THUD {
                            saw_damage_cue = true;
                        }
                        if let Some(effect) = SoundEffect::from_cue_id(raw_id) {
                            commands.push(PlaybackCommand {
                                effect,
                                position: cue
                                    .position()
                                    .map(|[x, y, z]| [x as f32, y as f32, z as f32]),
                                gain: cue.gain().get(),
                                pitch: cue.pitch().get(),
                            });
                        }
                    }
                }
                FamilyRecords::PlayerView(items) => {
                    if let Some(view) = items.last() {
                        if let Some(pose) = extract_camera_pose(view) {
                            self.listener_position = Some(pose.position);
                        }
                        if let MiningFeedback::Broken { target } = view.mining_feedback() {
                            broken_target = Some(target);
                        }
                    }
                }
                FamilyRecords::WorldUi(records) => {
                    for record in records {
                        if let WorldUiView::Survival(state) = record.view() {
                            latest_health = Some(state.health());
                        }
                    }
                }
                _ => {}
            }
        }

        if let Some(target) = broken_target {
            if self.last_broken_target != Some(target) {
                self.last_broken_target = Some(target);
                if !saw_mining_cue {
                    commands.push(PlaybackCommand {
                        effect: SoundEffect::MiningBreak,
                        position: Some([
                            target.x() as f32 + 0.5,
                            target.y() as f32 + 0.5,
                            target.z() as f32 + 0.5,
                        ]),
                        gain: 0.9,
                        pitch: 1.0,
                    });
                }
            }
        } else {
            self.last_broken_target = None;
        }

        if let Some(health) = latest_health {
            if let Some(prev) = self.last_health
                && health < prev
                && !saw_damage_cue
            {
                commands.push(PlaybackCommand {
                    effect: SoundEffect::DamageThud,
                    position: None,
                    gain: 0.95,
                    pitch: 1.0,
                });
            }
            self.last_health = Some(health);
        }

        commands
    }
}

fn gaussian(x: f32, center: f32, width: f32) -> f32 {
    let d = (x - center) / width;
    (-0.5 * d * d).exp()
}

fn next_signed(state: &mut u64) -> f32 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    let unit = ((*state >> 40) as u32) as f32 / ((1u32 << 24) as f32);
    unit * 2.0 - 1.0
}
