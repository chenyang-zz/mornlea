use domain::{
    CompanionDespawn, CompanionId, CompanionName, CompanionSpawn, CompanionSpawnParts,
    CompanionState, CompanionStateParts, CompanionStates, CompanionStatesParts, Dimension,
    DisplayName, DomainError, FiniteVec3, LookAngles, PlayerId, RemotePlayerDespawn,
    RemotePlayerSpawn, RemotePlayerSpawnParts, RemotePlayerState, RemotePlayerStateParts,
    RemotePlayerStates, RemotePlayerStatesParts,
};
use std::f32::consts::FRAC_PI_2;

const PLAYER_ID_FE: [u8; 16] = [
    0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xfe,
];

const PLAYER_ID_FF: [u8; 16] = [
    0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff,
];

const COMPANION_ID_FE: [u8; 16] = [
    0x22, 0x33, 0x44, 0x55, 0x46, 0x67, 0x48, 0x89, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x00, 0xfe,
];

const COMPANION_ID_FF: [u8; 16] = [
    0x22, 0x33, 0x44, 0x55, 0x46, 0x67, 0x48, 0x89, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x00, 0xff,
];

fn player_id_first() -> PlayerId {
    PlayerId::try_from_bytes(PLAYER_ID_FE).expect("the identity is a nonzero UUIDv4")
}

fn player_id_second() -> PlayerId {
    PlayerId::try_from_bytes(PLAYER_ID_FF).expect("the identity is a nonzero UUIDv4")
}

fn companion_id_first() -> CompanionId {
    CompanionId::try_from_bytes(COMPANION_ID_FE).expect("the identity is a nonzero UUIDv4")
}

fn companion_id_second() -> CompanionId {
    CompanionId::try_from_bytes(COMPANION_ID_FF).expect("the identity is a nonzero UUIDv4")
}

fn display_name() -> DisplayName {
    DisplayName::try_from_canonical("Alice".to_string()).expect("the name is canonical")
}

fn companion_name() -> CompanionName {
    CompanionName::try_from_canonical("Buddy".to_string()).expect("the name is canonical")
}

fn remote_player_spawn_seed() -> RemotePlayerSpawnParts {
    RemotePlayerSpawnParts {
        player_id: player_id_second(),
        display_name: display_name(),
        server_tick: 41,
        dimension: Dimension::OVERWORLD,
        position: FiniteVec3::try_new([1.5, 64.0, -3.25]).expect("the pose is finite"),
        look: LookAngles::try_new(0.5, -0.25).expect("the angles are finite"),
    }
}

fn remote_player_state_seed() -> RemotePlayerStateParts {
    RemotePlayerStateParts {
        player_id: player_id_first(),
        dimension: Dimension::OVERWORLD,
        position: FiniteVec3::try_new([2.5, 65.0, -4.25]).expect("the pose is finite"),
        look: LookAngles::try_new(-1.0, 0.75).expect("the angles are finite"),
        reset: false,
    }
}

fn companion_spawn_seed() -> CompanionSpawnParts {
    CompanionSpawnParts {
        id: companion_id_second(),
        name: companion_name(),
        server_tick: 41,
        dimension: Dimension::OVERWORLD,
        position: FiniteVec3::try_new([-8.5, 70.0, 12.25]).expect("the pose is finite"),
        look: LookAngles::try_new(3.0, -0.5).expect("the angles are finite"),
    }
}

fn companion_state_seed() -> CompanionStateParts {
    CompanionStateParts {
        id: companion_id_first(),
        dimension: Dimension::OVERWORLD,
        position: FiniteVec3::try_new([-7.5, 70.0, 11.25]).expect("the pose is finite"),
        look: LookAngles::try_new(-3.0, 0.5).expect("the angles are finite"),
        reset: false,
    }
}

fn remote_player_batch(records: [RemotePlayerState; 2]) -> RemotePlayerStatesParts {
    RemotePlayerStatesParts {
        server_tick: 7,
        states: Box::new(records),
    }
}

