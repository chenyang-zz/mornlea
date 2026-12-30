use domain::{
    Dimension, DomainError, FiniteVec3, HostileDespawn, HostileDespawnParts, HostileId,
    HostileKind, HostileSpawn, HostileSpawnParts, HostileSpawnRecord, HostileSpawnRecordParts,
    HostileState, HostileStateParts, HostileStateRecord, HostileStateRecordParts, PassiveDespawn,
    PassiveDespawnParts, PassiveDespawnReason, PassiveDespawnRecord, PassiveId, PassiveKind,
    PassiveSpawn, PassiveSpawnParts, PassiveSpawnRecord, PassiveSpawnRecordParts, PassiveState,
    PassiveStateParts, PassiveStateRecord, PassiveStateRecordParts,
};

fn hostile_spawn_seed() -> HostileSpawnRecordParts {
    HostileSpawnRecordParts {
        id: HostileId::try_new(9).expect("the identity is nonzero"),
        dimension: Dimension::OVERWORLD,
        position: FiniteVec3::try_new([12.5, 64.0, -7.25]).expect("the pose is finite"),
        yaw: 0.75,
        health: 12,
        kind: HostileKind::Nightwalker,
    }
}

fn hostile_state_seed() -> HostileStateRecordParts {
    HostileStateRecordParts {
        id: HostileId::try_new(9).expect("the identity is nonzero"),
        position: FiniteVec3::try_new([12.5, 64.0, -7.25]).expect("the pose is finite"),
        velocity: FiniteVec3::try_new([0.5, 0.0, -0.25]).expect("the velocity is finite"),
        yaw: 0.75,
        health: 12,
        kind: HostileKind::BoneThrower,
    }
}

fn passive_spawn_seed() -> PassiveSpawnRecordParts {
    PassiveSpawnRecordParts {
        id: PassiveId::try_new(5).expect("the identity is nonzero"),
        dimension: Dimension::OVERWORLD,
        position: FiniteVec3::try_new([-3.5, 70.0, 8.25]).expect("the pose is finite"),
        yaw: -1.25,
        health: 10,
        kind: PassiveKind::Cow,
    }
}

fn passive_state_seed() -> PassiveStateRecordParts {
    PassiveStateRecordParts {
        id: PassiveId::try_new(5).expect("the identity is nonzero"),
        position: FiniteVec3::try_new([-3.5, 70.0, 8.25]).expect("the pose is finite"),
        velocity: FiniteVec3::try_new([-0.5, 0.0, 0.75]).expect("the velocity is finite"),
        yaw: -1.25,
        health: 10,
    }
}

fn hostile_spawn_records(count: u64) -> Vec<HostileSpawnRecord> {
    (1..=count)
        .map(|n| {
            let mut parts = hostile_spawn_seed();
            parts.id = HostileId::try_new(n).expect("each identity is nonzero");
            HostileSpawnRecord::try_new(parts).expect("each seed record is admitted")
        })
        .collect()
}

fn hostile_state_records(count: u64) -> Vec<HostileStateRecord> {
    (1..=count)
        .map(|n| {
            let mut parts = hostile_state_seed();
            parts.id = HostileId::try_new(n).expect("each identity is nonzero");
            HostileStateRecord::try_new(parts).expect("each seed record is admitted")
        })
        .collect()
}

fn hostile_ids(count: u64) -> Vec<HostileId> {
    (1..=count)
        .map(|n| HostileId::try_new(n).expect("each identity is nonzero"))
        .collect()
}

fn passive_spawn_records(count: u64) -> Vec<PassiveSpawnRecord> {
    (1..=count)
        .map(|n| {
            let mut parts = passive_spawn_seed();
            parts.id = PassiveId::try_new(n).expect("each identity is nonzero");
            PassiveSpawnRecord::try_new(parts).expect("each seed record is admitted")
        })
        .collect()
}

fn passive_state_records(count: u64) -> Vec<PassiveStateRecord> {
    (1..=count)
        .map(|n| {
            let mut parts = passive_state_seed();
            parts.id = PassiveId::try_new(n).expect("each identity is nonzero");
            PassiveStateRecord::try_new(parts).expect("each seed record is admitted")
        })
        .collect()
}

