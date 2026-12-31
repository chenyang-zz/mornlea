use domain::{
    ChunkPos, ContainerKind, ContainerRef, Dimension, FiniteVec3, HeldActions, HotbarSlot,
    LookAngles, MotionState, MotionStateParts, Movement, PlayerControl, PlayerControlParts,
    SurvivalState, SurvivalStateParts,
};
use protocol::{LoginStart, admit_login};
use server::contracts::*;
use server::rules::eating as provider;
use server::state::{AuthorityState, TickContext};
use storage::{ItemStack, PlayerLocation, PlayerSave};

const ITEM_BREAD: u16 = 36;
const ITEM_POTATO: u16 = 40;
const ITEM_CARROT: u16 = 41;
const ITEM_POISONOUS_POTATO: u16 = 42;
const ITEM_ROTTEN_FLESH: u16 = 45;
const ITEM_RAW_BEEF: u16 = 53;
const ITEM_COOKED_BEEF: u16 = 54;

fn authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        7,
    )
    .expect("authority")
}

fn admitted(tag: u8, name: &str) -> protocol::AdmittedLogin {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = domain::PlayerId::try_from_bytes(bytes).expect("player id");
    let start = LoginStart::new(id, name, 8).expect("login start");
    let inbound = LoginStart::decode_inbound(&start.encode().expect("encoded")).expect("inbound");
    admit_login(inbound).expect("admitted login")
}

fn harness_context(authority: &mut AuthorityState) -> TickContext<'_> {
    TickContext::harness(authority, TickBudget::full())
}

fn stack(item: u16, count: u8) -> ItemStack {
    ItemStack {
        item,
        count,
        durability: 0,
        components: None,
    }
}

fn slot(index: u8) -> HotbarSlot {
    HotbarSlot::new(index).expect("hotbar slot")
}

fn player_actor(session: SessionKey, hunger: u8, saturation_zero: bool) -> ActorRecord {
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new([0.5, 64.0, 0.5]).expect("position"),
            velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).expect("velocity"),
            on_ground: true,
        }),
        LookAngles::try_new(0.0, 0.0).expect("look"),
        SurvivalState::try_new(SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger,
            saturation_zero,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .expect("survival"),
        ActorBody::Player(player_body()),
    )
    .expect("player actor")
}

fn player_body() -> PlayerSave {
    PlayerSave {
        player_id: storage::PlayerId::from_bytes(uuid(1)),
        revision: 1,
        display_name: "Tester".to_owned(),
        current: PlayerLocation {
            dimension: 0,
            position: [0.5, 64.0, 0.5],
        },
        yaw: 0.0,
        pitch: 0.0,
        safe: None,
        inventory: storage::Inventory::default(),
        health: 20.0,
        hunger: 20,
        saturation: 5.0,
        exhaustion: 0.0,
        respawn_present: false,
        respawn_position: [0.0, 0.0, 0.0],
        respawn_dimension: 0,
        armor: std::array::from_fn(|_| ItemStack::default()),
    }
}

fn uuid(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag.max(1);
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn hold_control(held: bool) -> PlayerControl {
    PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look: LookAngles::try_new(0.0, 0.0).expect("look"),
        actions: HeldActions {
            primary: false,
            eating: held,
            sprinting: false,
            sneaking: false,
        },
    })
}

fn hold_runtime(actor: ActorKey, saturation: f32, held: bool) -> ActorRuntime {
    ActorRuntime {
        drag: None,
        key: actor,
        controls: Some(hold_control(held)),
        locomotion: domain::LocomotionState::default(),
        has_view: true,
        reset: false,
        combat: Default::default(),
        hurt_cooldown: 0,
        burn_cooldown: 0,
        air_supply: 300,
        fall_distance: 0.0,
        exhaustion: 0.0,
        saturation,
        food_timer: 0,
        peaceful_tick: 0,
        freeze_ticks: 0,
        eating: None,
        bow: None,
        path: None,
        aux: ActorAux::Player {
            respawn: None,
            workbench: None,
        },
        item_cooldowns: Default::default(),
    }
}

