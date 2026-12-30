use domain::{
    ChunkPos, Dimension, DomainError, DropId, FiniteVec3, ItemDrop, ItemDropParts, ItemDropRemoves,
    ItemDropRemovesParts, ItemDropUpserts, ItemDropUpsertsParts, ItemStack, ProjectileDespawn,
    ProjectileDespawnParts, ProjectileId, ProjectileKind, ProjectileSpawn, ProjectileSpawnParts,
    ProjectileSpawnRecord, ProjectileSpawnRecordParts, ProjectileState, ProjectileStateParts,
    ProjectileStateRecord, ProjectileStateRecordParts,
};

fn projectile_spawn_seed() -> ProjectileSpawnRecordParts {
    ProjectileSpawnRecordParts {
        id: ProjectileId::try_new(11).expect("the identity is nonzero"),
        kind: ProjectileKind::Shard,
        dimension: Dimension::OVERWORLD,
        position: FiniteVec3::try_new([4.5, 66.0, -2.25]).expect("the pose is finite"),
        velocity: FiniteVec3::try_new([0.25, 0.0, -0.5]).expect("the velocity is finite"),
    }
}

fn projectile_state_seed() -> ProjectileStateRecordParts {
    ProjectileStateRecordParts {
        id: ProjectileId::try_new(11).expect("the identity is nonzero"),
        position: FiniteVec3::try_new([4.5, 66.0, -2.25]).expect("the pose is finite"),
    }
}

fn projectile_spawn_records(count: u64) -> Vec<ProjectileSpawnRecord> {
    (1..=count)
        .map(|n| {
            let mut parts = projectile_spawn_seed();
            parts.id = ProjectileId::try_new(n).expect("each identity is nonzero");
            ProjectileSpawnRecord::new(parts)
        })
        .collect()
}

fn projectile_state_records(count: u64) -> Vec<ProjectileStateRecord> {
    (1..=count)
        .map(|n| {
            let mut parts = projectile_state_seed();
            parts.id = ProjectileId::try_new(n).expect("each identity is nonzero");
            ProjectileStateRecord::new(parts)
        })
        .collect()
}

fn projectile_ids(count: u64) -> Vec<ProjectileId> {
    (1..=count)
        .map(|n| ProjectileId::try_new(n).expect("each identity is nonzero"))
        .collect()
}

fn drop_id_at(position: u32) -> DropId {
    let (chunk, slot) = if position < 32 {
        (ChunkPos::new(0, 0), position as u8)
    } else {
        (ChunkPos::new(1, 0), (position - 32) as u8)
    };
    DropId::try_new(0, chunk, slot, 1).expect("the slot is in range and the generation is nonzero")
}

fn item_drop_at(position: u32) -> ItemDrop {
    ItemDrop::try_new(ItemDropParts {
        id: drop_id_at(position),
        block_index: position * 3_000,
        stack: ItemStack::try_new(1, 3, 0).expect("the stack is an ordinary valid stack"),
    })
    .expect("the block index is inside the chunk")
}

#[test]
fn projectile_spawn_keeps_all_four_kind_dimension_combinations() {
    for kind in [ProjectileKind::Shard, ProjectileKind::Arrow] {
        for dimension in [Dimension::OVERWORLD, Dimension::DEPTHS] {
            let mut parts = projectile_spawn_seed();
            parts.kind = kind;
            parts.dimension = dimension;

            let record = ProjectileSpawnRecord::new(parts);

            assert_eq!(record.kind(), kind);
            assert_eq!(record.dimension(), dimension);
        }
    }
}

#[test]
fn projectile_spawn_keeps_position_and_velocity() {
    let record = ProjectileSpawnRecord::new(projectile_spawn_seed());

    assert_eq!(record.id().get(), 11);
    assert_eq!(record.kind(), ProjectileKind::Shard);
    assert_eq!(record.dimension(), Dimension::OVERWORLD);
    assert_eq!(record.position().get(), [4.5, 66.0, -2.25]);
    assert_eq!(record.velocity().get(), [0.25, 0.0, -0.5]);
}

#[test]
fn projectile_state_keeps_only_identity_and_position() {
    let record = ProjectileStateRecord::new(projectile_state_seed());

    assert_eq!(record.id().get(), 11);
    assert_eq!(record.position().get(), [4.5, 66.0, -2.25]);
}

