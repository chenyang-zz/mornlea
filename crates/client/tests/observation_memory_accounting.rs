use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use client::contracts::{ClientLimits, ConfirmedRevision, ObservationKey, SessionEpoch};
use client::presentation::{AcceptedObservation, PublicationConsumption};
use client::session::mirror::MirrorProvider;
use domain::{Dimension, HostileId, PlayerId, PrimedTntId};
use protocol::{
    ChunkSnapshot, HOSTILE_KIND_CREEPER, HOSTILE_KIND_NIGHTWALKER, HostileSpawn,
    HostileSpawnRecord, HostileState, HostileStateRecord, PrimedTntDespawn, PrimedTntSpawn,
    PrimedTntSpawnRecord, PrimedTntState, PrimedTntStateRecord, RemotePlayerSpawn, SectionData,
    ServerPacket,
};

struct CountingAlloc;

static TRACKING: AtomicBool = AtomicBool::new(false);
static ALLOC_BYTES: AtomicUsize = AtomicUsize::new(0);
static DEALLOC_BYTES: AtomicUsize = AtomicUsize::new(0);

// SAFETY: Delegates directly to the system allocator while counting byte totals when enabled.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if TRACKING.load(Ordering::Relaxed) {
            ALLOC_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if TRACKING.load(Ordering::Relaxed) {
            DEALLOC_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        }
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if TRACKING.load(Ordering::Relaxed) {
            DEALLOC_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
            ALLOC_BYTES.fetch_add(new_size, Ordering::Relaxed);
        }
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn measure_freed_bytes(f: impl FnOnce()) -> usize {
    ALLOC_BYTES.store(0, Ordering::SeqCst);
    DEALLOC_BYTES.store(0, Ordering::SeqCst);
    TRACKING.store(true, Ordering::SeqCst);
    f();
    TRACKING.store(false, Ordering::SeqCst);
    let dealloc = DEALLOC_BYTES.load(Ordering::SeqCst);
    let alloc = ALLOC_BYTES.load(Ordering::SeqCst);
    dealloc.saturating_sub(alloc)
}

fn stage(epoch: SessionEpoch, revision: u64, packet: ServerPacket) -> AcceptedObservation {
    let key = ObservationKey::try_new(epoch, ConfirmedRevision::new(revision), 0).unwrap();
    AcceptedObservation::try_new(key, None, packet, Vec::new()).unwrap()
}