fn passive_despawn_records(count: u64) -> Vec<PassiveDespawnRecord> {
    (1..=count)
        .map(|n| {
            PassiveDespawnRecord::new(
                PassiveId::try_new(n).expect("each identity is nonzero"),
                PassiveDespawnReason::Vanished,
            )
        })
        .collect()
}

#[test]
fn hostile_spawn_seed_keeps_every_field_and_zero_tick() {
    let record =
        HostileSpawnRecord::try_new(hostile_spawn_seed()).expect("the seed record is admitted");

    assert_eq!(
        record.id(),
        HostileId::try_new(9).expect("the identity is nonzero")
    );
    assert_eq!(record.dimension(), Dimension::OVERWORLD);
    assert_eq!(record.position().get(), [12.5, 64.0, -7.25]);
    assert_eq!(record.yaw(), 0.75);
    assert_eq!(record.health(), 12);
    assert_eq!(record.kind(), HostileKind::Nightwalker);

    let batch = HostileSpawn::try_new(HostileSpawnParts {
        server_tick: 0,
        spawns: [record].into(),
    })
    .expect("a one-record batch with a zero tick is admitted");

    assert_eq!(batch.server_tick(), 0);
    assert_eq!(batch.spawns().len(), 1);
}

#[test]
fn hostile_spawn_rejects_depths_before_yaw_and_health() {
    let mut parts = hostile_spawn_seed();
    parts.dimension = Dimension::DEPTHS;
    parts.yaw = f32::NAN;
    parts.health = 0;

    let result = HostileSpawnRecord::try_new(parts);

    assert_eq!(result, Err(DomainError::InvalidDimension));
}

#[test]
fn hostile_spawn_rejects_non_finite_yaw_before_health() {
    let mut parts = hostile_spawn_seed();
    parts.yaw = f32::NAN;
    parts.health = 0;

    let result = HostileSpawnRecord::try_new(parts);

    assert_eq!(result, Err(DomainError::NonFiniteRotation));
}

#[test]
fn hostile_spawn_health_accepts_one_and_twenty_and_rejects_zero_and_twenty_one() {
    for health in [1u8, 20] {
        let mut parts = hostile_spawn_seed();
        parts.health = health;

        let record = HostileSpawnRecord::try_new(parts).expect("the boundary health is admitted");

        assert_eq!(record.health(), health);
    }

    for health in [0u8, 21] {
        let mut parts = hostile_spawn_seed();
        parts.health = health;

        let result = HostileSpawnRecord::try_new(parts);

        assert_eq!(result, Err(DomainError::InvalidSurvivalValue));
    }
}

#[test]
fn hostile_state_keeps_position_velocity_kind_and_no_dimension() {
    let record =
        HostileStateRecord::try_new(hostile_state_seed()).expect("the seed record is admitted");

    assert_eq!(
        record.id(),
        HostileId::try_new(9).expect("the identity is nonzero")
    );
    assert_eq!(record.position().get(), [12.5, 64.0, -7.25]);
    assert_eq!(record.velocity().get(), [0.5, 0.0, -0.25]);
    assert_eq!(record.yaw(), 0.75);
    assert_eq!(record.health(), 12);
    assert_eq!(record.kind(), HostileKind::BoneThrower);

    let mut creeper_spawn = hostile_spawn_seed();
    creeper_spawn.kind = HostileKind::Creeper;
    assert_eq!(
        HostileSpawnRecord::try_new(creeper_spawn)
            .expect("creeper spawn is admitted")
            .kind(),
        HostileKind::Creeper
    );
    let mut creeper_state = hostile_state_seed();
    creeper_state.kind = HostileKind::Creeper;
    assert_eq!(
        HostileStateRecord::try_new(creeper_state)
            .expect("creeper state is admitted")
            .kind(),
        HostileKind::Creeper
    );
}

#[test]
fn hostile_state_rejects_non_finite_yaw_before_health() {
    let mut parts = hostile_state_seed();
    parts.yaw = f32::NEG_INFINITY;
    parts.health = 0;

    let result = HostileStateRecord::try_new(parts);

    assert_eq!(result, Err(DomainError::NonFiniteRotation));
}