fn inventory_with(slots: &[(u8, ItemStack)], selected: u8) -> InventoryRecord {
    let mut inventory = InventoryRecord::empty();
    for (index, item) in slots {
        inventory.slots[usize::from(*index)] = item.clone();
    }
    inventory.with_selected(slot(selected))
}

fn eating_scene(
    context: &mut TickContext<'_>,
    session: SessionKey,
    hunger: u8,
    saturation: f32,
    slots: &[(u8, ItemStack)],
    selected: u8,
) -> ActorKey {
    context
        .stage(RuleEffect::Environment(eating_environment(32)))
        .expect("eating snapshot");
    let actor = ActorKey::Player(session);
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            hunger,
            saturation == 0.0,
        )))
        .expect("actor");
    context
        .stage(RuleEffect::Runtime(hold_runtime(actor, saturation, true)))
        .expect("runtime");
    context.preload_inventory(actor, inventory_with(slots, selected));
    actor
}

fn eating_environment(ticks: u16) -> EnvironmentState {
    let defaults = RuleTunables::source_defaults();
    EnvironmentState {
        seed: 7,
        next_tick: 0,
        world_time: 0,
        day_phase_offset: 0,
        season_offset: 0,
        weather: domain::Weather::Clear,
        weather_remaining: 100,
        difficulty: 0,
        tunables: RuleTunables::try_new(RuleTunablesParts {
            physics: defaults.physics(),
            eating_ticks: ticks,
            furnace_burn_ticks: 1600,
            furnace_smelt_ticks: 200,
            fluid_delay: 5,
            random_attempts: 3,
            interaction_reach: 6.0,
            eye_height: 1.62,
            drop_pickup_delay_ticks: 10,
            player_drop_pickup_delay_ticks: 40,
            drop_lifetime_ticks: 6000,
        })
        .unwrap(),
    }
}

#[test]
fn configured_eating_duration_settles_at_exact_tick() {
    for configured in [8, 32, 0] {
        let mut state = authority();
        let session = state
            .admit(admitted(1, "Ada"), TransportKind::Memory)
            .unwrap();
        let mut context = harness_context(&mut state);
        let actor = eating_scene(
            &mut context,
            session,
            10,
            0.0,
            &[(0, stack(ITEM_BREAD, 2))],
            0,
        );
        context
            .stage(RuleEffect::Environment(eating_environment(configured)))
            .unwrap();
        for tick in 1..configured.max(1) {
            provider::run(&mut context, eating_call(actor)).unwrap();
            assert_eq!(held_progress(&context, actor).unwrap().ticks, tick);
            assert_eq!(context.read().inventory(actor).unwrap().slots[0].count, 2);
            assert_eq!(context.read().actor(actor).unwrap().survival.hunger(), 10);
            assert_eq!(context.read().runtime(actor).unwrap().saturation, 0.0);
        }
        provider::run(&mut context, eating_call(actor)).unwrap();
        assert_eq!(
            context.read().inventory(actor).unwrap().slots[0].count,
            1,
            "duration {configured}"
        );
        assert_eq!(context.read().actor(actor).unwrap().survival.hunger(), 15);
        assert_eq!(context.read().runtime(actor).unwrap().saturation, 6.0);
        assert_eq!(held_progress(&context, actor), None);
    }
}

