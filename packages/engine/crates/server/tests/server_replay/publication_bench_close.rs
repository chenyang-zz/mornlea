//! Source workbench close intent and real reducer hard-failure fencing.
use super::*;
use server::core::step::AuthoritativeFinalReducer;

fn unchanged_owner_inventory_event() -> Event {
    Event::InventoryState(
        InventoryState::try_new(InventoryStateParts {
            hotbar: item_array(&[(0, 36, 2)]),
            backpack: [ItemStack::EMPTY; 27],
            selected: HotbarSlot::new(0).unwrap(),
            armor: [ItemStack::EMPTY; 4],
            carried: ItemStack::EMPTY,
        })
        .unwrap(),
    )
}

fn empty_personal_grid_event() -> Event {
    Event::CraftingState(
        CraftingState::try_new(CraftingStateParts {
            size: CraftingSize::Personal,
            slots: [ItemStack::EMPTY; 9],
            output: ItemStack::EMPTY,
        })
        .unwrap(),
    )
}

fn open_bench(state: &mut AuthorityState, owner: SessionKey) {
    submit(
        state,
        owner,
        1,
        Command::OpenContainer(look(std::f32::consts::PI, 0.0)),
    );
    state.advance_tick(TickBudget::full()).unwrap();
}

#[test]
fn native_empty_bench_close_restates_owner_inventory_and_personal_close_is_quiet() {
    let (mut state, owner, other, _) = command_lifecycle::scene(ContainerKind::Chest);
    open_bench(&mut state, owner);
    let actor = ActorKey::Player(owner);
    let before = unchanged_owner_inventory_event();
    submit(&mut state, owner, 2, Command::CloseContainer);
    let tick = state.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(
        projection_inventory_states(&events_for(&tick, owner)),
        vec![before]
    );
    assert_eq!(
        projection_crafting_record_states(&events_for(&tick, owner)),
        vec![
            unchanged_owner_inventory_event(),
            empty_personal_grid_event()
        ]
    );
    assert_eq!(
        state.residents().inventories[&actor].crafting_size,
        CraftingSize::Personal
    );
    assert!(projection_inventory_states(&events_for(&tick, other)).is_empty());
    submit(&mut state, owner, 3, Command::CloseContainer);
    let tick = state.advance_tick(TickBudget::full()).unwrap();
    assert!(projection_inventory_states(&events_for(&tick, owner)).is_empty());
    assert!(projection_crafting_record_states(&events_for(&tick, owner)).is_empty());
}

#[test]
fn native_mined_empty_bench_close_retains_owner_inventory_intent() {
    let (mut state, owner, other, _) = command_lifecycle::scene(ContainerKind::Chest);
    open_bench(&mut state, owner);
    let actor = ActorKey::Player(owner);
    let before = unchanged_owner_inventory_event();
    submit(
        &mut state,
        owner,
        2,
        Command::PlayerInput(PlayerControl::new(PlayerControlParts {
            movement: Movement {
                move_x: 0,
                move_z: 0,
                jump: false,
            },
            look: look(std::f32::consts::PI, 0.0),
            actions: HeldActions {
                primary: true,
                eating: false,
                sprinting: false,
                sneaking: false,
            },
        })),
    );
    for elapsed in 1..=75 {
        state.advance_tick(TickBudget::full()).unwrap();
        assert!(matches!(
            state.settled_read().unwrap().mining(actor).unwrap().state,
            server::contracts::MiningEntry::Active { ticks, .. } if ticks == elapsed
        ));
    }
    let tick = state.advance_tick(TickBudget::full()).unwrap();
    let read = state.settled_read().unwrap();
    assert_eq!(
        read.observation(Dimension::OVERWORLD, BlockPos::new(0, 66, 1))
            .unwrap()
            .block,
        0
    );
    assert_eq!(
        read.inventory(actor).unwrap().crafting_size,
        CraftingSize::Personal
    );
    assert_eq!(
        projection_inventory_states(&events_for(&tick, owner)),
        vec![before]
    );
    assert_eq!(
        projection_crafting_record_states(&events_for(&tick, owner)),
        vec![
            unchanged_owner_inventory_event(),
            empty_personal_grid_event()
        ]
    );
    assert!(projection_inventory_states(&events_for(&tick, other)).is_empty());
}

fn invariant_fault_scene() -> (AuthorityState, SessionKey, SessionKey) {
    let (mut state, owner, other, _) = command_lifecycle::scene(ContainerKind::Chest);
    open_bench(&mut state, owner);
    // Trusted preparation corrupts the repack invariant and invalidates the anchor.
    // Actual admission cannot construct this state; the reducer must fence it.
    stage(&mut state, |context| {
        let actor = ActorKey::Player(owner);
        let mut inventory = *context.read().inventory(actor).unwrap();
        inventory.slots.fill(storage(ITEM_STONE, 64));
        inventory.crafting[4] = storage(ITEM_DIRT, 64);
        context.preload_inventory(actor, inventory);
        context.preload_ready_chunk(
            ReadyChunk::try_new(chunk_key(0, 0), 1, 1, ground_chunk()).unwrap(),
        );
    });
    for session in [owner, other] {
        state.take_outbox(session, 1024, 1_048_576).unwrap();
        assert!(
            state
                .take_outbox(session, 1024, 1_048_576)
                .unwrap()
                .is_empty()
        );
    }
    (state, owner, other)
}

#[test]
fn actual_automatic_close_drops_overflow_and_continues() {
    let (mut state, owner, other) = invariant_fault_scene();
    let tick = state.next_tick();
    let pub_out = state.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(pub_out.tick, tick);
    assert_eq!(
        state.residents().inventories[&ActorKey::Player(owner)].crafting_size,
        CraftingSize::Personal
    );
    assert!(
        state.residents().inventories[&ActorKey::Player(owner)]
            .crafting
            .iter()
            .all(|s| *s == StorageStack::default())
    );
    assert!(!state.residents().drop_records().is_empty());
    assert!(
        !events_for(&pub_out, other)
            .iter()
            .any(|e| matches!(e, Event::CraftingState(_)))
    );
}

#[test]
fn actual_automatic_close_drops_overflow_on_final() {
    let (mut state, owner, _) = invariant_fault_scene();
    let tick = state.next_tick();
    assert!(state.begin_close());
    assert_eq!(state.run_final(&mut AuthoritativeFinalReducer), Ok(tick));
    assert_eq!(
        state.residents().inventories[&ActorKey::Player(owner)].crafting_size,
        CraftingSize::Personal
    );
    assert!(!state.residents().drop_records().is_empty());
}
