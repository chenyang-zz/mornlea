use super::*;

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

pub(super) fn emit_passives(
    view_list: &mut [SessionView],
    observers: &[Observer],
    visibilities: &[Visibility],
    inputs: &WorldInputs<'_>,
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
        for (id, kind, index) in &inputs.entities.passives {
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
                kind: *kind,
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
        for (id, _, index) in &inputs.entities.passives {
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
    }
}

pub(super) fn emit_falling_blocks(
    view_list: &mut [SessionView],
    observers: &[Observer],
    visibilities: &[Visibility],
    falling_blocks: &[FallingBlockRecord],
    tick: u64,
    events: &mut Vec<RoutedEvent>,
) {
    for ((observer, view), visibility) in
        observers.iter().zip(view_list.iter_mut()).zip(visibilities)
    {
        let despawns: Vec<FallingBlockId> = view
            .visible_falling_blocks
            .difference(&visibility.falling_blocks)
            .copied()
            .collect();
        for group in despawns.chunks(FALLING_BLOCK_BATCH_CAP) {
            if let Ok(batch) = FallingBlockDespawn::try_new(FallingBlockDespawnParts {
                server_tick: tick,
                ids: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::FallingBlockDespawn(batch),
                ));
            }
        }
        let mut spawns = Vec::new();
        for record in falling_blocks {
            if !visibility.falling_blocks.contains(&record.id)
                || view.visible_falling_blocks.contains(&record.id)
            {
                continue;
            }
            if let Ok(spawn_record) =
                FallingBlockSpawnRecord::try_new(FallingBlockSpawnRecordParts {
                    id: record.id,
                    block_state: record.block_state,
                    dimension: record.dimension,
                    position: record.position,
                    velocity: record.velocity,
                })
            {
                spawns.push(spawn_record);
            }
        }
        spawns.sort_by_key(|record| record.id());
        for group in spawns.chunks(FALLING_BLOCK_BATCH_CAP) {
            if let Ok(batch) = FallingBlockSpawn::try_new(FallingBlockSpawnParts {
                server_tick: tick,
                spawns: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::FallingBlockSpawn(batch),
                ));
            }
        }
        let mut states = Vec::new();
        for record in falling_blocks {
            if !view.visible_falling_blocks.contains(&record.id)
                || !visibility.falling_blocks.contains(&record.id)
            {
                continue;
            }
            states.push(FallingBlockStateRecord::new(FallingBlockStateRecordParts {
                id: record.id,
                position: record.position,
                velocity: record.velocity,
            }));
        }
        states.sort_by_key(|record| record.id());
        for group in states.chunks(FALLING_BLOCK_BATCH_CAP) {
            if let Ok(batch) = FallingBlockState::try_new(FallingBlockStateParts {
                server_tick: tick,
                states: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::FallingBlockState(batch),
                ));
            }
        }
    }
}

pub(super) fn emit_primed_tnts(
    view_list: &mut [SessionView],
    observers: &[Observer],
    visibilities: &[Visibility],
    primed_tnts: &[PrimedTntRecord],
    tick: u64,
    events: &mut Vec<RoutedEvent>,
) {
    for ((observer, view), visibility) in
        observers.iter().zip(view_list.iter_mut()).zip(visibilities)
    {
        let despawns: Vec<PrimedTntId> = view
            .visible_primed_tnts
            .difference(&visibility.primed_tnts)
            .copied()
            .collect();
        for group in despawns.chunks(PRIMED_TNT_BATCH_CAP) {
            if let Ok(batch) = PrimedTntDespawn::try_new(PrimedTntDespawnParts {
                server_tick: tick,
                ids: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::PrimedTntDespawn(batch),
                ));
            }
        }
        let mut spawns = Vec::new();
        for record in primed_tnts {
            if !visibility.primed_tnts.contains(&record.id)
                || view.visible_primed_tnts.contains(&record.id)
            {
                continue;
            }
            spawns.push(PrimedTntSpawnRecord::new(PrimedTntSpawnRecordParts {
                id: record.id,
                dimension: record.dimension,
                position: record.position,
                velocity: record.velocity,
                fuse: record.fuse,
            }));
        }
        spawns.sort_by_key(|record| record.id());
        for group in spawns.chunks(PRIMED_TNT_BATCH_CAP) {
            if let Ok(batch) = PrimedTntSpawn::try_new(PrimedTntSpawnParts {
                server_tick: tick,
                spawns: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::PrimedTntSpawn(batch),
                ));
            }
        }
        let mut states = Vec::new();
        for record in primed_tnts {
            if !view.visible_primed_tnts.contains(&record.id)
                || !visibility.primed_tnts.contains(&record.id)
            {
                continue;
            }
            states.push(PrimedTntStateRecord::new(PrimedTntStateRecordParts {
                id: record.id,
                position: record.position,
                velocity: record.velocity,
                fuse: record.fuse,
            }));
        }
        states.sort_by_key(|record| record.id());
        for group in states.chunks(PRIMED_TNT_BATCH_CAP) {
            if let Ok(batch) = PrimedTntState::try_new(PrimedTntStateParts {
                server_tick: tick,
                states: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::PrimedTntState(batch),
                ));
            }
        }
    }
}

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
                upserts.push(drop.clone());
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
