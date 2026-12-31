use std::collections::{BTreeMap, BTreeSet};

use domain::blocks::{
    AIR, BlockId, BlockState, CRYING_OBSIDIAN, FURNACE, GLASS, GRASS, HorizontalFacing,
    JACK_O_LANTERN, LEAVES, MAGMA_BLOCK, REDSTONE_LAMP, REDSTONE_TORCH, SEA_LANTERN, SHROOMLIGHT,
    SOUL_CAMPFIRE, SOUL_LANTERN, SOUL_TORCH, STONE, TORCH_STANDING, TorchMount, WATER_SOURCE,
    state_of,
};
use domain::items::*;
use domain::{
    BlockPos, ChatIntent, ChunkPos, Command, CommandEnvelope, CommandEnvelopeParts, CommandText,
    CraftingSize, Dimension, FiniteVec3, HeldActions, HotbarSlot, LookAngles, MenuAction,
    MenuClick, MenuTarget, MotionState, MotionStateParts, Movement, PlacementIntent, PlayerControl,
    PlayerControlParts, SurvivalState, SurvivalStateParts, Weather,
};
use protocol::{LoginStart, PlayIntent, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, BlockWrite, ChunkKey,
    ChunkRequestId, Deadline, EnvironmentState, InventoryRecord, RecoveredChunk, RuleCall,
    RuleEffect, RulePhase, RuleReject, RuleTunables, ServerError, ServerLimits, SessionKey,
    SystemRule, TickBudget, TransportKind,
};
use server::core::acquisition::AcquiredChunkEvent;
use server::core::chunk_retirement::{
    ChunkRetirementPort, RejectedRetiredChunk, RetiredChunk, RetiredChunkId,
};
use server::core::mutation::{resolve_mine, resolve_place};
use server::core::state::{AuthorityReadView, AuthorityState, TickContext};
use server::core::world::{PreparedChunk, ReadyChunk};
use server::rules::player_survival::{
    FIRE_HEAT_BONUS_C, LIGHT_BLOCK_HEAT_BONUS_C, SurvivalDifficulty, TORCH_HEAT_BONUS_C,
    block_heat_bonus_c,
};
use server::rules::{hostile_actors, menu, passives, supports};
use storage::{
    Chunk, ContainerSnapshot, FurnaceSlot, ItemStack, PlayerId as StoredPlayerId, PlayerLocation,
    PlayerSave, StorageKind,
};
use world::mob_rules::{
    block_emission, block_light_attenuation, blocks_direct_sky, is_block_opaque,
};

const DIM: Dimension = Dimension::OVERWORLD;
const YEAR_TICKS: u64 = 288_000;

fn authority(seed: i64) -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).expect("limits"),
        seed,
    )
    .expect("authority")
}

fn uuid_bytes(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag.max(1);
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn admit_player(state: &mut AuthorityState, tag: u8, name: &str) -> SessionKey {
    let id = domain::PlayerId::try_from_bytes(uuid_bytes(tag)).expect("player id");
    let start = LoginStart::new(id, name, 8).expect("login start");
    let inbound = LoginStart::decode_inbound(&start.encode().expect("encoded")).expect("inbound");
    state
        .admit(
            admit_login(inbound).expect("admitted"),
            TransportKind::Memory,
        )
        .expect("session")
}

fn equinox_offset(world_time: u64) -> u32 {
    ((YEAR_TICKS - world_time % YEAR_TICKS) % YEAR_TICKS) as u32
}

fn env_at(seed: i64, tick: u64, world_time: u64) -> EnvironmentState {
    EnvironmentState {
        seed,
        next_tick: tick,
        world_time,
        day_phase_offset: 0,
        season_offset: equinox_offset(world_time),
        weather: Weather::Clear,
        weather_remaining: 1_000,
        difficulty: SurvivalDifficulty::Normal.to_wire(),
        tunables: RuleTunables::source_defaults(),
    }
}

fn stack(item: u16, count: u8) -> ItemStack {
    ItemStack {
        item,
        count,
        durability: domain::durability_max(item).unwrap_or(0),
        components: None,
    }
}

fn chunk_from_blocks(floor_y: Option<(i32, u16)>, blocks: &[(BlockPos, u16)]) -> Chunk {
    let mut section_cells = [[AIR; 4096]; 24];
    if let Some((fy, floor_block)) = floor_y {
        let sec = ((fy + 64) >> 4) as usize;
        let ly = ((fy + 64) & 15) as usize;
        for lz in 0..16 {
            for lx in 0..16 {
                section_cells[sec][(ly << 8) | (lz << 4) | lx] = floor_block;
            }
        }
    }
    for &(pos, block) in blocks {
        let sec = ((pos.y() + 64) >> 4) as usize;
        let ly = ((pos.y() + 64) & 15) as usize;
        let lx = (pos.x() & 15) as usize;
        let lz = (pos.z() & 15) as usize;
        section_cells[sec][(ly << 8) | (lz << 4) | lx] = block;
    }
    let sections = section_cells
        .iter()
        .map(|cells| {
            if cells.iter().all(|&b| b == cells[0]) {
                ContainerSnapshot {
                    kind: StorageKind::Single,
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
                ContainerSnapshot {
                    kind: StorageKind::Direct,
                    bits: 15,
                    single: 0,
                    palette: Vec::new(),
                    packed,
                }
            }
        })
        .collect();
    Chunk {
        sections,
        biomes: storage::uniform_biome_sections(0),
        drops: std::iter::repeat_with(|| Default::default())
            .take(32)
            .collect(),
        furnaces: std::iter::repeat_with(|| Default::default())
            .take(32)
            .collect(),
        chests: std::iter::repeat_with(|| Default::default())
            .take(16)
            .collect(),
    }
}

fn flat_chunk(blocks: &[(BlockPos, u16)]) -> Chunk {
    chunk_from_blocks(Some((0, STONE)), blocks)
}

fn set_block_tx(ctx: &mut TickContext<'_>, dim: Dimension, pos: BlockPos, block: u16) {
    let obs = ctx.read().observation(dim, pos).expect("observation");
    ctx.transaction()
        .try_system(
            SystemRule::Support,
            vec![BlockWrite::try_new(obs, block).expect("write")],
        )
        .expect("block write commits");
}

fn player_actor(session: SessionKey, tag: u8, position: [f32; 3], look: LookAngles) -> ActorRecord {
    let save = PlayerSave {
        player_id: StoredPlayerId::from_bytes(uuid_bytes(tag)),
        revision: 1,
        display_name: format!("P{tag}"),
        current: PlayerLocation {
            dimension: 0,
            position,
        },
        yaw: look.yaw(),
        pitch: look.pitch(),
        safe: None,
        inventory: storage::Inventory::default(),
        health: 20.0,
        hunger: 20,
        saturation: 5.0,
        exhaustion: 0.0,
        respawn_present: false,
        respawn_position: [0.0; 3],
        respawn_dimension: 0,
        armor: std::array::from_fn(|_| ItemStack::default()),
    };
    ActorRecord::try_new(
        ActorKey::Player(session),
        ActorLifecycle::Active,
        DIM,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("pos"),
            velocity: FiniteVec3::try_new([0.0; 3]).expect("vel"),
            on_ground: true,
        }),
        look,
        SurvivalState::try_new(SurvivalStateParts {
            health: 20,
            oxygen: 300,
            hunger: 20,
            saturation_zero: false,
            armor_points: 0,
            attack_ticker: 32,
            freeze_ticks: 0,
        })
        .expect("survival"),
        ActorBody::Player(save),
    )
    .expect("player")
}

