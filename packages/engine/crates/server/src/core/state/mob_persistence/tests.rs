use super::*;
use crate::core::step::AuthoritativeFinalReducer;
use storage::{HostileMob, PassiveMob};
fn fixture() -> AuthorityState {
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap();
    state.enable_source_player_restoration(1).unwrap();
    state.enable_live_chunks().unwrap();
    state.enable_actor_saves().unwrap();
    state.enable_player_persistence().unwrap();
    state
        .enable_mob_persistence(
            HostileMobs {
                revision: 9,
                records: vec![HostileMob {
                    id: 1,
                    dimension: 0,
                    position: [8.5, 65.0, 8.5],
                    velocity: [0.0; 3],
                    on_ground: true,
                    yaw: 0.0,
                    health: 20.0,
                    attack_cooldown: 0,
                    hurt_cooldown: 0,
                    fire_ticks: 20,
                    has_target: false,
                    player_id: storage::PlayerId::from_bytes([0; 16]),
                    next_repath_ticks: 0,
                    no_action_ticks: 0,
                    kind: 0,
                }],
            },
            PassiveMobs {
                revision: 5,
                records: vec![PassiveMob {
                    id: 1,
                    dimension: 0,
                    position: [9.5, 65.0, 8.5],
                    velocity: [0.0; 3],
                    on_ground: true,
                    yaw: 0.0,
                    health: 10.0,
                }],
            },
        )
        .unwrap();
    state
}
#[test]
fn bounded_terminal_control_accepts_110_and_checks_111_before_census() {
    let mut state = fixture();
    let template = state.residents.actors[0].clone();
    let runtime = state.residents.runtimes[&template.key].clone();
    state.residents.actors.clear();
    state.residents.runtimes.clear();
    for id in 1..=110 {
        let mut actor = template.clone();
        actor.key = ActorKey::Hostile(HostileId::try_new(id).unwrap());
        actor.lifecycle = ActorLifecycle::Dead;
        let ActorBody::Hostile(body) = &mut actor.body else {
            unreachable!()
        };
        body.id = id;
        let mut runtime = runtime.clone();
        runtime.key = actor.key;
        state.residents.runtimes.insert(actor.key, runtime);
        state.residents.actors.push(actor);
    }
    state.preflight_mob_persistence().unwrap();
    // Duplicate identity would fail census if the constant-time size guard were absent.
    state.residents.actors.push(template);
    assert_eq!(
        state.preflight_mob_persistence(),
        Err(ServerError::Capacity {
            resource: Resource::Actors,
            limit: 110,
            observed: 111,
        })
    );
    state.residents.actors.pop();
    state.capture_mob_saves().unwrap();
    assert!(state.residents.actors.is_empty());
    assert!(state.residents.runtimes.is_empty());
}
#[test]
fn invalid_second_runtime_keeps_both_current_values_and_terminal_diagnostics() {
    let mut state = fixture();
    state.residents.actors[0].lifecycle = ActorLifecycle::Dead;
    let passive = state.residents.actors[1].key;
    state.residents.runtimes.get_mut(&passive).unwrap().aux = ActorAux::Hostile {
        no_action_ticks: 0,
        fire_ticks: 0,
        shoot_cooldown: 0,
        fresh: false,
    };
    let actors = state.residents.actors.clone();
    let stats = state.save_stats();
    let hostiles = state
        .actor_save_current(&SaveKey::Hostiles)
        .unwrap()
        .1
        .clone();
    let passives = state
        .actor_save_current(&SaveKey::Passives)
        .unwrap()
        .1
        .clone();
    let error = state.capture_mob_saves().unwrap_err();
    assert_eq!(error, OWNERSHIP);
    assert_eq!(state.residents.actors, actors);
    assert_eq!(state.save_stats(), stats);
    assert_eq!(
        state.actor_save_current(&SaveKey::Hostiles).unwrap().1,
        &hostiles
    );
    assert_eq!(
        state.actor_save_current(&SaveKey::Passives).unwrap().1,
        &passives
    );
    state.fail_tick(error);
    assert_eq!(state.advance_tick(TickBudget::full()), Err(error));
    assert_eq!(state.run_final(&mut AuthoritativeFinalReducer), Err(error));
    assert_eq!(state.residents.actors, actors);
    assert_eq!(state.next_tick(), 0);
}
#[test]
fn disabled_context_keeps_legacy_fixture_family_admission() {
    let mut state = fixture();
    state.mob_persistence = false;
    let template = state.residents.actors[0].clone();
    let mut context = TickContext::restage(&mut state, TickBudget::full());
    for id in 2..=65 {
        let mut actor = template.clone();
        actor.key = ActorKey::Hostile(HostileId::try_new(id).unwrap());
        let ActorBody::Hostile(body) = &mut actor.body else {
            unreachable!()
        };
        body.id = id;
        context.stage(RuleEffect::Actor(actor)).unwrap();
    }
    assert_eq!(
        context
            .actors
            .iter()
            .filter(|a| matches!(a.key, ActorKey::Hostile(_)))
            .count(),
        65
    );
}
