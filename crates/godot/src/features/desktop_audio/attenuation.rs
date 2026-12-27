use godot::classes::AudioStreamPlayer3D;
use godot::classes::audio_stream_player_3d::AttenuationModel;
use godot::prelude::Gd;

pub(crate) struct LinearAttenuation;

impl LinearAttenuation {
    const MAX_DISTANCE: f32 = 32.0;

    pub(crate) fn configure(player: &mut Gd<AudioStreamPlayer3D>) {
        player.set_attenuation_model(AttenuationModel::DISABLED);
        player.set_max_distance(Self::MAX_DISTANCE);
    }

    pub(crate) fn gain(listener: [f32; 3], source: [f32; 3], base_gain: f32) -> f32 {
        if !base_gain.is_finite() || base_gain <= 0.0 {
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
        let falloff = (1.0 - dist / Self::MAX_DISTANCE).clamp(0.0, 1.0);
        (base_gain * falloff).clamp(0.0, 2.0)
    }
}