fn player_runtime(session: SessionKey) -> ActorRuntime {
    ActorRuntime {
        key: ActorKey::Player(session),
        controls: None,
        locomotion: domain::LocomotionState::default(),
        has_view: false,
        reset: false,
        combat: Default::default(),
        hurt_cooldown: 0,
        burn_cooldown: 0,
        air_supply: 300,
        fall_distance: 0.0,
        exhaustion: 0.0,
        saturation: 5.0,
        food_timer: 0,
        peaceful_tick: 0,
        freeze_ticks: 0,
        eating: None,
        bow: None,
        path: None,
        drag: None,
        aux: ActorAux::Player {
            respawn: None,
            workbench: None,
        },
        item_cooldowns: Default::default(),
    }
}

fn look_at(eye: [f32; 3], target: [f32; 3]) -> LookAngles {
    let dx = target[0] - eye[0];
    let dy = target[1] - eye[1];
    let dz = target[2] - eye[2];
    let horiz = (dx * dx + dz * dz).sqrt().max(1e-5);
    LookAngles::try_new((-dx).atan2(-dz), dy.atan2(horiz)).expect("look")
}

fn control_with_sneak(look: LookAngles, sneaking: bool) -> PlayerControl {
    PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look,
        actions: HeldActions {
            primary: false,
            eating: false,
            sprinting: false,
            sneaking,
        },
    })
}

fn submit_seq(state: &mut AuthorityState, session: SessionKey, sequence: u64, command: Command) {
    state
        .submit(session, PlayIntent::Sequenced { sequence, command })
        .expect("submit");
}

fn commit_scene(
    state: &mut AuthorityState,
    chunks: &[(ChunkPos, Chunk)],
    env: EnvironmentState,
    players: &[(SessionKey, u8, [f32; 3], LookAngles, InventoryRecord)],
) {
    let mut ctx = TickContext::restage(state, TickBudget::full());
    for (pos, chunk) in chunks {
        let key = ChunkKey {
            dimension: DIM,
            pos: *pos,
        };
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, chunk.clone()).expect("chunk"));
    }
    ctx.stage(RuleEffect::Environment(env)).expect("env");
    for (session, tag, pos, look, inv) in players {
        ctx.stage(RuleEffect::Actor(player_actor(*session, *tag, *pos, *look)))
            .expect("actor");
        ctx.stage(RuleEffect::Runtime(player_runtime(*session)))
            .expect("runtime");
        ctx.preload_inventory(ActorKey::Player(*session), inv.clone());
    }
    let residents = ctx.resident_snapshot();
    drop(ctx);
    state.commit_residents(residents);
}

fn craft_grid(cells_3x3: [u16; 9], size: CraftingSize) -> Option<ItemStack> {
    let mut state = authority(7);
    let session = admit_player(&mut state, 1, "Crafter");
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_at(7, 0, 6_000)))
        .expect("env");
    let look = LookAngles::try_new(0.0, 0.0).expect("look");
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        1,
        [4.5, 1.0, 4.5],
        look,
    )))
    .expect("actor");
    let mut inv = InventoryRecord::empty();
    inv.crafting_size = size;
    match size {
        CraftingSize::Workbench => {
            for (i, &item) in cells_3x3.iter().enumerate() {
                if item != ITEM_NONE {
                    inv.crafting[i] = stack(item, 1);
                }
            }
        }
        CraftingSize::Personal => {
            for (dst, src) in [(0, 0), (1, 1), (2, 3), (3, 4)] {
                if cells_3x3[src] != ITEM_NONE {
                    inv.crafting[dst] = stack(cells_3x3[src], 1);
                }
            }
        }
    }
    let actor = ActorKey::Player(session);
    ctx.preload_inventory(actor, inv);
    let target = match size {
        CraftingSize::Workbench => MenuTarget::Workbench,
        CraftingSize::Personal => MenuTarget::Inventory,
    };
    let envelope = CommandEnvelope::try_new(CommandEnvelopeParts {
        tick: 0,
        session: session.get(),
        sequence: 1,
        arrival_index: 0,
        command: Command::MenuClick(
            MenuClick::try_new(target, MenuAction::QuickMove { slot: 0 }).expect("click"),
        ),
    })
    .expect("envelope");
    let _ = menu::admit_click(&mut ctx, &envelope);
    let out = ctx.read().inventory(actor).expect("inv").slots[8].clone();
    (out.item != ITEM_NONE && out.count > 0).then_some(out)
}

fn try_place_item(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    tag: u8,
    pos: [f32; 3],
    look: LookAngles,
    item: u16,
) -> Result<(), RuleReject> {
    let actor = ActorKey::Player(session);
    ctx.stage(RuleEffect::Actor(player_actor(session, tag, pos, look)))
        .expect("actor");
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(item, 4);
    ctx.preload_inventory(actor, inv);
    let intent = PlacementIntent::try_new(look, 0).expect("intent");
    let resolved = resolve_place(actor, &intent, &ctx.read())?;
    ctx.transaction().try_place(resolved)?;
    Ok(())
}

fn mine_block_drops(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    tag: u8,
    pos: [f32; 3],
    target_point: [f32; 3],
    tool: u16,
) -> Vec<ItemStack> {
    let actor = ActorKey::Player(session);
    let eye = [pos[0], pos[1] + 1.62, pos[2]];
    let look = look_at(eye, target_point);
    ctx.stage(RuleEffect::Actor(player_actor(session, tag, pos, look)))
        .expect("actor");
    let mut inv = InventoryRecord::empty();
    if tool != ITEM_NONE {
        inv.slots[0] = stack(tool, 1);
    }
    ctx.preload_inventory(actor, inv);
    let ctrl = PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look,
        actions: HeldActions {
            primary: true,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    });
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    let before = ctx.read().drops(key).len();
    let resolved = resolve_mine(actor, &ctrl, &ctx.read())
        .expect("mine resolves")
        .expect("mine hit");
    ctx.transaction().try_mine(resolved).expect("mine commits");
    ctx.read().drops(key)[before..]
        .iter()
        .map(|d| d.stack.clone())
        .collect()
}

fn run_support(ctx: &mut TickContext<'_>) {
    supports::run(
        ctx,
        RuleCall {
            phase: RulePhase::Support,
            actor: None,
            command: None,
            internal: None,
        },
    )
    .expect("support");
}

struct ReferenceLightGrid {
    x_min: i32,
    y_min: i32,
    z_min: i32,
    sx: usize,
    sy: usize,
    sz: usize,
    sky: Vec<u8>,
    block: Vec<u8>,
    direct_sky: Vec<bool>,
}

