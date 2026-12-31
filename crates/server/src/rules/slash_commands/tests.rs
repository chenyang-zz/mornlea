use super::*;
use crate::core::acquisition::AcquiredChunkEvent;
use crate::core::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ChunkKey, ChunkRequestId,
    InventoryRecord, MenuDragState, MiningEntry, MiningProgress, RecoveredChunk, RuleEffect,
    ServerLimits, SessionKey, TickBudget, TransportKind, ViewLease,
};
use crate::core::source_acquisition::SourceGoals;
use crate::core::state::{AuthorityState, TickContext};
use crate::core::world::{PreparedChunk, ReadyChunk};
use domain::items::*;
use domain::{
    BlockPos, ChatBody, ChatIntent, ChunkPos, CommandText, ContainerKind, ContainerRef,
    CraftingSize, Dimension, DragMode, Event, EventRecipient, LookAngles, MenuTarget, MotionState,
    MotionStateParts, PlayerId, SurvivalState, SurvivalStateParts,
};
use protocol::{LoginStart, PlayIntent, admit_login};
use storage::ItemStack;
use storage::{PlayerLocation, PlayerSave};

fn player_id(tag: u8) -> PlayerId {
    PlayerId::try_from_bytes([tag, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, tag]).unwrap()
}

fn admit_player_with_health(
    state: &mut AuthorityState,
    tag: u8,
    name: &str,
    health: u8,
) -> (SessionKey, PlayerId) {
    let id = player_id(tag);
    let login = LoginStart::new(id, name, 8).unwrap();
    let inbound = LoginStart::decode_inbound(&login.encode().unwrap()).unwrap();
    let session = state
        .admit(admit_login(inbound).unwrap(), TransportKind::Memory)
        .unwrap();
    let save = PlayerSave {
        player_id: storage::PlayerId::from_bytes(id.bytes()),
        revision: 1,
        display_name: name.to_owned(),
        current: PlayerLocation {
            dimension: 0,
            position: [0.5, 65.0, 0.5],
        },
        yaw: 0.0,
        pitch: 0.0,
        safe: None,
        inventory: storage::Inventory::default(),
        health: f32::from(health),
        hunger: 20,
        saturation: 5.0,
        exhaustion: 0.0,
        respawn_present: false,
        respawn_position: [0.0; 3],
        respawn_dimension: 0,
        armor: [ItemStack::EMPTY; 4],
    };
    let actor = ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new([0.5, 65.0, 0.5]).unwrap(),
            velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
            on_ground: true,
        }),
        LookAngles::try_new(0.0, 0.0).unwrap(),
        SurvivalState::try_new(SurvivalStateParts {
            health,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .unwrap(),
        ActorBody::Player(save),
    )
    .unwrap();
    let mut ctx = TickContext::restage(state, TickBudget::full());
    ctx.stage(RuleEffect::Actor(actor)).unwrap();
    ctx.preload_inventory(ActorKey::Player(session), InventoryRecord::empty());
    let residents = ctx.resident_snapshot();
    drop(ctx);
    state.commit_residents(residents);
    (session, id)
}

fn flat_chunk_with_blocks(blocks: &[(BlockPos, u16)]) -> storage::Chunk {
    let mut section_cells = [[0u16; 4096]; 24];
    for x in 0..16 {
        for z in 0..16 {
            section_cells[4][z * 16 + x] = domain::blocks::STONE;
        }
    }
    for &(pos, block) in blocks {
        let sec = ((pos.y() + 64) / 16) as usize;
        let ly = ((pos.y() + 64) % 16) as usize;
        let lx = pos.x().rem_euclid(16) as usize;
        let lz = pos.z().rem_euclid(16) as usize;
        section_cells[sec][ly * 256 + lz * 16 + lx] = block;
    }
    let sections = section_cells
        .iter()
        .map(|cells| {
            if cells.iter().all(|&b| b == cells[0]) {
                storage::ContainerSnapshot {
                    kind: storage::StorageKind::Single,
                    bits: 0,
                    single: cells[0],
                    palette: Vec::new(),
                    packed: Vec::new(),
                }
            } else {
                let mut packed = vec![0u64; 1024];
                for (i, &block) in cells.iter().enumerate() {
                    packed[i / 4] |= u64::from(block) << ((i % 4) * 15);
                }
                storage::ContainerSnapshot {
                    kind: storage::StorageKind::Direct,
                    bits: 15,
                    single: 0,
                    palette: Vec::new(),
                    packed,
                }
            }
        })
        .collect();
    storage::Chunk {
        sections,
        biomes: storage::uniform_biome_sections(0),
        drops: std::iter::repeat_with(Default::default).take(32).collect(),
        furnaces: std::iter::repeat_with(Default::default).take(32).collect(),
        chests: std::iter::repeat_with(Default::default).take(16).collect(),
    }
}

fn preload_chunk_in(
    state: &mut AuthorityState,
    dimension: Dimension,
    pos: ChunkPos,
    blocks: &[(BlockPos, u16)],
) {
    let key = ChunkKey { dimension, pos };
    let mut ctx = TickContext::restage(state, TickBudget::full());
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(key, 1, 1, flat_chunk_with_blocks(blocks)).unwrap(),
    );
    let residents = ctx.resident_snapshot();
    drop(ctx);
    state.commit_residents(residents);
}

fn preload_chunk(state: &mut AuthorityState, pos: ChunkPos, blocks: &[(BlockPos, u16)]) {
    preload_chunk_in(state, Dimension::OVERWORLD, pos, blocks);
}

fn offer_source_chunk_with(
    state: &mut AuthorityState,
    key: ChunkKey,
    blocks: &[(BlockPos, u16)],
    drops: Vec<storage::DropSlot>,
) {
    let reservation = state
        .reserve_chunk_load(key)
        .expect("SourceGoals should want the target chunk");
    let request = ChunkRequestId::try_new(reservation.generation()).unwrap();
    state.bind_chunk_load(reservation, request).unwrap();
    let mut chunk = flat_chunk_with_blocks(blocks);
    chunk.drops = drops;
    let prepared = PreparedChunk::try_new(
        key,
        reservation.generation(),
        RecoveredChunk {
            chunk,
            revision: 1,
            persisted_revision: 1,
            needs_rewrite: false,
            recovered: false,
        },
    )
    .unwrap();
    state
        .offer_acquired(AcquiredChunkEvent::Load {
            key,
            generation: reservation.generation(),
            request,
            result: Ok(Some(prepared)),
        })
        .unwrap();
}

fn offer_source_chunk(state: &mut AuthorityState, key: ChunkKey) {
    offer_source_chunk_with(
        state,
        key,
        &[],
        std::iter::repeat_with(Default::default).take(32).collect(),
    );
}

fn persisted_source_authority() -> AuthorityState {
    let mut state = AuthorityState::try_new_with_metadata(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        storage::Metadata {
            generation: domain::WorldGenSettings::with_defaults(42),
            spawn_dimension: i32::from(Dimension::OVERWORLD.get()),
            spawn_anchor: storage::MetadataChunkPos { x: 0, z: 0 },
            world_time_ticks: 0,
            day_phase_offset: 0,
            weather_kind: 0,
            weather_ticks_remaining: 0,
            depths_spawn_anchor: storage::MetadataChunkPos { x: 0, z: 0 },
            depths_seed_salt: 0x9e37_79b9_7f4a_7c15,
            difficulty: 0,
        },
    )
    .unwrap();
    state.enable_source_player_restoration(1).unwrap();
    state.enable_live_chunks().unwrap();
    state.enable_actor_saves().unwrap();
    state.enable_player_persistence().unwrap();
    state
}

fn connect_persisted_player(state: &mut AuthorityState, tag: u8, name: &str) -> SessionKey {
    let login = LoginStart::new(player_id(tag), name, 2).unwrap();
    let inbound = LoginStart::decode_inbound(&login.encode().unwrap()).unwrap();
    let session = state
        .prepare(admit_login(inbound).unwrap(), TransportKind::Memory)
        .unwrap();
    assert!(!state.prepare_player_cache(session).unwrap());
    state.install(session, None).unwrap();
    state.activate(session).unwrap();
    session
}

fn full_inventory_with_transient_items() -> InventoryRecord {
    let mut inv = InventoryRecord::empty();
    inv.slots = std::array::from_fn(|_| ItemStack::plain(ITEM_STONE, 64, 0));
    inv.carried = ItemStack {
        components: None,
        item: ITEM_TORCH,
        count: 3,
        durability: 0,
    };
    inv.crafting[0] = ItemStack {
        components: None,
        item: ITEM_STICK,
        count: 2,
        durability: 0,
    };
    inv.crafting_size = CraftingSize::Workbench;
    inv
}

