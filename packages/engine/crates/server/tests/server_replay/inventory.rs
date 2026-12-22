//! Replay cases for the inventory authority provider.
//!
//! Every expected value mirrors a frozen Go oracle row, cited at each case:
//! the 36-slot move primitives from `packages/shared/core/inventory.go`, the
//! half/single amount derivation from `stackSplitAmount` in
//! `packages/server/sim/entity/container.go`, quick-move regions from
//! `packages/server/sim/entity/quick_move.go`, equip and wear from
//! `packages/server/sim/entity/armor.go` plus `packages/shared/core/armor.go`,
//! and the runtime command rows from
//! `packages/server/sim/runtime/inventory_test.go` with the duplicate gate in
//! `packages/server/sim/runtime/engine_step.go`. No case chooses a value the
//! oracle does not pin.

use std::collections::BTreeMap;

use super::*;
use domain::{
    Command, CommandEnvelope, CommandEnvelopeParts, HotbarSlot, MenuAction, MenuClick, MenuTarget,
    PlayerId, Season, Weather, WorldStateParts,
};
use protocol::{LoginStart, admit_login};
use server::contracts::{
    DamageCause, FixtureState, InventoryRecord, RulePhase, SessionKey, SleepState, TransportKind,
    WorkState,
};
use server::rules::inventory as provider;
use storage::ItemStack;

// Stable item numbers, mirrored from the frozen const block in
// `packages/shared/core/item.go`.
const ITEM_STONE: u16 = 1;
const ITEM_STONE_SWORD: u16 = 48;
const ITEM_IRON_HELMET: u16 = 58;
const ITEM_IRON_CHESTPLATE: u16 = 59;
const ITEM_IRON_LEGGINGS: u16 = 60;
const ITEM_IRON_BOOTS: u16 = 61;

/// Mints one session identity through the real admission path. Session keys
/// are process-local nonzero ids, so a key minted on a throwaway authority is
/// a valid fixture identity for the replay authority.
fn player_session() -> SessionKey {
    let mut bytes = [0u8; 16];
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = PlayerId::try_from_bytes(bytes).expect("player id");
    let start = LoginStart::new(id, "inventory", 8).expect("login start");
    let inbound = LoginStart::decode_inbound(&start.encode().expect("encoded")).expect("inbound");
    let login = admit_login(inbound).expect("admitted");
    let mut mint = AuthorityState::try_new(limits(), 0).expect("authority");
    mint.admit(login, TransportKind::Memory).expect("session")
}

fn stack(item: u16, count: u8) -> ItemStack {
    ItemStack {
        item,
        count,
        durability: 0,
    }
}

/// One wearable armor stack: armor pieces never stack above one
/// (`core.ItemStackLimit`, `packages/shared/core/item.go`).
fn armor_stack(item: u16, durability: u16) -> ItemStack {
    ItemStack {
        item,
        count: 1,
        durability,
    }
}

fn empty_armor() -> [ItemStack; 4] {
    [ItemStack::default(); 4]
}

/// A full iron set at each ceiling, the `intactIronArmor` fixture values
/// (`packages/server/sim/entity/armor_test.go`; the ceilings are the armor
/// domain constants in `packages/shared/core/armor.go`).
fn intact_iron_armor() -> [ItemStack; 4] {
    [
        armor_stack(ITEM_IRON_HELMET, 165),
        armor_stack(ITEM_IRON_CHESTPLATE, 240),
        armor_stack(ITEM_IRON_LEGGINGS, 225),
        armor_stack(ITEM_IRON_BOOTS, 195),
    ]
}

/// The zero-durability historical form of the full set, `brokenIronArmor`
/// (`packages/server/sim/entity/armor_test.go`): kept in place, zero points.
fn broken_iron_armor() -> [ItemStack; 4] {
    [
        armor_stack(ITEM_IRON_HELMET, 0),
        armor_stack(ITEM_IRON_CHESTPLATE, 0),
        armor_stack(ITEM_IRON_LEGGINGS, 0),
        armor_stack(ITEM_IRON_BOOTS, 0),
    ]
}