#[test]
fn eating_duration_changes_and_interrupts_use_current_snapshot() {
    for interruption in ["none", "release", "reset", "view"] {
        let mut state = authority();
        let session = state
            .admit(admitted(1, "Ada"), TransportKind::Memory)
            .unwrap();
        let mut context = harness_context(&mut state);
        let actor = eating_scene(
            &mut context,
            session,
            10,
            0.0,
            &[(0, stack(ITEM_BREAD, 2))],
            0,
        );
        for _ in 0..7 {
            provider::run(&mut context, eating_call(actor)).unwrap();
        }
        context
            .stage(RuleEffect::Environment(eating_environment(8)))
            .unwrap();
        match interruption {
            "release" | "reset" => {
                let mut runtime = context.read().runtime(actor).unwrap().clone();
                if interruption == "release" {
                    runtime.controls = Some(hold_control(false));
                } else {
                    runtime.reset = true;
                }
                context.stage(RuleEffect::Runtime(runtime)).unwrap();
            }
            "view" => {
                context
                    .stage(RuleEffect::Viewer {
                        session,
                        view: Some(ViewLease::new(session, chest_reference())),
                    })
                    .unwrap();
            }
            _ => {}
        }
        provider::run(&mut context, eating_call(actor)).unwrap();
        assert_eq!(
            context.read().inventory(actor).unwrap().slots[0].count,
            if interruption == "none" { 1 } else { 2 }
        );
        assert_eq!(
            context.read().actor(actor).unwrap().survival.hunger(),
            if interruption == "none" { 15 } else { 10 }
        );
        assert_eq!(held_progress(&context, actor), None);
    }
}

#[test]
fn eligible_eating_without_environment_refuses_before_effects() {
    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .unwrap();
    let mut context = harness_context(&mut state);
    let actor = ActorKey::Player(session);
    context
        .stage(RuleEffect::Actor(player_actor(session, 10, true)))
        .unwrap();
    context
        .stage(RuleEffect::Runtime(hold_runtime(actor, 0.0, true)))
        .unwrap();
    context.preload_inventory(actor, inventory_with(&[(0, stack(ITEM_BREAD, 2))], 0));
    let before = context.resident_snapshot();
    let events = context.events().to_vec();
    assert_eq!(
        provider::run(&mut context, eating_call(actor)),
        Err(ServerError::Internal {
            invariant: "eating snapshot"
        })
    );
    let after = context.resident_snapshot();
    assert_eq!(after.actors, before.actors);
    assert_eq!(after.runtimes, before.runtimes);
    assert_eq!(after.inventories, before.inventories);
    assert_eq!(after.projectiles, before.projectiles);
    assert_eq!(context.events(), events);
}

fn eating_call(actor: ActorKey) -> RuleCall<'static> {
    RuleCall {
        phase: RulePhase::Eating,
        actor: Some(actor),
        command: None,
        internal: None,
    }
}

fn chest_reference() -> ContainerRef {
    ContainerRef::try_new(ChunkPos::new(0, 0), ContainerKind::Chest, 0, 1)
        .expect("container reference")
}

fn held_progress(context: &TickContext<'_>, actor: ActorKey) -> Option<EatingProgress> {
    context.read().runtime(actor).expect("runtime").eating
}

