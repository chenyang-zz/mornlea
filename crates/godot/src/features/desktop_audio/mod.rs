pub(crate) mod synth;

use ::client::presentation::frame::PresentationFrame;
use godot::classes::audio_stream_player_3d::AttenuationModel;
use godot::classes::audio_stream_wav::Format;
use godot::classes::{AudioStreamPlayer, AudioStreamPlayer3D, AudioStreamWav, INode, Node};
use godot::prelude::*;

use crate::bridge::MornleaClientBridge;

use synth::{
    AudioFrameTracker, MAX_SPATIAL_DISTANCE, POOL_2D_SIZE, POOL_3D_SIZE, PlaybackCommand,
    SAMPLE_RATE, SoundEffect, VoiceAllocator, linear_attenuation_gain, linear_to_db,
    pcm_to_le_bytes, synthesize_pcm,
};

#[derive(GodotClass)]
#[class(base=Node)]
pub(crate) struct MornleaDesktopAudio {
    bridge: Option<Gd<MornleaClientBridge>>,
    streams: Vec<Gd<AudioStreamWav>>,
    pool_2d: Vec<Gd<AudioStreamPlayer>>,
    pool_3d: Vec<Gd<AudioStreamPlayer3D>>,
    alloc_2d: VoiceAllocator<POOL_2D_SIZE>,
    alloc_3d: VoiceAllocator<POOL_3D_SIZE>,
    tracker: AudioFrameTracker,
    epoch: i64,
    active: bool,
    #[base]
    base: Base<Node>,
}

#[godot_api]
impl INode for MornleaDesktopAudio {
    fn init(base: Base<Node>) -> Self {
        Self {
            bridge: None,
            streams: Vec::new(),
            pool_2d: Vec::new(),
            pool_3d: Vec::new(),
            alloc_2d: VoiceAllocator::default(),
            alloc_3d: VoiceAllocator::default(),
            tracker: AudioFrameTracker::default(),
            epoch: 0,
            active: false,
            base,
        }
    }

    fn exit_tree(&mut self) {
        self.deactivate();
    }
}

#[godot_api]
impl MornleaDesktopAudio {
    #[func]
    fn validate_feature(&self, feature_id: GString) -> GString {
        if feature_id == "platform.desktop.audio" {
            GString::new()
        } else {
            GString::from("unexpected desktop-audio feature ID")
        }
    }

    #[func]
    fn bind_host(&mut self, services_path: GString) -> GString {
        let Some(bridge) = self
            .base()
            .try_get_node_as::<MornleaClientBridge>(services_path.to_string().as_str())
        else {
            return GString::from("typed bridge service node is missing");
        };
        self.bind_bridge(bridge);
        GString::new()
    }

    #[func]
    fn activate_feature(&mut self, epoch: i64) -> GString {
        self.activate(epoch);
        GString::new()
    }

    #[func]
    fn reset_feature(&mut self, epoch: i64) {
        self.reset(epoch);
    }

    #[func]
    fn deactivate_feature(&mut self) {
        self.deactivate();
    }

    #[func]
    fn play_bubble_pop(&mut self, volume: f32, pitch: f32) {
        self.play_bubble_pop_typed(volume, pitch);
    }
}

impl MornleaDesktopAudio {
    pub(crate) fn bind_bridge(&mut self, bridge: Gd<MornleaClientBridge>) {
        self.bridge = Some(bridge);
    }

    pub(crate) fn activate(&mut self, epoch: i64) {
        self.epoch = epoch;
        self.ensure_resources();
        self.stop_all();
        self.tracker.reset();
        self.alloc_2d.reset();
        self.alloc_3d.reset();
        self.active = true;
    }

    pub(crate) fn reset(&mut self, epoch: i64) {
        self.epoch = epoch;
        self.stop_all();
        self.tracker.reset();
        self.alloc_2d.reset();
        self.alloc_3d.reset();
    }

    pub(crate) fn deactivate(&mut self) {
        self.active = false;
        self.stop_all();
        self.tracker.reset();
        self.alloc_2d.reset();
        self.alloc_3d.reset();
        for mut player in std::mem::take(&mut self.pool_2d) {
            player.queue_free();
        }
        for mut player in std::mem::take(&mut self.pool_3d) {
            player.queue_free();
        }
        self.streams.clear();
        self.bridge = None;
        self.epoch = 0;
    }