/// Builds one inventory record. Slots and armor hold raw storage triples so a
/// case can stage the zero-durability armor form the domain constructor
/// rejects outside the armor region.
fn record(selected: u8, slots: &[(usize, ItemStack)], armor: [ItemStack; 4]) -> InventoryRecord {
    let mut value = InventoryRecord::empty().with_selected(HotbarSlot::new(selected).unwrap());
    for (index, item) in slots {
        value.slots[*index] = *item;
    }
    value.armor = armor;
    value
}

fn envelope(session: SessionKey, sequence: u64, command: Command) -> CommandEnvelope {
    CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 0,
        session: session.get(),
        sequence,
        arrival_index: 0,
        command,
    })
    .expect("envelope")
}

fn command_call(envelope: &CommandEnvelope) -> RuleCall<'_> {
    RuleCall {
        phase: RulePhase::PlayerCommand,
        actor: None,
        command: Some(envelope),
        internal: None,
    }
}

fn fixture(actor: ActorKey, start: InventoryRecord) -> Fixture {
    Fixture {
        seed: 0,
        initial: FixtureState {
            runtime: Vec::new(),
            actors: Vec::new(),
            chunks: Vec::new(),
            inventories: vec![(actor, start)],
            containers: Vec::new(),
            work: WorkState::default(),
            sleep: SleepState {
                beds: Vec::new(),
                day_phase_offset: 0,
                pending_offset: None,
            },
            projectiles: Vec::new(),
            drops: Vec::new(),
            world: WorldState::try_new(WorldStateParts {
                day_phase_offset: 0,
                world_time_ticks: 0,
                weather: Weather::Clear,
                season: Season::Spring,
                season_progress: 0,
                temperature: 0,
            })
            .expect("world"),
        },
        schedule: Vec::new(),
        expected: Expected {
            events: Vec::new(),
            state_sha256: [0; 32],
            class: None,
            counters: TickCounters::default(),
        },
        budgets: Vec::new(),
    }
}

/// Settles one call over a fixture-held inventory and returns the outcome with
/// the resulting record, so cases can pin exact slot values.
fn settle_call(
    actor: ActorKey,
    start: InventoryRecord,
    call: RuleCall<'_>,
) -> (Result<PhaseReport, ServerError>, InventoryRecord) {
    let mut authority = AuthorityState::try_new(limits(), 0).expect("authority");
    let source = fixture(actor, start);
    let mut context =
        TickContext::from_fixture(&mut authority, &source.initial, TickBudget::full());
    let outcome = provider::run(&mut context, call);
    let after = context
        .read()
        .inventory(actor)
        .copied()
        .expect("inventory remains staged");
    (outcome, after)
}

fn settle(
    actor: ActorKey,
    start: InventoryRecord,
    envelope: &CommandEnvelope,
) -> (Result<PhaseReport, ServerError>, InventoryRecord) {
    if matches!(envelope.command(), Command::MenuClick(_)) {
        let _state = fixture(actor, start);
        let mut authority = server::state::AuthorityState::try_new(
            server::contracts::ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
            7,
        )
        .expect("authority");
        let mut context = server::state::TickContext::harness(&mut authority, TickBudget::full());
        let session_id = match actor {
            ActorKey::Player(s) => s,
            _ => panic!("expected player actor"),
        };
        let mut id = [0u8; 16];
        id[0] = 1;
        id[6] = 0x40;
        id[8] = 0x80;
        let record_actor = server::contracts::ActorRecord::try_new(
            actor,
            server::contracts::ActorLifecycle::Active,
            domain::Dimension::OVERWORLD,
            domain::MotionState::new(domain::MotionStateParts {
                position: domain::FiniteVec3::try_new([0.5, 64.0, 0.5]).unwrap(),
                velocity: domain::FiniteVec3::try_new([0.0, 0.0, 0.0]).unwrap(),
                on_ground: true,
            }),
            domain::LookAngles::try_new(0.0, 0.0).unwrap(),
            domain::SurvivalState::try_new(domain::SurvivalStateParts {
                health: 20,
                oxygen: 300,
                hunger: 20,
                saturation_zero: false,
                armor_points: 0,
            })
            .unwrap(),
            server::contracts::ActorBody::Player(storage::PlayerSave {
                revision: 1,
                player_id: storage::PlayerId::from_bytes(id),
                display_name: "Test".to_owned(),
                current: storage::PlayerLocation {
                    dimension: 0,
                    position: [0.5, 64.0, 0.5],
                },
                yaw: 0.0,
                pitch: 0.0,
                safe: None,
                inventory: storage::Inventory::default(),
                health: 20,
                hunger: 20,
                saturation_milli: 5000,
                exhaustion_milli: 0,
                respawn_present: false,
                respawn_position: [0.0; 3],
                respawn_dimension: 0,
                armor: [ItemStack::default(); 4],
            }),
        )
        .unwrap();
        let _ = session_id;
        context
            .stage(server::contracts::RuleEffect::Actor(record_actor))
            .unwrap();
        context.preload_inventory(actor, start);
        let outcome = match server::rules::menu::admit_click(&mut context, envelope) {
            Ok(server::core::command_outcome::CommandDisposition::Settled(r)) => Ok(r),
            _ => Err(ServerError::InvalidInput { field: "command" }),
        };
        let after = context
            .read()
            .inventory(actor)
            .copied()
            .expect("inventory remains staged");
        return (outcome, after);
    }
    settle_call(actor, start, command_call(envelope))
}