impl ReferenceLightGrid {
    fn solve(
        view: &AuthorityReadView<'_>,
        dimension: Dimension,
        x_range: std::ops::Range<i32>,
        y_range: std::ops::Range<i32>,
        z_range: std::ops::Range<i32>,
    ) -> Self {
        let sx = (x_range.end - x_range.start) as usize;
        let sy = (y_range.end - y_range.start) as usize;
        let sz = (z_range.end - z_range.start) as usize;
        let total = sx * sy * sz;
        let idx = |lx: usize, ly: usize, lz: usize| (ly * sz + lz) * sx + lx;

        let mut blocks = vec![None::<u16>; total];
        let mut sky = vec![0u8; total];
        let mut block = vec![0u8; total];
        let mut direct_sky = vec![false; total];
        let has_skylight = dimension.facts().skylight().has_skylight();

        for lx in 0..sx {
            let x = x_range.start + lx as i32;
            for lz in 0..sz {
                let z = z_range.start + lz as i32;
                let mut unobstructed = has_skylight
                    && view.highest_non_air(dimension, x, z).is_some()
                    && (y_range.end..domain::MAX_Y).all(|y| {
                        view.block(dimension, BlockPos::new(x, y, z))
                            .is_some_and(|b| !blocks_direct_sky(b))
                    });
                for ly in (0..sy).rev() {
                    let y = y_range.start + ly as i32;
                    let cell = idx(lx, ly, lz);
                    let loaded = view.block(dimension, BlockPos::new(x, y, z));
                    blocks[cell] = loaded;
                    let Some(b) = loaded else {
                        unobstructed = false;
                        continue;
                    };
                    let em = block_emission(b);
                    if em > 0 {
                        block[cell] = em;
                    }
                    if unobstructed {
                        if blocks_direct_sky(b) {
                            unobstructed = false;
                        } else {
                            direct_sky[cell] = true;
                            sky[cell] = 15;
                        }
                    }
                }
            }
        }

        let neighbors = [
            (-1i32, 0i32, 0i32),
            (1, 0, 0),
            (0, -1, 0),
            (0, 1, 0),
            (0, 0, -1),
            (0, 0, 1),
        ];
        for level in (2..=15u8).rev() {
            for ly in 0..sy {
                for lz in 0..sz {
                    for lx in 0..sx {
                        let cell = idx(lx, ly, lz);
                        let bl = block[cell];
                        let sl = sky[cell];
                        if bl != level && sl != level {
                            continue;
                        }
                        for (dx, dy, dz) in neighbors {
                            let nx = lx as i32 + dx;
                            let ny = ly as i32 + dy;
                            let nz = lz as i32 + dz;
                            if !(0..sx as i32).contains(&nx)
                                || !(0..sy as i32).contains(&ny)
                                || !(0..sz as i32).contains(&nz)
                            {
                                continue;
                            }
                            let ncell = idx(nx as usize, ny as usize, nz as usize);
                            let Some(nb) = blocks[ncell] else {
                                continue;
                            };
                            if is_block_opaque(nb) {
                                continue;
                            }
                            if bl == level {
                                let cost = 1 + block_light_attenuation(nb);
                                if level > cost {
                                    let cand = level - cost;
                                    if block[ncell] < cand {
                                        block[ncell] = cand;
                                    }
                                }
                            }
                            if sl == level {
                                let cand = level - 1;
                                if sky[ncell] < cand {
                                    sky[ncell] = cand;
                                }
                            }
                        }
                    }
                }
            }
        }

        Self {
            x_min: x_range.start,
            y_min: y_range.start,
            z_min: z_range.start,
            sx,
            sy,
            sz,
            sky,
            block,
            direct_sky,
        }
    }

    fn assert_matches(&self, view: &AuthorityReadView<'_>, dimension: Dimension, label: &str) {
        for ly in 0..self.sy {
            let y = self.y_min + ly as i32;
            for lz in 0..self.sz {
                let z = self.z_min + lz as i32;
                for lx in 0..self.sx {
                    let x = self.x_min + lx as i32;
                    let cell = (ly * self.sz + lz) * self.sx + lx;
                    let pos = BlockPos::new(x, y, z);
                    assert_eq!(
                        view.block_light(dimension, pos),
                        self.block[cell],
                        "{label}: block_light mismatch at {pos:?}"
                    );
                    assert_eq!(
                        view.sky_light(dimension, pos),
                        self.sky[cell],
                        "{label}: sky_light mismatch at {pos:?}"
                    );
                    assert_eq!(
                        view.can_see_sky(dimension, pos),
                        self.direct_sky[cell],
                        "{label}: can_see_sky mismatch at {pos:?}"
                    );
                }
            }
        }
    }
}

struct StubRetirementPort;

impl ChunkRetirementPort for StubRetirementPort {
    fn submit(&mut self, _: RetiredChunk) -> Result<(), RejectedRetiredChunk> {
        Ok(())
    }

    fn collect(&mut self, _: usize) -> Result<Vec<RetiredChunkId>, ServerError> {
        Ok(Vec::new())
    }

    fn occupied(&self) -> usize {
        0
    }

    fn close(&mut self, _: Deadline) -> Result<(), ServerError> {
        Ok(())
    }
}

fn load_live_chunk(state: &mut AuthorityState, key: ChunkKey, request_id: u64, chunk: Chunk) {
    let reservation = state.reserve_chunk_load(key).expect("reserve load");
    let request = ChunkRequestId::try_new(request_id).expect("request id");
    state
        .bind_chunk_load(reservation, request)
        .expect("bind load");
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
    .expect("prepared");
    state
        .offer_acquired(AcquiredChunkEvent::Load {
            key,
            generation: reservation.generation(),
            request,
            result: Ok(Some(prepared)),
        })
        .expect("offer");
    state.advance_tick_full().expect("install tick");
}

#[test]
fn persistent_light_field_matches_reference_across_seams_incremental_edits_and_waterlogging() {
    let mut state = authority(17);
    let mut ctx = TickContext::harness_full(&mut state);

    let mut per_chunk: BTreeMap<ChunkPos, Vec<(BlockPos, u16)>> = BTreeMap::new();
    for cz in -1..=1 {
        for cx in -1..=1 {
            per_chunk.insert(ChunkPos::new(cx, cz), Vec::new());
        }
    }
    let mut put = |pos: BlockPos, block: u16| {
        let cp = ChunkPos::new(pos.x() >> 4, pos.z() >> 4);
        per_chunk.get_mut(&cp).expect("in 3x3").push((pos, block));
    };

    for x in 0..=15 {
        for z in 0..=15 {
            put(BlockPos::new(x, 68, z), STONE);
        }
    }
    put(BlockPos::new(4, 68, 4), GLASS);
    put(BlockPos::new(8, 68, 8), LEAVES);
    put(BlockPos::new(15, 64, 8), TORCH_STANDING);
    put(BlockPos::new(-1, 64, 8), SEA_LANTERN);
    put(BlockPos::new(16, 64, 8), WATER_SOURCE);
    put(BlockPos::new(17, 64, 8), WATER_SOURCE);
    for y in 63..=66 {
        put(BlockPos::new(12, y, 8), STONE);
    }

    for (cp, blocks) in &per_chunk {
        let key = ChunkKey {
            dimension: DIM,
            pos: *cp,
        };
        let chunk = chunk_from_blocks(Some((62, STONE)), blocks);
        ctx.preload_ready_chunk(ReadyChunk::try_new(key, 1, 1, chunk).expect("ready"));
    }

    let check = |ctx: &TickContext<'_>, label: &str| {
        let view = ctx.read();
        let reference = ReferenceLightGrid::solve(&view, DIM, -16..32, 62..72, -16..32);
        reference.assert_matches(&view, DIM, label);
    };

    check(&ctx, "initial multi-chunk layout");
    assert_eq!(ctx.read().block_light(DIM, BlockPos::new(15, 64, 8)), 14);
    assert_eq!(ctx.read().block_light(DIM, BlockPos::new(16, 64, 8)), 12);
    assert_eq!(ctx.read().block_light(DIM, BlockPos::new(0, 64, 8)), 14);
    assert_eq!(ctx.read().sky_light(DIM, BlockPos::new(4, 65, 4)), 15);
    assert!(ctx.read().can_see_sky(DIM, BlockPos::new(4, 65, 4)));
    assert!(!ctx.read().can_see_sky(DIM, BlockPos::new(8, 65, 8)));

    set_block_tx(&mut ctx, DIM, BlockPos::new(6, 68, 6), AIR);
    check(&ctx, "after skylight shaft opened");
    set_block_tx(&mut ctx, DIM, BlockPos::new(6, 68, 6), STONE);
    check(&ctx, "after skylight shaft resealed");

    let seam_emitter = BlockPos::new(16, 65, 4);
    set_block_tx(&mut ctx, DIM, seam_emitter, SHROOMLIGHT);
    assert_eq!(ctx.read().block_light(DIM, BlockPos::new(15, 65, 4)), 14);
    check(&ctx, "after cross-chunk shroomlight placed");
    set_block_tx(&mut ctx, DIM, seam_emitter, AIR);
    check(&ctx, "after cross-chunk shroomlight removed");

    let camp_pos = BlockPos::new(10, 64, 10);
    set_block_tx(&mut ctx, DIM, camp_pos, SOUL_CAMPFIRE);
    assert_eq!(ctx.read().block_light(DIM, camp_pos), 10);
    check(&ctx, "after soul campfire placed");
    let flooded = state_of(SOUL_CAMPFIRE)
        .expect("soul campfire")
        .flood_with_water()
        .expect("waterloggable")
        .id();
    set_block_tx(&mut ctx, DIM, camp_pos, flooded);
    assert_eq!(ctx.read().block_light(DIM, camp_pos), 6);
    check(&ctx, "after soul campfire flooded");
}