fn companion_batch(records: [CompanionState; 2]) -> CompanionStatesParts {
    CompanionStatesParts {
        server_tick: 7,
        states: Box::new(records),
    }
}

#[test]
fn event_people_remote_player_spawn_seed_is_admitted_and_keeps_every_field() {
    let spawn = RemotePlayerSpawn::new(remote_player_spawn_seed());

    assert_eq!(spawn.player_id(), player_id_second());
    assert_eq!(spawn.display_name().as_str(), "Alice");
    assert_eq!(spawn.server_tick(), 41);
    assert_eq!(spawn.dimension(), Dimension::OVERWORLD);
    assert_eq!(spawn.position().get(), [1.5, 64.0, -3.25]);
    assert_eq!(spawn.look().yaw(), 0.5);
    assert_eq!(spawn.look().pitch(), -0.25);
}

#[test]
fn event_people_remote_player_spawn_accepts_a_zero_server_tick() {
    let mut parts = remote_player_spawn_seed();
    parts.server_tick = 0;

    let spawn = RemotePlayerSpawn::new(parts);

    assert_eq!(spawn.server_tick(), 0);
}

#[test]
fn event_people_remote_player_spawn_accepts_the_depths_dimension() {
    let mut parts = remote_player_spawn_seed();
    parts.dimension = Dimension::DEPTHS;

    let spawn = RemotePlayerSpawn::new(parts);

    assert_eq!(spawn.dimension(), Dimension::DEPTHS);
}

#[test]
fn event_people_remote_player_spawn_accepts_a_pitch_outside_the_vertical_look_range() {
    let mut parts = remote_player_spawn_seed();
    parts.look = LookAngles::try_new(0.0, 4.0).expect("4.0 is finite");

    let spawn = RemotePlayerSpawn::new(parts);

    assert_eq!(spawn.look().pitch(), 4.0);
}

#[test]
fn event_people_remote_player_spawn_names_a_checked_identity() {
    let zero = PlayerId::try_from_bytes([0; 16]);
    let wrong_version = PlayerId::try_from_bytes([
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x36, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ]);

    assert_eq!(zero, Err(DomainError::InvalidIdentity));
    assert_eq!(wrong_version, Err(DomainError::InvalidIdentity));
}

#[test]
fn event_people_remote_player_despawn_keeps_the_checked_identity() {
    let despawn = RemotePlayerDespawn::new(player_id_first());

    assert_eq!(despawn.player_id(), player_id_first());
}

#[test]
fn event_people_remote_player_states_seed_is_admitted_and_keeps_every_record() {
    let mut parts = remote_player_state_seed();
    parts.reset = true;
    let states = RemotePlayerStates::try_new(RemotePlayerStatesParts {
        server_tick: 0,
        states: Box::new([RemotePlayerState::new(parts)]),
    })
    .expect("a one-record batch with a zero tick is admitted");

    assert_eq!(states.server_tick(), 0);
    assert_eq!(states.states().len(), 1);
    assert_eq!(states.states()[0].player_id(), player_id_first());
    assert_eq!(states.states()[0].dimension(), Dimension::OVERWORLD);
    assert_eq!(states.states()[0].position().get(), [2.5, 65.0, -4.25]);
    assert_eq!(states.states()[0].look().yaw(), -1.0);
    assert_eq!(states.states()[0].look().pitch(), 0.75);
    assert!(states.states()[0].reset());
}

#[test]
fn event_people_remote_player_states_accept_the_depths_dimension_and_an_unbounded_pitch() {
    let mut first = remote_player_state_seed();
    first.dimension = Dimension::DEPTHS;
    first.look = LookAngles::try_new(0.0, 4.0).expect("4.0 is finite");
    let mut second = remote_player_state_seed();
    second.player_id = player_id_second();
    second.dimension = Dimension::DEPTHS;

    let states = RemotePlayerStates::try_new(remote_player_batch([
        RemotePlayerState::new(first),
        RemotePlayerState::new(second),
    ]))
    .expect("the depths dimension and an unbounded pitch are admitted");

    assert_eq!(states.states()[0].dimension(), Dimension::DEPTHS);
    assert_eq!(states.states()[0].look().pitch(), 4.0);
    assert_eq!(states.states()[1].dimension(), Dimension::DEPTHS);
}

