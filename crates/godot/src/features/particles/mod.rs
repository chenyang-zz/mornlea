use client::prediction::MiningFeedback;
use client::presentation::frame::{FamilyRecords, PresentationFrame};
use domain::BlockPos;
use godot::classes::base_material_3d::{Flags, ShadingMode, Transparency};
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::multi_mesh::TransformFormat;
use godot::classes::{BoxMesh, MultiMesh, MultiMeshInstance3D, Node, StandardMaterial3D};
use godot::prelude::*;

use super::camera::extract_camera_pose;
use super::frame_admitted;

pub(crate) const MAX_PARTICLES: usize = 192;
pub(crate) const DEBRIS_BURST_COUNT: usize = 12;
pub(crate) const SPLASH_BURST_COUNT: usize = 10;
pub(crate) const SPARK_BURST_COUNT: usize = 8;

const CUE_WATER_SPLASH: u16 = 4;
const CUE_COMBAT_HIT: u16 = 5;
const MAX_STEP_DT: f32 = 0.1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BurstKind {
    BlockDebris,
    WaterSplash,
    CombatSpark,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Particle {
    pub(crate) position: [f32; 3],
    pub(crate) velocity: [f32; 3],
    pub(crate) gravity: f32,
    pub(crate) drag: f32,
    pub(crate) age: f32,
    pub(crate) lifetime: f32,
    pub(crate) base_size: f32,
    pub(crate) spin: f32,
    pub(crate) color: [f32; 4],
}

impl Particle {
    pub(crate) fn current_scale(&self) -> f32 {
        let remaining = (1.0 - self.age / self.lifetime).clamp(0.0, 1.0);
        self.base_size * (0.35 + 0.65 * remaining)
    }

    pub(crate) fn current_alpha(&self) -> f32 {
        let remaining = (1.0 - self.age / self.lifetime).clamp(0.0, 1.0);
        self.color[3] * remaining.sqrt()
    }
}

pub(crate) struct ParticlePool {
    particles: Vec<Particle>,
    rng: u64,
    last_frame_index: Option<u64>,
    last_broken_target: Option<BlockPos>,
    last_camera: [f32; 3],
    last_forward: [f32; 3],
}

impl Default for ParticlePool {
    fn default() -> Self {
        Self {
            particles: Vec::with_capacity(MAX_PARTICLES),
            rng: 0x5041_5254_4943_4C45,
            last_frame_index: None,
            last_broken_target: None,
            last_camera: [0.0, 64.0, 0.0],
            last_forward: [0.0, 0.0, -1.0],
        }
    }
}

impl ParticlePool {
    pub(crate) fn len(&self) -> usize {
        self.particles.len()
    }

    pub(crate) fn particles(&self) -> &[Particle] {
        &self.particles
    }

    pub(crate) fn clear(&mut self) {
        self.particles.clear();
        self.last_frame_index = None;
        self.last_broken_target = None;
    }

    pub(crate) fn spawn_burst(&mut self, kind: BurstKind, origin: [f32; 3]) {
        if !origin.iter().all(|v| v.is_finite()) {
            return;
        }
        let count = match kind {
            BurstKind::BlockDebris => DEBRIS_BURST_COUNT,
            BurstKind::WaterSplash => SPLASH_BURST_COUNT,
            BurstKind::CombatSpark => SPARK_BURST_COUNT,
        };
        for index in 0..count {
            let particle = self.make_particle(kind, origin, index);
            if self.particles.len() < MAX_PARTICLES {
                self.particles.push(particle);
            } else {
                let mut victim = 0;
                let mut least_remaining = f32::INFINITY;
                for (slot, existing) in self.particles.iter().enumerate() {
                    let remaining = existing.lifetime - existing.age;
                    if remaining < least_remaining {
                        least_remaining = remaining;
                        victim = slot;
                    }
                }
                self.particles[victim] = particle;
            }
        }
    }

    pub(crate) fn ingest_frame(&mut self, frame: &PresentationFrame) {
        if !frame_admitted(frame) {
            self.clear();
            return;
        }
        if self.last_frame_index == Some(frame.frame_index()) {
            return;
        }
        self.last_frame_index = Some(frame.frame_index());

        let mut broken_target = None;
        let mut cue_bursts: Vec<(BurstKind, Option<[f64; 3]>)> = Vec::new();

        for family in frame.families() {
            match family.records() {
                FamilyRecords::PlayerView(items) => {
                    if let Some(view) = items.last() {
                        if let Some(pose) = extract_camera_pose(view) {
                            self.last_camera = pose.position;
                            self.last_forward = look_forward(pose.rotation[0], pose.rotation[1]);
                        }
                        if let MiningFeedback::Broken { target } = view.mining_feedback() {
                            broken_target = Some(target);
                        }
                    }
                }
                FamilyRecords::AudioCues(cues) => {
                    for cue in cues {
                        match cue.cue_id().get() {
                            CUE_WATER_SPLASH => {
                                cue_bursts.push((BurstKind::WaterSplash, cue.position()));
                            }
                            CUE_COMBAT_HIT => {
                                cue_bursts.push((BurstKind::CombatSpark, cue.position()));
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }

        if let Some(target) = broken_target {
            if self.last_broken_target != Some(target) {
                self.last_broken_target = Some(target);
                self.spawn_burst(
                    BurstKind::BlockDebris,
                    [
                        target.x() as f32 + 0.5,
                        target.y() as f32 + 0.5,
                        target.z() as f32 + 0.5,
                    ],
                );
            }
        } else {
            self.last_broken_target = None;
        }

        for (kind, pos) in cue_bursts {
            let origin = match pos {
                Some([x, y, z]) => [x as f32, y as f32, z as f32],
                None => self.fallback_origin(kind),
            };
            self.spawn_burst(kind, origin);
        }
    }

    pub(crate) fn step(&mut self, dt: f32) {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, MAX_STEP_DT)
        } else {
            0.0
        };
        if dt <= 0.0 || self.particles.is_empty() {
            return;
        }
        self.particles.retain_mut(|p| {
            p.age += dt;
            if p.age >= p.lifetime {
                return false;
            }
            let damp = (1.0 - p.drag * dt).clamp(0.0, 1.0);
            p.velocity[0] *= damp;
            p.velocity[1] = (p.velocity[1] - p.gravity * dt) * damp;
            p.velocity[2] *= damp;
            p.position[0] += p.velocity[0] * dt;
            p.position[1] += p.velocity[1] * dt;
            p.position[2] += p.velocity[2] * dt;
            true
        });
    }

    fn fallback_origin(&self, kind: BurstKind) -> [f32; 3] {
        let reach = match kind {
            BurstKind::CombatSpark => 2.0,
            BurstKind::WaterSplash => 1.5,
            BurstKind::BlockDebris => 2.5,
        };
        [
            self.last_camera[0] + self.last_forward[0] * reach,
            self.last_camera[1] + self.last_forward[1] * reach - 0.25,
            self.last_camera[2] + self.last_forward[2] * reach,
        ]
    }

    fn make_particle(&mut self, kind: BurstKind, origin: [f32; 3], index: usize) -> Particle {
        let angle = self.next_unit() * std::f32::consts::TAU;
        let radial = self.next_unit();
        let spread = self.next_signed();
        match kind {
            BurstKind::BlockDebris => {
                let speed = 1.6 + radial * 2.8;
                let tone = 0.72 + self.next_unit() * 0.28;
                let palette = match index % 3 {
                    0 => [0.56 * tone, 0.45 * tone, 0.34 * tone, 1.0],
                    1 => [0.52 * tone, 0.53 * tone, 0.55 * tone, 1.0],
                    _ => [0.46 * tone, 0.38 * tone, 0.29 * tone, 1.0],
                };
                Particle {
                    position: [
                        origin[0] + spread * 0.35,
                        origin[1] + self.next_signed() * 0.35,
                        origin[2] + self.next_signed() * 0.35,
                    ],
                    velocity: [
                        angle.cos() * speed,
                        2.4 + self.next_unit() * 2.8,
                        angle.sin() * speed,
                    ],
                    gravity: 16.5,
                    drag: 1.4,
                    age: 0.0,
                    lifetime: 0.45 + self.next_unit() * 0.35,
                    base_size: 0.14 + self.next_unit() * 0.08,
                    spin: self.next_signed() * 5.0,
                    color: palette,
                }
            }
            BurstKind::WaterSplash => {
                let speed = 1.4 + radial * 2.4;
                let bright = 0.85 + self.next_unit() * 0.15;
                Particle {
                    position: [
                        origin[0] + spread * 0.25,
                        origin[1] + 0.15,
                        origin[2] + self.next_signed() * 0.25,
                    ],
                    velocity: [
                        angle.cos() * speed,
                        2.8 + self.next_unit() * 2.4,
                        angle.sin() * speed,
                    ],
                    gravity: 14.0,
                    drag: 0.9,
                    age: 0.0,
                    lifetime: 0.38 + self.next_unit() * 0.28,
                    base_size: 0.11 + self.next_unit() * 0.07,
                    spin: self.next_signed() * 2.5,
                    color: [0.34 * bright, 0.68 * bright, 0.98 * bright, 0.92],
                }
            }
            BurstKind::CombatSpark => {
                let speed = 2.6 + radial * 3.8;
                let warm = if index.is_multiple_of(2) {
                    [1.0, 0.86, 0.36, 1.0]
                } else {
                    [1.0, 0.56, 0.22, 1.0]
                };
                Particle {
                    position: [
                        origin[0] + spread * 0.18,
                        origin[1] + self.next_signed() * 0.18,
                        origin[2] + self.next_signed() * 0.18,
                    ],
                    velocity: [
                        angle.cos() * speed,
                        1.4 + self.next_unit() * 2.6,
                        angle.sin() * speed,
                    ],
                    gravity: 6.5,
                    drag: 2.2,
                    age: 0.0,
                    lifetime: 0.24 + self.next_unit() * 0.22,
                    base_size: 0.10 + self.next_unit() * 0.05,
                    spin: self.next_signed() * 7.0,
                    color: warm,
                }
            }
        }
    }

    fn next_unit(&mut self) -> f32 {
        self.rng = self
            .rng
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.rng >> 40) as u32) as f32 / ((1u32 << 24) as f32)
    }

    fn next_signed(&mut self) -> f32 {
        self.next_unit() * 2.0 - 1.0
    }
}

fn look_forward(pitch: f32, yaw: f32) -> [f32; 3] {
    let cos_p = pitch.cos();
    [-yaw.sin() * cos_p, pitch.sin(), -yaw.cos() * cos_p]
}

pub(crate) struct ParticleRenderer {
    pool: ParticlePool,
    node: Option<Gd<MultiMeshInstance3D>>,
    multimesh: Option<Gd<MultiMesh>>,
    visible: bool,
}

impl Default for ParticleRenderer {
    fn default() -> Self {
        Self {
            pool: ParticlePool::default(),
            node: None,
            multimesh: None,
            visible: false,
        }
    }
}

impl ParticleRenderer {
    pub(crate) fn mount(&mut self, parent: &mut Node) {
        if self.node.is_some() {
            return;
        }
        let mut mesh = BoxMesh::new_gd();
        mesh.set_size(Vector3::ONE);

        let mut material = StandardMaterial3D::new_gd();
        material.set_shading_mode(ShadingMode::UNSHADED);
        material.set_flag(Flags::ALBEDO_FROM_VERTEX_COLOR, true);
        material.set_transparency(Transparency::ALPHA);

        let mut multimesh = MultiMesh::new_gd();
        multimesh.set_transform_format(TransformFormat::TRANSFORM_3D);
        multimesh.set_use_colors(true);
        multimesh.set_mesh(&mesh);
        multimesh.set_instance_count(MAX_PARTICLES as i32);
        multimesh.set_visible_instance_count(0);

        let mut instance = MultiMeshInstance3D::new_alloc();
        instance.set_name("WorldParticles");
        instance.set_multimesh(&multimesh);
        if let Some(sw_mat) =
            crate::terrain_resources::make_software_color_material(Color::WHITE, true, true, 0.0003)
        {
            instance.set_material_override(&sw_mat);
        } else {
            instance.set_material_override(&material);
        }
        instance.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        instance.set_visible(false);
        parent.add_child(&instance);

        self.node = Some(instance);
        self.multimesh = Some(multimesh);
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) {
        self.pool.ingest_frame(frame);
    }

    pub(crate) fn step(&mut self, dt: f32) {
        self.pool.step(dt);
        self.sync_multimesh();
    }

    pub(crate) fn reset(&mut self) {
        self.pool.clear();
        self.sync_multimesh();
    }

    pub(crate) fn deactivate(&mut self) {
        self.pool.clear();
        self.multimesh = None;
        self.visible = false;
        if let Some(mut node) = self.node.take() {
            node.queue_free();
        }
    }

    fn sync_multimesh(&mut self) {
        let Some(mm) = self.multimesh.as_mut() else {
            return;
        };
        let Some(node) = self.node.as_mut() else {
            return;
        };
        let count = self.pool.len().min(MAX_PARTICLES);
        if count == 0 {
            if self.visible {
                mm.set_visible_instance_count(0);
                node.set_visible(false);
                self.visible = false;
            }
            return;
        }
        for (index, p) in self.pool.particles().iter().take(count).enumerate() {
            let scale = p.current_scale();
            let angle = p.age * p.spin;
            let basis = Basis::from_euler(
                godot::builtin::EulerOrder::YXZ,
                Vector3::new(angle * 0.6, angle, 0.0),
            )
            .scaled(Vector3::splat(scale));
            let transform = Transform3D::new(basis, Vector3::from_array(p.position));
            mm.set_instance_transform(index as i32, transform);
            mm.set_instance_color(
                index as i32,
                Color::from_rgba(p.color[0], p.color[1], p.color[2], p.current_alpha()),
            );
        }
        mm.set_visible_instance_count(count as i32);
        if !self.visible {
            node.set_visible(true);
            self.visible = true;
        }
    }
}

#[cfg(test)]
mod tests;
