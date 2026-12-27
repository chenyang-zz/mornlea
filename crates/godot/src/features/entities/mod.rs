use std::collections::HashMap;

use ::client::contracts::FamilyOperation;
use ::client::presentation::frame::{
    ActorDetail, ActorId, ActorKind, ActorRecord, FamilyRecords, PresentationFrame,
};
use godot::classes::{INode3D, Node3D};
use godot::prelude::*;

use crate::features::camera::extract_camera_pose;
use crate::features::{format_player_uuid, frame_admitted};
use crate::hud::attack::ray_hits_aabb_within;

pub(crate) mod companions;
pub(crate) mod drops;
pub(crate) mod interpolate;
pub(crate) mod mobs;
pub(crate) mod name_tags;
pub(crate) mod projectiles;

#[cfg(test)]
mod tests;

use companions::{CompanionEvent, CompanionPoolState, CompanionVisuals};
use drops::{DropPoolState, DropVisuals};
use interpolate::{SmoothPose, actor_dimension_i64, finite_angle, finite_pos};
use mobs::{MobPoolState, MobVisuals};
use name_tags::{NameTagKey, NameTagPoolState, NameTagVisuals};
use projectiles::{ProjectilePoolState, ProjectileVisuals};

#[derive(Clone, Debug)]
struct RemoteTagTrack {
    dimension: i64,
    pose: SmoothPose,
}

#[derive(Default)]
pub(crate) struct EntityPresentationState {
    pub mobs: MobPoolState,
    pub companions: CompanionPoolState,
    pub drops: DropPoolState,
    pub projectiles: ProjectilePoolState,
    pub name_tags: NameTagPoolState,
    remote_tracks: HashMap<String, RemoteTagTrack>,
    viewer_pos: [f32; 3],
    viewer_dimension: Option<i64>,
    has_viewer_pos: bool,
}

impl EntityPresentationState {
    pub(crate) fn clear(&mut self) {
        self.mobs.clear();
        self.companions.clear();
        self.drops.clear();
        self.projectiles.clear();
        self.name_tags.clear();
        self.remote_tracks.clear();
        self.viewer_pos = [0.0; 3];
        self.viewer_dimension = None;
        self.has_viewer_pos = false;
    }

    pub(crate) fn viewer_pos(&self) -> [f32; 3] {
        self.viewer_pos
    }

    pub(crate) fn viewer_dimension(&self) -> Option<i64> {
        self.viewer_dimension
    }