#[test]
fn furnace_burn_transition_updates_persistent_light_field() {
    let mut state = authority(23);
    let session = admit_player(&mut state, 1, "Smelter");
    let furnace_on_pos = BlockPos::new(2, 1, 2);
    let furnace_off_pos = BlockPos::new(14, 1, 14);
    let lit_furnace = BlockState::furnace(HorizontalFacing::North, true).id();
    let mut chunk = flat_chunk(&[(furnace_on_pos, FURNACE), (furnace_off_pos, lit_furnace)]);
    chunk.furnaces[0] = FurnaceSlot {
        generation: 1,
        active: true,
        block_index: domain::chunk_block_index(furnace_on_pos),
        input: stack(ITEM_RAW_IRON, 1),
        fuel: stack(ITEM_COAL, 1),
        output: ItemStack::default(),
        burn_ticks: 0,
        burn_total: 0,
        progress_ticks: 0,
    };
    chunk.furnaces[1] = FurnaceSlot {
        generation: 1,
        active: true,
        block_index: domain::chunk_block_index(furnace_off_pos),
        input: ItemStack::default(),
        fuel: ItemStack::default(),
        output: ItemStack::default(),
        burn_ticks: 1,
        burn_total: 100,
        progress_ticks: 0,
    };
    commit_scene(
        &mut state,
        &[(ChunkPos::new(0, 0), chunk)],
        env_at(23, 0, 6_000),
        &[(
            session,
            1,
            [7.5, 1.0, 7.5],
            LookAngles::try_new(0.0, 0.0).expect("look"),
            InventoryRecord::empty(),
        )],
    );

    {
        let view = state.settled_read().expect("read before");
        assert_eq!(view.block_light(DIM, furnace_on_pos), 0);
        assert_eq!(view.block_light(DIM, BlockPos::new(3, 1, 2)), 0);
        assert_eq!(view.block_light(DIM, furnace_off_pos), 13);
        assert_eq!(view.block_light(DIM, BlockPos::new(13, 1, 14)), 12);
    }

    state.advance_tick_full().expect("furnace transition tick");
    let view = state.settled_read().expect("read after");
    assert_eq!(
        state_of(view.block(DIM, furnace_on_pos).expect("on")).and_then(BlockState::lit),
        Some(true)
    );
    assert_eq!(
        state_of(view.block(DIM, furnace_off_pos).expect("off")).and_then(BlockState::lit),
        Some(false)
    );
    assert_eq!(view.block_light(DIM, furnace_on_pos), 13);
    assert_eq!(view.block_light(DIM, BlockPos::new(3, 1, 2)), 12);
    assert_eq!(view.block_light(DIM, furnace_off_pos), 0);
    assert_eq!(view.block_light(DIM, BlockPos::new(13, 1, 14)), 0);
}

#[test]
fn live_chunk_install_seam_and_retirement_cleanup_update_neighbor_light() {
    let mut state = authority(31);
    state.enable_live_chunks().expect("live chunks");
    let key_a = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    let key_b = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(1, 0),
    };

    let mut roof_a = Vec::new();
    for x in 0..16 {
        for z in 0..16 {
            roof_a.push((BlockPos::new(x, 68, z), STONE));
        }
    }
    let local_torch = BlockPos::new(2, 64, 8);
    roof_a.push((local_torch, TORCH_STANDING));
    let chunk_a = chunk_from_blocks(Some((62, STONE)), &roof_a);

    let chunk_b = chunk_from_blocks(
        Some((62, STONE)),
        &[(BlockPos::new(16, 64, 8), SEA_LANTERN)],
    );

    state
        .replace_chunk_wants(BTreeSet::from([key_a]))
        .expect("want A");
    load_live_chunk(&mut state, key_a, 1, chunk_a);
    {
        let view = state.settled_read().expect("read A");
        assert_eq!(view.sky_light(DIM, BlockPos::new(15, 64, 8)), 0);
        assert_eq!(view.block_light(DIM, BlockPos::new(15, 64, 8)), 1);
        assert_eq!(view.block_light(DIM, local_torch), 14);
    }

    state
        .replace_chunk_wants(BTreeSet::from([key_a, key_b]))
        .expect("want A+B");
    load_live_chunk(&mut state, key_b, 2, chunk_b);
    {
        let view = state.settled_read().expect("read A+B");
        assert_eq!(view.sky_light(DIM, BlockPos::new(15, 64, 8)), 13);
        assert_eq!(view.sky_light(DIM, BlockPos::new(15, 64, 7)), 14);
        assert_eq!(view.block_light(DIM, BlockPos::new(15, 64, 8)), 14);
        assert_eq!(view.block_light(DIM, BlockPos::new(16, 64, 8)), 15);
    }

    state
        .replace_chunk_wants(BTreeSet::from([key_a]))
        .expect("drop B");
    let mut port = StubRetirementPort;
    let report = state.retire_unwanted_chunks(&mut port, 4).expect("retire");
    assert_eq!(report.retired, 1);

    let view = state.settled_read().expect("read after retire");
    assert_eq!(view.sky_light(DIM, BlockPos::new(16, 64, 8)), 0);
    assert_eq!(view.block_light(DIM, BlockPos::new(16, 64, 8)), 0);
    assert!(!view.can_see_sky(DIM, BlockPos::new(16, 64, 8)));
    assert_eq!(view.sky_light(DIM, BlockPos::new(15, 64, 8)), 0);
    assert_eq!(view.sky_light(DIM, BlockPos::new(15, 64, 7)), 0);
    assert_eq!(view.block_light(DIM, BlockPos::new(15, 64, 8)), 1);
    assert_eq!(view.block_light(DIM, local_torch), 14);
}