fn sample_drag() -> MenuDragState {
    MenuDragState {
        target: MenuTarget::Inventory,
        mode: DragMode::EvenSplit,
        len: 1,
        slots: [0; 63],
    }
}

fn sample_view_lease(session: SessionKey) -> ViewLease {
    ViewLease::new(
        session,
        ContainerRef::try_new(ChunkPos::new(0, 0), ContainerKind::Chest, 0, 1).unwrap(),
    )
}

fn test_authority() -> (AuthorityState, SessionKey) {
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap();
    let (session, _) = admit_player_with_health(&mut state, 1, "Ada", 20);
    (state, session)
}

fn send_chat(state: &mut AuthorityState, session: SessionKey, text: &str) {
    state
        .submit(
            session,
            PlayIntent::Chat(
                ChatIntent::try_new(CommandText::try_from_canonical(text.to_owned()).unwrap())
                    .unwrap(),
            ),
        )
        .unwrap();
}

fn speech_events(events: &[domain::RoutedEvent]) -> Vec<(EventRecipient, String)> {
    events
        .iter()
        .filter_map(|event| match event.event() {
            Event::Chat(chat) => match chat.body() {
                ChatBody::Speech { text, .. } => {
                    Some((event.recipient(), text.as_str().to_owned()))
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn parser_validates_all_slash_commands_and_rejects_invalid_boundaries() {
    assert_eq!(parse_slash_command("/help"), Ok(SlashCommand::Help));
    assert_eq!(
        parse_slash_command("/time set day"),
        Ok(SlashCommand::TimeSet(1_000))
    );
    assert_eq!(
        parse_slash_command("/time set noon"),
        Ok(SlashCommand::TimeSet(6_000))
    );
    assert_eq!(
        parse_slash_command("/time set night"),
        Ok(SlashCommand::TimeSet(13_000))
    );
    assert_eq!(
        parse_slash_command("/time set midnight"),
        Ok(SlashCommand::TimeSet(18_000))
    );
    assert_eq!(
        parse_slash_command("/time set 4200"),
        Ok(SlashCommand::TimeSet(4_200))
    );
    assert_eq!(
        parse_slash_command("/time query"),
        Ok(SlashCommand::TimeQuery)
    );
    assert_eq!(
        parse_slash_command("/weather rain"),
        Ok(SlashCommand::Weather(Weather::Rain))
    );
    assert_eq!(
        parse_slash_command("/difficulty"),
        Ok(SlashCommand::DifficultyQuery)
    );
    assert_eq!(
        parse_slash_command("/DIFFICULTY"),
        Ok(SlashCommand::DifficultyQuery)
    );
    assert_eq!(
        parse_slash_command("/difficulty peaceful"),
        Ok(SlashCommand::Difficulty(SurvivalDifficulty::Peaceful))
    );
    assert_eq!(
        parse_slash_command("/difficulty easy"),
        Ok(SlashCommand::Difficulty(SurvivalDifficulty::Easy))
    );
    assert_eq!(
        parse_slash_command("/difficulty EASY"),
        Ok(SlashCommand::Difficulty(SurvivalDifficulty::Easy))
    );
    assert_eq!(
        parse_slash_command("/difficulty normal"),
        Ok(SlashCommand::Difficulty(SurvivalDifficulty::Normal))
    );
    assert_eq!(
        parse_slash_command("/difficulty hard"),
        Ok(SlashCommand::Difficulty(SurvivalDifficulty::Hard))
    );
    assert_eq!(
        parse_slash_command("/difficulty extreme"),
        Err("Usage: /difficulty [peaceful|easy|normal|hard]")
    );
    assert_eq!(
        parse_slash_command("/difficulty easy extra"),
        Err("Usage: /difficulty [peaceful|easy|normal|hard]")
    );
    assert_eq!(
        parse_slash_command("/dimension"),
        Ok(SlashCommand::DimensionQuery)
    );
    assert_eq!(
        parse_slash_command("/DIMENSION"),
        Ok(SlashCommand::DimensionQuery)
    );
    assert_eq!(
        parse_slash_command("/dimension depths"),
        Ok(SlashCommand::DimensionSwitch(Dimension::DEPTHS))
    );
    assert_eq!(
        parse_slash_command("/dimension overworld"),
        Ok(SlashCommand::DimensionSwitch(Dimension::OVERWORLD))
    );
    assert_eq!(
        parse_slash_command("/dimension mornlea:depths"),
        Ok(SlashCommand::DimensionSwitch(Dimension::DEPTHS))
    );
    assert_eq!(
        parse_slash_command("/dimension MORNLEA:OVERWORLD"),
        Ok(SlashCommand::DimensionSwitch(Dimension::OVERWORLD))
    );
    assert_eq!(dimension_label(Dimension::OVERWORLD), "overworld");
    assert_eq!(dimension_label(Dimension::DEPTHS), "depths");
    assert_eq!(
        parse_slash_command("/give bone_meal 16"),
        Ok(SlashCommand::Give(ItemStack {
            components: None,
            item: ITEM_BONE_MEAL,
            count: 16,
            durability: 0,
        }))
    );
    assert_eq!(
        parse_slash_command("/give 10"),
        Ok(SlashCommand::Give(ItemStack {
            components: None,
            item: ITEM_STONE_PICKAXE,
            count: 1,
            durability: 131,
        }))
    );
    for (name, item, durability) in [
        ("stone_shovel", ITEM_STONE_SHOVEL, 131),
        ("iron_shovel", ITEM_IRON_SHOVEL, 250),
        ("shears", ITEM_SHEARS, 238),
        ("flint_and_steel", ITEM_FLINT_AND_STEEL, 64),
    ] {
        assert_eq!(
            parse_slash_command(&format!("/give {name}")),
            Ok(SlashCommand::Give(ItemStack {
                components: None,
                item,
                count: 1,
                durability,
            }))
        );
    }
    for (name, item, count) in [
        ("flint", ITEM_FLINT, 8),
        ("feather", ITEM_FEATHER, 4),
        ("deepslate", domain::items::ITEM_DEEPSLATE, 16),
        (
            "cobbled_deepslate",
            domain::items::ITEM_COBBLED_DEEPSLATE,
            8,
        ),
        ("raw_copper", domain::items::ITEM_RAW_COPPER, 3),
        ("copper_ingot", domain::items::ITEM_COPPER_INGOT, 5),
        ("raw_gold", domain::items::ITEM_RAW_GOLD, 2),
        ("gold_ingot", domain::items::ITEM_GOLD_INGOT, 4),
        ("redstone", domain::items::ITEM_REDSTONE, 12),
        ("lapis_lazuli", domain::items::ITEM_LAPIS_LAZULI, 6),
        ("diamond", domain::items::ITEM_DIAMOND, 4),
        ("birch_log", ITEM_BIRCH_LOG, 4),
        ("spruce_log", ITEM_SPRUCE_LOG, 4),
        ("jungle_log", ITEM_JUNGLE_LOG, 4),
        ("acacia_log", ITEM_ACACIA_LOG, 4),
        ("birch_planks", ITEM_BIRCH_PLANKS, 8),
        ("spruce_planks", ITEM_SPRUCE_PLANKS, 8),
        ("jungle_planks", ITEM_JUNGLE_PLANKS, 8),
        ("acacia_planks", ITEM_ACACIA_PLANKS, 8),
        ("birch_leaves", ITEM_BIRCH_LEAVES, 8),
        ("spruce_leaves", ITEM_SPRUCE_LEAVES, 8),
        ("jungle_leaves", ITEM_JUNGLE_LEAVES, 8),
        ("acacia_leaves", ITEM_ACACIA_LEAVES, 8),
        ("birch_sapling", ITEM_BIRCH_SAPLING, 4),
        ("spruce_sapling", ITEM_SPRUCE_SAPLING, 4),
        ("jungle_sapling", ITEM_JUNGLE_SAPLING, 4),
        ("acacia_sapling", ITEM_ACACIA_SAPLING, 4),
        ("dandelion", ITEM_DANDELION, 2),
        ("poppy", ITEM_POPPY, 2),
        ("blue_orchid", ITEM_BLUE_ORCHID, 2),
        ("allium", ITEM_ALLIUM, 2),
        ("azure_bluet", ITEM_AZURE_BLUET, 2),
        ("oxeye_daisy", ITEM_OXEYE_DAISY, 2),
        ("cornflower", ITEM_CORNFLOWER, 2),
        ("lily_of_the_valley", ITEM_LILY_OF_THE_VALLEY, 2),
        ("fern", ITEM_FERN, 2),
        ("sugar_cane", ITEM_SUGAR_CANE, 4),
        ("cactus", ITEM_CACTUS, 4),
        ("brown_mushroom", ITEM_BROWN_MUSHROOM, 2),
        ("red_mushroom", ITEM_RED_MUSHROOM, 2),
        ("pumpkin", ITEM_PUMPKIN, 2),
        ("melon", ITEM_MELON, 2),
        ("melon_slice", ITEM_MELON_SLICE, 9),
        ("oak_stairs", ITEM_OAK_STAIRS, 4),
        ("cobblestone_stairs", ITEM_COBBLESTONE_STAIRS, 4),
        ("oak_slab", ITEM_OAK_SLAB, 6),
        ("cobblestone_slab", ITEM_COBBLESTONE_SLAB, 6),
        ("oak_fence", ITEM_OAK_FENCE, 3),
        ("oak_fence_gate", ITEM_OAK_FENCE_GATE, 1),
        ("oak_trapdoor", ITEM_OAK_TRAPDOOR, 2),
        ("ladder", ITEM_LADDER, 3),
        ("cobblestone_wall", ITEM_COBBLESTONE_WALL, 6),
        ("glass_pane", ITEM_GLASS_PANE, 16),
        ("iron_bars", ITEM_IRON_BARS, 16),
        ("white_carpet", ITEM_WHITE_CARPET, 3),
        ("lava_bucket", ITEM_LAVA_BUCKET, 1),
        ("obsidian", ITEM_OBSIDIAN, 4),
        ("basalt", ITEM_BASALT, 8),
        ("soul_soil", ITEM_SOUL_SOIL, 8),
        ("blue_ice", ITEM_BLUE_ICE, 4),
        ("sandstone", ITEM_SANDSTONE, 16),
        ("coal_block", ITEM_COAL_BLOCK, 4),
        ("copper_block", ITEM_COPPER_BLOCK, 4),
        ("gold_block", ITEM_GOLD_BLOCK, 4),
        ("redstone_block", ITEM_REDSTONE_BLOCK, 4),
        ("lapis_block", ITEM_LAPIS_BLOCK, 4),
        ("diamond_block", ITEM_DIAMOND_BLOCK, 4),
        ("iron_nugget", ITEM_IRON_NUGGET, 9),
        ("lantern", ITEM_LANTERN, 4),
        ("campfire", ITEM_CAMPFIRE, 2),
        ("glowstone", ITEM_GLOWSTONE, 4),
        ("glowstone_dust", ITEM_GLOWSTONE_DUST, 8),
        ("red_wool", ITEM_RED_WOOL, 6),
        ("cyan_bed", ITEM_CYAN_BED, 1),
        ("anvil", ITEM_ANVIL, 1),
        ("chipped_anvil", ITEM_CHIPPED_ANVIL, 1),
        ("damaged_anvil", ITEM_DAMAGED_ANVIL, 1),
        ("enchanting_table", ITEM_ENCHANTING_TABLE, 1),
        ("bookshelf", ITEM_BOOKSHELF, 4),
        ("paper", ITEM_PAPER, 12),
        ("leather", ITEM_LEATHER, 6),
        ("book", ITEM_BOOK, 3),
        ("barrel", ITEM_BARREL, 2),
        ("composter", ITEM_COMPOSTER, 2),
        ("oak_sign", ITEM_OAK_SIGN, 16),
        ("red_sand", ITEM_RED_SAND, 8),
        ("white_concrete_powder", ITEM_WHITE_CONCRETE_POWDER, 8),
        ("white_concrete", ITEM_WHITE_CONCRETE, 8),
        ("dragon_egg", ITEM_DRAGON_EGG, 1),
        ("pointed_dripstone", ITEM_POINTED_DRIPSTONE, 4),
        ("apple", ITEM_APPLE, 4),
        ("netherrack", ITEM_NETHERRACK, 16),
        ("tnt", ITEM_TNT, 4),
        ("gunpowder", ITEM_GUNPOWDER, 5),
        ("redstone_torch", ITEM_REDSTONE_TORCH, 4),
        ("sea_lantern", ITEM_SEA_LANTERN, 4),
        ("jack_o_lantern", ITEM_JACK_O_LANTERN, 4),
        ("soul_torch", ITEM_SOUL_TORCH, 4),
        ("soul_lantern", ITEM_SOUL_LANTERN, 4),
        ("soul_campfire", ITEM_SOUL_CAMPFIRE, 2),
        ("redstone_lamp", ITEM_REDSTONE_LAMP, 4),
        ("shroomlight", ITEM_SHROOMLIGHT, 4),
        ("magma_block", ITEM_MAGMA_BLOCK, 4),
        ("crying_obsidian", ITEM_CRYING_OBSIDIAN, 4),
    ] {
        assert_eq!(
            parse_slash_command(&format!("/give {name} {count}")),
            Ok(SlashCommand::Give(ItemStack {
                components: None,
                item,
                count,
                durability: 0,
            }))
        );
        assert_eq!(item_label(item), name);
    }
    assert_eq!(
        parse_slash_command("/give white_bed 1"),
        Ok(SlashCommand::Give(ItemStack {
            components: None,
            item: ITEM_BED,
            count: 1,
            durability: 0,
        }))
    );
    assert_eq!(
        parse_slash_command("/tp 10 70 -5.5"),
        Ok(SlashCommand::Teleport {
            dimension: None,
            position: FiniteVec3::try_new([10.0, 70.0, -5.5]).unwrap(),
        })
    );
    assert_eq!(
        parse_slash_command("/tp depths 8.5 65.0 8.5"),
        Ok(SlashCommand::Teleport {
            dimension: Some(Dimension::DEPTHS),
            position: FiniteVec3::try_new([8.5, 65.0, 8.5]).unwrap(),
        })
    );
    assert_eq!(
        parse_slash_command("/tp MORNLEA:DEPTHS 8.5 65.0 8.5"),
        Ok(SlashCommand::Teleport {
            dimension: Some(Dimension::DEPTHS),
            position: FiniteVec3::try_new([8.5, 65.0, 8.5]).unwrap(),
        })
    );

    for invalid in [
        "/unknown",
        "/help extra",
        "/time set -1",
        "/weather fog",
        "/difficulty extreme",
        "/difficulty easy extra",
        "/dimension nether",
        "/dimension minecraft:depths",
        "/dimension depths extra",
        "/give 0 1",
        "/give 205 1",
        "/give flint_and_steel 2",
        "/give oak_sign 17",
        "/give lava_bucket 2",
        "/give nonexistent 1",
        "/give stone 0",
        "/give stone 65",
        "/give stone_pickaxe 2",
        "/tp 0 400 0",
        "/tp nan 64 0",
        "/tp 1 2",
        "/tp nether 8.5 65.0 8.5",
        "/tp depths 1 2",
        "/tp depths 0 400 0",
        "/tp depths 1 2 3 4",
    ] {
        assert!(parse_slash_command(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn slash_commands_mutate_world_inventory_and_teleport_with_reset_flag() {
    let (mut state, session) = test_authority();
    preload_chunk(&mut state, ChunkPos::new(0, -1), &[]);
    send_chat(&mut state, session, "/help");
    let help_tick = state.advance_tick_full().unwrap();
    let replies = speech_events(&help_tick.events);
    assert_eq!(
        replies,
        vec![(EventRecipient::Session(session.get()), HELP_TEXT.to_owned())]
    );

    send_chat(&mut state, session, "/time set night");
    send_chat(&mut state, session, "/weather thunder");
    send_chat(&mut state, session, "/difficulty hard");
    send_chat(&mut state, session, "/give iron_ingot 12");
    send_chat(&mut state, session, "/tp 12.5 72.0 -8.25");
    let tick = state.advance_tick_full().unwrap();

    let env = state.residents().environment.expect("environment");
    assert_eq!(env.weather, Weather::Thunder);
    assert_eq!(env.difficulty, SurvivalDifficulty::Hard.to_wire());
    assert_eq!(
        display_time(env.world_time - 1, env.day_phase_offset, env.season_offset),
        13_000
    );

    let inv = &state.residents().inventories[&ActorKey::Player(session)];
    assert_eq!(
        inv.slots[0],
        ItemStack {
            components: None,
            item: ITEM_IRON_INGOT,
            count: 12,
            durability: 0,
        }
    );

    let player_state = tick
        .events
        .iter()
        .find_map(|event| match event.event() {
            Event::PlayerState(ps) => Some(ps),
            _ => None,
        })
        .expect("player state published");
    assert!(player_state.reset(), "/tp must publish reset=true");
    assert_eq!(player_state.motion().position().get(), [12.5, 72.0, -8.25]);
    assert!(
        !state.residents().runtimes[&ActorKey::Player(session)].reset,
        "reset clears after publication"
    );

    send_chat(&mut state, session, "/time query");
    let query_tick = state.advance_tick_full().unwrap();
    let query_replies = speech_events(&query_tick.events);
    assert_eq!(query_replies.len(), 1);
    assert_eq!(query_replies[0].0, EventRecipient::Session(session.get()));
    assert!(query_replies[0].1.starts_with("Time is "));

    let offset = day_phase_offset_for(1_234, 60_000, 13_000);
    let effective = display_time(1_234, offset, 60_000);
    assert!((12_999..=13_001).contains(&effective));
}

#[test]
fn non_operator_can_query_and_help_but_mutating_commands_are_denied() {
    let (mut state, first) = test_authority();
    let (second, second_id) = admit_player_with_health(&mut state, 2, "Bob", 20);
    preload_chunk(&mut state, ChunkPos::new(0, 0), &[]);
    assert!(state.is_operator(player_id(1)));
    assert!(!state.is_operator(second_id));

    send_chat(&mut state, second, "/help");
    send_chat(&mut state, second, "/time query");
    send_chat(&mut state, second, "/dimension");
    for denied in [
        "/time set night",
        "/weather rain",
        "/difficulty hard",
        "/dimension depths",
        "/give stone 4",
        "/tp 4.5 65.0 4.5",
        "/tp depths 4.5 65.0 4.5",
    ] {
        send_chat(&mut state, second, denied);
    }
    let tick = state.advance_tick_full().unwrap();
    let replies = speech_events(&tick.events);
    assert_eq!(replies.len(), 10);
    assert!(
        replies
            .iter()
            .all(|(recipient, _)| *recipient == EventRecipient::Session(second.get())),
        "non-operator responses stay sender-only"
    );
    assert_eq!(replies[0].1, HELP_TEXT);
    assert!(replies[1].1.starts_with("Time is "));
    assert_eq!(replies[2].1, "Dimension is overworld.");
    for (_, text) in &replies[3..] {
        assert_eq!(text, "Permission denied: operator privileges required.");
    }
    let env = state.residents().environment.expect("environment");
    assert_eq!(env.weather, Weather::Clear);
    assert_eq!(env.difficulty, SurvivalDifficulty::Normal.to_wire());
    assert_eq!(
        state.residents().inventories[&ActorKey::Player(second)].slots[0],
        ItemStack::default()
    );
    let bob_pos = state
        .residents()
        .actors
        .iter()
        .find(|a| a.key == ActorKey::Player(second))
        .unwrap()
        .motion
        .position()
        .get();
    assert_eq!(bob_pos, [0.5, 65.0, 0.5]);

    state.set_operator(second_id, true);
    state.set_operator(player_id(1), false);
    assert!(state.is_operator(second_id));
    assert!(!state.is_operator(player_id(1)));

    send_chat(&mut state, first, "/weather rain");
    send_chat(&mut state, second, "/weather rain");
    let promoted = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&promoted.events),
        vec![
            (
                EventRecipient::Session(first.get()),
                "Permission denied: operator privileges required.".to_owned(),
            ),
            (EventRecipient::Broadcast, "Weather set to rain.".to_owned()),
        ]
    );
}

#[test]
fn failed_prepared_login_does_not_consume_first_operator_assignment() {
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        0,
    )
    .unwrap();

    let login = |tag: u8, name: &str| {
        let id = player_id(tag);
        let start = protocol::LoginStart::new(id, name, 8).unwrap();
        let inbound = protocol::LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
        (id, protocol::admit_login(inbound).unwrap())
    };

    let (failed_id, failed_login) = login(1, "FailedFirst");
    let failed_session = state.prepare(failed_login, TransportKind::Memory).unwrap();
    assert!(!state.is_operator(failed_id));
    state
        .retire(failed_session, crate::contracts::CloseReason::PeerGone)
        .unwrap();
    assert!(!state.is_operator(failed_id));

    let (first_active_id, first_active_login) = login(2, "FirstActive");
    let first_active_session = state
        .prepare(first_active_login, TransportKind::Memory)
        .unwrap();
    assert!(!state.is_operator(first_active_id));
    state.install(first_active_session, None).unwrap();
    assert!(!state.is_operator(first_active_id));
    state.activate(first_active_session).unwrap();
    assert!(state.is_operator(first_active_id));

    let (second_active_id, second_active_login) = login(3, "SecondActive");
    let second_active_session = state
        .prepare(second_active_login, TransportKind::Memory)
        .unwrap();
    state.install(second_active_session, None).unwrap();
    state.activate(second_active_session).unwrap();
    assert!(!state.is_operator(second_active_id));
}

#[test]
fn dead_player_cannot_use_give_or_teleport() {
    let mut state = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap();
    let (session, _) = admit_player_with_health(&mut state, 1, "Ada", 0);
    preload_chunk(&mut state, ChunkPos::new(0, 0), &[]);

    send_chat(&mut state, session, "/dimension");
    send_chat(&mut state, session, "/give stone 8");
    send_chat(&mut state, session, "/tp 4.5 65.0 4.5");
    send_chat(&mut state, session, "/dimension depths");
    let tick = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&tick.events),
        vec![
            (
                EventRecipient::Session(session.get()),
                "Dimension is overworld.".to_owned(),
            ),
            (
                EventRecipient::Session(session.get()),
                "Cannot use this command while dead.".to_owned(),
            ),
            (
                EventRecipient::Session(session.get()),
                "Cannot use this command while dead.".to_owned(),
            ),
            (
                EventRecipient::Session(session.get()),
                "Cannot use this command while dead.".to_owned(),
            ),
        ]
    );
    assert_eq!(
        state.residents().inventories[&ActorKey::Player(session)].slots[0],
        ItemStack::default()
    );
    let pos = state
        .residents()
        .actors
        .iter()
        .find(|a| a.key == ActorKey::Player(session))
        .unwrap()
        .motion
        .position()
        .get();
    assert_eq!(pos, [0.5, 65.0, 0.5]);
}

#[test]
fn safe_teleport_rejects_unloaded_and_obstructed_targets_and_wakes_sleepers() {
    let (mut state, session) = test_authority();
    let (_awake, _) = admit_player_with_health(&mut state, 2, "Bob", 20);
    preload_chunk(
        &mut state,
        ChunkPos::new(0, 0),
        &[(BlockPos::new(5, 66, 5), domain::blocks::STONE)],
    );
    {
        let mut ctx = TickContext::restage(&mut state, TickBudget::full());
        ctx.set_sleeping(vec![session]);
        let residents = ctx.resident_snapshot();
        drop(ctx);
        state.commit_residents(residents);
    }

    send_chat(&mut state, session, "/tp 64.5 65.0 64.5");
    send_chat(&mut state, session, "/tp 5.5 65.0 5.5");
    let refused = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&refused.events),
        vec![
            (
                EventRecipient::Session(session.get()),
                "Target chunk is not loaded.".to_owned(),
            ),
            (
                EventRecipient::Session(session.get()),
                "Target position is obstructed.".to_owned(),
            ),
        ]
    );
    assert!(
        state.residents().sleeping.contains(&session),
        "refused teleport keeps sleeping state"
    );
    let pos_after_refusal = state
        .residents()
        .actors
        .iter()
        .find(|a| a.key == ActorKey::Player(session))
        .unwrap()
        .motion
        .position()
        .get();
    assert_eq!(pos_after_refusal, [0.5, 65.0, 0.5]);

    send_chat(&mut state, session, "/tp 8.5 65.0 8.5");
    let accepted = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&accepted.events),
        vec![(
            EventRecipient::Session(session.get()),
            "Teleported to 8.5 65.0 8.5.".to_owned(),
        )]
    );
    assert!(
        !state.residents().sleeping.contains(&session),
        "successful teleport wakes sleeping player"
    );
    let player_state = accepted
        .events
        .iter()
        .find_map(|event| match event.event() {
            Event::PlayerState(ps) => Some(ps),
            _ => None,
        })
        .expect("player state published");
    assert!(player_state.reset());
    assert_eq!(player_state.motion().position().get(), [8.5, 65.0, 8.5]);
}