/// The conservation invariant: the multiset of item counts keyed by item and
/// durability form over slots plus armor. A settlement may regroup stacks but
/// never mints or destroys a count.
fn item_totals(value: &InventoryRecord) -> Vec<((u16, u16), u64)> {
    let mut totals: BTreeMap<(u16, u16), u64> = BTreeMap::new();
    for held in value.slots.iter().chain(value.armor.iter()) {
        if held.item != 0 {
            *totals.entry((held.item, held.durability)).or_insert(0) += u64::from(held.count);
        }
    }
    totals.into_iter().collect()
}

#[test]
fn armor_swap_and_zero() {
    let session = player_session();
    let actor = ActorKey::Player(session);

    // Empty-slot wear: the selected single helmet stack lands in the
    // piece-derived head slot and the hotbar slot empties
    // (`TestEquipArmorSwapsHotbarAndArmorSlot`, empty-slot arm; the derived
    // slot comes from `core.ArmorSlotOf`).
    let start = record(0, &[(0, armor_stack(ITEM_IRON_HELMET, 165))], empty_armor());
    let (outcome, after) = settle(actor, start, &envelope(session, 7, Command::EquipArmor));
    assert!(outcome.is_ok());
    assert_eq!(after.armor[0], armor_stack(ITEM_IRON_HELMET, 165));
    assert_eq!(after.slots[0], ItemStack::default());
    assert_eq!(item_totals(&after), item_totals(&start));

    // Occupied swap: the worn piece returns to the selected hotbar slot as
    // the raw storage triple (occupied-swap arm of the same oracle test).
    let worn_first = armor_stack(ITEM_IRON_HELMET, 100);
    let swap_start = record(
        0,
        &[(0, armor_stack(ITEM_IRON_HELMET, 165))],
        [
            worn_first,
            ItemStack::default(),
            ItemStack::default(),
            ItemStack::default(),
        ],
    );
    let (outcome, after) = settle(
        actor,
        swap_start,
        &envelope(session, 8, Command::EquipArmor),
    );
    assert!(outcome.is_ok());
    assert_eq!(after.armor[0], armor_stack(ITEM_IRON_HELMET, 165));
    assert_eq!(after.slots[0], worn_first);
    assert_eq!(item_totals(&after), item_totals(&swap_start));

    // Only the derived slot changes: equipping a chestplate leaves the worn
    // helmet untouched and the points projection reads 2 + 6
    // (cross-slot arm; point values are the `armorPieceOf` table).
    let cross_start = record(
        0,
        &[(0, armor_stack(ITEM_IRON_CHESTPLATE, 240))],
        [
            worn_first,
            ItemStack::default(),
            ItemStack::default(),
            ItemStack::default(),
        ],
    );
    let (outcome, after) = settle(
        actor,
        cross_start,
        &envelope(session, 9, Command::EquipArmor),
    );
    assert!(outcome.is_ok());
    assert_eq!(after.armor[1], armor_stack(ITEM_IRON_CHESTPLATE, 240));
    assert_eq!(after.armor[0], worn_first);
    assert_eq!(after.slots[0], ItemStack::default());
    assert_eq!(provider::armor_points(&after.armor), 8);

    // A non-armor selected stack refuses with every slot and armor cell
    // unchanged (`RejectNotArmor`, non-armor arm of the same oracle test).
    let refused = record(
        0,
        &[(
            0,
            ItemStack {
                item: ITEM_STONE_SWORD,
                count: 1,
                durability: 131,
            },
        )],
        intact_iron_armor(),
    );
    let (outcome, after) = settle(actor, refused, &envelope(session, 10, Command::EquipArmor));
    assert!(outcome.is_err());
    assert_eq!(after, refused);

    // The zero-durability historical form is wearable, stays in place and
    // contributes zero points
    // (`TestEquipBrokenArmorFormIsWearable`; `armorRestoreValid` admits
    // durability zero only in the armor region).
    let zero_start = record(0, &[(0, armor_stack(ITEM_IRON_HELMET, 0))], empty_armor());
    let (outcome, after) = settle(
        actor,
        zero_start,
        &envelope(session, 11, Command::EquipArmor),
    );
    assert!(outcome.is_ok());
    assert_eq!(after.armor[0], armor_stack(ITEM_IRON_HELMET, 0));
    assert_eq!(after.slots[0], ItemStack::default());
    assert_eq!(provider::armor_points(&after.armor), 0);

    // Physical damage over a full intact set: 15 points turn raw 3 into
    // max(1, 3 * (100 - 60) / 100) = 1 and every piece wears exactly one
    // (`TestHostileMeleeReducedByArmor`, `TestPvPMeleeReducedByArmor`;
    // formula is `core.ReducedDamage`).
    let mut melee_worn = intact_iron_armor();
    let points = provider::armor_points(&melee_worn);
    assert_eq!(points, 15);
    let effective = provider::settle_damage(DamageCause::Melee, 3, points, &mut melee_worn);
    assert_eq!(effective, 1);
    assert_eq!(melee_worn[0].durability, 164);
    assert_eq!(melee_worn[1].durability, 239);
    assert_eq!(melee_worn[2].durability, 224);
    assert_eq!(melee_worn[3].durability, 194);

    // The projectile cause shares the melee reduction and wear gate
    // (`settleProjectileEntityHit` in
    // `packages/server/sim/entity/projectile.go`).
    let mut shot_worn = intact_iron_armor();
    let effective = provider::settle_damage(DamageCause::Projectile, 5, 15, &mut shot_worn);
    assert_eq!(effective, 2);
    assert_eq!(shot_worn[0].durability, 164);

    // A hit held up by the floor of one reduces nothing and wears nothing
    // (`TestArmorDurabilityConsumesOnlyOnReduction`, floor arm).
    let mut floored = intact_iron_armor();
    let effective = provider::settle_damage(DamageCause::Melee, 1, 15, &mut floored);
    assert_eq!(effective, 1);
    assert_eq!(floored, intact_iron_armor());

    // A zero-point set takes raw damage and stays unworn (broken-form arm of
    // the same oracle test).
    let mut broken = broken_iron_armor();
    assert_eq!(provider::armor_points(&broken), 0);
    let effective = provider::settle_damage(DamageCause::Melee, 3, 0, &mut broken);
    assert_eq!(effective, 3);
    assert_eq!(broken, broken_iron_armor());

    // Durability one clears the worn slot on break (Horizon rule).
    let mut last_point = [ItemStack::default(); 4];
    last_point[0] = armor_stack(ITEM_IRON_HELMET, 1);
    let effective = provider::settle_damage(DamageCause::Melee, 5, 2, &mut last_point);
    assert_eq!(effective, 4);
    assert_eq!(last_point[0], ItemStack::default());

    // Fall damage bypasses armor: the fall cause keeps the raw damage and
    // never wears (`TestFallDamageNotReduced`; the Go fall path calls
    // `applyFallDamage` without the reduction settle point).
    let mut fallen = intact_iron_armor();
    let effective = provider::settle_damage(DamageCause::Fall, 3, 15, &mut fallen);
    assert_eq!(effective, 3);
    assert_eq!(fallen, intact_iron_armor());

    // The four piece point values 2/6/5/2 through the frozen formula
    // `max(1, damage * (100 - 4 * points) / 100)` with damage 10: 92%, 76%,
    // 80% and 92% of ten truncate to 9/7/8/9 (`armorPieceOf`,
    // `core.ReducedDamage`).
    for (points, expected) in [(2u8, 9i32), (6, 7), (5, 8), (2, 9)] {
        assert_eq!(provider::reduced_damage(10, points), expected);
    }
    // Every point combination keeps at least one damage
    // (`core.ReducedDamage` floor).
    assert_eq!(provider::reduced_damage(1, 15), 1);
}

