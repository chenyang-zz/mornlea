use super::*;

/// Hostile despawn, spawn and survivor state batches split at the
/// mob wire cap, with the exact body, kind and health of each record.
pub(super) fn emit_hostiles(
    view_list: &mut [SessionView],
    observers: &[Observer],
    visibilities: &[Visibility],
    inputs: &WorldInputs<'_>,
    events: &mut Vec<RoutedEvent>,
) {
    for ((observer, view), visibility) in
        observers.iter().zip(view_list.iter_mut()).zip(visibilities)
    {
        let despawns: Vec<HostileId> = view
            .visible_hostiles
            .difference(&visibility.hostiles)
            .copied()
            .collect();
        for group in despawns.chunks(MOB_BATCH_CAP) {
            if let Ok(batch) = HostileDespawn::try_new(HostileDespawnParts {
                server_tick: inputs.tick,
                ids: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::HostileDespawn(batch),
                ));
            }
        }
        let mut spawns = Vec::new();
        for (id, kind, index) in &inputs.entities.hostiles {
            if !visibility.hostiles.contains(id) || view.visible_hostiles.contains(id) {
                continue;
            }
            let actor = &inputs.actors[*index];
            if let Ok(record) = HostileSpawnRecord::try_new(HostileSpawnRecordParts {
                id: *id,
                dimension: actor.dimension,
                position: actor.motion.position(),
                yaw: actor.look.yaw(),
                health: actor.survival.health(),
                kind: *kind,
            }) {
                spawns.push(record);
            }
        }
        for group in spawns.chunks(MOB_BATCH_CAP) {
            if let Ok(batch) = HostileSpawn::try_new(HostileSpawnParts {
                server_tick: inputs.tick,
                spawns: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::HostileSpawn(batch),
                ));
            }
        }
        let mut states = Vec::new();
        for (id, kind, index) in &inputs.entities.hostiles {
            if !view.visible_hostiles.contains(id) || !visibility.hostiles.contains(id) {
                continue;
            }
            let actor = &inputs.actors[*index];
            if let Ok(record) = HostileStateRecord::try_new(HostileStateRecordParts {
                id: *id,
                position: actor.motion.position(),
                velocity: actor.motion.velocity(),
                yaw: actor.look.yaw(),
                health: actor.survival.health(),
                kind: *kind,
            }) {
                states.push(record);
            }
        }
        for group in states.chunks(MOB_BATCH_CAP) {
            if let Ok(batch) = HostileState::try_new(HostileStateParts {
                server_tick: inputs.tick,
                states: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::HostileState(batch),
                ));
            }
        }
    }
}

/// Passive despawn, spawn and survivor state batches. Grazing is
/// the transient observation the actor runtime carries; despawns publish the
/// died reason for resident death-settlement removals and the vanished reason
/// otherwise (live view exit, missing actor, or quiet movement termination).
pub(super) fn emit_passives(
    view_list: &mut [SessionView],
    observers: &[Observer],
    visibilities: &[Visibility],
    inputs: &WorldInputs<'_>,
    state: &AuthorityState,
    events: &mut Vec<RoutedEvent>,
) {
    for ((observer, view), visibility) in
        observers.iter().zip(view_list.iter_mut()).zip(visibilities)
    {
        let despawns: Vec<PassiveDespawnRecord> = view
            .visible_passives
            .difference(&visibility.passives)
            .copied()
            .map(|id| {
                let reason = if inputs.passive_deaths.contains(&id) {
                    PassiveDespawnReason::Died
                } else {
                    PassiveDespawnReason::Vanished
                };
                PassiveDespawnRecord::new(id, reason)
            })
            .collect();
        for group in despawns.chunks(MOB_BATCH_CAP) {
            if let Ok(batch) = PassiveDespawn::try_new(PassiveDespawnParts {
                server_tick: inputs.tick,
                despawns: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::PassiveDespawn(batch),
                ));
            }
        }
        let mut spawns = Vec::new();
        for (id, index) in &inputs.entities.passives {
            if !visibility.passives.contains(id) || view.visible_passives.contains(id) {
                continue;
            }
            let actor = &inputs.actors[*index];
            if let Ok(record) = PassiveSpawnRecord::try_new(PassiveSpawnRecordParts {
                id: *id,
                dimension: actor.dimension,
                position: actor.motion.position(),
                yaw: actor.look.yaw(),
                health: actor.survival.health(),
            }) {
                spawns.push(record);
            }
        }
        for group in spawns.chunks(MOB_BATCH_CAP) {
            if let Ok(batch) = PassiveSpawn::try_new(PassiveSpawnParts {
                server_tick: inputs.tick,
                spawns: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::PassiveSpawn(batch),
                ));
            }
        }
        let mut states = Vec::new();
        for (id, index) in &inputs.entities.passives {
            if !view.visible_passives.contains(id) || !visibility.passives.contains(id) {
                continue;
            }
            let actor = &inputs.actors[*index];
            if let Ok(record) = PassiveStateRecord::try_new(PassiveStateRecordParts {
                id: *id,
                position: actor.motion.position(),
                velocity: actor.motion.velocity(),
                yaw: actor.look.yaw(),
                health: actor.survival.health(),
                grazing: state.resident_grazing(*id),
            }) {
                states.push(record);
            }
        }
        for group in states.chunks(MOB_BATCH_CAP) {
            if let Ok(batch) = PassiveState::try_new(PassiveStateParts {
                server_tick: inputs.tick,
                states: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::PassiveState(batch),
                ));
            }
        }
    }
}