#[test]
fn difficulty_query_and_easy_update_enforce_permissions_and_persist() {
    let (mut state, operator) = test_authority();
    let (guest, _) = admit_player_with_health(&mut state, 2, "Bob", 20);

    send_chat(&mut state, guest, "/difficulty");
    send_chat(&mut state, operator, "/difficulty");
    send_chat(&mut state, guest, "/difficulty easy");
    let initial_tick = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&initial_tick.events),
        vec![
            (
                EventRecipient::Session(guest.get()),
                "Difficulty is normal.".to_owned(),
            ),
            (
                EventRecipient::Session(operator.get()),
                "Difficulty is normal.".to_owned(),
            ),
            (
                EventRecipient::Session(guest.get()),
                "Permission denied: operator privileges required.".to_owned(),
            ),
        ]
    );
    assert_eq!(
        state
            .residents()
            .environment
            .expect("environment")
            .difficulty,
        SurvivalDifficulty::Normal.to_wire()
    );

    send_chat(&mut state, operator, "/difficulty easy");
    let update_tick = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&update_tick.events),
        vec![(
            EventRecipient::Broadcast,
            "Difficulty set to easy.".to_owned(),
        )]
    );
    assert_eq!(
        state
            .residents()
            .environment
            .expect("environment")
            .difficulty,
        SurvivalDifficulty::Easy.to_wire()
    );
    match state.metadata_snapshot().value {
        crate::contracts::SaveValue::Metadata(metadata) => {
            assert_eq!(metadata.difficulty, SurvivalDifficulty::Easy.to_wire());
        }
        other => panic!("expected metadata snapshot, got {other:?}"),
    }

    send_chat(&mut state, guest, "/difficulty");
    send_chat(&mut state, operator, "/difficulty");
    let query_tick = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&query_tick.events),
        vec![
            (
                EventRecipient::Session(guest.get()),
                "Difficulty is easy.".to_owned(),
            ),
            (
                EventRecipient::Session(operator.get()),
                "Difficulty is easy.".to_owned(),
            ),
        ]
    );
}