#[test]
fn rejected_placement_and_stale_transactions_leave_persistent_light_untouched() {
    let mut state = authority(41);
    let session = admit_player(&mut state, 1, "Rollback");
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_at(41, 0, 6_000)))
        .expect("env");
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    let mut roof = Vec::new();
    for x in 0..16 {
        for z in 0..16 {
            roof.push((BlockPos::new(x, 68, z), STONE));
        }
    }
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(key, 1, 1, chunk_from_blocks(Some((62, STONE)), &roof)).expect("ready"),
    );
    let stand = [6.5, 63.0, 8.5];
    let eye = [stand[0], stand[1] + 1.62, stand[2]];
    let look = look_at(eye, [8.5, 63.0, 8.5]);
    let actor = ActorKey::Player(session);
    ctx.stage(RuleEffect::Actor(player_actor(session, 1, stand, look)))
        .expect("player");
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(ITEM_SEA_LANTERN, 2);
    ctx.preload_inventory(actor, inv);

    let lamp_pos = BlockPos::new(8, 63, 8);
    assert_eq!(ctx.read().block_light(DIM, lamp_pos), 0);
    assert_eq!(ctx.read().sky_light(DIM, lamp_pos), 0);
    assert!(!ctx.read().can_see_sky(DIM, lamp_pos));

    let intent = PlacementIntent::try_new(look, 0).expect("intent");
    let stale_resolved = resolve_place(actor, &intent, &ctx.read()).expect("resolve lantern place");
    set_block_tx(&mut ctx, DIM, BlockPos::new(8, 62, 8), GRASS);
    assert_eq!(
        ctx.transaction().try_place(stale_resolved),
        Err(RuleReject::StaleObservation)
    );

    assert_eq!(ctx.read().block(DIM, lamp_pos), Some(AIR));
    assert_eq!(ctx.read().block_light(DIM, lamp_pos), 0);
    assert_eq!(ctx.read().block_light(DIM, BlockPos::new(9, 63, 8)), 0);
    assert_eq!(ctx.read().sky_light(DIM, lamp_pos), 0);
}

#[test]
fn all_ten_luminous_families_emit_expected_server_light_and_heat_levels() {
    let cases = [
        (REDSTONE_TORCH, 7, TORCH_HEAT_BONUS_C),
        (
            BlockState::redstone_torch(TorchMount::Standing, false).id(),
            0,
            0,
        ),
        (SEA_LANTERN, 15, LIGHT_BLOCK_HEAT_BONUS_C),
        (JACK_O_LANTERN, 15, LIGHT_BLOCK_HEAT_BONUS_C),
        (SOUL_TORCH, 10, TORCH_HEAT_BONUS_C),
        (SOUL_LANTERN, 10, TORCH_HEAT_BONUS_C),
        (SOUL_CAMPFIRE, 10, FIRE_HEAT_BONUS_C),
        (
            BlockState::soul_campfire(HorizontalFacing::North, false, false, false).id(),
            0,
            0,
        ),
        (REDSTONE_LAMP, 0, 0),
        (
            BlockState::redstone_lamp(true).id(),
            15,
            LIGHT_BLOCK_HEAT_BONUS_C,
        ),
        (SHROOMLIGHT, 15, LIGHT_BLOCK_HEAT_BONUS_C),
        (MAGMA_BLOCK, 3, LIGHT_BLOCK_HEAT_BONUS_C),
        (CRYING_OBSIDIAN, 10, LIGHT_BLOCK_HEAT_BONUS_C),
    ];

    for (block, expected_light, expected_heat) in cases {
        let mut state = authority(51);
        let mut ctx = TickContext::harness_full(&mut state);
        let pos = BlockPos::new(8, 64, 8);
        let key = ChunkKey {
            dimension: DIM,
            pos: ChunkPos::new(0, 0),
        };
        ctx.preload_ready_chunk(
            ReadyChunk::try_new(
                key,
                1,
                1,
                chunk_from_blocks(Some((62, STONE)), &[(pos, block)]),
            )
            .expect("chunk"),
        );
        let view = ctx.read();
        assert_eq!(
            view.block_light(DIM, pos),
            expected_light,
            "emission mismatch for block {block}"
        );
        assert_eq!(
            view.block_light(DIM, BlockPos::new(9, 64, 8)),
            expected_light.saturating_sub(1),
            "adjacent light mismatch for block {block}"
        );
        assert_eq!(
            block_heat_bonus_c(block),
            expected_heat,
            "heat bonus mismatch for block {block}"
        );
    }
}

#[test]
fn luminous_crafting_recipes_and_give_commands_cover_all_new_items() {
    assert_eq!(
        craft_grid(
            [ITEM_REDSTONE, 0, 0, ITEM_STICK, 0, 0, 0, 0, 0],
            CraftingSize::Personal
        ),
        Some(stack(ITEM_REDSTONE_TORCH, 1))
    );
    assert_eq!(
        craft_grid(
            [ITEM_PUMPKIN, 0, 0, ITEM_TORCH, 0, 0, 0, 0, 0],
            CraftingSize::Personal
        ),
        Some(stack(ITEM_JACK_O_LANTERN, 1))
    );
    assert_eq!(
        craft_grid(
            [ITEM_COAL, 0, 0, ITEM_STICK, 0, 0, ITEM_SOUL_SOIL, 0, 0],
            CraftingSize::Workbench
        ),
        Some(stack(ITEM_SOUL_TORCH, 4))
    );
    assert_eq!(
        craft_grid(
            [
                ITEM_IRON_NUGGET,
                ITEM_IRON_NUGGET,
                ITEM_IRON_NUGGET,
                ITEM_IRON_NUGGET,
                ITEM_SOUL_TORCH,
                ITEM_IRON_NUGGET,
                ITEM_IRON_NUGGET,
                ITEM_IRON_NUGGET,
                ITEM_IRON_NUGGET,
            ],
            CraftingSize::Workbench
        ),
        Some(stack(ITEM_SOUL_LANTERN, 1))
    );
    assert_eq!(
        craft_grid(
            [
                0,
                ITEM_STICK,
                0,
                ITEM_STICK,
                ITEM_SOUL_SOIL,
                ITEM_STICK,
                ITEM_BIRCH_LOG,
                ITEM_SPRUCE_LOG,
                ITEM_ACACIA_LOG,
            ],
            CraftingSize::Workbench
        ),
        Some(stack(ITEM_SOUL_CAMPFIRE, 1))
    );
    assert_eq!(
        craft_grid(
            [
                0,
                ITEM_REDSTONE,
                0,
                ITEM_REDSTONE,
                ITEM_GLOWSTONE,
                ITEM_REDSTONE,
                0,
                ITEM_REDSTONE,
                0,
            ],
            CraftingSize::Workbench
        ),
        Some(stack(ITEM_REDSTONE_LAMP, 1))
    );

    let mut state = authority(61);
    let session = admit_player(&mut state, 1, "Op");
    commit_scene(
        &mut state,
        &[(ChunkPos::new(0, 0), flat_chunk(&[]))],
        env_at(61, 0, 6_000),
        &[(
            session,
            1,
            [4.5, 1.0, 4.5],
            LookAngles::try_new(0.0, 0.0).expect("look"),
            InventoryRecord::empty(),
        )],
    );
    let names = [
        ("redstone_torch", ITEM_REDSTONE_TORCH),
        ("sea_lantern", ITEM_SEA_LANTERN),
        ("jack_o_lantern", ITEM_JACK_O_LANTERN),
        ("soul_torch", ITEM_SOUL_TORCH),
        ("soul_lantern", ITEM_SOUL_LANTERN),
        ("soul_campfire", ITEM_SOUL_CAMPFIRE),
        ("redstone_lamp", ITEM_REDSTONE_LAMP),
        ("shroomlight", ITEM_SHROOMLIGHT),
        ("magma_block", ITEM_MAGMA_BLOCK),
        ("crying_obsidian", ITEM_CRYING_OBSIDIAN),
    ];
    for (name, _) in names {
        state
            .submit(
                session,
                PlayIntent::Chat(
                    ChatIntent::try_new(
                        CommandText::try_from_canonical(format!("/give {name} 2")).expect("text"),
                    )
                    .expect("chat"),
                ),
            )
            .expect("submit give");
    }
    state.advance_tick_full().expect("give tick");
    let inv = &state.residents().inventories[&ActorKey::Player(session)];
    for (slot, (_, expected_item)) in names.iter().enumerate() {
        assert_eq!(inv.slots[slot], stack(*expected_item, 2), "slot {slot}");
    }
}