/// Projectile despawn, spawn and survivor state batches split at
/// the projectile wire cap, carrying the exact flight values.
pub(super) fn emit_projectiles(
    view_list: &mut [SessionView],
    observers: &[Observer],
    visibilities: &[Visibility],
    projectiles: &[ProjectileRecord],
    tick: u64,
    events: &mut Vec<RoutedEvent>,
) {
    for ((observer, view), visibility) in
        observers.iter().zip(view_list.iter_mut()).zip(visibilities)
    {
        let despawns: Vec<ProjectileId> = view
            .visible_projectiles
            .difference(&visibility.projectiles)
            .copied()
            .collect();
        for group in despawns.chunks(PROJECTILE_BATCH_CAP) {
            if let Ok(batch) = ProjectileDespawn::try_new(ProjectileDespawnParts {
                server_tick: tick,
                ids: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::ProjectileDespawn(batch),
                ));
            }
        }
        let mut spawns = Vec::new();
        for record in projectiles {
            if !visibility.projectiles.contains(&record.id)
                || view.visible_projectiles.contains(&record.id)
            {
                continue;
            }
            spawns.push(ProjectileSpawnRecord::new(ProjectileSpawnRecordParts {
                id: record.id,
                kind: record.kind,
                dimension: record.dimension,
                position: record.position,
                velocity: record.velocity,
            }));
        }
        spawns.sort_by_key(|record| record.id());
        for group in spawns.chunks(PROJECTILE_BATCH_CAP) {
            if let Ok(batch) = ProjectileSpawn::try_new(ProjectileSpawnParts {
                server_tick: tick,
                spawns: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::ProjectileSpawn(batch),
                ));
            }
        }
        let mut states = Vec::new();
        for record in projectiles {
            if !view.visible_projectiles.contains(&record.id)
                || !visibility.projectiles.contains(&record.id)
            {
                continue;
            }
            states.push(ProjectileStateRecord::new(ProjectileStateRecordParts {
                id: record.id,
                position: record.position,
            }));
        }
        states.sort_by_key(|record| record.id());
        for group in states.chunks(PROJECTILE_BATCH_CAP) {
            if let Ok(batch) = ProjectileState::try_new(ProjectileStateParts {
                server_tick: tick,
                states: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::ProjectileState(batch),
                ));
            }
        }
        // The earlier admitted set survives projection; exact frame admission
        // owns each departure and arrival independently of this desired set.
    }
}

/// Item-drop upserts for newly visible or changed stacks and the
/// removes batch for the ones that left, both split at the drop wire cap.
/// Removes precede changed/new upserts as in the source server. The mirror
/// compares only the complete wire value, so lifecycle counters stay quiet.
pub(super) fn emit_drops(
    view_list: &mut [SessionView],
    observers: &[Observer],
    visibilities: &[Visibility],
    drops: &[ItemDrop],
    tick: u64,
    events: &mut Vec<RoutedEvent>,
) {
    for ((observer, view), visibility) in
        observers.iter().zip(view_list.iter_mut()).zip(visibilities)
    {
        let mut upserts = Vec::new();
        for drop in drops {
            if visibility.drops.contains(&drop.id())
                && view.visible_drops.get(&drop.id()) != Some(drop)
            {
                upserts.push(*drop);
            }
        }
        upserts.sort_by_key(|drop| drop.id());
        let removes: Vec<domain::DropId> = view
            .visible_drops
            .keys()
            .filter(|id| !visibility.drops.contains(id))
            .copied()
            .collect();
        for group in removes.chunks(DROP_BATCH_CAP) {
            if let Ok(batch) = ItemDropRemoves::try_new(ItemDropRemovesParts {
                server_tick: tick,
                ids: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::ItemDropRemoves(batch),
                ));
            }
        }
        for group in upserts.chunks(DROP_BATCH_CAP) {
            if let Ok(batch) = ItemDropUpserts::try_new(ItemDropUpsertsParts {
                server_tick: tick,
                drops: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::ItemDropUpserts(batch),
                ));
            }
        }
    }
}