#[test]
fn projectile_despawn_keeps_only_tick_and_ids() {
    let ids = [
        ProjectileId::try_new(4).expect("the identity is nonzero"),
        ProjectileId::try_new(9).expect("the identity is nonzero"),
    ];
    let despawns = ProjectileDespawn::try_new(ProjectileDespawnParts {
        server_tick: 21,
        ids: ids.into(),
    })
    .expect("two strictly increasing identities are admitted");

    assert_eq!(despawns.server_tick(), 21);
    assert_eq!(despawns.ids(), ids.as_slice());
}

#[test]
fn projectile_batches_reject_empty_reversed_and_duplicate_ids() {
    assert_eq!(
        ProjectileSpawn::try_new(ProjectileSpawnParts {
            server_tick: 7,
            spawns: Box::new([]),
        }),
        Err(DomainError::EmptyStateBatch)
    );
    assert_eq!(
        ProjectileState::try_new(ProjectileStateParts {
            server_tick: 7,
            states: Box::new([]),
        }),
        Err(DomainError::EmptyStateBatch)
    );
    assert_eq!(
        ProjectileDespawn::try_new(ProjectileDespawnParts {
            server_tick: 7,
            ids: Box::new([]),
        }),
        Err(DomainError::EmptyStateBatch)
    );

    let reversed_spawns = [
        ProjectileSpawnRecord::new({
            let mut parts = projectile_spawn_seed();
            parts.id = ProjectileId::try_new(2).expect("the identity is nonzero");
            parts
        }),
        ProjectileSpawnRecord::new({
            let mut parts = projectile_spawn_seed();
            parts.id = ProjectileId::try_new(1).expect("the identity is nonzero");
            parts
        }),
    ];
    assert_eq!(
        ProjectileSpawn::try_new(ProjectileSpawnParts {
            server_tick: 7,
            spawns: reversed_spawns.into(),
        }),
        Err(DomainError::InvalidStateOrder)
    );

    let duplicate_states = [
        ProjectileStateRecord::new(projectile_state_seed()),
        ProjectileStateRecord::new(projectile_state_seed()),
    ];
    assert_eq!(
        ProjectileState::try_new(ProjectileStateParts {
            server_tick: 7,
            states: duplicate_states.into(),
        }),
        Err(DomainError::InvalidStateOrder)
    );

    let reversed_ids = [
        ProjectileId::try_new(2).expect("the identity is nonzero"),
        ProjectileId::try_new(1).expect("the identity is nonzero"),
    ];
    assert_eq!(
        ProjectileDespawn::try_new(ProjectileDespawnParts {
            server_tick: 7,
            ids: reversed_ids.into(),
        }),
        Err(DomainError::InvalidStateOrder)
    );
}

#[test]
fn projectile_batches_accept_one_hundred_twenty_nine_records_beyond_one_packet() {
    let spawns = ProjectileSpawn::try_new(ProjectileSpawnParts {
        server_tick: 3,
        spawns: projectile_spawn_records(129).into(),
    })
    .expect("129 strictly increasing records are a publishable domain batch");
    assert_eq!(spawns.spawns().len(), 129);
    assert_eq!(spawns.spawns()[0], projectile_spawn_records(1)[0]);
    assert_eq!(spawns.spawns()[128], projectile_spawn_records(129)[128]);

    let states = ProjectileState::try_new(ProjectileStateParts {
        server_tick: 3,
        states: projectile_state_records(129).into(),
    })
    .expect("129 strictly increasing records are a publishable domain batch");
    assert_eq!(states.states().len(), 129);
    assert_eq!(states.states()[0], projectile_state_records(1)[0]);
    assert_eq!(states.states()[128], projectile_state_records(129)[128]);

    let despawns = ProjectileDespawn::try_new(ProjectileDespawnParts {
        server_tick: 3,
        ids: projectile_ids(129).into(),
    })
    .expect("129 strictly increasing identities are a publishable domain batch");
    assert_eq!(despawns.ids().len(), 129);
    assert_eq!(despawns.ids()[0].get(), 1);
    assert_eq!(despawns.ids()[128].get(), 129);
}