#[test]
fn hostile_batches_reject_empty_reversed_and_duplicate_ids() {
    assert_eq!(
        HostileSpawn::try_new(HostileSpawnParts {
            server_tick: 7,
            spawns: Box::new([]),
        }),
        Err(DomainError::EmptyStateBatch)
    );
    assert_eq!(
        HostileState::try_new(HostileStateParts {
            server_tick: 7,
            states: Box::new([]),
        }),
        Err(DomainError::EmptyStateBatch)
    );
    assert_eq!(
        HostileDespawn::try_new(HostileDespawnParts {
            server_tick: 7,
            ids: Box::new([]),
        }),
        Err(DomainError::EmptyStateBatch)
    );

    let reversed_spawns = [
        HostileSpawnRecord::try_new({
            let mut parts = hostile_spawn_seed();
            parts.id = HostileId::try_new(2).expect("the identity is nonzero");
            parts
        })
        .expect("the seed record is admitted"),
        HostileSpawnRecord::try_new({
            let mut parts = hostile_spawn_seed();
            parts.id = HostileId::try_new(1).expect("the identity is nonzero");
            parts
        })
        .expect("the seed record is admitted"),
    ];
    assert_eq!(
        HostileSpawn::try_new(HostileSpawnParts {
            server_tick: 7,
            spawns: reversed_spawns.into(),
        }),
        Err(DomainError::InvalidStateOrder)
    );

    let duplicate_states = [
        HostileStateRecord::try_new(hostile_state_seed()).expect("the seed record is admitted"),
        HostileStateRecord::try_new(hostile_state_seed()).expect("the seed record is admitted"),
    ];
    assert_eq!(
        HostileState::try_new(HostileStateParts {
            server_tick: 7,
            states: duplicate_states.into(),
        }),
        Err(DomainError::InvalidStateOrder)
    );

    let reversed_ids = [
        HostileId::try_new(2).expect("the identity is nonzero"),
        HostileId::try_new(1).expect("the identity is nonzero"),
    ];
    assert_eq!(
        HostileDespawn::try_new(HostileDespawnParts {
            server_tick: 7,
            ids: reversed_ids.into(),
        }),
        Err(DomainError::InvalidStateOrder)
    );
}

#[test]
fn hostile_batches_accept_sixty_five_records_beyond_one_packet() {
    let expected_first_spawn = hostile_spawn_records(1)[0];
    let expected_last_spawn = hostile_spawn_records(65)[64];
    let spawns = HostileSpawn::try_new(HostileSpawnParts {
        server_tick: 3,
        spawns: hostile_spawn_records(65).into(),
    })
    .expect("sixty-five strictly increasing records are a publishable domain batch");
    assert_eq!(spawns.spawns().len(), 65);
    assert_eq!(spawns.spawns()[0], expected_first_spawn);
    assert_eq!(spawns.spawns()[64], expected_last_spawn);

    let expected_first_state = hostile_state_records(1)[0];
    let expected_last_state = hostile_state_records(65)[64];
    let states = HostileState::try_new(HostileStateParts {
        server_tick: 3,
        states: hostile_state_records(65).into(),
    })
    .expect("sixty-five strictly increasing records are a publishable domain batch");
    assert_eq!(states.states().len(), 65);
    assert_eq!(states.states()[0], expected_first_state);
    assert_eq!(states.states()[64], expected_last_state);

    let despawns = HostileDespawn::try_new(HostileDespawnParts {
        server_tick: 3,
        ids: hostile_ids(65).into(),
    })
    .expect("sixty-five strictly increasing identities are a publishable domain batch");
    assert_eq!(despawns.ids().len(), 65);
    assert_eq!(despawns.ids()[0].get(), 1);
    assert_eq!(despawns.ids()[64].get(), 65);
}

#[test]
fn hostile_despawn_keeps_only_tick_and_ids() {
    let ids = [
        HostileId::try_new(4).expect("the identity is nonzero"),
        HostileId::try_new(9).expect("the identity is nonzero"),
    ];
    let despawns = HostileDespawn::try_new(HostileDespawnParts {
        server_tick: 21,
        ids: ids.into(),
    })
    .expect("two strictly increasing identities are admitted");

    assert_eq!(despawns.server_tick(), 21);
    assert_eq!(despawns.ids(), ids.as_slice());
}