#[test]
fn luminous_placement_orientation_support_drops_and_mining_drops() {
    let mut state = authority(71);
    let session = admit_player(&mut state, 1, "Builder");
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_at(71, 0, 6_000)))
        .expect("env");
    let key = ChunkKey {
        dimension: DIM,
        pos: ChunkPos::new(0, 0),
    };
    let wall = BlockPos::new(6, 2, 5);
    let ceiling = BlockPos::new(8, 4, 5);
    let wet_lantern_pos = BlockPos::new(8, 3, 5);
    let floor_pillar = BlockPos::new(4, 1, 5);
    ctx.preload_ready_chunk(
        ReadyChunk::try_new(
            key,
            1,
            1,
            flat_chunk(&[
                (wall, STONE),
                (ceiling, STONE),
                (wet_lantern_pos, WATER_SOURCE),
                (floor_pillar, STONE),
            ]),
        )
        .expect("chunk"),
    );

    let stand = [4.5, 1.0, 2.5];
    let eye = [stand[0], stand[1] + 1.62, stand[2]];

    try_place_item(
        &mut ctx,
        session,
        1,
        stand,
        look_at(eye, [4.5, 2.0, 5.5]),
        ITEM_REDSTONE_TORCH,
    )
    .expect("standing redstone torch");
    let standing_rt_pos = BlockPos::new(4, 2, 5);
    assert_eq!(
        ctx.read().block(DIM, standing_rt_pos),
        Some(BlockState::redstone_torch(TorchMount::Standing, true).id())
    );

    try_place_item(
        &mut ctx,
        session,
        1,
        stand,
        look_at(eye, [6.0, 2.5, 5.5]),
        ITEM_SOUL_TORCH,
    )
    .expect("wall soul torch");
    let wall_st_pos = BlockPos::new(5, 2, 5);
    assert_eq!(
        ctx.read().block(DIM, wall_st_pos),
        Some(BlockState::soul_torch(TorchMount::WallNegX).id())
    );

    let lantern_stand = [8.5, 1.0, 2.5];
    let lantern_eye = [lantern_stand[0], lantern_stand[1] + 1.62, lantern_stand[2]];
    try_place_item(
        &mut ctx,
        session,
        1,
        lantern_stand,
        look_at(lantern_eye, [8.5, 4.0, 5.5]),
        ITEM_SOUL_LANTERN,
    )
    .expect("hanging waterlogged soul lantern");
    assert_eq!(
        ctx.read().block(DIM, wet_lantern_pos),
        Some(BlockState::soul_lantern(true, true).id())
    );

    let jack_stand = [10.5, 1.0, 3.0];
    let jack_eye = [jack_stand[0], jack_stand[1] + 1.62, jack_stand[2]];
    try_place_item(
        &mut ctx,
        session,
        1,
        jack_stand,
        look_at(jack_eye, [10.5, 1.0, 5.5]),
        ITEM_JACK_O_LANTERN,
    )
    .expect("jack o lantern");
    let jack_pos = BlockPos::new(10, 1, 5);
    let jack_state = state_of(ctx.read().block(DIM, jack_pos).expect("jack")).expect("state");
    assert_eq!(jack_state.block(), BlockId::JackOLantern);
    assert_eq!(jack_state.facing(), Some(HorizontalFacing::South));

    let drops_before = ctx.read().drops(key).len();
    set_block_tx(&mut ctx, DIM, floor_pillar, AIR);
    set_block_tx(&mut ctx, DIM, wall, AIR);
    set_block_tx(&mut ctx, DIM, ceiling, AIR);
    run_support(&mut ctx);

    assert_eq!(ctx.read().block(DIM, standing_rt_pos), Some(AIR));
    assert_eq!(ctx.read().block(DIM, wall_st_pos), Some(AIR));
    assert_eq!(ctx.read().block(DIM, wet_lantern_pos), Some(WATER_SOURCE));
    let support_items: BTreeSet<u16> = ctx.read().drops(key)[drops_before..]
        .iter()
        .map(|d| d.stack.item)
        .collect();
    assert!(support_items.contains(&ITEM_REDSTONE_TORCH));
    assert!(support_items.contains(&ITEM_SOUL_TORCH));
    assert!(support_items.contains(&ITEM_SOUL_LANTERN));

    let mine_pos = BlockPos::new(12, 1, 5);
    let mine_stand = [12.5, 1.0, 3.0];
    let mine_cases = [
        (
            REDSTONE_TORCH,
            ITEM_NONE,
            vec![stack(ITEM_REDSTONE_TORCH, 1)],
        ),
        (SEA_LANTERN, ITEM_NONE, vec![stack(ITEM_SEA_LANTERN, 1)]),
        (
            JACK_O_LANTERN,
            ITEM_NONE,
            vec![stack(ITEM_JACK_O_LANTERN, 1)],
        ),
        (SOUL_TORCH, ITEM_NONE, vec![stack(ITEM_SOUL_TORCH, 1)]),
        (SOUL_LANTERN, ITEM_NONE, Vec::new()),
        (
            SOUL_LANTERN,
            ITEM_STONE_PICKAXE,
            vec![stack(ITEM_SOUL_LANTERN, 1)],
        ),
        (SOUL_CAMPFIRE, ITEM_NONE, vec![stack(ITEM_SOUL_SOIL, 1)]),
        (REDSTONE_LAMP, ITEM_NONE, vec![stack(ITEM_REDSTONE_LAMP, 1)]),
        (SHROOMLIGHT, ITEM_NONE, vec![stack(ITEM_SHROOMLIGHT, 1)]),
        (MAGMA_BLOCK, ITEM_NONE, Vec::new()),
        (
            MAGMA_BLOCK,
            ITEM_STONE_PICKAXE,
            vec![stack(ITEM_MAGMA_BLOCK, 1)],
        ),
        (CRYING_OBSIDIAN, ITEM_STONE_PICKAXE, Vec::new()),
        (CRYING_OBSIDIAN, ITEM_IRON_PICKAXE, Vec::new()),
        (
            CRYING_OBSIDIAN,
            ITEM_DIAMOND_PICKAXE,
            vec![stack(ITEM_CRYING_OBSIDIAN, 1)],
        ),
    ];
    for (block, tool, expected) in mine_cases {
        set_block_tx(&mut ctx, DIM, mine_pos, block);
        let drops = mine_block_drops(&mut ctx, session, 1, mine_stand, [12.5, 1.3, 5.5], tool);
        assert_eq!(
            drops, expected,
            "mine drop mismatch for block {block} tool {tool}"
        );
    }
}

