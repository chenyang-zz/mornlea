use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::hash::Hash;

use ::client::presentation::frame::ActorDimension;
use godot::classes::base_material_3d::Feature;
use godot::classes::{BoxMesh, Material, MeshInstance3D, Node3D, StandardMaterial3D};
use godot::prelude::*;

pub(crate) const POS_SMOOTH_RATE: f32 = 14.0;
pub(crate) const ROT_SMOOTH_RATE: f32 = 16.0;
pub(crate) const MAX_EXTRAPOLATE_SECS: f32 = 0.12;
pub(crate) const MAX_STEP_DT: f32 = 0.1;
pub(crate) const HIT_FLASH_DURATION: f32 = 0.25;
pub(crate) const WALK_CYCLE_RATE: f32 = 6.5;
pub(crate) const MAX_LIMB_SWING: f32 = 0.72;

pub(crate) struct SlotPool<K, T> {
    key_to_slot: HashMap<K, usize>,
    slots: Vec<Option<T>>,
}

impl<K: Eq + Hash + Clone, T> SlotPool<K, T> {
    pub(crate) fn new(capacity: usize) -> Self {
        let mut slots = Vec::with_capacity(capacity);
        slots.resize_with(capacity, || None);
        Self {
            key_to_slot: HashMap::new(),
            slots,
        }
    }

    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.slots.len()
    }

    #[cfg(test)]
    pub(crate) fn active_count(&self) -> usize {
        self.key_to_slot.len()
    }

    #[cfg(test)]
    pub(crate) fn get(&self, key: &K) -> Option<(usize, &T)> {
        let &slot = self.key_to_slot.get(key)?;
        self.slots.get(slot)?.as_ref().map(|entry| (slot, entry))
    }

    pub(crate) fn get_mut(&mut self, key: &K) -> Option<(usize, &mut T)> {
        let &slot = self.key_to_slot.get(key)?;
        self.slots
            .get_mut(slot)?
            .as_mut()
            .map(|entry| (slot, entry))
    }

    pub(crate) fn get_slot(&self, slot: usize) -> Option<&T> {
        self.slots.get(slot)?.as_ref()
    }

    pub(crate) fn upsert(
        &mut self,
        key: K,
        create: impl FnOnce() -> T,
        update: impl FnOnce(&mut T),
    ) -> Option<(usize, bool)> {
        if let Some(&slot) = self.key_to_slot.get(&key) {
            if let Some(entry) = self.slots[slot].as_mut() {
                update(entry);
            }
            return Some((slot, false));
        }
        let slot = self.slots.iter().position(Option::is_none)?;
        self.slots[slot] = Some(create());
        self.key_to_slot.insert(key, slot);
        Some((slot, true))
    }

    pub(crate) fn remove(&mut self, key: &K) -> Option<(usize, T)> {
        let slot = self.key_to_slot.remove(key)?;
        let entry = self.slots[slot].take()?;
        Some((slot, entry))
    }

    pub(crate) fn clear(&mut self) {
        self.key_to_slot.clear();
        for slot in &mut self.slots {
            *slot = None;
        }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (usize, &T)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| entry.as_ref().map(|value| (index, value)))
    }

    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = (usize, &mut T)> {
        self.slots
            .iter_mut()
            .enumerate()
            .filter_map(|(index, entry)| entry.as_mut().map(|value| (index, value)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SmoothPose {
    pub current_pos: [f32; 3],
    pub target_pos: [f32; 3],
    pub velocity: [f32; 3],
    pub current_yaw: f32,
    pub target_yaw: f32,
    pub current_pitch: f32,
    pub target_pitch: f32,
    pub extrapolation_elapsed: f32,
    pub walk_phase: f32,
    pub walk_amplitude: f32,
    pub hit_flash_remaining: f32,
}

impl SmoothPose {
    pub(crate) fn spawned(pos: [f32; 3], yaw: f32, pitch: f32) -> Self {
        let yaw = wrap_angle(yaw);
        Self {
            current_pos: pos,
            target_pos: pos,
            velocity: [0.0; 3],
            current_yaw: yaw,
            target_yaw: yaw,
            current_pitch: pitch,
            target_pitch: pitch,
            extrapolation_elapsed: 0.0,
            walk_phase: 0.0,
            walk_amplitude: 0.0,
            hit_flash_remaining: 0.0,
        }
    }

    pub(crate) fn apply_target(
        &mut self,
        pos: [f32; 3],
        yaw: f32,
        pitch: f32,
        velocity: Option<[f32; 3]>,
        reset: bool,
    ) {
        let yaw = wrap_angle(yaw);
        self.target_pos = pos;
        self.target_yaw = yaw;
        self.target_pitch = pitch;
        self.velocity = velocity.unwrap_or([0.0; 3]);
        self.extrapolation_elapsed = 0.0;
        if reset {
            self.current_pos = pos;
            self.current_yaw = yaw;
            self.current_pitch = pitch;
            self.walk_amplitude = 0.0;
        }
    }

    pub(crate) fn trigger_hit_flash(&mut self) {
        self.hit_flash_remaining = HIT_FLASH_DURATION;
    }

    pub(crate) fn hit_flash_active(&self) -> bool {
        self.hit_flash_remaining > 0.0
    }

    pub(crate) fn limb_swing_angle(&self) -> f32 {
        self.walk_phase.sin() * MAX_LIMB_SWING * self.walk_amplitude
    }

    pub(crate) fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let dt = dt.min(MAX_STEP_DT);
        let remaining_extrap = (MAX_EXTRAPOLATE_SECS - self.extrapolation_elapsed).max(0.0);
        let extrap_dt = dt.min(remaining_extrap);
        if extrap_dt > 0.0 {
            self.extrapolation_elapsed += extrap_dt;
            for axis in 0..3 {
                self.target_pos[axis] += self.velocity[axis] * extrap_dt;
            }
        }
        let alpha_pos = 1.0 - (-POS_SMOOTH_RATE * dt).exp();
        let alpha_rot = 1.0 - (-ROT_SMOOTH_RATE * dt).exp();
        let prev_x = self.current_pos[0];
        let prev_z = self.current_pos[2];
        for axis in 0..3 {
            self.current_pos[axis] += (self.target_pos[axis] - self.current_pos[axis]) * alpha_pos;
        }
        self.current_yaw = lerp_angle(self.current_yaw, self.target_yaw, alpha_rot);
        self.current_pitch += (self.target_pitch - self.current_pitch) * alpha_rot;

        let dx = self.current_pos[0] - prev_x;
        let dz = self.current_pos[2] - prev_z;
        let horiz_dist = (dx * dx + dz * dz).sqrt();
        let horiz_speed = horiz_dist / dt;
        if horiz_speed > 0.05 {
            self.walk_phase = (self.walk_phase + horiz_dist * WALK_CYCLE_RATE).rem_euclid(TAU);
            let target_amp = (horiz_speed / 3.5).clamp(0.25, 1.0);
            let amp_alpha = 1.0 - (-12.0 * dt).exp();
            self.walk_amplitude += (target_amp - self.walk_amplitude) * amp_alpha;
        } else {
            self.walk_amplitude *= (-10.0 * dt).exp();
            if self.walk_amplitude < 0.005 {
                self.walk_amplitude = 0.0;
            }
        }

        if self.hit_flash_remaining > 0.0 {
            self.hit_flash_remaining = (self.hit_flash_remaining - dt).max(0.0);
        }
    }
}

pub(crate) fn wrap_angle(angle: f32) -> f32 {
    if !angle.is_finite() {
        return 0.0;
    }
    let shifted = (angle + PI).rem_euclid(TAU);
    shifted - PI
}

pub(crate) fn shortest_angle_delta(from: f32, to: f32) -> f32 {
    wrap_angle(to - from)
}

pub(crate) fn lerp_angle(from: f32, to: f32, t: f32) -> f32 {
    wrap_angle(from + shortest_angle_delta(from, to) * t)
}

pub(crate) fn finite_pos(pos: [f64; 3]) -> Option<[f32; 3]> {
    if pos.iter().all(|v| v.is_finite()) {
        Some([pos[0] as f32, pos[1] as f32, pos[2] as f32])
    } else {
        None
    }
}

pub(crate) const SERVER_TICK_HZ: f32 = 20.0;

pub(crate) fn finite_vel(vel: Option<[f64; 3]>) -> Option<[f32; 3]> {
    let v = vel?;
    if v.iter().all(|c| c.is_finite()) {
        Some([v[0] as f32, v[1] as f32, v[2] as f32])
    } else {
        None
    }
}

pub(crate) fn tick_velocity_blocks_per_sec(vel: Option<[f64; 3]>) -> Option<[f32; 3]> {
    let per_tick = finite_vel(vel)?;
    let scaled = [
        per_tick[0] * SERVER_TICK_HZ,
        per_tick[1] * SERVER_TICK_HZ,
        per_tick[2] * SERVER_TICK_HZ,
    ];
    scaled.iter().all(|c| c.is_finite()).then_some(scaled)
}

pub(crate) fn finite_angle(angle: Option<f64>) -> f32 {
    angle
        .filter(|v| v.is_finite())
        .map_or(0.0, |v| wrap_angle(v as f32))
}

pub(crate) fn actor_dimension_i64(dimension: &ActorDimension) -> i64 {
    match dimension {
        ActorDimension::Known(known) => i64::from(known.get()),
        ActorDimension::DropRaw(raw) => i64::from(*raw),
    }
}

pub(crate) fn make_box_mesh(sx: f32, sy: f32, sz: f32) -> Gd<BoxMesh> {
    let mut mesh = BoxMesh::new_gd();
    mesh.set_size(Vector3::new(sx, sy, sz));
    mesh
}

pub(crate) fn make_material(r: f32, g: f32, b: f32, roughness: f32) -> Gd<Material> {
    let color = Color::from_rgba(r, g, b, 1.0);
    if let Some(mat) =
        crate::terrain_resources::make_software_color_material(color, false, false, 0.00015)
    {
        return mat.upcast::<Material>();
    }
    let mut mat = StandardMaterial3D::new_gd();
    mat.set_albedo(color);
    mat.set_roughness(roughness);
    mat.upcast::<Material>()
}

pub(crate) fn make_emissive_material(
    albedo: [f32; 3],
    emission: [f32; 3],
    energy: f32,
) -> Gd<Material> {
    if let Some(mat) = crate::terrain_resources::make_software_color_material(
        Color::from_rgba(albedo[0], albedo[1], albedo[2], 1.0),
        false,
        false,
        0.00015,
    ) {
        return mat.upcast::<Material>();
    }
    let mut mat = StandardMaterial3D::new_gd();
    mat.set_albedo(Color::from_rgba(albedo[0], albedo[1], albedo[2], 1.0));
    mat.set_roughness(0.6);
    mat.set_feature(Feature::EMISSION, true);
    mat.set_emission(Color::from_rgba(emission[0], emission[1], emission[2], 1.0));
    mat.set_emission_energy_multiplier(energy);
    mat.upcast::<Material>()
}

pub(crate) fn add_box_part(
    parent: &mut Node3D,
    name: &str,
    mesh: &Gd<BoxMesh>,
    material: &Gd<Material>,
    offset: Vector3,
) -> Gd<MeshInstance3D> {
    let mut instance = MeshInstance3D::new_alloc();
    instance.set_name(name);
    instance.set_mesh(mesh);
    instance.set_material_override(material);
    instance.set_position(offset);
    parent.add_child(&instance);
    instance
}

pub(crate) fn add_pivot(parent: &mut Node3D, name: &str, offset: Vector3) -> Gd<Node3D> {
    let mut pivot = Node3D::new_alloc();
    pivot.set_name(name);
    pivot.set_position(offset);
    parent.add_child(&pivot);
    pivot
}