#[test]
fn ready_chunk_dimension_switch_and_cross_dimension_tp_update_actor_save_and_state() {
    let (mut state, session) = test_authority();
    preload_chunk_in(&mut state, Dimension::OVERWORLD, ChunkPos::new(0, 0), &[]);
    preload_chunk_in(&mut state, Dimension::DEPTHS, ChunkPos::new(0, 0), &[]);
    {
        let mut residents = state.residents();
        residents.sleeping.insert(session);
        residents.mining.insert(
            ActorKey::Player(session),
            MiningProgress {
                actor: ActorKey::Player(session),
                dimension: Dimension::OVERWORLD,
                state: MiningEntry::Cooldown { remaining: 1 },
                last_tick: 0,
            },
        );
        state.commit_residents(residents);
    }

    send_chat(&mut state, session, "/dimension depths");
    let switch_tick = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&switch_tick.events),
        vec![(
            EventRecipient::Session(session.get()),
            "Switched dimension to depths at 0.5 1.0 0.5.".to_owned(),
        )]
    );
    assert!(
        !state.residents().sleeping.contains(&session),
        "dimension switch wakes sleeping player"
    );
    let actor = state
        .residents()
        .actors
        .into_iter()
        .find(|a| a.key == ActorKey::Player(session))
        .unwrap();
    assert_eq!(actor.dimension, Dimension::DEPTHS);
    assert!(actor.motion.on_ground());
    assert_eq!(actor.motion.position().get(), [0.5, 1.0, 0.5]);
    match actor.body {
        ActorBody::Player(save) => {
            assert_eq!(save.current.dimension, i32::from(Dimension::DEPTHS.get()));
            assert_eq!(save.current.position, [0.5, 1.0, 0.5]);
        }
        _ => panic!("expected player body"),
    }
    let switched_ps = switch_tick
        .events
        .iter()
        .find_map(|event| match event.event() {
            Event::PlayerState(ps) => Some(ps),
            _ => None,
        })
        .expect("player state published");
    assert_eq!(switched_ps.dimension(), Dimension::DEPTHS);
    assert!(switched_ps.ready());
    assert!(switched_ps.reset());

    send_chat(&mut state, session, "/dimension");
    send_chat(&mut state, session, "/dimension depths");
    let repeat_tick = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&repeat_tick.events),
        vec![
            (
                EventRecipient::Session(session.get()),
                "Dimension is depths.".to_owned(),
            ),
            (
                EventRecipient::Session(session.get()),
                "Already in depths.".to_owned(),
            ),
        ]
    );
    let repeat_ps = repeat_tick
        .events
        .iter()
        .find_map(|event| match event.event() {
            Event::PlayerState(ps) => Some(ps),
            _ => None,
        })
        .expect("player state published");
    assert!(!repeat_ps.reset(), "idempotent /dimension does not reset");

    {
        let mut residents = state.residents();
        residents
            .runtimes
            .get_mut(&ActorKey::Player(session))
            .expect("player runtime")
            .drag = Some(sample_drag());
        state.commit_residents(residents);
    }
    state.commit_viewers(std::collections::BTreeMap::from([(
        session,
        sample_view_lease(session),
    )]));

    send_chat(&mut state, session, "/tp overworld 8.5 65.0 8.5");
    let tp_back_tick = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&tp_back_tick.events),
        vec![(
            EventRecipient::Session(session.get()),
            "Teleported to overworld 8.5 65.0 8.5.".to_owned(),
        )]
    );
    assert_eq!(
        state.residents().runtimes[&ActorKey::Player(session)].drag,
        None
    );
    assert_eq!(state.committed_lease(session), None);
    let tp_back_ps = tp_back_tick
        .events
        .iter()
        .find_map(|event| match event.event() {
            Event::PlayerState(ps) => Some(ps),
            _ => None,
        })
        .expect("player state published");
    assert_eq!(tp_back_ps.dimension(), Dimension::OVERWORLD);
    assert!(tp_back_ps.reset());
    assert_eq!(tp_back_ps.motion().position().get(), [8.5, 65.0, 8.5]);

    send_chat(&mut state, session, "/tp depths 8.5 65.0 8.5");
    let tp_depths_tick = state.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&tp_depths_tick.events),
        vec![(
            EventRecipient::Session(session.get()),
            "Teleported to depths 8.5 65.0 8.5.".to_owned(),
        )]
    );
    let tp_depths_actor = state
        .residents()
        .actors
        .into_iter()
        .find(|a| a.key == ActorKey::Player(session))
        .unwrap();
    assert_eq!(tp_depths_actor.dimension, Dimension::DEPTHS);
    match tp_depths_actor.body {
        ActorBody::Player(save) => {
            assert_eq!(save.current.dimension, i32::from(Dimension::DEPTHS.get()));
            assert_eq!(save.current.position, [8.5, 65.0, 8.5]);
        }
        _ => panic!("expected player body"),
    }
    let tp_depths_ps = tp_depths_tick
        .events
        .iter()
        .find_map(|event| match event.event() {
            Event::PlayerState(ps) => Some(ps),
            _ => None,
        })
        .expect("player state published");
    assert_eq!(tp_depths_ps.dimension(), Dimension::DEPTHS);
    assert!(tp_depths_ps.reset());
    assert_eq!(tp_depths_ps.motion().position().get(), [8.5, 65.0, 8.5]);
}

