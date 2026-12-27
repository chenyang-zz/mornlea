use std::collections::{BTreeMap, BTreeSet, HashMap};

use ::client::contracts::FamilyOperation;
use ::client::presentation::frame::{
    ActorDetail, ActorDimension, ActorId, ActorKind, ActorRecord, FamilyRecords, PresentationFrame,
};
use godot::classes::{INode3D, MeshInstance3D, Node3D};
use godot::prelude::*;

use super::entities::interpolate::SmoothPose;
use super::{format_player_uuid, frame_admitted};

pub(crate) const MAX_REMOTE_PLAYERS: usize = 7;
const REMOTE_PLAYER_HALF_HEIGHT: f32 = 0.9;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RemoteEntity {
    pub player_id: String,
    pub display_name: Option<String>,
    pub dimension: i64,
    pub position: [f64; 3],
    pub yaw: f64,
    pub pitch: f64,
    pub reset: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SlotUpdate {
    Active(RemoteEntity),
    Retire,
}

#[derive(Default)]
pub(crate) struct RemotePlayerPool {
    player_slots: HashMap<String, usize>,
    display_names: HashMap<String, String>,
    last_error: String,
    last_callback_units: usize,
}

impl RemotePlayerPool {
    pub(crate) fn reset(&mut self) {
        self.player_slots.clear();
        self.display_names.clear();
        self.last_error.clear();
        self.last_callback_units = 0;
    }

    pub(crate) fn clear_presentation(&mut self) {
        self.player_slots.clear();
        self.display_names.clear();
        self.last_callback_units = 0;
    }

    pub(crate) fn active_count(&self) -> usize {
        self.player_slots.len()
    }

    pub(crate) fn last_callback_units(&self) -> usize {
        self.last_callback_units
    }

    pub(crate) fn last_error(&self) -> &str {
        &self.last_error
    }

    pub(crate) fn apply_records(
        &mut self,
        admitted: bool,
        records: &[ActorRecord],
    ) -> Result<BTreeMap<usize, SlotUpdate>, String> {
        if !admitted {
            let mut updates = BTreeMap::new();
            for &slot in self.player_slots.values() {
                updates.insert(slot, SlotUpdate::Retire);
            }
            self.clear_presentation();
            return Ok(updates);
        }
        let mut seen: BTreeSet<String> = self.player_slots.keys().cloned().collect();
        let mut changed_order: Vec<String> = Vec::new();
        let mut changed: HashMap<String, RemoteEntity> = HashMap::new();
        let mut next_names = self.display_names.clone();
        for record in records {
            if record.kind() != ActorKind::RemotePlayer {
                continue;
            }
            let ActorId::RemotePlayer(id) = record.id() else {
                continue;
            };
            let player_id = format_player_uuid(&id.bytes());
            if record.header().operation() == FamilyOperation::Remove {
                seen.remove(&player_id);
                changed.remove(&player_id);
                next_names.remove(&player_id);
                continue;
            }
            let (Some(position), Some(yaw), Some(pitch)) =
                (record.position(), record.yaw(), record.pitch())
            else {
                return Err(self.fail("the remote-player pose is incomplete"));
            };
            if !position.iter().all(|v| v.is_finite()) || !yaw.is_finite() || !pitch.is_finite() {
                return Err(self.fail("the remote-player pose is incomplete"));
            }
            seen.insert(player_id.clone());
            if seen.len() > MAX_REMOTE_PLAYERS {
                return Err(self.fail("the remote-player updates exceed the pool capacity"));
            }
            let dimension = match record.dimension() {
                ActorDimension::Known(known) => i64::from(known.get()),
                ActorDimension::DropRaw(raw) => i64::from(*raw),
            };
            let (incoming_name, reset) = match record.detail() {
                Some(ActorDetail::RemotePlayer {
                    display_name,
                    reset,
                }) => (
                    display_name.as_ref().map(|text| text.as_str().to_owned()),
                    reset.unwrap_or(false),
                ),
                _ => (None, false),
            };
            if let Some(name) = incoming_name {
                next_names.insert(player_id.clone(), name);
            }
            let display_name = next_names.get(&player_id).cloned();
            if !changed.contains_key(&player_id) {
                changed_order.push(player_id.clone());
            }
            changed.insert(
                player_id.clone(),
                RemoteEntity {
                    player_id,
                    display_name,
                    dimension,
                    position,
                    yaw,
                    pitch,
                    reset,
                },
            );
        }
        let mut next_slots: HashMap<String, usize> = self
            .player_slots
            .iter()
            .filter(|(player_id, _)| seen.contains(*player_id))
            .map(|(player_id, &slot)| (player_id.clone(), slot))
            .collect();
        let mut used: BTreeSet<usize> = next_slots.values().copied().collect();
        let mut free_slots: Vec<usize> = (0..MAX_REMOTE_PLAYERS)
            .filter(|idx| !used.contains(idx))
            .collect();
        let mut updates = BTreeMap::new();
        for player_id in changed_order {
            let Some(entity) = changed.remove(&player_id) else {
                continue;
            };
            let slot = if let Some(&existing) = next_slots.get(&entity.player_id) {
                existing
            } else {
                let assigned = free_slots.remove(0);
                used.insert(assigned);
                next_slots.insert(entity.player_id.clone(), assigned);
                assigned
            };
            updates.insert(slot, SlotUpdate::Active(entity));
        }
        for &old_slot in self.player_slots.values() {
            if !used.contains(&old_slot) {
                updates.insert(old_slot, SlotUpdate::Retire);
            }
        }
        self.player_slots = next_slots;
        self.display_names = next_names;
        self.last_callback_units = updates.len();
        self.last_error.clear();
        Ok(updates)
    }

    fn fail(&mut self, message: &str) -> String {
        self.last_error.clear();
        self.last_error.push_str(message);
        message.to_string()
    }
}

#[derive(GodotClass)]
#[class(base=Node3D)]
pub(crate) struct MornleaRemotePlayers {
    slots: Vec<Gd<MeshInstance3D>>,
    slot_poses: Vec<Option<SmoothPose>>,
    pool: RemotePlayerPool,
    epoch: i64,
    #[base]
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for MornleaRemotePlayers {
    fn init(base: Base<Node3D>) -> Self {
        Self {
            slots: Vec::new(),
            slot_poses: vec![None; MAX_REMOTE_PLAYERS],
            pool: RemotePlayerPool::default(),
            epoch: 0,
            base,
        }
    }

    fn ready(&mut self) {
        self.slots.clear();
        for index in 0..MAX_REMOTE_PLAYERS {
            let name = format!("Player{index}");
            if let Some(slot) = self.base().try_get_node_as::<MeshInstance3D>(name.as_str()) {
                self.slots.push(slot);
            }
        }
        self.pool.reset();
        self.clear_slots();
    }

    fn process(&mut self, delta: f64) {
        let dt = delta as f32;
        for (slot, pose_opt) in self.slots.iter_mut().zip(self.slot_poses.iter_mut()) {
            let Some(pose) = pose_opt.as_mut() else {
                continue;
            };
            pose.step(dt);
            slot.set_position(Vector3::new(
                pose.current_pos[0],
                pose.current_pos[1] + REMOTE_PLAYER_HALF_HEIGHT,
                pose.current_pos[2],
            ));
            slot.set_rotation(Vector3::new(0.0, pose.current_yaw, 0.0));
        }
    }
}

#[godot_api]
impl MornleaRemotePlayers {
    #[func]
    fn validate_pool(&self) -> GString {
        match self.check_pool() {
            Ok(()) => GString::new(),
            Err(err) => GString::from(err),
        }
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
    fn active_count(&self) -> i64 {
        self.pool.active_count() as i64
    }

    #[func]
    fn last_callback_units(&self) -> i64 {
        self.pool.last_callback_units() as i64
    }

    #[func]
    fn last_error(&self) -> GString {
        GString::from(self.pool.last_error())
    }
}

impl MornleaRemotePlayers {
    pub(crate) fn check_pool(&self) -> Result<(), &'static str> {
        if self.slots.len() == MAX_REMOTE_PLAYERS {
            Ok(())
        } else {
            Err("the remote-player pool is incomplete")
        }
    }

    pub(crate) fn reset(&mut self, epoch: i64) {
        self.clear_slots();
        self.pool.reset();
        self.epoch = epoch;
    }

    pub(crate) fn deactivate(&mut self) {
        self.reset(0);
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) -> Result<(), String> {
        if let Err(err) = self.check_pool() {
            return Err(self.pool.fail(err));
        }
        let admitted = frame_admitted(frame);
        let records = frame
            .families()
            .iter()
            .find_map(|family| match family.records() {
                FamilyRecords::Actors(items) => Some(items.as_slice()),
                _ => None,
            })
            .unwrap_or(&[]);
        let updates = self.pool.apply_records(admitted, records)?;
        for (slot_index, update) in updates {
            let slot = &mut self.slots[slot_index];
            match update {
                SlotUpdate::Retire => {
                    self.slot_poses[slot_index] = None;
                    slot.set_visible(false);
                    slot.set_meta("mornlea_player_id", &Variant::from(GString::new()));
                    slot.set_meta("mornlea_dimension", &Variant::from(-1_i64));
                }
                SlotUpdate::Active(entity) => {
                    let target_pos = [
                        entity.position[0] as f32,
                        entity.position[1] as f32,
                        entity.position[2] as f32,
                    ];
                    let yaw = entity.yaw as f32;
                    let pitch = entity.pitch as f32;
                    let pose = match self.slot_poses[slot_index].as_mut() {
                        Some(existing) => {
                            existing.apply_target(target_pos, yaw, pitch, None, entity.reset);
                            *existing
                        }
                        None => {
                            let created = SmoothPose::spawned(target_pos, yaw, pitch);
                            self.slot_poses[slot_index] = Some(created);
                            created
                        }
                    };
                    slot.set_position(Vector3::new(
                        pose.current_pos[0],
                        pose.current_pos[1] + REMOTE_PLAYER_HALF_HEIGHT,
                        pose.current_pos[2],
                    ));
                    slot.set_rotation(Vector3::new(0.0, pose.current_yaw, 0.0));
                    slot.set_visible(true);
                    slot.set_meta(
                        "mornlea_player_id",
                        &Variant::from(GString::from(entity.player_id.as_str())),
                    );
                    slot.set_meta("mornlea_dimension", &Variant::from(entity.dimension));
                }
            }
        }
        Ok(())
    }

    fn clear_slots(&mut self) {
        self.slot_poses.fill(None);
        for slot in &mut self.slots {
            slot.set_visible(false);
            slot.set_meta("mornlea_player_id", &Variant::from(GString::new()));
            slot.set_meta("mornlea_dimension", &Variant::from(-1_i64));
        }
    }
}