#[test]
fn event_people_remote_player_states_reject_an_empty_batch() {
    let result = RemotePlayerStates::try_new(RemotePlayerStatesParts {
        server_tick: 7,
        states: Box::new([]),
    });

    assert_eq!(result, Err(DomainError::EmptyStateBatch));
}

#[test]
fn event_people_remote_player_states_reject_reversed_identities() {
    let mut second = remote_player_state_seed();
    second.player_id = player_id_second();
    let first = RemotePlayerState::new(remote_player_state_seed());

    let result =
        RemotePlayerStates::try_new(remote_player_batch([RemotePlayerState::new(second), first]));

    assert_eq!(result, Err(DomainError::InvalidStateOrder));
}

#[test]
fn event_people_remote_player_states_reject_duplicate_identities() {
    let first = RemotePlayerState::new(remote_player_state_seed());
    let second = RemotePlayerState::new(remote_player_state_seed());

    let result = RemotePlayerStates::try_new(remote_player_batch([first, second]));

    assert_eq!(result, Err(DomainError::InvalidStateOrder));
}

#[test]
fn event_people_remote_player_states_admit_more_records_than_the_wire_batch_maximum() {
    let mut states = Vec::with_capacity(8);
    for index in 0..8u8 {
        let mut parts = remote_player_state_seed();
        parts.player_id = PlayerId::try_from_bytes([
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x46, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0x00, index,
        ])
        .expect("each identity is a nonzero UUIDv4");
        states.push(RemotePlayerState::new(parts));
    }

    let batch = RemotePlayerStates::try_new(RemotePlayerStatesParts {
        server_tick: 9,
        states: states.into_boxed_slice(),
    })
    .expect("eight strictly increasing identities are a publishable domain batch");

    assert_eq!(batch.states().len(), 8);
}

#[test]
fn event_people_companion_spawn_seed_is_admitted_and_keeps_every_field() {
    let spawn = CompanionSpawn::try_new(companion_spawn_seed())
        .expect("the overworld, a finite pose and a bounded pitch are admitted");

    assert_eq!(spawn.id(), companion_id_second());
    assert_eq!(spawn.name().as_str(), "Buddy");
    assert_eq!(spawn.server_tick(), 41);
    assert_eq!(spawn.dimension(), Dimension::OVERWORLD);
    assert_eq!(spawn.position().get(), [-8.5, 70.0, 12.25]);
    assert_eq!(spawn.look().yaw(), 3.0);
    assert_eq!(spawn.look().pitch(), -0.5);
}

#[test]
fn event_people_companion_spawn_accepts_both_ends_of_the_vertical_look_range() {
    for pitch in [-FRAC_PI_2, FRAC_PI_2] {
        let mut parts = companion_spawn_seed();
        parts.look = LookAngles::try_new(0.0, pitch).expect("the limit is finite");

        let spawn =
            CompanionSpawn::try_new(parts).expect("the inclusive vertical look limit is admitted");

        assert_eq!(spawn.look().pitch(), pitch);
    }
}

#[test]
fn event_people_companion_spawn_rejects_the_depths_dimension() {
    let mut parts = companion_spawn_seed();
    parts.dimension = Dimension::DEPTHS;

    let result = CompanionSpawn::try_new(parts);

    assert_eq!(result, Err(DomainError::InvalidCompanionDimension));
}

#[test]
fn event_people_companion_spawn_rejects_the_next_float_above_the_vertical_look_limit() {
    let mut parts = companion_spawn_seed();
    parts.look = LookAngles::try_new(0.0, FRAC_PI_2.next_up()).expect("the value is finite");

    let result = CompanionSpawn::try_new(parts);

    assert_eq!(result, Err(DomainError::InvalidCompanionPitch));
}