#[test]
fn unloaded_cross_dimension_travel_refuses_non_source_and_activates_source_player_in_depths() {
    let (mut non_source, non_source_session) = test_authority();
    send_chat(&mut non_source, non_source_session, "/dimension depths");
    send_chat(
        &mut non_source,
        non_source_session,
        "/tp depths 8.5 65.0 8.5",
    );
    let refused = non_source.advance_tick_full().unwrap();
    assert_eq!(
        speech_events(&refused.events),
        vec![
            (
                EventRecipient::Session(non_source_session.get()),
                "Target chunk is not loaded.".to_owned(),
            ),
            (
                EventRecipient::Session(non_source_session.get()),
                "Target chunk is not loaded.".to_owned(),
            ),
        ]
    );
    let non_source_actor = non_source
        .residents()
        .actors
        .into_iter()
        .find(|a| a.key == ActorKey::Player(non_source_session))
        .unwrap();
    assert_eq!(non_source_actor.dimension, Dimension::OVERWORLD);
    assert_eq!(non_source_actor.lifecycle, ActorLifecycle::Active);

    let mut state = AuthorityState::try_new_with_metadata(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        storage::Metadata {
            generation: domain::WorldGenSettings::with_defaults(42),
            spawn_dimension: i32::from(Dimension::OVERWORLD.get()),
            spawn_anchor: storage::MetadataChunkPos { x: 0, z: 0 },
            world_time_ticks: 0,
            day_phase_offset: 0,
            weather_kind: 0,
            weather_ticks_remaining: 0,
            depths_spawn_anchor: storage::MetadataChunkPos { x: 0, z: 0 },
            depths_seed_salt: 0x9e37_79b9_7f4a_7c15,
            difficulty: 0,
        },
    )
    .unwrap();
    state.enable_source_player_restoration(1).unwrap();
    state.enable_live_chunks().unwrap();
    let login = LoginStart::new(player_id(1), "Ada", 2).unwrap();
    let inbound = LoginStart::decode_inbound(&login.encode().unwrap()).unwrap();
    let session = state
        .prepare(admit_login(inbound).unwrap(), TransportKind::Memory)
        .unwrap();
    state.install(session, None).unwrap();
    state.activate(session).unwrap();

    let mut goals = SourceGoals::default();
    state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();
    offer_source_chunk(
        &mut state,
        ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        },
    );
    state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();
    let initial_actor = state
        .residents()
        .actors
        .into_iter()
        .find(|a| a.key == ActorKey::Player(session))
        .unwrap();
    assert_eq!(initial_actor.lifecycle, ActorLifecycle::Active);
    assert_eq!(initial_actor.dimension, Dimension::OVERWORLD);

    send_chat(&mut state, session, "/dimension depths");
    let travel_tick = state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();
    assert_eq!(
        speech_events(&travel_tick.events),
        vec![(
            EventRecipient::Session(session.get()),
            "Traveling to depths...".to_owned(),
        )]
    );
    let pending_actor = state
        .residents()
        .actors
        .into_iter()
        .find(|a| a.key == ActorKey::Player(session))
        .unwrap();
    assert_eq!(pending_actor.lifecycle, ActorLifecycle::Pending);
    assert_eq!(pending_actor.dimension, Dimension::DEPTHS);
    let pending_ps = travel_tick
        .events
        .iter()
        .find_map(|event| match event.event() {
            Event::PlayerState(ps) => Some(ps),
            _ => None,
        })
        .expect("pending player state published");
    assert_eq!(pending_ps.dimension(), Dimension::DEPTHS);
    assert!(!pending_ps.ready());

    send_chat(&mut state, session, "/dimension depths");
    let duplicate_pending = state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();
    assert_eq!(
        speech_events(&duplicate_pending.events),
        vec![(
            EventRecipient::Session(session.get()),
            "Player actor unavailable.".to_owned(),
        )]
    );

    offer_source_chunk(
        &mut state,
        ChunkKey {
            dimension: Dimension::DEPTHS,
            pos: ChunkPos::new(0, 0),
        },
    );
    let arrived_tick = state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();
    let arrived_actor = state
        .residents()
        .actors
        .into_iter()
        .find(|a| a.key == ActorKey::Player(session))
        .unwrap();
    assert_eq!(arrived_actor.lifecycle, ActorLifecycle::Active);
    assert_eq!(arrived_actor.dimension, Dimension::DEPTHS);
    let arrived_ps = arrived_tick
        .events
        .iter()
        .find_map(|event| match event.event() {
            Event::PlayerState(ps) => Some(ps),
            _ => None,
        })
        .expect("activated player state published");
    assert_eq!(arrived_ps.dimension(), Dimension::DEPTHS);
    assert!(arrived_ps.ready());
    assert!(arrived_ps.reset());

    send_chat(&mut state, session, "/tp overworld 80.5 65.0 80.5");
    let tp_pending_tick = state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();
    assert_eq!(
        speech_events(&tp_pending_tick.events),
        vec![(
            EventRecipient::Session(session.get()),
            "Traveling to overworld...".to_owned(),
        )]
    );
    let tp_pending_actor = state
        .residents()
        .actors
        .into_iter()
        .find(|a| a.key == ActorKey::Player(session))
        .unwrap();
    assert_eq!(tp_pending_actor.lifecycle, ActorLifecycle::Pending);
    assert_eq!(tp_pending_actor.dimension, Dimension::OVERWORLD);

    offer_source_chunk(
        &mut state,
        ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(5, 5),
        },
    );
    let tp_arrived_tick = state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();
    let tp_arrived_actor = state
        .residents()
        .actors
        .into_iter()
        .find(|a| a.key == ActorKey::Player(session))
        .unwrap();
    assert_eq!(tp_arrived_actor.lifecycle, ActorLifecycle::Active);
    assert_eq!(tp_arrived_actor.dimension, Dimension::OVERWORLD);
    assert_eq!(tp_arrived_actor.motion.position().get(), [80.5, 65.0, 80.5]);
    let tp_arrived_ps = tp_arrived_tick
        .events
        .iter()
        .find_map(|event| match event.event() {
            Event::PlayerState(ps) => Some(ps),
            _ => None,
        })
        .expect("tp activated player state published");
    assert_eq!(tp_arrived_ps.dimension(), Dimension::OVERWORLD);
    assert!(tp_arrived_ps.ready());
    assert!(tp_arrived_ps.reset());
    assert_eq!(tp_arrived_ps.motion().position().get(), [80.5, 65.0, 80.5]);
}

