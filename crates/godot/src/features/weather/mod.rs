use ::client::presentation::WorldUiView;
use ::client::presentation::frame::{FamilyRecords, PresentationFrame};
use domain::{Dimension, Season, Weather};
use godot::classes::base_material_3d::{Flags, ShadingMode, Transparency};
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::multi_mesh::TransformFormat;
use godot::classes::{BoxMesh, MultiMesh, MultiMeshInstance3D, Node, StandardMaterial3D};
use godot::prelude::*;

use super::camera::extract_camera_pose;
use super::frame_admitted;

pub(crate) const WEATHER_PARTICLE_COUNT: usize = 96;
pub(crate) const WEATHER_RADIUS: f32 = 14.0;
const WEATHER_TOP_OFFSET: f32 = 13.0;
const WEATHER_BOTTOM_OFFSET: f32 = -6.0;
const MAX_STEP_DT: f32 = 0.1;
const FLASH_DECAY_PER_SEC: f32 = 3.2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PrecipitationKind {
    None,
    Rain,
    Snow,
}

pub(crate) fn classify_precipitation(
    weather: Weather,
    season: Season,
    temperature: i8,
    dimension: Dimension,
) -> PrecipitationKind {
    if !dimension.facts().allows_precipitation() {
        return PrecipitationKind::None;
    }
    match weather {
        Weather::Clear => PrecipitationKind::None,
        Weather::Rain | Weather::Thunder => {
            if temperature <= 0 || season == Season::Winter {
                PrecipitationKind::Snow
            } else {
                PrecipitationKind::Rain
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct WeatherDrop {
    pub(crate) position: [f32; 3],
    pub(crate) speed: f32,
    pub(crate) phase: f32,
    pub(crate) sway: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct WeatherInstance {
    pub(crate) position: [f32; 3],
    pub(crate) scale: [f32; 3],
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
    pub(crate) color: [f32; 4],
}

pub(crate) struct WeatherSimulation {
    kind: PrecipitationKind,
    thunder: bool,
    camera: [f32; 3],
    has_camera: bool,
    time: f32,
    flash_intensity: f32,
    flash_cooldown: f32,
    rng: u64,
    drops: Vec<WeatherDrop>,
}

impl Default for WeatherSimulation {
    fn default() -> Self {
        let mut sim = Self {
            kind: PrecipitationKind::None,
            thunder: false,
            camera: [0.0; 3],
            has_camera: false,
            time: 0.0,
            flash_intensity: 0.0,
            flash_cooldown: 4.0,
            rng: 0x5745_4154_4845_5201,
            drops: Vec::with_capacity(WEATHER_PARTICLE_COUNT),
        };
        sim.seed_drops();
        sim
    }
}

impl WeatherSimulation {
    #[cfg(test)]
    pub(crate) fn kind(&self) -> PrecipitationKind {
        self.kind
    }

    pub(crate) fn thunder_flash(&self) -> f32 {
        self.flash_intensity
    }

    pub(crate) fn set_conditions(
        &mut self,
        weather: Weather,
        season: Season,
        temperature: i8,
        dimension: Dimension,
    ) {
        let next_kind = classify_precipitation(weather, season, temperature, dimension);
        let next_thunder = dimension.facts().allows_precipitation() && weather == Weather::Thunder;
        if next_kind != self.kind {
            self.kind = next_kind;
            self.reseed_around_camera();
        }
        self.thunder = next_thunder;
        if !self.thunder {
            self.flash_intensity = 0.0;
            self.flash_cooldown = 4.0;
        }
    }

    pub(crate) fn set_camera(&mut self, position: [f32; 3]) {
        if !position.iter().all(|v| v.is_finite()) {
            return;
        }
        let first = !self.has_camera;
        let dx = position[0] - self.camera[0];
        let dy = position[1] - self.camera[1];
        let dz = position[2] - self.camera[2];
        let teleported = dx * dx + dy * dy + dz * dz > (WEATHER_RADIUS * 2.0).powi(2);
        self.camera = position;
        self.has_camera = true;
        if first || teleported {
            self.reseed_around_camera();
        }
    }

    pub(crate) fn reset(&mut self) {
        self.kind = PrecipitationKind::None;
        self.thunder = false;
        self.has_camera = false;
        self.camera = [0.0; 3];
        self.time = 0.0;
        self.flash_intensity = 0.0;
        self.flash_cooldown = 4.0;
    }

    pub(crate) fn step(&mut self, dt: f32) {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, MAX_STEP_DT)
        } else {
            0.0
        };
        if dt <= 0.0 {
            return;
        }
        self.time += dt;

        if self.thunder {
            if self.flash_intensity > 0.0 {
                self.flash_intensity = (self.flash_intensity - FLASH_DECAY_PER_SEC * dt).max(0.0);
            }
            self.flash_cooldown -= dt;
            if self.flash_cooldown <= 0.0 {
                self.flash_intensity = 1.0;
                self.flash_cooldown = 6.5 + self.next_unit() * 5.0;
            }
        } else {
            self.flash_intensity = 0.0;
        }

        if self.kind == PrecipitationKind::None {
            return;
        }
        let [cx, cy, cz] = self.camera;
        let snow = self.kind == PrecipitationKind::Snow;
        let max_r2 = WEATHER_RADIUS * WEATHER_RADIUS;
        let top_y = cy + WEATHER_TOP_OFFSET;
        let bottom_y = cy + WEATHER_BOTTOM_OFFSET;

        for idx in 0..self.drops.len() {
            let speed = self.drops[idx].speed;
            let phase = self.drops[idx].phase;
            let sway = self.drops[idx].sway;
            let mut pos = self.drops[idx].position;

            pos[1] -= speed * dt;
            if snow {
                let angle = self.time * 1.4 + phase;
                pos[0] += angle.cos() * sway * dt;
                pos[2] += angle.sin() * sway * dt;
            }

            let dx = pos[0] - cx;
            let dz = pos[2] - cz;
            if pos[1] < bottom_y || pos[1] > top_y + 2.0 || dx * dx + dz * dz > max_r2 {
                let (ox, oz) = self.random_disk_offset();
                pos = [cx + ox, top_y - self.next_unit() * 2.5, cz + oz];
            }
            self.drops[idx].position = pos;
        }
    }

    pub(crate) fn instances(&self) -> Vec<WeatherInstance> {
        if self.kind == PrecipitationKind::None {
            return Vec::new();
        }
        let snow = self.kind == PrecipitationKind::Snow;
        let color = if snow {
            [0.94, 0.97, 1.0, 0.85]
        } else if self.thunder {
            [0.64, 0.74, 0.92, 0.62]
        } else {
            [0.72, 0.82, 0.96, 0.56]
        };
        let scale = if snow {
            [0.14, 0.14, 0.14]
        } else {
            [0.032, 0.82, 0.032]
        };

        self.drops
            .iter()
            .map(|drop| {
                let (yaw, pitch) = if snow {
                    (
                        self.time * 1.3 + drop.phase,
                        (self.time * 0.9 + drop.phase).sin() * 0.6,
                    )
                } else {
                    (0.0, 0.04)
                };
                WeatherInstance {
                    position: drop.position,
                    scale,
                    yaw,
                    pitch,
                    color,
                }
            })
            .collect()
    }

    fn seed_drops(&mut self) {
        self.drops.clear();
        for _ in 0..WEATHER_PARTICLE_COUNT {
            let (ox, oz) = self.random_disk_offset();
            let oy = WEATHER_BOTTOM_OFFSET
                + self.next_unit() * (WEATHER_TOP_OFFSET - WEATHER_BOTTOM_OFFSET);
            let phase = self.next_unit() * std::f32::consts::TAU;
            let sway = 0.55 + self.next_unit() * 0.65;
            self.drops.push(WeatherDrop {
                position: [ox, oy, oz],
                speed: 20.0,
                phase,
                sway,
            });
        }
    }

    fn reseed_around_camera(&mut self) {
        let [cx, cy, cz] = self.camera;
        let snow = self.kind == PrecipitationKind::Snow;
        for idx in 0..self.drops.len() {
            let (ox, oz) = self.random_disk_offset();
            let oy = WEATHER_BOTTOM_OFFSET
                + self.next_unit() * (WEATHER_TOP_OFFSET - WEATHER_BOTTOM_OFFSET);
            let speed = if snow {
                1.8 + self.next_unit() * 1.4
            } else {
                18.0 + self.next_unit() * 6.0
            };
            self.drops[idx].position = [cx + ox, cy + oy, cz + oz];
            self.drops[idx].speed = speed;
        }
    }

    fn random_disk_offset(&mut self) -> (f32, f32) {
        let angle = self.next_unit() * std::f32::consts::TAU;
        let radius = self.next_unit().sqrt() * WEATHER_RADIUS;
        (angle.cos() * radius, angle.sin() * radius)
    }

    fn next_unit(&mut self) -> f32 {
        self.rng = self
            .rng
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.rng >> 40) as u32) as f32 / ((1u32 << 24) as f32)
    }
}

pub(crate) struct WeatherRenderer {
    sim: WeatherSimulation,
    node: Option<Gd<MultiMeshInstance3D>>,
    multimesh: Option<Gd<MultiMesh>>,
    admitted: bool,
    visible: bool,
}

impl Default for WeatherRenderer {
    fn default() -> Self {
        Self {
            sim: WeatherSimulation::default(),
            node: None,
            multimesh: None,
            admitted: false,
            visible: false,
        }
    }
}

impl WeatherRenderer {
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
        multimesh.set_instance_count(WEATHER_PARTICLE_COUNT as i32);
        multimesh.set_visible_instance_count(0);

        let mut instance = MultiMeshInstance3D::new_alloc();
        instance.set_name("WeatherPrecipitation");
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
        if !frame_admitted(frame) {
            self.admitted = false;
            self.sim.reset();
            self.hide();
            return;
        }
        self.admitted = true;
        for family in frame.families() {
            match family.records() {
                FamilyRecords::WorldUi(records) => {
                    for record in records.iter().rev() {
                        if let WorldUiView::Environment(environment) = record.view() {
                            let state = environment.world();
                            self.sim.set_conditions(
                                state.weather(),
                                state.season(),
                                state.temperature(),
                                environment.dimension(),
                            );
                            break;
                        }
                    }
                }
                FamilyRecords::PlayerView(records) => {
                    if let Some(view) = records.last()
                        && let Some(pose) = extract_camera_pose(view)
                    {
                        self.sim.set_camera(pose.position);
                    }
                }
                _ => {}
            }
        }
    }

    pub(crate) fn step(&mut self, dt: f32) -> f32 {
        if !self.admitted {
            return 0.0;
        }
        self.sim.step(dt);
        self.sync_multimesh();
        self.sim.thunder_flash()
    }

    pub(crate) fn reset(&mut self) {
        self.admitted = false;
        self.sim.reset();
        self.hide();
    }

    pub(crate) fn deactivate(&mut self) {
        self.admitted = false;
        self.visible = false;
        self.sim.reset();
        self.multimesh = None;
        if let Some(mut node) = self.node.take() {
            node.queue_free();
        }
    }

    fn hide(&mut self) {
        if !self.visible {
            return;
        }
        if let Some(mm) = self.multimesh.as_mut() {
            mm.set_visible_instance_count(0);
        }
        if let Some(node) = self.node.as_mut() {
            node.set_visible(false);
        }
        self.visible = false;
    }

    fn sync_multimesh(&mut self) {
        let instances = self.sim.instances();
        let Some(mm) = self.multimesh.as_mut() else {
            return;
        };
        let Some(node) = self.node.as_mut() else {
            return;
        };
        if instances.is_empty() {
            if self.visible {
                mm.set_visible_instance_count(0);
                node.set_visible(false);
                self.visible = false;
            }
            return;
        }
        let count = instances.len().min(WEATHER_PARTICLE_COUNT);
        for (index, item) in instances.iter().take(count).enumerate() {
            let rotation = Basis::from_euler(
                godot::builtin::EulerOrder::YXZ,
                Vector3::new(item.pitch, item.yaw, 0.0),
            );
            let basis = rotation.scaled(Vector3::from_array(item.scale));
            let transform = Transform3D::new(basis, Vector3::from_array(item.position));
            mm.set_instance_transform(index as i32, transform);
            mm.set_instance_color(
                index as i32,
                Color::from_rgba(item.color[0], item.color[1], item.color[2], item.color[3]),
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