#[test]
fn passive_spawn_seed_keeps_every_field_and_zero_tick() {
    let record =
        PassiveSpawnRecord::try_new(passive_spawn_seed()).expect("the seed record is admitted");

    assert_eq!(
        record.id(),
        PassiveId::try_new(5).expect("the identity is nonzero")
    );
    assert_eq!(record.dimension(), Dimension::OVERWORLD);
    assert_eq!(record.position().get(), [-3.5, 70.0, 8.25]);
    assert_eq!(record.yaw(), -1.25);
    assert_eq!(record.health(), 10);
    assert_eq!(record.kind(), PassiveKind::Cow);

    let mut chicken_parts = passive_spawn_seed();
    chicken_parts.kind = PassiveKind::Chicken;
    chicken_parts.health = 4;
    let chicken = PassiveSpawnRecord::try_new(chicken_parts).expect("chicken spawn is admitted");
    assert_eq!(chicken.kind(), PassiveKind::Chicken);
    assert_eq!(chicken.health(), 4);

    let batch = PassiveSpawn::try_new(PassiveSpawnParts {
        server_tick: 0,
        spawns: [record].into(),
    })
    .expect("a one-record batch with a zero tick is admitted");

    assert_eq!(batch.server_tick(), 0);
    assert_eq!(batch.spawns().len(), 1);
}

#[test]
fn passive_spawn_rejects_depths_before_yaw_and_health() {
    let mut parts = passive_spawn_seed();
    parts.dimension = Dimension::DEPTHS;
    parts.yaw = f32::NAN;
    parts.health = 0;

    let result = PassiveSpawnRecord::try_new(parts);

    assert_eq!(result, Err(DomainError::InvalidDimension));
}

#[test]
fn passive_spawn_health_accepts_one_and_twenty_and_rejects_zero_and_twenty_one() {
    for health in [1u8, 20] {
        let mut parts = passive_spawn_seed();
        parts.health = health;

        let record = PassiveSpawnRecord::try_new(parts).expect("the boundary health is admitted");

        assert_eq!(record.health(), health);
    }

    for health in [0u8, 21] {
        let mut parts = passive_spawn_seed();
        parts.health = health;

        let result = PassiveSpawnRecord::try_new(parts);

        assert_eq!(result, Err(DomainError::InvalidSurvivalValue));
    }
}

#[test]
fn passive_state_keeps_velocity_without_dimension() {
    let record =
        PassiveStateRecord::try_new(passive_state_seed()).expect("the seed record is admitted");

    assert_eq!(
        record.id(),
        PassiveId::try_new(5).expect("the identity is nonzero")
    );
    assert_eq!(record.position().get(), [-3.5, 70.0, 8.25]);
    assert_eq!(record.velocity().get(), [-0.5, 0.0, 0.75]);
    assert_eq!(record.yaw(), -1.25);
    assert_eq!(record.health(), 10);
}

#[test]
fn passive_state_rejects_non_finite_yaw_before_health() {
    let mut parts = passive_state_seed();
    parts.yaw = f32::NAN;
    parts.health = 0;

    let result = PassiveStateRecord::try_new(parts);

    assert_eq!(result, Err(DomainError::NonFiniteRotation));
}

#[test]
fn passive_despawn_preserves_vanished_and_died() {
    let vanished = PassiveDespawnRecord::new(
        PassiveId::try_new(5).expect("the identity is nonzero"),
        PassiveDespawnReason::Vanished,
    );
    let died = PassiveDespawnRecord::new(
        PassiveId::try_new(7).expect("the identity is nonzero"),
        PassiveDespawnReason::Died,
    );

    assert_eq!(
        vanished.id(),
        PassiveId::try_new(5).expect("the identity is nonzero")
    );
    assert_eq!(vanished.reason(), PassiveDespawnReason::Vanished);
    assert_eq!(
        died.id(),
        PassiveId::try_new(7).expect("the identity is nonzero")
    );
    assert_eq!(died.reason(), PassiveDespawnReason::Died);
}