#[test]
fn pending_cross_dimension_travel_settles_overflow_before_disconnect_under_persistence() {
    for command in ["/dimension depths", "/tp depths 80.5 65.0 80.5"] {
        let mut state = persisted_source_authority();
        let ada = connect_persisted_player(&mut state, 1, "Ada");
        let bob = connect_persisted_player(&mut state, 2, "Bob");
        let mut goals = SourceGoals::default();
        let origin_chunk = ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        };
        state
            .advance_source_tick(TickBudget::full(), &mut goals)
            .unwrap();
        offer_source_chunk(&mut state, origin_chunk);
        state
            .advance_source_tick(TickBudget::full(), &mut goals)
            .unwrap();

        let ada_key = ActorKey::Player(ada);
        let full_inv = full_inventory_with_transient_items();
        {
            let mut residents = state.residents();
            residents.inventories.insert(ada_key, full_inv.clone());
            let runtime = residents.runtimes.get_mut(&ada_key).expect("ada runtime");
            runtime.drag = Some(sample_drag());
            if let ActorAux::Player { workbench, .. } = &mut runtime.aux {
                *workbench = Some(BlockPos::new(1, 1, 1));
            }
            state.commit_residents(residents);
        }
        state.commit_viewers(std::collections::BTreeMap::from([(
            ada,
            sample_view_lease(ada),
        )]));

        let origin_rev_before = state
            .ready_chunk_current_revision(origin_chunk)
            .expect("origin chunk ready");
        send_chat(&mut state, ada, command);
        let travel_tick = state
            .advance_source_tick(TickBudget::full(), &mut goals)
            .unwrap();
        assert_eq!(
            speech_events(&travel_tick.events),
            vec![(
                EventRecipient::Session(ada.get()),
                "Traveling to depths...".to_owned(),
            )],
            "command={command}"
        );
        let pending_actor = state
            .residents()
            .actors
            .into_iter()
            .find(|a| a.key == ada_key)
            .unwrap();
        assert_eq!(pending_actor.lifecycle, ActorLifecycle::Pending);
        assert_eq!(pending_actor.dimension, Dimension::DEPTHS);

        let pre_retire_inv = state.residents().inventories[&ada_key].clone();
        let pre_retire_runtime = state.residents().runtimes[&ada_key].clone();
        let pre_retire_view = state.committed_lease(ada);

        let retire_result = state.retire(ada, crate::contracts::CloseReason::PeerGone);
        assert_eq!(retire_result, Ok(()), "command={command}");
        assert_eq!(state.tick_failure(), None, "command={command}");
        assert_eq!(
            state.phase(),
            crate::contracts::ServerPhase::Running,
            "command={command}"
        );
        state
            .advance_source_tick(TickBudget::full(), &mut goals)
            .expect("server must keep ticking for Bob after Ada disconnects mid-travel");
        assert!(
            state
                .residents()
                .actors
                .iter()
                .any(|a| a.key == ActorKey::Player(bob) && a.lifecycle == ActorLifecycle::Active),
            "command={command}"
        );

        assert_eq!(pre_retire_inv.carried, ItemStack::default());
        assert_eq!(pre_retire_inv.crafting, [ItemStack::EMPTY; 9]);
        assert_eq!(pre_retire_inv.crafting_size, CraftingSize::Personal);
        assert_eq!(pre_retire_inv.slots, full_inv.slots);
        assert_eq!(pre_retire_runtime.drag, None);
        assert!(matches!(
            pre_retire_runtime.aux,
            ActorAux::Player {
                workbench: None,
                ..
            }
        ));
        assert_eq!(pre_retire_view, None);

        let origin_drops: Vec<(u16, u8)> = state
            .residents()
            .ready_snapshot()
            .into_iter()
            .find(|(key, _, _, _)| *key == origin_chunk)
            .expect("origin chunk snapshot")
            .3
            .drops
            .into_iter()
            .filter(|slot| slot.active)
            .map(|slot| (slot.stack.item, slot.stack.count))
            .collect();
        assert_eq!(
            origin_drops,
            vec![(ITEM_TORCH, 3), (ITEM_STICK, 2)],
            "command={command}"
        );
        assert!(
            state.ready_chunk_current_revision(origin_chunk).unwrap() > origin_rev_before,
            "origin chunk revision must advance for persisted drops (command={command})"
        );
    }
}