#[test]
fn projectile_records_require_checked_nonzero_identity_and_finite_vectors() {
    assert_eq!(ProjectileId::try_new(0), Err(DomainError::InvalidIdentity));

    assert_eq!(
        FiniteVec3::try_new([f32::NAN, 66.0, 0.0]),
        Err(DomainError::NonFiniteValue)
    );
    assert_eq!(
        FiniteVec3::try_new([0.0, f32::NEG_INFINITY, 0.0]),
        Err(DomainError::NonFiniteValue)
    );

    assert!(FiniteVec3::try_new([4.5, 66.0, -2.25]).is_ok());
    assert!(FiniteVec3::try_new([0.25, 0.0, -0.5]).is_ok());
}

#[test]
fn item_drop_keeps_raw_negative_dimension_and_stack_fields() {
    let id = DropId::try_new(-1, ChunkPos::new(3, -4), 5, 2).expect("the slot and generation hold");
    let drop = ItemDrop::try_new(ItemDropParts {
        id,
        block_index: 4_000,
        stack: ItemStack::try_new(1, 3, 0).expect("the stack is an ordinary valid stack"),
    })
    .expect("the raw dimension is publishable");

    assert_eq!(drop.id().dimension(), -1);
    assert_eq!(drop.id().chunk(), ChunkPos::new(3, -4));
    assert_eq!(drop.id().slot(), 5);
    assert_eq!(drop.id().generation(), 2);
    assert_eq!(drop.block_index(), 4_000);
    assert_eq!(drop.stack().item(), 1);
    assert_eq!(drop.stack().count(), 3);
    assert_eq!(drop.stack().durability(), 0);
}

#[test]
fn item_drop_accepts_empty_stack_and_block_index_98303() {
    let drop = ItemDrop::try_new(ItemDropParts {
        id: drop_id_at(0),
        block_index: 98_303,
        stack: ItemStack::EMPTY,
    })
    .expect("the last chunk cell with an empty stack is admitted");

    assert_eq!(drop.block_index(), 98_303);
    assert_eq!(drop.stack(), ItemStack::EMPTY);
}

#[test]
fn item_drop_rejects_block_index_98304_without_clamping() {
    let rejected = |block_index| {
        ItemDrop::try_new(ItemDropParts {
            id: drop_id_at(0),
            block_index,
            stack: ItemStack::EMPTY,
        })
    };

    assert_eq!(rejected(98_304), Err(DomainError::InvalidBlockIndex));
    assert_eq!(rejected(u32::MAX), Err(DomainError::InvalidBlockIndex));
}

#[test]
fn item_drop_uses_existing_stack_registration_count_and_durability_rules() {
    assert_eq!(
        ItemStack::try_new(domain::items::ITEM_ID_MAX, 1, 0),
        Err(DomainError::InvalidItem)
    );
    assert_eq!(ItemStack::try_new(1, 0, 0), Err(DomainError::InvalidCount));
    assert_eq!(ItemStack::try_new(1, 65, 0), Err(DomainError::InvalidCount));
    assert_eq!(
        ItemStack::try_new(10, 1, 0),
        Err(DomainError::InvalidDurability)
    );
    assert_eq!(
        ItemStack::try_new(10, 1, 132),
        Err(DomainError::InvalidDurability)
    );

    let intact = ItemStack::try_new(10, 1, 131).expect("the durability is at the budget");
    let drop = ItemDrop::try_new(ItemDropParts {
        id: drop_id_at(0),
        block_index: 0,
        stack: intact.clone(),
    })
    .expect("a valid durable stack is admitted");

    assert_eq!(drop.stack(), intact);
}

#[test]
fn item_drop_upserts_reject_empty_reversed_and_duplicate_ids() {
    assert_eq!(
        ItemDropUpserts::try_new(ItemDropUpsertsParts {
            server_tick: 7,
            drops: Box::new([]),
        }),
        Err(DomainError::EmptyStateBatch)
    );

    let reversed_drops = [item_drop_at(32), item_drop_at(31)];
    assert_eq!(
        ItemDropUpserts::try_new(ItemDropUpsertsParts {
            server_tick: 7,
            drops: reversed_drops.into(),
        }),
        Err(DomainError::InvalidStateOrder)
    );

    let duplicate_drops = [item_drop_at(0), item_drop_at(0)];
    assert_eq!(
        ItemDropUpserts::try_new(ItemDropUpsertsParts {
            server_tick: 7,
            drops: duplicate_drops.into(),
        }),
        Err(DomainError::InvalidStateOrder)
    );
}