#[test]
fn held_observation_bytes_covers_actual_retained_heap_for_dynamic_packets() {
    let epoch = SessionEpoch::try_new(1).unwrap();
    let limits = ClientLimits::try_new().unwrap();
    let mut mirror = MirrorProvider::new(epoch, limits).unwrap();
    mirror.admit().unwrap();

    let hostile = HostileId::try_new(7).unwrap();
    let spawn = ServerPacket::HostileSpawn(
        HostileSpawn::new(
            1,
            vec![HostileSpawnRecord {
                id: hostile,
                dimension: Dimension::OVERWORLD,
                position: [0.0, 64.0, 0.0],
                yaw: 0.0,
                health: 20,
                kind: HOSTILE_KIND_NIGHTWALKER,
            }],
        )
        .unwrap(),
    );
    mirror.commit(&stage(epoch, 1, spawn)).unwrap();
    mirror
        .consume(&PublicationConsumption::try_new(1, 0, 0, 0).unwrap())
        .unwrap();

    let sections: Vec<_> = (0..protocol::SECTIONS_PER_CHUNK)
        .map(|index| SectionData::direct(index as i32, vec![0; 1024]))
        .collect();
    let chunk_snapshot = ServerPacket::ChunkSnapshot(
        ChunkSnapshot::new(
            Dimension::OVERWORLD,
            0,
            0,
            1,
            sections,
            protocol::uniform_biome_sections(0),
        )
        .unwrap(),
    );
    let hostile_state = ServerPacket::HostileState(
        HostileState::new(
            2,
            vec![HostileStateRecord {
                id: hostile,
                position: [1.0, 64.0, 2.0],
                velocity: [0.0, 0.0, 0.0],
                yaw: 0.5,
                health: 20,
                kind: HOSTILE_KIND_NIGHTWALKER,
            }],
        )
        .unwrap(),
    );
    let remote_spawn = ServerPacket::RemotePlayerSpawn(
        RemotePlayerSpawn::new(
            PlayerId::try_from_bytes([0, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 9])
                .unwrap(),
            "horizon_player_name".to_owned(),
            3,
            Dimension::OVERWORLD,
            [2.0, 64.0, 3.0],
            0.0,
            0.0,
        )
        .unwrap(),
    );
    let creeper = HostileId::try_new(8).unwrap();
    let creeper_spawn = ServerPacket::HostileSpawn(
        HostileSpawn::new(
            4,
            vec![HostileSpawnRecord {
                id: creeper,
                dimension: Dimension::OVERWORLD,
                position: [3.0, 64.0, 4.0],
                yaw: 0.0,
                health: 20,
                kind: HOSTILE_KIND_CREEPER,
            }],
        )
        .unwrap(),
    );
    let tnt = PrimedTntId::try_new(11).unwrap();
    let primed_tnt_spawn = ServerPacket::PrimedTntSpawn(
        PrimedTntSpawn::new(
            5,
            vec![PrimedTntSpawnRecord {
                id: tnt,
                dimension: Dimension::OVERWORLD,
                position: [4.5, 65.0, 5.5],
                velocity: [0.02, 0.2, -0.02],
                fuse: 80,
            }],
        )
        .unwrap(),
    );
    let primed_tnt_state = ServerPacket::PrimedTntState(
        PrimedTntState::new(
            6,
            vec![PrimedTntStateRecord {
                id: tnt,
                position: [4.52, 65.16, 5.48],
                velocity: [0.0196, 0.16, -0.0196],
                fuse: 79,
            }],
        )
        .unwrap(),
    );
    let primed_tnt_despawn =
        ServerPacket::PrimedTntDespawn(PrimedTntDespawn::new(7, vec![tnt]).unwrap());
    let mut comp = domain::ItemComponents::default();
    comp.custom_name = Some(domain::items::ItemCustomName::try_new("RelicBladeOfTesting").unwrap());
    let named_stack = domain::ItemStack::try_new_with_components(
        domain::items::ITEM_STONE,
        1,
        0,
        Some(std::sync::Arc::new(comp)),
    )
    .unwrap();
    let mut hotbar = [domain::ItemStack::EMPTY; domain::items::HOTBAR_SLOTS];
    hotbar[0] = named_stack;
    let inventory_components = ServerPacket::InventoryState(
        protocol::InventoryState::new(
            0,
            hotbar,
            std::array::from_fn(|_| domain::ItemStack::EMPTY),
            std::array::from_fn(|_| domain::ItemStack::EMPTY),
            domain::ItemStack::EMPTY,
        )
        .unwrap(),
    );
    let named_group = domain::CooldownGroup::Named(
        domain::items::ResourceId::try_new("mornlea:memory_accounting_group").unwrap(),
    );
    let item_cooldown =
        ServerPacket::ItemCooldown(protocol::ItemCooldown::new(named_group, 40).unwrap());

    let rid = |raw: &str| domain::items::ResourceId::try_new(raw).unwrap();
    let inv_packet = |stack: domain::ItemStack| {
        let mut slots = [domain::ItemStack::EMPTY; domain::items::HOTBAR_SLOTS];
        slots[0] = stack;
        ServerPacket::InventoryState(
            protocol::InventoryState::new(
                0,
                slots,
                std::array::from_fn(|_| domain::ItemStack::EMPTY),
                std::array::from_fn(|_| domain::ItemStack::EMPTY),
                domain::ItemStack::EMPTY,
            )
            .unwrap(),
        )
    };
    let single_enchant = domain::ItemStack::try_new_with_components(
        domain::items::ITEM_STONE,
        1,
        0,
        Some(std::sync::Arc::new(
            domain::ItemComponents::default().with_enchantment(rid("mornlea:sharpness"), 5),
        )),
    )
    .unwrap();
    let inventory_single_enchantment = inv_packet(single_enchant);

    let build_rich = || {
        let mut spare_name = String::with_capacity(64);
        spare_name.push_str("SpareCap");
        let mut spare_text = String::with_capacity(96);
        spare_text.push_str("note");
        let mut rich = domain::ItemComponents::default()
            .with_custom_name(domain::items::ItemCustomName::try_new(spare_name).unwrap())
            .with_stored_enchantment(rid("mornlea:unbreaking"), 3)
            .with_trim(domain::items::ArmorTrim::new(
                rid("mornlea:gold"),
                rid("mornlea:coast"),
            ))
            .with_use_cooldown(
                domain::items::UseCooldown::try_new(40, Some(rid("mornlea:rich_cd"))).unwrap(),
            )
            .with_potion_contents(domain::items::PotionContents {
                potion: Some(rid("mornlea:swiftness")),
                custom_color: Some(domain::items::RgbColor::from_rgb(10, 20, 30)),
                custom_effects: vec![
                    domain::items::StatusEffectInstance::try_new(
                        rid("mornlea:speed"),
                        1,
                        200,
                        false,
                        true,
                        true,
                    )
                    .unwrap(),
                    domain::items::StatusEffectInstance::try_new(
                        rid("mornlea:haste"),
                        0,
                        120,
                        true,
                        false,
                        true,
                    )
                    .unwrap(),
                    domain::items::StatusEffectInstance::try_new(
                        rid("mornlea:regen"),
                        2,
                        80,
                        false,
                        true,
                        false,
                    )
                    .unwrap(),
                ],
                custom_name: Some(domain::items::ItemCustomName::try_new("Brew").unwrap()),
            });
        for i in 0..16u8 {
            rich = rich.with_enchantment(rid(&format!("mornlea:e{i:02}")), i + 1);
        }
        let nested = domain::ItemStack::try_new_with_components(
            domain::items::ITEM_STONE,
            1,
            0,
            Some(std::sync::Arc::new(
                domain::ItemComponents::default().with_enchantment(rid("mornlea:inner"), 2),
            )),
        )
        .unwrap();
        rich = rich.with_container_slot(0, nested);
        rich = rich.with_custom(
            rid("mornlea:text"),
            domain::ComponentValue::Text(spare_text),
        );
        rich = rich.with_custom(rid("mornlea:flag"), domain::ComponentValue::Bool(true));
        rich = rich.with_custom(rid("mornlea:num"), domain::ComponentValue::Int(42));
        for i in 0..9u8 {
            rich = rich.with_custom(
                rid(&format!("mornlea:b{i:02}")),
                domain::ComponentValue::Bytes(vec![i; 32].into_boxed_slice()),
            );
        }
        std::sync::Arc::new(rich)
    };
    let inventory_rich_components = inv_packet(
        domain::ItemStack::try_new_with_components(
            domain::items::ITEM_STONE,
            1,
            0,
            Some(build_rich()),
        )
        .unwrap(),
    );
    let item_drop_upserts_components = ServerPacket::ItemDropUpserts(
        protocol::ItemDropUpserts::new(
            10,
            vec![protocol::ItemDrop {
                id: protocol::DropId::try_new(0, domain::ChunkPos::new(0, 0), 1, 1).unwrap(),
                block_index: 5,
                item: domain::items::ITEM_STONE,
                count: 1,
                durability: 0,
                components: Some(build_rich()),
            }],
        )
        .unwrap(),
    );
    let item_cooldown_clear = ServerPacket::ItemCooldown(
        protocol::ItemCooldown::new(
            domain::CooldownGroup::Named(rid("mornlea:cleared_group_name")),
            0,
        )
        .unwrap(),
    );

    let consumption = PublicationConsumption::try_new(1, 0, 0, 0).unwrap();
    for (index, (label, packet)) in [
        ("chunk_snapshot", chunk_snapshot),
        ("hostile_state", hostile_state),
        ("remote_spawn", remote_spawn),
        ("creeper_spawn", creeper_spawn),
        ("primed_tnt_spawn", primed_tnt_spawn),
        ("primed_tnt_state", primed_tnt_state),
        ("primed_tnt_despawn", primed_tnt_despawn),
        ("inventory_components", inventory_components),
        ("item_cooldown", item_cooldown),
        ("inventory_single_enchantment", inventory_single_enchantment),
        ("inventory_rich_components", inventory_rich_components),
        ("item_drop_upserts_components", item_drop_upserts_components),
        ("item_cooldown_clear", item_cooldown_clear),
    ]
    .into_iter()
    .enumerate()
    {
        let revision = index as u64 + 2;
        mirror.commit(&stage(epoch, revision, packet)).unwrap();
        let before = mirror.held_observation_bytes().unwrap();
        let freed = measure_freed_bytes(|| {
            mirror.consume(&consumption).unwrap();
        });
        let after = mirror.held_observation_bytes().unwrap();
        let charged = before - after;
        if matches!(
            label,
            "inventory_components"
                | "inventory_single_enchantment"
                | "inventory_rich_components"
                | "item_drop_upserts_components"
                | "item_cooldown_clear"
        ) {
            assert!(
                freed > 0,
                "{label}: expected non-zero heap deallocation on consume"
            );
        }
        if label == "item_cooldown" {
            assert!(
                charged >= "mornlea:memory_accounting_group".len(),
                "{label}: expected named cooldown group bytes to be charged, got {charged}"
            );
        }
        assert!(
            freed <= charged,
            "{label}: queued observation retained {freed} heap bytes but held_observation_bytes only charged {charged} bytes"
        );
    }
}