fn dispatch_slash_before_chunk_recovery(
    state: &mut AuthorityState,
    session: SessionKey,
    command: &str,
) -> Vec<String> {
    send_chat(state, session, command);
    state.prepare_companion_chat().unwrap();
    state
        .take_decided_chat_facts()
        .into_iter()
        .filter_map(|fact| match fact.body {
            ChatBody::Speech { text, .. } => Some(text.as_str().to_owned()),
            _ => None,
        })
        .collect()
}

#[test]
fn pending_cross_dimension_travel_refuses_atomically_when_origin_drops_cannot_fit() {
    let full_drop_slots: Vec<storage::DropSlot> = (0..32u32)
        .map(|index| storage::DropSlot {
            generation: index + 1,
            active: true,
            stack: ItemStack {
                components: None,
                item: ITEM_STONE,
                count: 64,
                durability: 0,
            },
            block_index: 33_024,
            age_ticks: 100,
            pickup_delay_ticks: 2,
        })
        .collect();

    for origin_unloaded in [false, true] {
        let mut state = persisted_source_authority();
        let ada = connect_persisted_player(&mut state, 1, "Ada");
        let mut goals = SourceGoals::default();
        let origin_chunk = ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        };
        state
            .advance_source_tick(TickBudget::full(), &mut goals)
            .unwrap();
        let drops = if origin_unloaded {
            std::iter::repeat_with(Default::default).take(32).collect()
        } else {
            full_drop_slots.clone()
        };
        offer_source_chunk_with(&mut state, origin_chunk, &[], drops);
        state
            .advance_source_tick(TickBudget::full(), &mut goals)
            .unwrap();

        let ada_key = ActorKey::Player(ada);
        let mut inv = full_inventory_with_transient_items();
        inv.crafting_size = CraftingSize::Personal;
        {
            let mut residents = state.residents();
            residents.inventories.insert(ada_key, inv.clone());
            let runtime = residents.runtimes.get_mut(&ada_key).expect("ada runtime");
            runtime.drag = Some(sample_drag());
            if origin_unloaded {
                let actor = residents
                    .actors
                    .iter_mut()
                    .find(|a| a.key == ada_key)
                    .unwrap();
                actor.motion = MotionState::new(MotionStateParts {
                    position: FiniteVec3::try_new([64.5, 1.0, 64.5]).unwrap(),
                    velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                    on_ground: true,
                });
            }
            state.commit_residents(residents);
        }

        let drops_before: Vec<_> = state
            .residents()
            .drop_records()
            .into_iter()
            .map(|drop| (drop.id, drop.stack))
            .collect();

        if origin_unloaded {
            let replies =
                dispatch_slash_before_chunk_recovery(&mut state, ada, "/dimension depths");
            assert_eq!(
                replies,
                vec!["Inventory has unsettled items; clear space before traveling.".to_owned()],
            );
        } else {
            send_chat(&mut state, ada, "/dimension depths");
            let tick = state
                .advance_source_tick(TickBudget::full(), &mut goals)
                .unwrap();
            assert_eq!(
                speech_events(&tick.events),
                vec![(
                    EventRecipient::Session(ada.get()),
                    "Inventory has unsettled items; clear space before traveling.".to_owned(),
                )],
            );
        }

        let actor_after = state
            .residents()
            .actors
            .into_iter()
            .find(|a| a.key == ada_key)
            .unwrap();
        assert_eq!(actor_after.dimension, Dimension::OVERWORLD);
        assert_eq!(actor_after.lifecycle, ActorLifecycle::Active);
        assert_eq!(state.residents().inventories[&ada_key], inv);
        assert_eq!(
            state.residents().runtimes[&ada_key].drag,
            Some(sample_drag())
        );
        let drops_after: Vec<_> = state
            .residents()
            .drop_records()
            .into_iter()
            .map(|drop| (drop.id, drop.stack))
            .collect();
        assert_eq!(drops_after, drops_before);
        let entry = &state.source_players_mut().entries[&ada];
        assert!(
            entry.restore.pending_keys().is_empty(),
            "refused travel must not restart entry.restore (origin_unloaded={origin_unloaded})"
        );
        assert!(
            entry.restore.player_reset_anchor().is_ok(),
            "entry.restore must remain completed after refusal (origin_unloaded={origin_unloaded})"
        );
    }
}

#[test]
fn pending_cross_dimension_travel_repacks_transient_items_without_overflow() {
    let mut state = persisted_source_authority();
    let ada = connect_persisted_player(&mut state, 1, "Ada");
    let mut goals = SourceGoals::default();
    let origin_chunk = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();
    let bench_pos = BlockPos::new(1, 1, 0);
    offer_source_chunk_with(
        &mut state,
        origin_chunk,
        &[(bench_pos, domain::blocks::WORKBENCH)],
        std::iter::repeat_with(Default::default).take(32).collect(),
    );
    state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();

    let ada_key = ActorKey::Player(ada);
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = ItemStack {
        components: None,
        item: ITEM_STONE,
        count: 10,
        durability: 0,
    };
    inv.carried = ItemStack {
        components: None,
        item: ITEM_TORCH,
        count: 3,
        durability: 0,
    };
    inv.crafting[0] = ItemStack {
        components: None,
        item: ITEM_STICK,
        count: 2,
        durability: 0,
    };
    inv.crafting_size = CraftingSize::Workbench;
    {
        let mut residents = state.residents();
        residents.inventories.insert(ada_key, inv);
        let runtime = residents.runtimes.get_mut(&ada_key).expect("ada runtime");
        runtime.drag = Some(sample_drag());
        if let ActorAux::Player { workbench, .. } = &mut runtime.aux {
            *workbench = Some(bench_pos);
        }
        state.commit_residents(residents);
    }
    let open_bench_tick = state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();
    let initial_craft = open_bench_tick
        .events
        .iter()
        .find_map(|event| match event.event() {
            Event::CraftingState(craft_state) => Some(craft_state),
            _ => None,
        })
        .expect("open workbench crafting grid published before traveling");
    assert_eq!(initial_craft.size(), CraftingSize::Workbench);
    state.commit_viewers(std::collections::BTreeMap::from([(
        ada,
        sample_view_lease(ada),
    )]));

    let origin_rev_before = state
        .ready_chunk_current_revision(origin_chunk)
        .expect("origin chunk ready");
    send_chat(&mut state, ada, "/dimension depths");
    let travel_tick = state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();
    assert_eq!(
        speech_events(&travel_tick.events),
        vec![(
            EventRecipient::Session(ada.get()),
            "Traveling to depths...".to_owned(),
        )]
    );

    let pending_actor = state
        .residents()
        .actors
        .into_iter()
        .find(|a| a.key == ada_key)
        .unwrap();
    assert_eq!(pending_actor.lifecycle, ActorLifecycle::Pending);
    assert_eq!(pending_actor.dimension, Dimension::DEPTHS);

    let repacked = state.residents().inventories[&ada_key].clone();
    assert_eq!(repacked.carried, ItemStack::default());
    assert_eq!(repacked.crafting, [ItemStack::EMPTY; 9]);
    assert_eq!(repacked.crafting_size, CraftingSize::Personal);
    assert_eq!(
        repacked.slots[0],
        ItemStack {
            components: None,
            item: ITEM_STONE,
            count: 10,
            durability: 0,
        }
    );
    assert_eq!(
        repacked.slots[1],
        ItemStack {
            components: None,
            item: ITEM_TORCH,
            count: 3,
            durability: 0,
        }
    );
    assert_eq!(
        repacked.slots[2],
        ItemStack {
            components: None,
            item: ITEM_STICK,
            count: 2,
            durability: 0,
        }
    );
    assert!(state.residents().drop_records().is_empty());
    assert_eq!(
        state.ready_chunk_current_revision(origin_chunk),
        Some(origin_rev_before)
    );
    assert_eq!(state.residents().runtimes[&ada_key].drag, None);
    assert!(matches!(
        state.residents().runtimes[&ada_key].aux,
        ActorAux::Player {
            workbench: None,
            ..
        }
    ));
    assert_eq!(state.committed_lease(ada), None);

    offer_source_chunk(
        &mut state,
        ChunkKey {
            dimension: Dimension::DEPTHS,
            pos: ChunkPos::new(0, 0),
        },
    );
    let arrived_tick = state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();
    let arrived = state
        .residents()
        .actors
        .into_iter()
        .find(|a| a.key == ada_key)
        .unwrap();
    assert_eq!(arrived.lifecycle, ActorLifecycle::Active);
    assert_eq!(arrived.dimension, Dimension::DEPTHS);
    assert_eq!(state.residents().inventories[&ada_key], repacked);

    let published_inv = arrived_tick
        .events
        .iter()
        .find_map(|event| match event.event() {
            Event::InventoryState(inv_state) => Some(inv_state),
            _ => None,
        })
        .expect("repacked inventory published upon arrival");
    assert_eq!(published_inv.carried(), domain::ItemStack::EMPTY);
    assert_eq!(published_inv.hotbar()[1].item(), ITEM_TORCH);
    assert_eq!(published_inv.hotbar()[1].count(), 3);
    assert_eq!(published_inv.hotbar()[2].item(), ITEM_STICK);
    assert_eq!(published_inv.hotbar()[2].count(), 2);

    let published_craft = arrived_tick
        .events
        .iter()
        .find_map(|event| match event.event() {
            Event::CraftingState(craft_state) => Some(craft_state),
            _ => None,
        })
        .expect("cleared crafting grid published upon arrival");
    assert_eq!(published_craft.size(), CraftingSize::Personal);
    assert!(
        published_craft
            .slots()
            .iter()
            .all(|stack| *stack == domain::ItemStack::EMPTY)
    );
}