#[test]
fn soul_campfire_shovel_extinguish_flint_relight_and_soul_fire_damage() {
    let mut state = authority(81);
    let session = admit_player(&mut state, 1, "Camper");
    let camp_pos = BlockPos::new(5, 1, 5);
    let wet_camp_pos = BlockPos::new(5, 1, 7);
    let mut inv = InventoryRecord::empty();
    inv.slots[0] = stack(ITEM_SOUL_CAMPFIRE, 2);
    inv.slots[1] = stack(ITEM_STONE_SHOVEL, 1);
    inv.slots[2] = stack(ITEM_FLINT_AND_STEEL, 1);
    let stand = [3.5, 1.0, 5.5];
    let eye = [stand[0], stand[1] + 1.62, stand[2]];
    let look_dry = look_at(eye, [5.5, 1.0, 5.5]);

    commit_scene(
        &mut state,
        &[(
            ChunkPos::new(0, 0),
            flat_chunk(&[(wet_camp_pos, WATER_SOURCE)]),
        )],
        env_at(81, 0, 6_000),
        &[(session, 1, stand, look_dry, inv)],
    );

    submit_seq(
        &mut state,
        session,
        1,
        Command::PlaceBlock(PlacementIntent::try_new(look_dry, 0).expect("place dry")),
    );
    let look_wet = look_at(eye, [5.5, 1.0, 7.5]);
    submit_seq(
        &mut state,
        session,
        2,
        Command::PlaceBlock(PlacementIntent::try_new(look_wet, 0).expect("place wet")),
    );
    state.advance_tick_full().expect("place tick");
    {
        let view = state.settled_read().expect("read");
        let dry = state_of(view.block(DIM, camp_pos).expect("dry")).expect("state");
        assert_eq!(dry.block(), BlockId::SoulCampfire);
        assert_eq!(dry.lit(), Some(true));
        assert!(!dry.is_waterlogged());
        assert_eq!(view.block_light(DIM, camp_pos), 10);

        let wet = state_of(view.block(DIM, wet_camp_pos).expect("wet")).expect("state");
        assert_eq!(wet.block(), BlockId::SoulCampfire);
        assert_eq!(wet.lit(), Some(false));
        assert!(wet.is_waterlogged());
        assert_eq!(view.block_light(DIM, wet_camp_pos), 7);
    }

    let look_camp = look_at(eye, [5.5, 1.2, 5.5]);
    submit_seq(
        &mut state,
        session,
        3,
        Command::SelectHotbar(HotbarSlot::new(1).expect("shovel")),
    );
    submit_seq(&mut state, session, 4, Command::ToggleDoor(look_camp));
    state.advance_tick_full().expect("extinguish tick");
    {
        let view = state.settled_read().expect("read");
        let doused = state_of(view.block(DIM, camp_pos).expect("doused")).expect("state");
        assert_eq!(doused.lit(), Some(false));
        assert_eq!(view.block_light(DIM, camp_pos), 0);
        assert_eq!(view.block_light(DIM, wet_camp_pos), 0);
    }

    submit_seq(
        &mut state,
        session,
        5,
        Command::PlaceBlock(PlacementIntent::try_new(look_camp, 2).expect("relight")),
    );
    state.advance_tick_full().expect("relight tick");
    {
        let view = state.settled_read().expect("read");
        let relit = state_of(view.block(DIM, camp_pos).expect("relit")).expect("state");
        assert_eq!(relit.lit(), Some(true));
        assert_eq!(view.block_light(DIM, camp_pos), 10);
    }

    let look_wet_camp = look_at(eye, [5.5, 1.2, 7.5]);
    submit_seq(
        &mut state,
        session,
        6,
        Command::PlaceBlock(PlacementIntent::try_new(look_wet_camp, 2).expect("wet relight")),
    );
    state.advance_tick_full().expect("wet relight tick");
    {
        let view = state.settled_read().expect("read");
        let wet = state_of(view.block(DIM, wet_camp_pos).expect("wet")).expect("state");
        assert_eq!(wet.lit(), Some(false));
    }

    let mut hurt_state = authority(82);
    let hurt_session = admit_player(&mut hurt_state, 2, "Walker");
    let look_zero = LookAngles::try_new(0.0, 0.0).expect("look");
    commit_scene(
        &mut hurt_state,
        &[(
            ChunkPos::new(0, 0),
            flat_chunk(&[(camp_pos, SOUL_CAMPFIRE)]),
        )],
        env_at(82, 0, 6_000),
        &[(
            hurt_session,
            2,
            [5.5, 1.4375, 5.5],
            look_zero,
            InventoryRecord::empty(),
        )],
    );
    submit_seq(
        &mut hurt_state,
        hurt_session,
        1,
        Command::PlayerInput(control_with_sneak(look_zero, true)),
    );
    hurt_state.advance_tick_full().expect("sneak tick");
    let health_sneaking = match &hurt_state
        .settled_read()
        .expect("read")
        .actor(ActorKey::Player(hurt_session))
        .expect("actor")
        .body
    {
        ActorBody::Player(save) => save.health,
        _ => unreachable!(),
    };
    assert_eq!(health_sneaking, 20.0);

    submit_seq(
        &mut hurt_state,
        hurt_session,
        2,
        Command::PlayerInput(control_with_sneak(look_zero, false)),
    );
    hurt_state.advance_tick_full().expect("burn tick");
    let health_burned = match &hurt_state
        .settled_read()
        .expect("read")
        .actor(ActorKey::Player(hurt_session))
        .expect("actor")
        .body
    {
        ActorBody::Player(save) => save.health,
        _ => unreachable!(),
    };
    assert_eq!(health_burned, 18.0, "lit soul campfire deals 2.0 damage");
}