#[test]
fn passive_batches_reject_empty_reversed_and_duplicate_ids() {
    assert_eq!(
        PassiveSpawn::try_new(PassiveSpawnParts {
            server_tick: 7,
            spawns: Box::new([]),
        }),
        Err(DomainError::EmptyStateBatch)
    );
    assert_eq!(
        PassiveState::try_new(PassiveStateParts {
            server_tick: 7,
            states: Box::new([]),
        }),
        Err(DomainError::EmptyStateBatch)
    );
    assert_eq!(
        PassiveDespawn::try_new(PassiveDespawnParts {
            server_tick: 7,
            despawns: Box::new([]),
        }),
        Err(DomainError::EmptyStateBatch)
    );

    let reversed_spawns = [
        PassiveSpawnRecord::try_new({
            let mut parts = passive_spawn_seed();
            parts.id = PassiveId::try_new(2).expect("the identity is nonzero");
            parts
        })
        .expect("the seed record is admitted"),
        PassiveSpawnRecord::try_new({
            let mut parts = passive_spawn_seed();
            parts.id = PassiveId::try_new(1).expect("the identity is nonzero");
            parts
        })
        .expect("the seed record is admitted"),
    ];
    assert_eq!(
        PassiveSpawn::try_new(PassiveSpawnParts {
            server_tick: 7,
            spawns: reversed_spawns.into(),
        }),
        Err(DomainError::InvalidStateOrder)
    );

    let duplicate_states = [
        PassiveStateRecord::try_new(passive_state_seed()).expect("the seed record is admitted"),
        PassiveStateRecord::try_new(passive_state_seed()).expect("the seed record is admitted"),
    ];
    assert_eq!(
        PassiveState::try_new(PassiveStateParts {
            server_tick: 7,
            states: duplicate_states.into(),
        }),
        Err(DomainError::InvalidStateOrder)
    );

    let reversed_despawns = [
        PassiveDespawnRecord::new(
            PassiveId::try_new(2).expect("the identity is nonzero"),
            PassiveDespawnReason::Vanished,
        ),
        PassiveDespawnRecord::new(
            PassiveId::try_new(1).expect("the identity is nonzero"),
            PassiveDespawnReason::Died,
        ),
    ];
    assert_eq!(
        PassiveDespawn::try_new(PassiveDespawnParts {
            server_tick: 7,
            despawns: reversed_despawns.into(),
        }),
        Err(DomainError::InvalidStateOrder)
    );
}

#[test]
fn passive_batches_accept_sixty_five_records_beyond_one_packet() {
    let expected_first_spawn = passive_spawn_records(1)[0];
    let expected_last_spawn = passive_spawn_records(65)[64];
    let spawns = PassiveSpawn::try_new(PassiveSpawnParts {
        server_tick: 3,
        spawns: passive_spawn_records(65).into(),
    })
    .expect("sixty-five strictly increasing records are a publishable domain batch");
    assert_eq!(spawns.spawns().len(), 65);
    assert_eq!(spawns.spawns()[0], expected_first_spawn);
    assert_eq!(spawns.spawns()[64], expected_last_spawn);

    let expected_first_state = passive_state_records(1)[0];
    let expected_last_state = passive_state_records(65)[64];
    let states = PassiveState::try_new(PassiveStateParts {
        server_tick: 3,
        states: passive_state_records(65).into(),
    })
    .expect("sixty-five strictly increasing records are a publishable domain batch");
    assert_eq!(states.states().len(), 65);
    assert_eq!(states.states()[0], expected_first_state);
    assert_eq!(states.states()[64], expected_last_state);

    let despawns = PassiveDespawn::try_new(PassiveDespawnParts {
        server_tick: 3,
        despawns: passive_despawn_records(65).into(),
    })
    .expect("sixty-five strictly increasing records are a publishable domain batch");
    assert_eq!(despawns.despawns().len(), 65);
    assert_eq!(
        despawns.despawns()[0],
        PassiveDespawnRecord::new(
            PassiveId::try_new(1).expect("the identity is nonzero"),
            PassiveDespawnReason::Vanished,
        )
    );
    assert_eq!(
        despawns.despawns()[64],
        PassiveDespawnRecord::new(
            PassiveId::try_new(65).expect("the identity is nonzero"),
            PassiveDespawnReason::Vanished,
        )
    );
}

#[test]
fn mob_records_require_checked_nonzero_identity_and_finite_vectors() {
    assert_eq!(HostileId::try_new(0), Err(DomainError::InvalidIdentity));
    assert_eq!(PassiveId::try_new(0), Err(DomainError::InvalidIdentity));

    assert_eq!(
        FiniteVec3::try_new([f32::NAN, 64.0, 0.0]),
        Err(DomainError::NonFiniteValue)
    );
    assert_eq!(
        FiniteVec3::try_new([0.0, f32::NEG_INFINITY, 0.0]),
        Err(DomainError::NonFiniteValue)
    );

    assert!(FiniteVec3::try_new([12.5, 64.0, -7.25]).is_ok());
    assert!(FiniteVec3::try_new([0.5, 0.0, -0.25]).is_ok());
}