    // Invoked by MornleaFeatureHost once mounted.rs registers MornleaDesktopAudio.
    #[allow(dead_code)]
    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) {
        if !self.active {
            return;
        }
        let commands = self.tracker.ingest_frame(frame);
        for cmd in commands {
            self.play_command(cmd);
        }
    }

    pub(crate) fn play_bubble_pop_typed(&mut self, volume: f32, pitch: f32) {
        if !self.active {
            return;
        }
        let gain = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let pitch = if pitch.is_finite() && pitch > 0.0 {
            pitch
        } else {
            1.0
        };
        self.play_command(PlaybackCommand {
            effect: SoundEffect::BubblePop,
            position: None,
            gain,
            pitch,
        });
    }

    fn ensure_resources(&mut self) {
        if self.streams.is_empty() {
            for effect in SoundEffect::ALL {
                let pcm = synthesize_pcm(effect);
                let bytes = pcm_to_le_bytes(&pcm);
                let mut wav = AudioStreamWav::new_gd();
                wav.set_format(Format::FORMAT_16_BITS);
                wav.set_mix_rate(SAMPLE_RATE);
                wav.set_stereo(false);
                wav.set_data(&PackedByteArray::from(bytes.as_slice()));
                self.streams.push(wav);
            }
        }
        if self.pool_2d.is_empty() {
            for idx in 0..POOL_2D_SIZE {
                let mut player = AudioStreamPlayer::new_alloc();
                let name = format!("Voice2D_{idx}");
                player.set_name(name.as_str());
                self.base_mut().add_child(&player);
                self.pool_2d.push(player);
            }
        }
        if self.pool_3d.is_empty() {
            for idx in 0..POOL_3D_SIZE {
                let mut player = AudioStreamPlayer3D::new_alloc();
                let name = format!("Voice3D_{idx}");
                player.set_name(name.as_str());
                // Apply Horizon linear distance attenuation explicitly while keeping 3D panning.
                player.set_attenuation_model(AttenuationModel::DISABLED);
                player.set_max_distance(MAX_SPATIAL_DISTANCE);
                self.base_mut().add_child(&player);
                self.pool_3d.push(player);
            }
        }
    }

    fn play_command(&mut self, cmd: PlaybackCommand) {
        let Some(stream) = self.streams.get(cmd.effect.index()).cloned() else {
            return;
        };
        let pitch = if cmd.pitch.is_finite() {
            cmd.pitch.clamp(0.25, 4.0)
        } else {
            1.0
        };
        if let Some(pos) = cmd.position {
            if self.pool_3d.len() != POOL_3D_SIZE {
                return;
            }
            let listener = self.tracker.listener_position().unwrap_or(pos);
            let gain = linear_attenuation_gain(listener, pos, cmd.gain, MAX_SPATIAL_DISTANCE);
            if gain <= 1e-4 {
                return;
            }
            let playing = std::array::from_fn(|i| self.pool_3d[i].is_playing());
            let slot = self.alloc_3d.allocate(playing);
            let player = &mut self.pool_3d[slot];
            player.stop();
            player.set_position(Vector3::from_array(pos));
            player.set_stream(&stream);
            player.set_volume_db(linear_to_db(gain));
            player.set_pitch_scale(pitch);
            player.play();
        } else {
            if self.pool_2d.len() != POOL_2D_SIZE || cmd.gain <= 1e-4 {
                return;
            }
            let playing = std::array::from_fn(|i| self.pool_2d[i].is_playing());
            let slot = self.alloc_2d.allocate(playing);
            let player = &mut self.pool_2d[slot];
            player.stop();
            player.set_stream(&stream);
            player.set_volume_db(linear_to_db(cmd.gain));
            player.set_pitch_scale(pitch);
            player.play();
        }
    }

    fn stop_all(&mut self) {
        for player in &mut self.pool_2d {
            player.stop();
        }
        for player in &mut self.pool_3d {
            player.stop();
        }
    }
}

#[cfg(test)]
mod tests;