#[test]
fn persistent_light_field_gates_hostile_and_passive_spawning_across_incremental_edits() {
    let mut spawn_site = None;
    {
        let mut state = authority(17);
        let session = admit_player(&mut state, 1, "NightWatch");
        let mut ctx = TickContext::harness_full(&mut state);
        ctx.stage(RuleEffect::Actor(player_actor(
            session,
            1,
            [0.5, 1.0, 0.5],
            LookAngles::try_new(0.0, 0.0).expect("look"),
        )))
        .expect("player");
        for cx in 2..=7 {
            let key = ChunkKey {
                dimension: DIM,
                pos: ChunkPos::new(cx, 0),
            };
            ctx.preload_ready_chunk(
                ReadyChunk::try_new(key, 1, 1, chunk_from_blocks(Some((0, GRASS)), &[]))
                    .expect("chunk"),
            );
        }
        for offset in 0..80u64 {
            let tick = 18_000 + offset;
            ctx.stage(RuleEffect::Environment(env_at(17, tick, tick)))
                .expect("env");
            hostile_actors::run(
                &mut ctx,
                RuleCall {
                    phase: RulePhase::HostileMotion,
                    actor: None,
                    command: None,
                    internal: None,
                },
            )
            .expect("hostile motion");
            if let Some(mob) = ctx.read().actors().iter().find(|a| {
                matches!(a.key, ActorKey::Hostile(_)) && a.lifecycle == ActorLifecycle::Active
            }) {
                let pos = mob.motion.position().get();
                spawn_site = Some((tick, pos[0].floor() as i32, pos[2].floor() as i32));
                break;
            }
        }
    }
    let (hostile_tick, hx, hz) = spawn_site.expect("deterministic night hostile spawn");
    {
        let mut state = authority(17);
        let session = admit_player(&mut state, 1, "NightWatch");
        let mut ctx = TickContext::harness_full(&mut state);
        ctx.stage(RuleEffect::Environment(env_at(
            17,
            hostile_tick,
            hostile_tick,
        )))
        .expect("env");
        ctx.stage(RuleEffect::Actor(player_actor(
            session,
            1,
            [0.5, 1.0, 0.5],
            LookAngles::try_new(0.0, 0.0).expect("look"),
        )))
        .expect("player");
        for cx in 2..=7 {
            let key = ChunkKey {
                dimension: DIM,
                pos: ChunkPos::new(cx, 0),
            };
            ctx.preload_ready_chunk(
                ReadyChunk::try_new(key, 1, 1, chunk_from_blocks(Some((0, GRASS)), &[]))
                    .expect("chunk"),
            );
        }
        let magma_pos = BlockPos::new(hx + 2, 1, hz);
        set_block_tx(&mut ctx, DIM, magma_pos, MAGMA_BLOCK);
        assert_eq!(ctx.read().block_light(DIM, BlockPos::new(hx, 1, hz)), 1);
        hostile_actors::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::HostileMotion,
                actor: None,
                command: None,
                internal: None,
            },
        )
        .expect("lit hostile motion");
        assert!(
            ctx.read()
                .actors()
                .iter()
                .all(|a| !matches!(a.key, ActorKey::Hostile(_))),
            "magma block light=1 refuses monster spawn"
        );

        set_block_tx(&mut ctx, DIM, magma_pos, AIR);
        assert_eq!(ctx.read().block_light(DIM, BlockPos::new(hx, 1, hz)), 0);
        hostile_actors::run(
            &mut ctx,
            RuleCall {
                phase: RulePhase::HostileMotion,
                actor: None,
                command: None,
                internal: None,
            },
        )
        .expect("darkened hostile motion");
        assert!(
            ctx.read().actors().iter().any(|a| {
                matches!(a.key, ActorKey::Hostile(_)) && a.lifecycle == ActorLifecycle::Active
            }),
            "breaking magma block restores darkness and re-admits monster spawn"
        );
    }

    let mut passive_tick = None;
    let sealed_chunk = |roof_block: u16| -> Chunk {
        let mut cells = Vec::new();
        for x in 0..16 {
            for z in 0..16 {
                cells.push((BlockPos::new(x, 6, z), roof_block));
            }
        }
        chunk_from_blocks(Some((0, GRASS)), &cells)
    };
    {
        let mut state = authority(91);
        let session = admit_player(&mut state, 1, "Herder");
        let mut ctx = TickContext::harness_full(&mut state);
        ctx.stage(RuleEffect::Actor(player_actor(
            session,
            1,
            [0.5, 1.0, 0.5],
            LookAngles::try_new(0.0, 0.0).expect("look"),
        )))
        .expect("player");
        for cx in 2..=4 {
            for cz in -1..=1 {
                let key = ChunkKey {
                    dimension: DIM,
                    pos: ChunkPos::new(cx, cz),
                };
                ctx.preload_ready_chunk(
                    ReadyChunk::try_new(key, 1, 1, chunk_from_blocks(Some((0, GRASS)), &[]))
                        .expect("open chunk"),
                );
            }
        }
        for step in 0..40u64 {
            let tick = step * 400;
            ctx.stage(RuleEffect::Environment(env_at(91, tick, tick)))
                .expect("env");
            passives::run(
                &mut ctx,
                RuleCall {
                    phase: RulePhase::PassiveStepDeaths,
                    actor: None,
                    command: None,
                    internal: None,
                },
            )
            .expect("passive spawn");
            if let Some(animal) = ctx.read().actors().iter().find(|a| {
                matches!(a.key, ActorKey::Passive(_)) && a.lifecycle == ActorLifecycle::Active
            }) {
                let pos = animal.motion.position().get();
                let ax = pos[0].floor() as i32;
                let az = pos[2].floor() as i32;
                if (32..=47).contains(&ax) && (0..=15).contains(&az) {
                    passive_tick = Some((tick, ax, az));
                    break;
                }
                let mut dead = animal.clone();
                dead.lifecycle = ActorLifecycle::Dead;
                ctx.stage(RuleEffect::Actor(dead)).expect("clear animal");
            }
        }
    }
    let (ptick, px, pz) = passive_tick.expect("deterministic passive spawn in chunk (2, 0)");

    let mut state = authority(91);
    let session = admit_player(&mut state, 1, "Herder");
    let mut ctx = TickContext::harness_full(&mut state);
    ctx.stage(RuleEffect::Environment(env_at(91, ptick, ptick)))
        .expect("env");
    ctx.stage(RuleEffect::Actor(player_actor(
        session,
        1,
        [0.5, 1.0, 0.5],
        LookAngles::try_new(0.0, 0.0).expect("look"),
    )))
    .expect("player");
    for cx in 2..=4 {
        for cz in -1..=1 {
            let key = ChunkKey {
                dimension: DIM,
                pos: ChunkPos::new(cx, cz),
            };
            ctx.preload_ready_chunk(
                ReadyChunk::try_new(key, 1, 1, sealed_chunk(STONE)).expect("sealed chunk"),
            );
        }
    }
    assert_eq!(ctx.read().sky_light(DIM, BlockPos::new(px, 1, pz)), 0);
    assert_eq!(ctx.read().block_light(DIM, BlockPos::new(px, 1, pz)), 0);
    passives::run(
        &mut ctx,
        RuleCall {
            phase: RulePhase::PassiveStepDeaths,
            actor: None,
            command: None,
            internal: None,
        },
    )
    .expect("dark passive attempt");
    assert!(
        ctx.read()
            .actors()
            .iter()
            .all(|a| !matches!(a.key, ActorKey::Passive(_))),
        "sealed dark room blocks passive spawning"
    );

    set_block_tx(&mut ctx, DIM, BlockPos::new(px, 6, pz), SEA_LANTERN);
    assert_eq!(ctx.read().block_light(DIM, BlockPos::new(px, 1, pz)), 10);
    passives::run(
        &mut ctx,
        RuleCall {
            phase: RulePhase::PassiveStepDeaths,
            actor: None,
            command: None,
            internal: None,
        },
    )
    .expect("lit passive attempt");
    assert!(
        ctx.read().actors().iter().any(|a| {
            matches!(a.key, ActorKey::Passive(_)) && a.lifecycle == ActorLifecycle::Active
        }),
        "incremental sea lantern raises block light > 8 and admits passive spawning"
    );
}