#[test]
fn event_people_companion_spawn_names_a_checked_identity() {
    let zero = CompanionId::try_from_bytes([0; 16]);

    assert_eq!(zero, Err(DomainError::InvalidIdentity));
}

#[test]
fn event_people_companion_spawn_rejects_a_name_with_embedded_whitespace() {
    let spaced = CompanionName::try_from_canonical("Best Buddy".to_string());

    assert_eq!(spaced, Err(DomainError::InvalidText));
    assert!(DisplayName::try_from_canonical("Best Buddy".to_string()).is_ok());
}

#[test]
fn event_people_companion_despawn_keeps_the_checked_identity() {
    let despawn = CompanionDespawn::new(companion_id_first());

    assert_eq!(despawn.id(), companion_id_first());
}

#[test]
fn event_people_companion_state_seed_is_admitted_and_keeps_every_field() {
    let state = CompanionState::try_new(companion_state_seed())
        .expect("the overworld, a finite pose and a bounded pitch are admitted");

    assert_eq!(state.id(), companion_id_first());
    assert_eq!(state.dimension(), Dimension::OVERWORLD);
    assert_eq!(state.position().get(), [-7.5, 70.0, 11.25]);
    assert_eq!(state.look().yaw(), -3.0);
    assert_eq!(state.look().pitch(), 0.5);
    assert!(!state.reset());
}

#[test]
fn event_people_companion_state_rejects_the_depths_dimension() {
    let mut parts = companion_state_seed();
    parts.dimension = Dimension::DEPTHS;

    let result = CompanionState::try_new(parts);

    assert_eq!(result, Err(DomainError::InvalidCompanionDimension));
}

#[test]
fn event_people_companion_state_rejects_the_next_float_above_the_vertical_look_limit() {
    let mut parts = companion_state_seed();
    parts.look = LookAngles::try_new(0.0, FRAC_PI_2.next_up()).expect("the value is finite");

    let result = CompanionState::try_new(parts);

    assert_eq!(result, Err(DomainError::InvalidCompanionPitch));
}

#[test]
fn event_people_companion_state_rejects_the_pitch_a_remote_player_record_accepts() {
    let mut parts = companion_state_seed();
    parts.look = LookAngles::try_new(0.0, 4.0).expect("4.0 is finite");

    assert_eq!(
        CompanionState::try_new(parts),
        Err(DomainError::InvalidCompanionPitch)
    );

    let mut remote = remote_player_state_seed();
    remote.look = LookAngles::try_new(0.0, 4.0).expect("4.0 is finite");
    let batch = RemotePlayerStates::try_new(RemotePlayerStatesParts {
        server_tick: 7,
        states: Box::new([RemotePlayerState::new(remote)]),
    });

    assert_eq!(
        batch.expect("the remote pitch is unbounded").states()[0]
            .look()
            .pitch(),
        4.0
    );
}

#[test]
fn event_people_companion_states_seed_is_admitted_and_keeps_every_record() {
    let mut parts = companion_state_seed();
    parts.reset = true;
    let states = CompanionStates::try_new(CompanionStatesParts {
        server_tick: 0,
        states: Box::new([
            CompanionState::try_new(parts).expect("the seed companion record is admitted")
        ]),
    })
    .expect("a one-record batch with a zero tick is admitted");

    assert_eq!(states.server_tick(), 0);
    assert_eq!(states.states().len(), 1);
    assert_eq!(states.states()[0].id(), companion_id_first());
    assert_eq!(states.states()[0].dimension(), Dimension::OVERWORLD);
    assert_eq!(states.states()[0].position().get(), [-7.5, 70.0, 11.25]);
    assert_eq!(states.states()[0].look().yaw(), -3.0);
    assert_eq!(states.states()[0].look().pitch(), 0.5);
    assert!(states.states()[0].reset());
}

#[test]
fn event_people_companion_states_reject_an_empty_batch() {
    let result = CompanionStates::try_new(CompanionStatesParts {
        server_tick: 7,
        states: Box::new([]),
    });

    assert_eq!(result, Err(DomainError::EmptyStateBatch));
}