#[test]
fn conservation_and_duplicate_command() {
    let session = player_session();
    let actor = ActorKey::Player(session);

    let cases: Vec<(InventoryRecord, Command)> = vec![
        (
            record(0, &[(1, stack(ITEM_STONE, 7))], empty_armor()),
            Command::MenuClick(
                MenuClick::try_new(
                    MenuTarget::Inventory,
                    MenuAction::Swap {
                        slot: 13,
                        hotbar: HotbarSlot::new(1).unwrap(),
                    },
                )
                .unwrap(),
            ),
        ),
        (
            record(
                0,
                &[(0, stack(ITEM_STONE, 64)), (9, stack(ITEM_STONE, 63))],
                empty_armor(),
            ),
            Command::MenuClick(
                MenuClick::try_new(MenuTarget::Inventory, MenuAction::QuickMove { slot: 36 })
                    .unwrap(),
            ),
        ),
        (
            record(0, &[(0, armor_stack(ITEM_IRON_BOOTS, 195))], empty_armor()),
            Command::EquipArmor,
        ),
    ];
    for (index, (start, command)) in cases.iter().enumerate() {
        let (outcome, after) = settle(actor, *start, &envelope(session, 20, *command));
        assert!(outcome.is_ok(), "case {index} must settle");
        assert_ne!(&after, start, "case {index} must change the record");
        assert_eq!(
            item_totals(&after),
            item_totals(start),
            "case {index} must conserve the item multiset"
        );
    }

    // A select that changes the hotbar stages one inventory effect the
    // canonical replay hash observes, and the expected hash is minted from
    // the fixture state carrying the selected slot (`CommandSelectHotbar`
    // settlement in `packages/server/sim/entity/tick.go`).
    let start = record(0, &[(0, stack(ITEM_STONE, 5))], empty_armor());
    let selected = start.with_selected(HotbarSlot::new(4).unwrap());
    let mut expected_state = fixture(actor, start).initial;
    expected_state.inventories[0].1 = selected;
    let expected = Expected {
        events: Vec::new(),
        state_sha256: canonical_state_sha256(&expected_state),
        class: None,
        counters: TickCounters::default(),
    };
    let observed = run_phase(
        &fixture(actor, start),
        provider::run,
        command_call(&envelope(
            session,
            21,
            Command::SelectHotbar(HotbarSlot::new(4).unwrap()),
        )),
        TickBudget::full(),
    );
    assert_expected(&observed, &expected);
    let (_, after) = settle(
        actor,
        start,
        &envelope(
            session,
            22,
            Command::SelectHotbar(HotbarSlot::new(4).unwrap()),
        ),
    );
    assert_eq!(after, selected);

    // A duplicate select of the already-selected slot settles idempotently:
    // the Go settlement writes and publishes nothing when the slot is
    // unchanged, and never rejects (`tick.go` select settlement guards the
    // write with `Selected != Slot`).
    let (outcome, after) = settle(
        actor,
        start,
        &envelope(
            session,
            23,
            Command::SelectHotbar(HotbarSlot::new(0).unwrap()),
        ),
    );
    assert!(outcome.is_ok());
    assert_eq!(after, start);

    let shape_start = record(0, &[(0, stack(ITEM_STONE, 5))], empty_armor());
    let shape_envelope = envelope(
        session,
        25,
        Command::MenuClick(
            MenuClick::try_new(
                MenuTarget::Inventory,
                MenuAction::Swap {
                    slot: 40,
                    hotbar: HotbarSlot::new(0).unwrap(),
                },
            )
            .unwrap(),
        ),
    );
    let wrong_phase = RuleCall {
        phase: RulePhase::CompanionIntent,
        actor: None,
        command: Some(&shape_envelope),
        internal: None,
    };
    let (outcome, after) = settle_call(actor, shape_start, wrong_phase);
    assert!(outcome.is_err());
    assert_eq!(after, shape_start);
    let missing_command = RuleCall {
        phase: RulePhase::PlayerCommand,
        actor: Some(actor),
        command: None,
        internal: None,
    };
    let (outcome, after) = settle_call(actor, shape_start, missing_command);
    assert!(outcome.is_err());
    assert_eq!(after, shape_start);
}