#[test]
fn tick_31_32_atomic() {
    let mut state = authority();
    let session = state
        .admit(admitted(1, "Ada"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let actor = eating_scene(
        &mut context,
        session,
        10,
        0.0,
        &[(0, stack(ITEM_BREAD, 2))],
        0,
    );
    let call = eating_call(actor);
    for tick in 1..=31u16 {
        provider::run(&mut context, call).expect("hold");
        assert_eq!(
            held_progress(&context, actor),
            Some(EatingProgress {
                slot: slot(0),
                item: ITEM_BREAD,
                ticks: tick,
            }),
            "tick {tick} advances the hold by exactly one"
        );
        let view = context.read();
        assert_eq!(
            view.inventory(actor).expect("inventory").slots[0].count,
            2,
            "tick {tick} consumes nothing"
        );
        assert_eq!(
            view.actor(actor).expect("actor").survival.hunger(),
            10,
            "tick {tick} leaves hunger untouched"
        );
        assert_eq!(
            view.runtime(actor).expect("runtime").saturation,
            0.0,
            "tick {tick} leaves saturation untouched"
        );
    }
    provider::run(&mut context, call).expect("settle");
    let view = context.read();
    assert_eq!(
        view.inventory(actor).expect("inventory").slots[0],
        stack(ITEM_BREAD, 1),
        "tick 32 consumes exactly one item"
    );
    assert_eq!(
        view.actor(actor).expect("actor").survival.hunger(),
        15,
        "tick 32 settles the bread hunger gain"
    );
    let runtime = view.runtime(actor).expect("runtime");
    assert_eq!(runtime.saturation, 6.0, "tick 32 settles saturation");
    assert_eq!(runtime.eating, None, "tick 32 resets the progress");
}

#[test]
fn interrupt_on_completion() {
    let mut state = authority();
    let session = state
        .admit(admitted(2, "Bea"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let actor = eating_scene(
        &mut context,
        session,
        12,
        0.0,
        &[(0, stack(ITEM_BREAD, 2))],
        0,
    );
    let call = eating_call(actor);
    for tick in 1..=31u16 {
        provider::run(&mut context, call).expect("hold");
        assert_eq!(
            held_progress(&context, actor),
            Some(EatingProgress {
                slot: slot(0),
                item: ITEM_BREAD,
                ticks: tick,
            }),
            "fixture self-check: the hold must reach tick 31"
        );
    }
    context
        .stage(RuleEffect::Viewer {
            session,
            view: Some(ViewLease::new(session, chest_reference())),
        })
        .expect("viewer");
    provider::run(&mut context, call).expect("interrupted tick");
    let view = context.read();
    assert_eq!(
        view.inventory(actor).expect("inventory").slots[0],
        stack(ITEM_BREAD, 2),
        "the interrupt on the settlement tick consumes nothing"
    );
    let actor_record = view.actor(actor).expect("actor");
    assert_eq!(actor_record.survival.hunger(), 12, "no hunger gain");
    let runtime = view.runtime(actor).expect("runtime");
    assert_eq!(runtime.saturation, 0.0, "no saturation gain");
    assert_eq!(runtime.eating, None, "the interrupt clears the progress");
}

#[test]
fn slot_change_and_restore() {
    let mut state = authority();
    let session = state
        .admit(admitted(3, "Cate"), TransportKind::Memory)
        .expect("session");
    let mut context = harness_context(&mut state);
    let actor = eating_scene(
        &mut context,
        session,
        12,
        0.0,
        &[(0, stack(ITEM_BREAD, 2)), (1, stack(ITEM_BREAD, 3))],
        0,
    );
    let call = eating_call(actor);
    for _ in 1..=17u16 {
        provider::run(&mut context, call).expect("hold");
    }
    assert_eq!(
        held_progress(&context, actor),
        Some(EatingProgress {
            slot: slot(0),
            item: ITEM_BREAD,
            ticks: 17,
        }),
        "fixture self-check: 17 banked ticks on slot 0"
    );
    context.preload_inventory(
        actor,
        inventory_with(&[(0, stack(ITEM_BREAD, 2)), (1, stack(ITEM_BREAD, 3))], 1),
    );
    provider::run(&mut context, call).expect("switch tick");
    assert_eq!(
        held_progress(&context, actor),
        Some(EatingProgress {
            slot: slot(1),
            item: ITEM_BREAD,
            ticks: 1,
        }),
        "the slot switch restarts the hold at 1"
    );
    let view = context.read();
    let inventory = view.inventory(actor).expect("inventory");
    assert_eq!(inventory.slots[0].count, 2, "the old slot keeps its stack");
    assert_eq!(inventory.slots[1].count, 3, "the new slot keeps its stack");
    context.preload_inventory(
        actor,
        inventory_with(&[(0, stack(ITEM_BREAD, 2)), (1, stack(ITEM_BREAD, 3))], 0),
    );
    provider::run(&mut context, call).expect("restore tick");
    assert_eq!(
        held_progress(&context, actor),
        Some(EatingProgress {
            slot: slot(0),
            item: ITEM_BREAD,
            ticks: 1,
        }),
        "restoring the original slot restarts from zero"
    );
    for tick in 2..=31u16 {
        provider::run(&mut context, call).expect("restored hold");
        assert_eq!(
            held_progress(&context, actor),
            Some(EatingProgress {
                slot: slot(0),
                item: ITEM_BREAD,
                ticks: tick,
            }),
            "restored hold tick {tick} stays unsettled"
        );
    }
    let view = context.read();
    assert_eq!(
        view.inventory(actor).expect("inventory").slots[0].count,
        2,
        "tick 31 after the restart keeps the stack"
    );
    provider::run(&mut context, call).expect("restored settle");
    let view = context.read();
    assert_eq!(
        view.inventory(actor).expect("inventory").slots[0],
        stack(ITEM_BREAD, 1),
        "the restored hold settles one item on its own 32nd tick"
    );
    assert_eq!(view.actor(actor).expect("actor").survival.hunger(), 17);
    let runtime = view.runtime(actor).expect("runtime");
    assert_eq!(runtime.saturation, 6.0);
    assert_eq!(runtime.eating, None);
}

#[test]
fn all_food_and_clamp() {
    let rows: [(&str, u16, u8, f32, u8, f32); 9] = [
        ("bread", ITEM_BREAD, 10, 0.0, 15, 6.0),
        ("potato", ITEM_POTATO, 10, 0.0, 11, 0.6),
        ("carrot", ITEM_CARROT, 10, 0.0, 13, 3.6),
        ("poisonous potato", ITEM_POISONOUS_POTATO, 10, 0.0, 12, 1.2),
        ("rotten flesh", ITEM_ROTTEN_FLESH, 10, 0.0, 14, 0.8),
        ("raw beef", ITEM_RAW_BEEF, 10, 0.0, 13, 1.8),
        ("cooked beef", ITEM_COOKED_BEEF, 10, 0.0, 18, 12.8),
        ("bread clamps hunger", ITEM_BREAD, 17, 0.0, 20, 6.0),
        ("bread clamps saturation", ITEM_BREAD, 12, 12.0, 17, 17.0),
    ];
    for (name, item, hunger, saturation, want_hunger, want_saturation) in rows {
        let mut state = authority();
        let session = state
            .admit(admitted(4, "Dora"), TransportKind::Memory)
            .expect("session");
        let mut context = harness_context(&mut state);
        let actor = eating_scene(
            &mut context,
            session,
            hunger,
            saturation,
            &[(0, stack(item, 2))],
            0,
        );
        let call = eating_call(actor);
        for tick in 1..=32u16 {
            provider::run(&mut context, call).expect("hold");
            if tick < 32 {
                assert_eq!(
                    view_inventory_count(&context, actor),
                    2,
                    "{name} tick {tick} consumes nothing"
                );
            }
        }
        let view = context.read();
        assert_eq!(
            view.inventory(actor).expect("inventory").slots[0],
            stack(item, 1),
            "{name} settles exactly one item"
        );
        let actor_record = view.actor(actor).expect("actor");
        assert_eq!(
            actor_record.survival.hunger(),
            want_hunger,
            "{name} settles hunger exactly"
        );
        let runtime = view.runtime(actor).expect("runtime");
        assert_eq!(
            runtime.saturation, want_saturation,
            "{name} settles saturation exactly"
        );
        assert_eq!(runtime.eating, None, "{name} resets the progress");
        assert_eq!(
            actor_record.survival.saturation_zero(),
            want_saturation == 0.0,
            "{name} keeps the zero-saturation hint aligned"
        );
    }
}

fn view_inventory_count(context: &TickContext<'_>, actor: ActorKey) -> u8 {
    context.read().inventory(actor).expect("inventory").slots[0].count
}