#[test]
fn event_people_companion_states_reject_reversed_identities() {
    let mut second = companion_state_seed();
    second.id = companion_id_second();
    let first = CompanionState::try_new(companion_state_seed())
        .expect("the seed companion record is admitted");

    let result = CompanionStates::try_new(companion_batch([
        CompanionState::try_new(second).expect("the seed companion record is admitted"),
        first,
    ]));

    assert_eq!(result, Err(DomainError::InvalidStateOrder));
}

#[test]
fn event_people_companion_states_reject_duplicate_identities() {
    let first = CompanionState::try_new(companion_state_seed())
        .expect("the seed companion record is admitted");
    let second = CompanionState::try_new(companion_state_seed())
        .expect("the seed companion record is admitted");

    let result = CompanionStates::try_new(companion_batch([first, second]));

    assert_eq!(result, Err(DomainError::InvalidStateOrder));
}

#[test]
fn event_people_companion_states_admit_more_records_than_the_wire_batch_maximum() {
    let mut states = Vec::with_capacity(5);
    for index in 0..5u8 {
        let mut parts = companion_state_seed();
        parts.id = CompanionId::try_from_bytes([
            0x22, 0x33, 0x44, 0x55, 0x46, 0x67, 0x48, 0x89, 0xaa, 0xbb, 0xcc, 0xdd, 0x00, 0x00,
            0x00, index,
        ])
        .expect("each identity is a nonzero UUIDv4");
        states
            .push(CompanionState::try_new(parts).expect("each seed companion record is admitted"));
    }

    let batch = CompanionStates::try_new(CompanionStatesParts {
        server_tick: 9,
        states: states.into_boxed_slice(),
    })
    .expect("five strictly increasing companion identities are a publishable domain batch");

    assert_eq!(batch.states().len(), 5);
}

#[test]
fn event_people_records_carry_no_profile_persona_mining_or_velocity() {
    let spawn = CompanionSpawn::try_new(CompanionSpawnParts {
        id: companion_id_first(),
        name: companion_name(),
        server_tick: 41,
        dimension: Dimension::OVERWORLD,
        position: FiniteVec3::try_new([0.0, 64.0, 0.0]).expect("the pose is finite"),
        look: LookAngles::try_new(0.0, 0.0).expect("the angles are finite"),
    })
    .expect("the seed companion spawn is admitted");
    let state = CompanionState::try_new(CompanionStateParts {
        id: companion_id_first(),
        dimension: Dimension::OVERWORLD,
        position: FiniteVec3::try_new([0.0, 64.0, 0.0]).expect("the pose is finite"),
        look: LookAngles::try_new(0.0, 0.0).expect("the angles are finite"),
        reset: false,
    })
    .expect("the seed companion state is admitted");
    let remote_spawn = RemotePlayerSpawn::new(RemotePlayerSpawnParts {
        player_id: player_id_first(),
        display_name: display_name(),
        server_tick: 41,
        dimension: Dimension::OVERWORLD,
        position: FiniteVec3::try_new([0.0, 64.0, 0.0]).expect("the pose is finite"),
        look: LookAngles::try_new(0.0, 0.0).expect("the angles are finite"),
    });
    let remote_state = RemotePlayerState::new(RemotePlayerStateParts {
        player_id: player_id_first(),
        dimension: Dimension::OVERWORLD,
        position: FiniteVec3::try_new([0.0, 64.0, 0.0]).expect("the pose is finite"),
        look: LookAngles::try_new(0.0, 0.0).expect("the angles are finite"),
        reset: false,
    });

    assert_eq!(spawn.position().get(), [0.0, 64.0, 0.0]);
    assert_eq!(state.position().get(), [0.0, 64.0, 0.0]);
    assert_eq!(remote_spawn.position().get(), [0.0, 64.0, 0.0]);
    assert_eq!(remote_state.position().get(), [0.0, 64.0, 0.0]);
}