#[test]
fn item_drop_removes_reject_empty_reversed_and_duplicate_ids() {
    assert_eq!(
        ItemDropRemoves::try_new(ItemDropRemovesParts {
            server_tick: 7,
            ids: Box::new([]),
        }),
        Err(DomainError::EmptyStateBatch)
    );

    let reversed_ids = [drop_id_at(32), drop_id_at(31)];
    assert_eq!(
        ItemDropRemoves::try_new(ItemDropRemovesParts {
            server_tick: 7,
            ids: reversed_ids.into(),
        }),
        Err(DomainError::InvalidStateOrder)
    );

    let duplicate_ids = [drop_id_at(0), drop_id_at(0)];
    assert_eq!(
        ItemDropRemoves::try_new(ItemDropRemovesParts {
            server_tick: 7,
            ids: duplicate_ids.into(),
        }),
        Err(DomainError::InvalidStateOrder)
    );
}

#[test]
fn item_drop_batches_accept_thirty_three_records_beyond_one_packet() {
    let drops = ItemDropUpserts::try_new(ItemDropUpsertsParts {
        server_tick: 3,
        drops: (0..33).map(item_drop_at).collect(),
    })
    .expect("33 strictly increasing drops are a publishable domain batch");
    assert_eq!(drops.drops().len(), 33);
    assert_eq!(drops.drops()[0], item_drop_at(0));
    assert_eq!(drops.drops()[32], item_drop_at(32));

    let removes = ItemDropRemoves::try_new(ItemDropRemovesParts {
        server_tick: 3,
        ids: (0..33).map(drop_id_at).collect(),
    })
    .expect("33 strictly increasing identities are a publishable domain batch");
    assert_eq!(removes.ids().len(), 33);
    assert_eq!(removes.ids()[0], drop_id_at(0));
    assert_eq!(removes.ids()[32], drop_id_at(32));
}

#[test]
fn object_batches_accept_zero_server_tick() {
    let spawns = ProjectileSpawn::try_new(ProjectileSpawnParts {
        server_tick: 0,
        spawns: [ProjectileSpawnRecord::new(projectile_spawn_seed())].into(),
    })
    .expect("a one-record batch with a zero tick is admitted");
    assert_eq!(spawns.server_tick(), 0);

    let states = ProjectileState::try_new(ProjectileStateParts {
        server_tick: 0,
        states: [ProjectileStateRecord::new(projectile_state_seed())].into(),
    })
    .expect("a one-record batch with a zero tick is admitted");
    assert_eq!(states.server_tick(), 0);

    let despawns = ProjectileDespawn::try_new(ProjectileDespawnParts {
        server_tick: 0,
        ids: [ProjectileId::try_new(11).expect("the identity is nonzero")].into(),
    })
    .expect("a one-record batch with a zero tick is admitted");
    assert_eq!(despawns.server_tick(), 0);

    let upserts = ItemDropUpserts::try_new(ItemDropUpsertsParts {
        server_tick: 0,
        drops: [item_drop_at(0)].into(),
    })
    .expect("a one-record batch with a zero tick is admitted");
    assert_eq!(upserts.server_tick(), 0);

    let removes = ItemDropRemoves::try_new(ItemDropRemovesParts {
        server_tick: 0,
        ids: [drop_id_at(0)].into(),
    })
    .expect("a one-record batch with a zero tick is admitted");
    assert_eq!(removes.server_tick(), 0);
}

#[test]
fn object_seed_literals_expose_no_authority_only_fields() {
    let state = ProjectileStateRecord::new(projectile_state_seed());
    assert_eq!(state.id().get(), 11);
    assert_eq!(state.position().get(), [4.5, 66.0, -2.25]);

    let drop = item_drop_at(0);
    assert_eq!(drop.id(), drop_id_at(0));
    assert_eq!(drop.block_index(), 0);
    assert_eq!(
        drop.stack(),
        ItemStack::try_new(1, 3, 0).expect("the stack is valid")
    );
}