#[test]
fn real_depths_terrain_travel_lands_in_cavern_and_rejects_roof_tp() {
    use crate::core::actor_placement::{body_space, support_contact};
    use crate::core::generation::ChunkGenerator;

    let mut state = persisted_source_authority();
    let ada = connect_persisted_player(&mut state, 1, "Ada");
    let mut goals = SourceGoals::default();
    state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();
    offer_source_chunk(
        &mut state,
        ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        },
    );
    state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();

    send_chat(&mut state, ada, "/tp depths 8.5 320.0 8.5");
    send_chat(&mut state, ada, "/tp depths 8.5 130.0 8.5");
    let unloaded_oob = state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();
    assert_eq!(
        speech_events(&unloaded_oob.events),
        vec![
            (
                EventRecipient::Session(ada.get()),
                "Target position is out of bounds.".to_owned(),
            ),
            (
                EventRecipient::Session(ada.get()),
                "Target position is out of bounds.".to_owned(),
            ),
        ]
    );

    send_chat(&mut state, ada, "/dimension depths");
    let travel_tick = state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();
    assert_eq!(
        speech_events(&travel_tick.events),
        vec![(
            EventRecipient::Session(ada.get()),
            "Traveling to depths...".to_owned(),
        )]
    );

    let depths_key = ChunkKey {
        dimension: Dimension::DEPTHS,
        pos: ChunkPos::new(0, 0),
    };
    let mut generator = ChunkGenerator::try_new(
        domain::WorldGenSettings::with_defaults(42),
        domain::ChunkPos::new(0, 0),
        true,
    )
    .unwrap();
    let chunk = generator.generate(depths_key).unwrap();
    let reservation = state
        .reserve_chunk_load(depths_key)
        .expect("SourceGoals wants depths chunk");
    let request = ChunkRequestId::try_new(reservation.generation()).unwrap();
    state.bind_chunk_load(reservation, request).unwrap();
    let prepared = PreparedChunk::try_new(
        depths_key,
        reservation.generation(),
        RecoveredChunk {
            chunk: chunk.clone(),
            revision: 1,
            persisted_revision: 1,
            needs_rewrite: false,
            recovered: false,
        },
    )
    .unwrap();
    state
        .offer_acquired(AcquiredChunkEvent::Load {
            key: depths_key,
            generation: reservation.generation(),
            request,
            result: Ok(Some(prepared)),
        })
        .unwrap();
    state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();

    let actor = state
        .residents()
        .actors
        .into_iter()
        .find(|a| a.key == ActorKey::Player(ada))
        .unwrap();
    assert_eq!(actor.lifecycle, ActorLifecycle::Active);
    assert_eq!(actor.dimension, Dimension::DEPTHS);
    let landed = actor.motion.position().get();
    assert!(
        landed[1] > -64.0 && landed[1] < 127.0,
        "expected cavern landing below roof, got {landed:?}"
    );
    let view = state.settled_read().unwrap();
    let space = body_space(&view, Dimension::DEPTHS, landed).unwrap();
    let support = support_contact(&view, Dimension::DEPTHS, landed).unwrap();
    assert!(space.ready && space.free, "landing space: {space:?}");
    assert!(support.complete, "landing support: {support:?}");

    let cell = |lx: usize, y: i32, lz: usize| {
        let sec = ((y + 64) / 16) as usize;
        let ly = ((y + 64) % 16) as usize;
        storage::checked_section(&chunk.sections[sec])
            .unwrap()
            .block_at(ly * 256 + lz * 16 + lx)
            .unwrap()
    };
    let mut solid_target = None;
    let mut air_target = None;
    for y in -50..115 {
        for lz in 2..14 {
            for lx in 2..14 {
                if solid_target.is_none() && cell(lx, y, lz) != domain::blocks::AIR {
                    solid_target = Some((lx, y, lz));
                }
                if air_target.is_none()
                    && cell(lx, y - 1, lz) != domain::blocks::AIR
                    && cell(lx, y, lz) == domain::blocks::AIR
                    && cell(lx, y + 1, lz) == domain::blocks::AIR
                {
                    air_target = Some((lx, y, lz));
                }
            }
        }
    }
    let (sx, sy, sz) = solid_target.expect("solid cell in depths chunk");
    let (ax, ay, az) = air_target.expect("cavern floor cell in depths chunk");

    send_chat(&mut state, ada, "/tp depths 8.5 320.0 8.5");
    send_chat(
        &mut state,
        ada,
        &format!("/tp depths {}.5 {sy}.0 {}.5", sx, sz),
    );
    send_chat(
        &mut state,
        ada,
        &format!("/tp depths {}.5 {ay}.0 {}.5", ax, az),
    );
    let tp_tick = state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();
    assert_eq!(
        speech_events(&tp_tick.events),
        vec![
            (
                EventRecipient::Session(ada.get()),
                "Target position is out of bounds.".to_owned(),
            ),
            (
                EventRecipient::Session(ada.get()),
                "Target position is obstructed.".to_owned(),
            ),
            (
                EventRecipient::Session(ada.get()),
                format!("Teleported to depths {ax}.5 {ay}.0 {az}.5."),
            ),
        ]
    );
}

#[test]
fn pending_dimension_restore_emits_item_cooldown_clear_events() {
    let mut state = AuthorityState::try_new_with_metadata(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        storage::Metadata {
            generation: domain::WorldGenSettings::with_defaults(42),
            spawn_dimension: i32::from(Dimension::OVERWORLD.get()),
            spawn_anchor: storage::MetadataChunkPos { x: 0, z: 0 },
            world_time_ticks: 0,
            day_phase_offset: 0,
            weather_kind: 0,
            weather_ticks_remaining: 0,
            depths_spawn_anchor: storage::MetadataChunkPos { x: 0, z: 0 },
            depths_seed_salt: 0x9e37_79b9_7f4a_7c15,
            difficulty: 0,
        },
    )
    .unwrap();
    state.enable_source_player_restoration(1).unwrap();
    state.enable_live_chunks().unwrap();
    let login = LoginStart::new(player_id(1), "Ada", 2).unwrap();
    let inbound = LoginStart::decode_inbound(&login.encode().unwrap()).unwrap();
    let session = state
        .prepare(admit_login(inbound).unwrap(), TransportKind::Memory)
        .unwrap();
    state.install(session, None).unwrap();
    state.activate(session).unwrap();

    let mut goals = SourceGoals::default();
    state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();
    offer_source_chunk(
        &mut state,
        ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        },
    );
    state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();

    let named = domain::CooldownGroup::Named(
        domain::items::ResourceId::try_new("mornlea:travel_group").unwrap(),
    );
    let item = domain::CooldownGroup::Item(domain::items::ITEM_STONE);
    let mut residents = state.residents();
    let runtime = residents
        .runtimes
        .get_mut(&ActorKey::Player(session))
        .expect("player runtime");
    runtime.item_cooldowns.add(item.clone(), 15).unwrap();
    runtime.item_cooldowns.add(named.clone(), 30).unwrap();
    state.commit_residents(residents);

    send_chat(&mut state, session, "/dimension depths");
    let travel_tick = state
        .advance_source_tick(TickBudget::full(), &mut goals)
        .unwrap();
    assert!(
        state.residents().runtimes[&ActorKey::Player(session)]
            .item_cooldowns
            .is_empty()
    );
    for group in [item, named] {
        let expected = domain::RoutedEvent::new(
            EventRecipient::Session(session.get()),
            Event::ItemCooldown(domain::ItemCooldown::clear(group)),
        );
        assert!(
            travel_tick.events.contains(&expected),
            "missing cooldown clear event: {expected:?}, got {:?}",
            travel_tick.events
        );
    }
}