    pub(crate) fn has_living_target_along_ray(
        &self,
        eye: [f32; 3],
        dir: [f32; 3],
        max_dist: f32,
    ) -> bool {
        let Some(dim) = self.viewer_dimension else {
            return false;
        };
        let hits = |pos, hw, h| ray_hits_aabb_within(eye, dir, pos, hw, h, max_dist).is_some();
        self.mobs.hostiles().iter().any(|(_, e)| {
            e.dimension == dim
                && e.health > 0
                && hits(e.pose.current_pos, 0.3, e.archetype.height())
        }) || self.mobs.passives().iter().any(|(_, e)| {
            e.dimension == dim && e.health != Some(0) && hits(e.pose.current_pos, 0.45, 1.4)
        }) || self
            .remote_tracks
            .values()
            .any(|t| t.dimension == dim && hits(t.pose.current_pos, 0.3, 1.8))
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) -> Result<(), String> {
        if !frame_admitted(frame) {
            self.clear();
            return Ok(());
        }
        for family in frame.families() {
            match family.records() {
                FamilyRecords::PlayerView(items) => {
                    if let Some(record) = items.first()
                        && let Some(pose) = extract_camera_pose(record)
                    {
                        self.viewer_pos = pose.position;
                        self.has_viewer_pos = true;
                    }
                }
                FamilyRecords::Terrain(items) => {
                    if let Some(record) = items
                        .iter()
                        .rev()
                        .find(|r| r.header().operation() == FamilyOperation::Upsert)
                        .or_else(|| items.last())
                    {
                        self.viewer_dimension = Some(i64::from(record.dimension().get()));
                    }
                }
                _ => {}
            }
        }
        let mut first_error = None;
        for family in frame.families() {
            if let FamilyRecords::Actors(records) = family.records()
                && let Err(err) = self.apply_actor_records(records)
                && first_error.is_none()
            {
                first_error = Some(err);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    pub(crate) fn apply_actor_records(&mut self, records: &[ActorRecord]) -> Result<(), String> {
        let mut first_error = None;
        for record in records {
            match record.kind() {
                ActorKind::Hostile | ActorKind::Passive => self.mobs.apply_record(record),
                ActorKind::Companion => {
                    if let Some(event) = self.companions.apply_record(record) {
                        match event {
                            CompanionEvent::Upserted {
                                key,
                                name,
                                dimension,
                                pos,
                            } => {
                                self.name_tags.upsert(
                                    NameTagKey::Companion(key),
                                    name,
                                    dimension,
                                    pos,
                                );
                            }
                            CompanionEvent::Removed { key } => {
                                self.name_tags.remove(&NameTagKey::Companion(key));
                            }
                        }
                    }
                }
                ActorKind::Drop => self.drops.apply_record(record),
                ActorKind::Projectile => {
                    if let Err(err) = self.projectiles.apply_record(record)
                        && first_error.is_none()
                    {
                        first_error = Some(err.to_string());
                    }
                }
                ActorKind::RemotePlayer => self.apply_remote_player_tag(record),
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn apply_remote_player_tag(&mut self, record: &ActorRecord) {
        let ActorId::RemotePlayer(id) = *record.id() else {
            return;
        };
        let key = format_player_uuid(&id.bytes());
        if record.header().operation() == FamilyOperation::Remove {
            self.remote_tracks.remove(&key);
            self.name_tags.remove(&NameTagKey::RemotePlayer(key));
            return;
        }
        let Some(pos) = record.position().and_then(finite_pos) else {
            return;
        };
        let yaw = finite_angle(record.yaw());
        let pitch = finite_angle(record.pitch());
        let dimension = actor_dimension_i64(record.dimension());
        let (display_name, reset) = match record.detail() {
            Some(ActorDetail::RemotePlayer {
                display_name,
                reset,
            }) => (
                display_name.as_ref().map(|text| text.as_str().to_owned()),
                reset.unwrap_or(false),
            ),
            _ => (None, false),
        };
        let current_pos = match self.remote_tracks.get_mut(&key) {
            Some(track) => {
                track.dimension = dimension;
                track.pose.apply_target(pos, yaw, pitch, None, reset);
                track.pose.current_pos
            }
            None => {
                let pose = SmoothPose::spawned(pos, yaw, pitch);
                self.remote_tracks
                    .insert(key.clone(), RemoteTagTrack { dimension, pose });
                pos
            }
        };
        self.name_tags.upsert(
            NameTagKey::RemotePlayer(key),
            display_name,
            dimension,
            current_pos,
        );
    }

    pub(crate) fn step(&mut self, dt: f32) {
        self.mobs.step(dt);
        self.companions.step(dt);
        self.drops.step(dt);
        self.projectiles.step(dt);
        for (_, companion) in self.companions.pool().iter() {
            self.name_tags.update_position(
                &NameTagKey::Companion(companion.key.clone()),
                companion.dimension,
                companion.pose.current_pos,
            );
        }
        for (key, track) in &mut self.remote_tracks {
            track.pose.step(dt);
            self.name_tags.update_position(
                &NameTagKey::RemotePlayer(key.clone()),
                track.dimension,
                track.pose.current_pos,
            );
        }
    }
}

struct EntityVisualSet {
    mobs: MobVisuals,
    companions: CompanionVisuals,
    drops: DropVisuals,
    projectiles: ProjectileVisuals,
    name_tags: NameTagVisuals,
}

impl EntityVisualSet {
    fn new(parent: &mut Node3D) -> Self {
        Self {
            mobs: MobVisuals::new(parent),
            companions: CompanionVisuals::new(parent),
            drops: DropVisuals::new(parent),
            projectiles: ProjectileVisuals::new(parent),
            name_tags: NameTagVisuals::new(parent),
        }
    }

    fn hide_all(&mut self) {
        self.mobs.hide_all();
        self.companions.hide_all();
        self.drops.hide_all();
        self.projectiles.hide_all();
        self.name_tags.hide_all();
    }

    fn sync(&mut self, state: &EntityPresentationState) {
        let dim = state.viewer_dimension();
        self.mobs.sync(&state.mobs, dim);
        self.companions.sync(&state.companions, dim);
        self.drops.sync(&state.drops, dim);
        self.projectiles.sync(&state.projectiles, dim);
        self.name_tags
            .sync(&state.name_tags, state.viewer_pos(), dim);
    }
}

#[derive(GodotClass)]
#[class(base=Node3D)]
pub(crate) struct MornleaEntityPresentation {
    state: EntityPresentationState,
    visuals: Option<EntityVisualSet>,
    active: bool,
    epoch: i64,
    #[base]
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for MornleaEntityPresentation {
    fn init(base: Base<Node3D>) -> Self {
        Self {
            state: EntityPresentationState::default(),
            visuals: None,
            active: false,
            epoch: 0,
            base,
        }
    }

    fn ready(&mut self) {
        self.ensure_visuals();
    }

    fn exit_tree(&mut self) {
        self.active = false;
        self.visuals = None;
    }

    fn process(&mut self, delta: f64) {
        if !self.active {
            return;
        }
        self.refresh_camera_position();
        self.state.step(delta as f32);
        if let Some(visuals) = self.visuals.as_mut() {
            visuals.sync(&self.state);
        }
    }
}

impl MornleaEntityPresentation {
    fn ensure_visuals(&mut self) {
        if self.visuals.is_some() {
            return;
        }
        let visuals = {
            let mut root = self.base_mut();
            EntityVisualSet::new(&mut root)
        };
        self.visuals = Some(visuals);
    }

    fn refresh_camera_position(&mut self) {
        if let Some(camera) = self
            .base()
            .get_viewport()
            .and_then(|viewport| viewport.get_camera_3d())
        {
            let pos = camera.get_global_position();
            if pos.x.is_finite() && pos.y.is_finite() && pos.z.is_finite() {
                self.state.viewer_pos = [pos.x, pos.y, pos.z];
                self.state.has_viewer_pos = true;
            }
        }
    }

    pub(crate) fn reset(&mut self, epoch: i64) {
        self.ensure_visuals();
        self.epoch = epoch;
        self.active = true;
        self.state.clear();
        if let Some(visuals) = self.visuals.as_mut() {
            visuals.hide_all();
        }
    }

    pub(crate) fn deactivate(&mut self) {
        self.active = false;
        self.epoch = 0;
        self.state.clear();
        if let Some(visuals) = self.visuals.as_mut() {
            visuals.hide_all();
        }
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) -> Result<(), String> {
        self.ensure_visuals();
        let result = self.state.apply_frame(frame);
        if !self.state.has_viewer_pos {
            self.refresh_camera_position();
        }
        if let Some(visuals) = self.visuals.as_mut() {
            visuals.sync(&self.state);
        }
        result
    }

    pub(crate) fn has_living_target_along_ray(
        &self,
        eye: [f32; 3],
        dir: [f32; 3],
        max_dist: f32,
    ) -> bool {
        self.active && self.state.has_living_target_along_ray(eye, dir, max_dist)
    }
}

#[cfg(test)]
mod living_target_tests {
    use ::client::contracts::{ConfirmedRevision, FamilyOperation, RecordHeader, SessionEpoch};
    use ::client::presentation::frame::{
        ActorDetail, ActorDimension, ActorId, ActorKind, ActorRecord,
    };
    use domain::{Dimension, HostileId, PassiveId, PlayerId};
    use protocol::{HOSTILE_KIND_BONE_THROWER, HOSTILE_KIND_NIGHTWALKER};

    use super::EntityPresentationState;
    use crate::hud::attack::{MELEE_REACH, look_direction};

    fn rec(
        kind: ActorKind,
        id: ActorId,
        dim: u8,
        pos: [f64; 3],
        detail: Option<ActorDetail>,
    ) -> ActorRecord {
        let h = RecordHeader::try_new(
            SessionEpoch::try_new(1).unwrap(),
            ConfirmedRevision::new(1),
            Some(1),
            FamilyOperation::Upsert,
        )
        .unwrap();
        let d = ActorDimension::Known(Dimension::new(dim).unwrap());
        ActorRecord::try_new(h, kind, id, d, Some(pos), Some(0.0), None, None, detail).unwrap()
    }

    #[test]
    fn living_target_ray_filters_by_kind_range_occlusion_dimension_and_health() {
        let (eye, dir) = ([0.5, 65.62, 0.5], look_direction(0.0, 0.0));
        let mut s = EntityPresentationState::default();
        let set = |s: &mut EntityPresentationState, records: &[ActorRecord]| {
            s.clear();
            s.viewer_dimension = Some(0);
            s.apply_actor_records(records).unwrap();
        };
        let mob = |id, dim, z, archetype, health| {
            let id = ActorId::Hostile(HostileId::try_new(id).unwrap());
            rec(
                ActorKind::Hostile,
                id,
                dim,
                [0.5, 64.0, z],
                Some(ActorDetail::Hostile { archetype, health }),
            )
        };
        let cow = |id, health| {
            let id = ActorId::Passive(PassiveId::try_new(id).unwrap());
            rec(
                ActorKind::Passive,
                id,
                0,
                [0.5, 64.5, -1.8],
                Some(ActorDetail::Passive {
                    health,
                    despawn_reason: None,
                }),
            )
        };
        set(
            &mut s,
            &[
                mob(1, 0, -2.0, HOSTILE_KIND_NIGHTWALKER, 0),
                mob(2, 1, -2.0, HOSTILE_KIND_NIGHTWALKER, 20),
                mob(3, 0, -3.0, HOSTILE_KIND_BONE_THROWER, 20),
            ],
        );
        assert!(!s.has_living_target_along_ray(eye, dir, MELEE_REACH));
        s.apply_actor_records(&[mob(4, 0, -2.0, HOSTILE_KIND_BONE_THROWER, 12)])
            .unwrap();
        assert!(s.has_living_target_along_ray(eye, dir, MELEE_REACH));
        assert!(!s.has_living_target_along_ray(eye, dir, 1.5));

        set(&mut s, &[cow(10, Some(0))]);
        assert!(!s.has_living_target_along_ray(eye, dir, MELEE_REACH));
        s.apply_actor_records(&[cow(11, None)]).unwrap();
        assert!(s.has_living_target_along_ray(eye, dir, MELEE_REACH));

        let mut uuid = [0u8; 16];
        (uuid[6], uuid[8], uuid[15]) = (0x40, 0x80, 7);
        let pid = ActorId::RemotePlayer(PlayerId::try_from_bytes(uuid).unwrap());
        set(
            &mut s,
            &[rec(
                ActorKind::RemotePlayer,
                pid,
                0,
                [0.5, 64.0, -1.5],
                None,
            )],
        );
        assert!(s.has_living_target_along_ray(eye, dir, MELEE_REACH));
        s.viewer_dimension = Some(1);
        assert!(!s.has_living_target_along_ray(eye, dir, MELEE_REACH));
    }
}
