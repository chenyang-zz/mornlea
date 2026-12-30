use std::f32::consts::FRAC_PI_2;

use super::*;
use domain::{
    BlockPos, ChunkPos, Command, CommandEnvelope, CommandEnvelopeParts, ContainerKind,
    ContainerRef, CraftingSize, Dimension, FiniteVec3, HotbarSlot, LookAngles, MenuAction,
    MenuClick, MenuTarget, MotionState, MotionStateParts, PlayerId, SurvivalState,
    SurvivalStateParts, chunk_block_index,
};
use protocol::{LoginStart, admit_login};
use server::contracts::{
    ActorAux, ActorBody, ActorLifecycle, ActorRecord, BlockObservation, ChunkKey, EnvironmentState,
    InventoryRecord, RuleEffect, RulePhase, RuleTunables, SessionKey, TransportKind, ViewLease,
};
use server::core::world::ReadyChunk;
use server::rules::containers;
use server::rules::crafting as provider;
use storage::{
    ChestSlot, Chunk, ContainerSnapshot, ItemStack, PlayerLocation, PlayerSave, StorageKind,
    decode_player, encode_player,
};

const AIR: u16 = 0;
const GRASS_BLOCK: u16 = 2;
const CHEST_BLOCK: u16 = 11;
const WORKBENCH_BLOCK: u16 = 45;

const ITEM_STONE: u16 = 1;
const ITEM_COBBLESTONE: u16 = 16;
const ITEM_DIRT: u16 = 2;
const ITEM_STONE_BRICK: u16 = 4;
const ITEM_COAL: u16 = 5;
const ITEM_IRON_INGOT: u16 = 7;
const ITEM_FURNACE: u16 = 8;
const ITEM_IRON_BLOCK: u16 = 9;
const ITEM_STONE_PICKAXE: u16 = 10;
const ITEM_IRON_PICKAXE: u16 = 11;
const ITEM_CHEST: u16 = 14;
const ITEM_LIGHT_BLOCK: u16 = 15;
const ITEM_OAK_LOG: u16 = 20;
const ITEM_OAK_PLANKS: u16 = 21;
const ITEM_GLASS: u16 = 23;
const ITEM_STONE_HOE: u16 = 30;
const ITEM_IRON_HOE: u16 = 31;
const ITEM_WHEAT: u16 = 35;
const ITEM_BREAD: u16 = 36;
const ITEM_STICK: u16 = 37;
const ITEM_WORKBENCH: u16 = 38;
const ITEM_DOOR: u16 = 43;
const ITEM_TORCH: u16 = 44;
const ITEM_BED: u16 = 46;
const ITEM_WOODEN_SWORD: u16 = 47;
const ITEM_STONE_SWORD: u16 = 48;
const ITEM_IRON_SWORD: u16 = 49;
const ITEM_EMPTY_BUCKET: u16 = 55;
const ITEM_IRON_HELMET: u16 = 58;
const ITEM_IRON_CHESTPLATE: u16 = 59;
const ITEM_IRON_LEGGINGS: u16 = 60;
const ITEM_IRON_BOOTS: u16 = 61;
const ITEM_ARROW: u16 = 63;
const ITEM_FLINT: u16 = 72;
const ITEM_FEATHER: u16 = 73;
const ITEM_OAK_TRAPDOOR: u16 = domain::items::ITEM_OAK_TRAPDOOR;

struct FrozenRecipe {
    name: &'static str,
    width: u8,
    height: u8,
    cells: [u16; 9],
    output_item: u16,
    output_count: u8,
    output_durability: u16,
    mirror: bool,
}

const FROZEN_RECIPES: [FrozenRecipe; 25] = [
    FrozenRecipe {
        name: "RecipeStoneBricks",
        width: 2,
        height: 2,
        cells: [
            ITEM_STONE, ITEM_STONE, 0, ITEM_STONE, ITEM_STONE, 0, 0, 0, 0,
        ],
        output_item: ITEM_STONE_BRICK,
        output_count: 4,
        output_durability: 0,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeFurnace",
        width: 3,
        height: 3,
        cells: [
            ITEM_COBBLESTONE,
            ITEM_COBBLESTONE,
            ITEM_COBBLESTONE,
            ITEM_COBBLESTONE,
            0,
            ITEM_COBBLESTONE,
            ITEM_COBBLESTONE,
            ITEM_COBBLESTONE,
            ITEM_COBBLESTONE,
        ],
        output_item: ITEM_FURNACE,
        output_count: 1,
        output_durability: 0,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeIronBlock",
        width: 3,
        height: 3,
        cells: [ITEM_IRON_INGOT; 9],
        output_item: ITEM_IRON_BLOCK,
        output_count: 1,
        output_durability: 0,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeStonePickaxe",
        width: 3,
        height: 3,
        cells: [
            ITEM_COBBLESTONE,
            ITEM_COBBLESTONE,
            ITEM_COBBLESTONE,
            0,
            ITEM_STICK,
            0,
            0,
            ITEM_STICK,
            0,
        ],
        output_item: ITEM_STONE_PICKAXE,
        output_count: 1,
        output_durability: 131,
        mirror: false,
    },
    FrozenRecipe {
        name: "RecipeIronPickaxe",
        width: 3,
        height: 3,
        cells: [
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            0,
            ITEM_STICK,
            0,
            0,
            ITEM_STICK,
            0,
        ],
        output_item: ITEM_IRON_PICKAXE,
        output_count: 1,
        output_durability: 250,
        mirror: false,
    },
    FrozenRecipe {
        name: "RecipeChest",
        width: 3,
        height: 3,
        cells: [
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            0,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
        ],
        output_item: ITEM_CHEST,
        output_count: 1,
        output_durability: 0,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeOakPlanks",
        width: 1,
        height: 1,
        cells: [ITEM_OAK_LOG, 0, 0, 0, 0, 0, 0, 0, 0],
        output_item: ITEM_OAK_PLANKS,
        output_count: 4,
        output_durability: 0,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeLightBlock",
        width: 2,
        height: 2,
        cells: [
            ITEM_GLASS, ITEM_GLASS, 0, ITEM_GLASS, ITEM_GLASS, 0, 0, 0, 0,
        ],
        output_item: ITEM_LIGHT_BLOCK,
        output_count: 4,
        output_durability: 0,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeStoneHoe",
        width: 2,
        height: 3,
        cells: [
            ITEM_COBBLESTONE,
            ITEM_COBBLESTONE,
            0,
            0,
            ITEM_STICK,
            0,
            0,
            ITEM_STICK,
            0,
        ],
        output_item: ITEM_STONE_HOE,
        output_count: 1,
        output_durability: 131,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeIronHoe",
        width: 2,
        height: 3,
        cells: [
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            0,
            0,
            ITEM_STICK,
            0,
            0,
            ITEM_STICK,
            0,
        ],
        output_item: ITEM_IRON_HOE,
        output_count: 1,
        output_durability: 250,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeBread",
        width: 3,
        height: 1,
        cells: [ITEM_WHEAT, ITEM_WHEAT, ITEM_WHEAT, 0, 0, 0, 0, 0, 0],
        output_item: ITEM_BREAD,
        output_count: 1,
        output_durability: 0,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeStick",
        width: 1,
        height: 2,
        cells: [ITEM_OAK_PLANKS, 0, 0, ITEM_OAK_PLANKS, 0, 0, 0, 0, 0],
        output_item: ITEM_STICK,
        output_count: 4,
        output_durability: 0,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeWorkbench",
        width: 2,
        height: 2,
        cells: [
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            0,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            0,
            0,
            0,
            0,
        ],
        output_item: ITEM_WORKBENCH,
        output_count: 1,
        output_durability: 0,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeDoor",
        width: 2,
        height: 3,
        cells: [
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            0,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            0,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            0,
        ],
        output_item: ITEM_DOOR,
        output_count: 3,
        output_durability: 0,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeTorch",
        width: 1,
        height: 2,
        cells: [ITEM_COAL, 0, 0, ITEM_STICK, 0, 0, 0, 0, 0],
        output_item: ITEM_TORCH,
        output_count: 4,
        output_durability: 0,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeBed",
        width: 3,
        height: 3,
        cells: [
            ITEM_WHEAT,
            ITEM_WHEAT,
            ITEM_WHEAT,
            0,
            0,
            0,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
            ITEM_OAK_PLANKS,
        ],
        output_item: ITEM_BED,
        output_count: 1,
        output_durability: 0,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeWoodenSword",
        width: 1,
        height: 3,
        cells: [
            ITEM_OAK_PLANKS,
            0,
            0,
            ITEM_OAK_PLANKS,
            0,
            0,
            ITEM_STICK,
            0,
            0,
        ],
        output_item: ITEM_WOODEN_SWORD,
        output_count: 1,
        output_durability: 59,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeStoneSword",
        width: 1,
        height: 3,
        cells: [
            ITEM_COBBLESTONE,
            0,
            0,
            ITEM_COBBLESTONE,
            0,
            0,
            ITEM_STICK,
            0,
            0,
        ],
        output_item: ITEM_STONE_SWORD,
        output_count: 1,
        output_durability: 131,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeIronSword",
        width: 1,
        height: 3,
        cells: [
            ITEM_IRON_INGOT,
            0,
            0,
            ITEM_IRON_INGOT,
            0,
            0,
            ITEM_STICK,
            0,
            0,
        ],
        output_item: ITEM_IRON_SWORD,
        output_count: 1,
        output_durability: 250,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeBucket",
        width: 3,
        height: 2,
        cells: [
            ITEM_IRON_INGOT,
            0,
            ITEM_IRON_INGOT,
            0,
            ITEM_IRON_INGOT,
            0,
            0,
            0,
            0,
        ],
        output_item: ITEM_EMPTY_BUCKET,
        output_count: 1,
        output_durability: 0,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeIronHelmet",
        width: 3,
        height: 2,
        cells: [
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            0,
            ITEM_IRON_INGOT,
            0,
            0,
            0,
        ],
        output_item: ITEM_IRON_HELMET,
        output_count: 1,
        output_durability: 165,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeIronChestplate",
        width: 3,
        height: 3,
        cells: [
            ITEM_IRON_INGOT,
            0,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
        ],
        output_item: ITEM_IRON_CHESTPLATE,
        output_count: 1,
        output_durability: 240,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeIronLeggings",
        width: 3,
        height: 3,
        cells: [
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            0,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            0,
            ITEM_IRON_INGOT,
        ],
        output_item: ITEM_IRON_LEGGINGS,
        output_count: 1,
        output_durability: 225,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeIronBoots",
        width: 3,
        height: 2,
        cells: [
            ITEM_IRON_INGOT,
            0,
            ITEM_IRON_INGOT,
            ITEM_IRON_INGOT,
            0,
            ITEM_IRON_INGOT,
            0,
            0,
            0,
        ],
        output_item: ITEM_IRON_BOOTS,
        output_count: 1,
        output_durability: 195,
        mirror: true,
    },
    FrozenRecipe {
        name: "RecipeArrow",
        width: 1,
        height: 3,
        cells: [ITEM_FLINT, 0, 0, ITEM_STICK, 0, 0, ITEM_FEATHER, 0, 0],
        output_item: ITEM_ARROW,
        output_count: 4,
        output_durability: 0,
        mirror: true,
    },
];

fn player_session(tag: u8, name: &str) -> SessionKey {
    let mut bytes = [0u8; 16];
    bytes[0] = tag.max(1);
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = PlayerId::try_from_bytes(bytes).expect("player id");
    let start = LoginStart::new(id, name, 8).expect("login start");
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
        components: None,
    }
}

fn durable(item: u16, count: u8, durability: u16) -> ItemStack {
    ItemStack {
        item,
        count,
        durability,
        components: None,
    }
}

fn uuid(tag: u8) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[0] = tag.max(1);
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes
}

fn environment() -> EnvironmentState {
    EnvironmentState {
        seed: 7,
        next_tick: 0,
        world_time: 0,
        day_phase_offset: 0,
        season_offset: 0,
        weather: domain::Weather::Clear,
        weather_remaining: 0,
        difficulty: 0,
        tunables: RuleTunables::source_defaults(),
    }
}

fn player_body(position: [f32; 3]) -> PlayerSave {
    PlayerSave {
        player_id: storage::PlayerId::from_bytes(uuid(1)),
        revision: 1,
        display_name: "Tester".to_owned(),
        current: PlayerLocation {
            dimension: 0,
            position,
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

fn player_actor(
    session: SessionKey,
    position: [f32; 3],
    yaw: f32,
    pitch: f32,
    lifecycle: ActorLifecycle,
) -> ActorRecord {
    ActorRecord::try_new(
        ActorKey::Player(session),
        lifecycle,
        Dimension::OVERWORLD,
        MotionState::new(MotionStateParts {
            position: FiniteVec3::try_new(position).expect("position"),
            velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).expect("velocity"),
            on_ground: true,
        }),
        LookAngles::try_new(yaw, pitch).expect("look"),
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
        ActorBody::Player(player_body(position)),
    )
    .expect("player actor")
}

fn overworld_key(pos: BlockPos) -> ChunkKey {
    ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
    }
}

fn observation(pos: BlockPos, block: u16) -> BlockObservation {
    BlockObservation::try_new(overworld_key(pos), 1, 1, pos, block).expect("block observation")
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

fn admit(
    context: &mut TickContext<'_>,
    envelope: &CommandEnvelope,
) -> Result<PhaseReport, ServerError> {
    if matches!(envelope.command(), Command::MenuClick(_)) {
        return match server::rules::menu::admit_click(context, envelope)? {
            server::core::command_outcome::CommandDisposition::Settled(report) => Ok(report),
            _ => Err(ServerError::InvalidInput { field: "command" }),
        };
    }
    provider::run(
        context,
        RuleCall {
            phase: RulePhase::PlayerCommand,
            actor: None,
            command: Some(envelope),
            internal: None,
        },
    )
}

fn drain(context: &mut TickContext<'_>) -> Result<PhaseReport, ServerError> {
    provider::run(
        context,
        RuleCall {
            phase: RulePhase::WorkbenchLifecycle,
            actor: None,
            command: None,
            internal: None,
        },
    )
}

fn scene(
    context: &mut TickContext<'_>,
    session: SessionKey,
    inventory: InventoryRecord,
    lifecycle: ActorLifecycle,
) -> ActorKey {
    let actor = ActorKey::Player(session);
    context
        .stage(RuleEffect::Environment(environment()))
        .expect("environment");
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 64.0, 0.5],
            0.0,
            0.0,
            lifecycle,
        )))
        .expect("actor");
    context.preload_inventory(actor, inventory);
    actor
}

fn inventory_of(context: &TickContext<'_>, actor: ActorKey) -> InventoryRecord {
    context
        .read()
        .inventory(actor)
        .cloned()
        .expect("inventory staged")
}

fn placed_grid(width: u8, height: u8, cells: &[u16; 9], size: u8, count: u8) -> [ItemStack; 9] {
    let mut grid = std::array::from_fn(|_| ItemStack::default());
    for y in 0..height {
        for x in 0..width {
            let item = cells[usize::from(y) * 3 + usize::from(x)];
            if item != 0 {
                grid[usize::from(y) * usize::from(size) + usize::from(x)] = stack(item, count);
            }
        }
    }
    grid
}

fn mirrored(recipe: &FrozenRecipe) -> ([u16; 9], u8, u8) {
    let mut cells = [0u16; 9];
    for y in 0..recipe.height {
        for x in 0..recipe.width {
            cells[usize::from(y) * 3 + usize::from(x)] =
                recipe.cells[usize::from(y) * 3 + usize::from(recipe.width - 1 - x)];
        }
    }
    (cells, recipe.width, recipe.height)
}

fn rotated(recipe: &FrozenRecipe) -> ([u16; 9], u8, u8) {
    let mut cells = [0u16; 9];
    for y in 0..recipe.width {
        for x in 0..recipe.height {
            cells[usize::from(y) * 3 + usize::from(x)] =
                recipe.cells[usize::from(recipe.height - 1 - x) * 3 + usize::from(y)];
        }
    }
    (cells, recipe.height, recipe.width)
}

fn fits_personal(width: u8, height: u8) -> bool {
    width <= 2 && height <= 2
}

fn grid_size_for(width: u8, height: u8) -> (u8, CraftingSize) {
    if fits_personal(width, height) {
        (2, CraftingSize::Personal)
    } else {
        (3, CraftingSize::Workbench)
    }
}

fn with_take(
    slots: &[(usize, ItemStack)],
    crafting: [ItemStack; 9],
    size: CraftingSize,
    check: impl FnOnce(Result<PhaseReport, ServerError>, &InventoryRecord),
) {
    let session = player_session(21, "take");
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let mut inventory = InventoryRecord::empty();
    inventory.crafting_size = size;
    inventory.crafting = crafting;
    for (index, held) in slots {
        inventory.slots[*index] = held.clone();
    }
    let actor = scene(&mut context, session, inventory, ActorLifecycle::Active);
    let target = if size == CraftingSize::Workbench {
        MenuTarget::Workbench
    } else {
        MenuTarget::Inventory
    };
    let result = admit(
        &mut context,
        &envelope(
            session,
            1,
            Command::MenuClick(
                MenuClick::try_new(target, MenuAction::QuickMove { slot: 0 }).unwrap(),
            ),
        ),
    );
    check(result, &inventory_of(&context, actor));
}

#[test]
fn all_25_recipes_and_mirror() {
    for recipe in &FROZEN_RECIPES {
        let (stride, size) = grid_size_for(recipe.width, recipe.height);
        let grid = placed_grid(recipe.width, recipe.height, &recipe.cells, stride, 1);
        let expected = durable(
            recipe.output_item,
            recipe.output_count,
            recipe.output_durability,
        );
        with_take(&[], grid.clone(), size, |result, after| {
            let report =
                result.unwrap_or_else(|error| panic!("{} take refused: {error:?}", recipe.name));
            assert_eq!(report.examined, 1);
            assert_eq!(report.applied, 1);
            assert_eq!(
                after.slots[8], expected,
                "{} exact output in the last empty hotbar slot",
                recipe.name
            );
            assert!(
                after.crafting.iter().all(|held| held.count == 0),
                "{} grid consumed once",
                recipe.name
            );
        });
        let (cells, width, height) = mirrored(recipe);
        let identical = cells == recipe.cells;
        let (stride, size) = grid_size_for(width, height);
        let mirrored_grid = placed_grid(width, height, &cells, stride, 1);
        let name = recipe.name;
        let mirror_ok = identical || recipe.mirror;
        with_take(&[], mirrored_grid.clone(), size, |result, after| {
            if mirror_ok {
                let _ = result
                    .unwrap_or_else(|error| panic!("{name} mirrored variant refused: {error:?}"));
                assert_eq!(
                    after.slots[8], expected,
                    "{name} mirrored variant exact output"
                );
            } else {
                assert!(result.is_ok(), "{name} mirrored variant must not craft");
                assert_eq!(
                    after.crafting, mirrored_grid,
                    "no-match leaves the grid unchanged"
                );
            }
        });

        let (cells, width, height) = rotated(recipe);
        let symmetric = width == recipe.width && height == recipe.height && cells == recipe.cells;
        let (stride, size) = grid_size_for(width, height);
        let grid = placed_grid(width, height, &cells, stride, 1);
        let name = recipe.name;
        with_take(&[], grid.clone(), size, |result, after| {
            if symmetric {
                let _ = result.unwrap_or_else(|error| {
                    panic!("{name} rotated symmetric shape refused: {error:?}")
                });
            } else if name == "RecipeDoor" {
                let _ = result.unwrap_or_else(|error| {
                    panic!("{name} rotated 3x2 shape must craft oak trapdoor: {error:?}")
                });
                assert_eq!(
                    after.slots[8],
                    stack(ITEM_OAK_TRAPDOOR, 2),
                    "{name} rotated 3x2 shape crafts oak trapdoor"
                );
                assert!(
                    after.crafting.iter().all(|held| held.count == 0),
                    "{name} rotated 3x2 grid consumed once"
                );
            } else {
                assert!(result.is_ok(), "{name} rotated shape must not craft");
                assert_eq!(after.crafting, grid, "no-match leaves the grid unchanged");
            }
        });
    }

    let session = player_session(22, "repeat");
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let mut inventory = InventoryRecord::empty();
    inventory.crafting = placed_grid(2, 2, &FROZEN_RECIPES[0].cells, 2, 2);
    let actor = scene(&mut context, session, inventory, ActorLifecycle::Active);
    assert!(
        admit(
            &mut context,
            &envelope(
                session,
                1,
                Command::MenuClick(
                    MenuClick::try_new(MenuTarget::Inventory, MenuAction::QuickMove { slot: 0 })
                        .unwrap(),
                )
            )
        )
        .is_ok()
    );
    let once = inventory_of(&context, actor);
    assert_eq!(
        once.slots[8],
        stack(ITEM_STONE_BRICK, 8),
        "quick-move crafts all layers"
    );
    assert!(
        once.crafting.iter().all(|held| held.count == 0),
        "both layers consumed"
    );
    assert!(
        admit(
            &mut context,
            &envelope(
                session,
                2,
                Command::MenuClick(
                    MenuClick::try_new(MenuTarget::Inventory, MenuAction::QuickMove { slot: 0 })
                        .unwrap(),
                )
            )
        )
        .is_ok()
    );
    assert_eq!(
        inventory_of(&context, actor),
        once,
        "extra quick-move on empty result is a no-op"
    );

    let mut corner = std::array::from_fn(|_| ItemStack::default());
    corner[4] = stack(ITEM_STONE, 1);
    corner[5] = stack(ITEM_STONE, 1);
    corner[7] = stack(ITEM_STONE, 1);
    corner[8] = stack(ITEM_STONE, 1);
    with_take(&[], corner, CraftingSize::Workbench, |result, after| {
        let _ = result.expect("corner placement trims to the same shape");
        assert_eq!(after.slots[8], stack(ITEM_STONE_BRICK, 4));
    });

    let mut widened = std::array::from_fn(|_| ItemStack::default());
    widened[0] = stack(ITEM_STONE, 1);
    widened[1] = stack(ITEM_STONE, 1);
    widened[2] = stack(ITEM_STONE, 1);
    widened[3] = stack(ITEM_STONE, 1);
    with_take(&[], widened, CraftingSize::Workbench, |result, after| {
        assert!(result.is_ok(), "widened bounding box must not craft");
        assert_eq!(after.crafting[0], stack(ITEM_STONE, 1));
    });

    let pickaxe = durable(ITEM_STONE_PICKAXE, 1, 131);
    let mut grid = placed_grid(2, 2, &FROZEN_RECIPES[0].cells, 2, 1);
    grid[2] = pickaxe.clone();
    with_take(&[], grid, CraftingSize::Personal, |result, after| {
        assert!(result.is_ok(), "durability item must not settle");
        assert_eq!(after.crafting[2], pickaxe, "tool untouched");
    });
}

#[test]
fn bench_open_passes_transparent_cells() {
    const WATER_SOURCE: u16 = 27;
    const WATER_FLOWING: u16 = 34;
    const DOOR_LOWER_SOUTH_OPEN: u16 = 63;
    const DOOR_LOWER_SOUTH_CLOSED: u16 = 62;
    for corridor in [WATER_SOURCE, WATER_FLOWING, DOOR_LOWER_SOUTH_OPEN] {
        let session = player_session(40, "bench-ray");
        let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
        let mut context = TickContext::harness(&mut state, TickBudget::full());
        let actor = scene(
            &mut context,
            session,
            InventoryRecord::empty(),
            ActorLifecycle::Active,
        );
        context.preload_ready_chunk(ready_chunk(
            overworld_key(BlockPos::new(0, 63, 0)),
            &[
                (BlockPos::new(0, 65, 0), AIR),
                (BlockPos::new(0, 64, 0), corridor),
                (BlockPos::new(0, 63, 0), WORKBENCH_BLOCK),
            ],
        ));
        let open_look = LookAngles::try_new(0.0, -FRAC_PI_2).expect("look down");
        assert!(
            admit(
                &mut context,
                &envelope(session, 1, Command::OpenContainer(open_look))
            )
            .is_ok()
        );
        let report = drain(&mut context).expect("drain settles the deferred open");
        assert_eq!(report.applied, 1, "transparent corridor {corridor}");
        assert_eq!(
            inventory_of(&context, actor).crafting_size,
            CraftingSize::Workbench,
            "the bench below corridor {corridor} widens the grid"
        );
    }

    let session = player_session(41, "bench-door");
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let actor = scene(
        &mut context,
        session,
        InventoryRecord::empty(),
        ActorLifecycle::Active,
    );
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 64.0, 0.9],
            0.0,
            0.0,
            ActorLifecycle::Active,
        )))
        .expect("actor");
    context.preload_block(observation(BlockPos::new(0, 65, 0), AIR));
    context.preload_block(observation(
        BlockPos::new(0, 64, 0),
        DOOR_LOWER_SOUTH_CLOSED,
    ));
    context.preload_block(observation(BlockPos::new(0, 63, 0), WORKBENCH_BLOCK));
    let open_look = LookAngles::try_new(0.0, -FRAC_PI_2).expect("look down");
    assert!(
        admit(
            &mut context,
            &envelope(session, 1, Command::OpenContainer(open_look))
        )
        .is_ok()
    );
    let report = drain(&mut context).expect("drain reports the refused open");
    assert_eq!(report.applied, 0);
    assert_eq!(report.rejected, 1);
    assert_eq!(
        inventory_of(&context, actor).crafting_size,
        CraftingSize::Personal,
        "a closed door above the bench is the hit, not the bench"
    );
}

fn ready_chunk(key: ChunkKey, cells: &[(BlockPos, u16)]) -> ReadyChunk {
    let mut chunk = Chunk {
        sections: vec![
            ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: 0,
                palette: vec![],
                packed: vec![]
            };
            24
        ],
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
    };
    for (pos, block) in cells {
        let index = chunk_block_index(*pos) as usize;
        let section = &mut chunk.sections[index / 4096];
        if section.kind != StorageKind::Direct {
            *section = ContainerSnapshot {
                kind: StorageKind::Direct,
                bits: 15,
                single: 0,
                palette: vec![],
                packed: vec![0; 1024],
            };
        }
        let cell = index % 4096;
        section.packed[cell / 4] |= u64::from(*block) << ((cell % 4) * 15);
    }
    ReadyChunk::try_new(key, 1, 1, chunk).expect("ready chunk")
}

fn open_down(session: SessionKey, sequence: u64) -> CommandEnvelope {
    envelope(
        session,
        sequence,
        Command::OpenContainer(LookAngles::try_new(0.0, -FRAC_PI_2).expect("look down")),
    )
}

fn anchor_of(context: &TickContext<'_>, actor: ActorKey) -> Option<BlockPos> {
    match context.read().runtime(actor).map(|runtime| &runtime.aux) {
        Some(ActorAux::Player { workbench, .. }) => *workbench,
        _ => None,
    }
}

fn stage_lease(context: &mut TickContext<'_>, session: SessionKey) {
    let reference = ContainerRef::try_new(ChunkPos::new(0, -1), ContainerKind::Chest, 0, 1)
        .expect("lease reference");
    context
        .stage(RuleEffect::Viewer {
            session,
            view: Some(ViewLease::new(session, reference)),
        })
        .expect("lease");
}

fn move_view(context: &mut TickContext<'_>, session: SessionKey, sequence: u64, from: u8, to: u8) {
    assert!(
        admit(
            context,
            &envelope(
                session,
                sequence,
                Command::MenuClick(
                    MenuClick::try_new(
                        MenuTarget::Workbench,
                        MenuAction::Swap {
                            slot: to + 1,
                            hotbar: HotbarSlot::new((from - 9).min(8)).unwrap(),
                        },
                    )
                    .unwrap(),
                ),
            )
        )
        .is_ok(),
        "view move {from} to {to} settles"
    );
}

fn stocked_bench(
    context: &mut TickContext<'_>,
    session: SessionKey,
    actor: ActorKey,
) -> InventoryRecord {
    context.preload_ready_chunk(ready_chunk(
        overworld_key(BlockPos::new(0, 63, 0)),
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (BlockPos::new(0, 64, 0), AIR),
            (BlockPos::new(0, 63, 0), WORKBENCH_BLOCK),
        ],
    ));
    assert!(admit(context, &open_down(session, 1)).is_ok());
    let report = drain(context).expect("drain settles the deferred open");
    assert_eq!(report.applied, 1, "the bench open widens the grid");
    assert_eq!(
        inventory_of(context, actor).crafting_size,
        CraftingSize::Workbench,
    );
    move_view(context, session, 2, 9, 0);
    for offset in 0..5u8 {
        move_view(
            context,
            session,
            3 + u64::from(offset),
            10 + offset,
            4 + offset,
        );
    }
    inventory_of(context, actor)
}

#[test]
fn bench_open_stages_anchor_size_and_clears_lease() {
    let session = player_session(60, "anchor-open");
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let mut inventory = InventoryRecord::empty();
    inventory.slots[0] = stack(ITEM_OAK_PLANKS, 4);
    let actor = scene(&mut context, session, inventory, ActorLifecycle::Active);
    context.preload_ready_chunk(ready_chunk(
        overworld_key(BlockPos::new(0, 63, 0)),
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (BlockPos::new(0, 64, 0), AIR),
            (BlockPos::new(0, 63, 0), WORKBENCH_BLOCK),
        ],
    ));
    stage_lease(&mut context, session);
    assert!(admit(&mut context, &open_down(session, 1)).is_ok());
    let report = drain(&mut context).expect("drain settles the deferred open");
    assert_eq!(
        report.examined, 2,
        "one open plus one bench session examined"
    );
    assert_eq!(report.applied, 1);
    assert_eq!(report.carried, 0);
    assert_eq!(report.rejected, 0);
    assert_eq!(
        inventory_of(&context, actor).crafting_size,
        CraftingSize::Workbench,
        "the settled open widens the grid"
    );
    assert_eq!(
        anchor_of(&context, actor),
        Some(BlockPos::new(0, 63, 0)),
        "the anchor names the hit block"
    );
    assert_eq!(
        context.read().viewer(session),
        None,
        "the bench open ends the container lease"
    );
}

#[test]
fn bench_reopen_reanchors_with_grid_intact() {
    let session = player_session(61, "re-anchor");
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let mut inventory = InventoryRecord::empty();
    inventory.slots[0] = stack(ITEM_OAK_PLANKS, 4);
    inventory.slots[1] = stack(ITEM_DIRT, 2);
    let actor = scene(&mut context, session, inventory, ActorLifecycle::Active);
    context.preload_ready_chunk(ready_chunk(
        overworld_key(BlockPos::new(0, 63, 0)),
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (BlockPos::new(0, 64, 0), AIR),
            (BlockPos::new(0, 63, 0), WORKBENCH_BLOCK),
            (BlockPos::new(10, 65, 0), AIR),
            (BlockPos::new(10, 64, 0), AIR),
            (BlockPos::new(10, 63, 0), WORKBENCH_BLOCK),
        ],
    ));
    assert!(admit(&mut context, &open_down(session, 1)).is_ok());
    drain(&mut context).expect("first open anchors the lower bench");
    assert_eq!(anchor_of(&context, actor), Some(BlockPos::new(0, 63, 0)),);
    move_view(&mut context, session, 2, 9, 0);
    move_view(&mut context, session, 3, 10, 4);
    stage_lease(&mut context, session);
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [10.5, 64.0, 0.5],
            0.0,
            0.0,
            ActorLifecycle::Active,
        )))
        .expect("moved actor");
    assert!(admit(&mut context, &open_down(session, 4)).is_ok());
    let report = drain(&mut context).expect("drain re-settles both opens");
    assert_eq!(report.examined, 3, "two opens plus one bench session");
    assert_eq!(report.applied, 1, "only the first replayed open stages");
    assert_eq!(report.carried, 1, "the second open finds nothing to change");
    assert_eq!(report.rejected, 0);
    let after = inventory_of(&context, actor);
    assert_eq!(after.crafting_size, CraftingSize::Workbench);
    assert_eq!(
        after.crafting[0],
        stack(ITEM_OAK_PLANKS, 4),
        "re-anchor keeps the personal cell"
    );
    assert_eq!(
        after.crafting[4],
        stack(ITEM_DIRT, 2),
        "re-anchor keeps the extended cell"
    );
    assert_eq!(
        anchor_of(&context, actor),
        Some(BlockPos::new(10, 63, 0)),
        "re-open moves the anchor to the new hit"
    );
    assert_eq!(
        context.read().viewer(session),
        None,
        "re-open ends the container lease again"
    );
}

#[test]
fn bench_walk_away_closes_and_repacks() {
    let session = player_session(62, "walk-away");
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let mut inventory = InventoryRecord::empty();
    inventory.slots[0] = stack(ITEM_OAK_PLANKS, 4);
    for index in 1..6 {
        inventory.slots[index] = stack(ITEM_DIRT, 2);
    }
    let actor = scene(&mut context, session, inventory, ActorLifecycle::Active);
    stocked_bench(&mut context, session, actor);
    context
        .stage(RuleEffect::Actor(player_actor(
            session,
            [10.5, 64.0, 10.5],
            0.0,
            0.0,
            ActorLifecycle::Active,
        )))
        .expect("walked actor");
    let report = drain(&mut context).expect("drain revalidates the anchor");
    assert_eq!(
        report.examined, 2,
        "the replayed open plus the bench session"
    );
    assert_eq!(report.applied, 1, "the walk-away closes the bench");
    assert_eq!(report.carried, 0);
    assert_eq!(report.rejected, 1, "the replayed open refuses from afar");
    let closed = inventory_of(&context, actor);
    assert_eq!(closed.crafting_size, CraftingSize::Personal);
    assert_eq!(
        closed.crafting[0],
        ItemStack::default(),
        "the personal cell clears on close"
    );
    for cell in 4..9 {
        assert_eq!(
            closed.crafting[cell],
            ItemStack::default(),
            "extended cell {cell} reclaims"
        );
    }
    let mut total = 0u32;
    for held in closed.slots {
        if held.item == ITEM_DIRT {
            total += u32::from(held.count);
        }
    }
    assert_eq!(total, 10, "all ten dirt return to the pack");
}

#[test]
fn bench_mined_same_tick_closes() {
    let session = player_session(63, "mined");
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let mut inventory = InventoryRecord::empty();
    inventory.slots[0] = stack(ITEM_OAK_PLANKS, 4);
    for index in 1..6 {
        inventory.slots[index] = stack(ITEM_DIRT, 2);
    }
    let actor = scene(&mut context, session, inventory, ActorLifecycle::Active);
    stocked_bench(&mut context, session, actor);
    context.preload_ready_chunk(ready_chunk(
        overworld_key(BlockPos::new(0, 63, 0)),
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (BlockPos::new(0, 64, 0), AIR),
            (BlockPos::new(0, 63, 0), AIR),
        ],
    ));
    let report = drain(&mut context).expect("drain revalidates the anchor");
    assert_eq!(
        report.examined, 2,
        "the replayed open plus the bench session"
    );
    assert_eq!(report.applied, 1, "the mined bench closes");
    assert_eq!(report.carried, 0);
    assert_eq!(
        report.rejected, 1,
        "the replayed open misses the mined bench"
    );
    let closed = inventory_of(&context, actor);
    assert_eq!(closed.crafting_size, CraftingSize::Personal);
    assert_eq!(
        closed.crafting[0],
        ItemStack::default(),
        "the personal cell clears on close"
    );
    for cell in 4..9 {
        assert_eq!(
            closed.crafting[cell],
            ItemStack::default(),
            "extended cell {cell} reclaims same tick"
        );
    }
    let mut total = 0u32;
    for held in closed.slots {
        if held.item == ITEM_DIRT {
            total += u32::from(held.count);
        }
    }
    assert_eq!(total, 10, "all ten dirt return to the pack");
}

#[test]
fn bench_wrong_block_closes() {
    let session = player_session(64, "replaced");
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let mut inventory = InventoryRecord::empty();
    inventory.slots[0] = stack(ITEM_OAK_PLANKS, 4);
    for index in 1..6 {
        inventory.slots[index] = stack(ITEM_DIRT, 2);
    }
    let actor = scene(&mut context, session, inventory, ActorLifecycle::Active);
    stocked_bench(&mut context, session, actor);
    context.preload_ready_chunk(ready_chunk(
        overworld_key(BlockPos::new(0, 63, 0)),
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (BlockPos::new(0, 64, 0), AIR),
            (BlockPos::new(0, 63, 0), GRASS_BLOCK),
        ],
    ));
    let report = drain(&mut context).expect("drain revalidates the anchor");
    assert_eq!(report.applied, 1, "the replaced bench closes");
    assert_eq!(
        report.rejected, 1,
        "the replayed open refuses the new block"
    );
    let closed = inventory_of(&context, actor);
    assert_eq!(closed.crafting_size, CraftingSize::Personal);
    assert_eq!(closed.crafting[0], ItemStack::default());
    for cell in 4..9 {
        assert_eq!(
            closed.crafting[cell],
            ItemStack::default(),
            "extended cell {cell} reclaims"
        );
    }
}

#[test]
fn bench_not_ready_chunk_closes() {
    let session = player_session(65, "sparse");
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let actor = scene(
        &mut context,
        session,
        InventoryRecord::empty(),
        ActorLifecycle::Active,
    );
    context.preload_block(observation(BlockPos::new(0, 65, 0), AIR));
    context.preload_block(observation(BlockPos::new(0, 64, 0), AIR));
    context.preload_block(observation(BlockPos::new(0, 63, 0), WORKBENCH_BLOCK));
    assert!(admit(&mut context, &open_down(session, 1)).is_ok());
    let report = drain(&mut context).expect("drain settles the open and the bench");
    assert_eq!(
        report.examined, 2,
        "one open plus one bench session examined"
    );
    assert_eq!(
        report.applied, 2,
        "the open settles, then the anchor check closes"
    );
    assert_eq!(report.carried, 0);
    assert_eq!(report.rejected, 0);
    assert_eq!(
        inventory_of(&context, actor).crafting_size,
        CraftingSize::Personal,
        "a not-Ready anchor never holds the bench open"
    );
}

#[test]
fn bench_dimension_move_closes() {
    let session = player_session(66, "dimension");
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let mut inventory = InventoryRecord::empty();
    inventory.slots[0] = stack(ITEM_OAK_PLANKS, 4);
    for index in 1..6 {
        inventory.slots[index] = stack(ITEM_DIRT, 2);
    }
    let actor = scene(&mut context, session, inventory, ActorLifecycle::Active);
    stocked_bench(&mut context, session, actor);
    context
        .stage(RuleEffect::Actor(
            ActorRecord::try_new(
                ActorKey::Player(session),
                ActorLifecycle::Active,
                Dimension::DEPTHS,
                MotionState::new(MotionStateParts {
                    position: FiniteVec3::try_new([0.5, 64.0, 0.5]).expect("position"),
                    velocity: FiniteVec3::try_new([0.0, 0.0, 0.0]).expect("velocity"),
                    on_ground: true,
                }),
                LookAngles::try_new(0.0, 0.0).expect("look"),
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
                ActorBody::Player(player_body([0.5, 64.0, 0.5])),
            )
            .expect("moved actor"),
        ))
        .expect("dimension move");
    let report = drain(&mut context).expect("drain revalidates the anchor");
    assert_eq!(report.applied, 1, "the dimension move closes the bench");
    assert_eq!(
        report.rejected, 1,
        "the replayed open refuses off-overworld"
    );
    let closed = inventory_of(&context, actor);
    assert_eq!(closed.crafting_size, CraftingSize::Personal);
    assert_eq!(closed.crafting[0], ItemStack::default());
    for cell in 4..9 {
        assert_eq!(
            closed.crafting[cell],
            ItemStack::default(),
            "extended cell {cell} reclaims"
        );
    }
}

#[test]
fn stale_anchor_crafting_works_until_close() {
    let session = player_session(69, "stale");
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let mut inventory = InventoryRecord::empty();
    inventory.slots[0] = stack(ITEM_OAK_LOG, 1);
    inventory.slots[1] = stack(ITEM_DIRT, 2);
    inventory.slots[2] = stack(ITEM_DIRT, 2);
    let actor = scene(&mut context, session, inventory, ActorLifecycle::Active);
    context.preload_ready_chunk(ready_chunk(
        overworld_key(BlockPos::new(0, 63, 0)),
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (BlockPos::new(0, 64, 0), AIR),
            (BlockPos::new(0, 63, 0), WORKBENCH_BLOCK),
        ],
    ));
    assert!(admit(&mut context, &open_down(session, 1)).is_ok());
    drain(&mut context).expect("open anchors the bench");
    move_view(&mut context, session, 2, 9, 0);
    context.preload_ready_chunk(ready_chunk(
        overworld_key(BlockPos::new(0, 63, 0)),
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (BlockPos::new(0, 64, 0), AIR),
            (BlockPos::new(0, 63, 0), AIR),
        ],
    ));
    assert!(
        admit(
            &mut context,
            &envelope(
                session,
                3,
                Command::MenuClick(
                    MenuClick::try_new(MenuTarget::Workbench, MenuAction::QuickMove { slot: 0 },)
                        .unwrap(),
                )
            )
        )
        .is_ok(),
        "a take settles with a stale anchor"
    );
    assert_eq!(
        inventory_of(&context, actor).slots[8],
        stack(ITEM_OAK_PLANKS, 4),
        "the stale take credits the log recipe output"
    );
    move_view(&mut context, session, 4, 10, 4);
    assert_eq!(
        inventory_of(&context, actor).crafting[4],
        stack(ITEM_DIRT, 2),
        "a grid move lands with a stale anchor"
    );
    let report = drain(&mut context).expect("drain closes the stale bench");
    assert_eq!(report.applied, 1, "the stale bench closes on revalidation");
    assert_eq!(
        inventory_of(&context, actor).crafting_size,
        CraftingSize::Personal,
    );
}

#[test]
fn chest_open_preserves_bench() {
    let session = player_session(70, "preserve");
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let mut inventory = InventoryRecord::empty();
    inventory.slots[0] = stack(ITEM_OAK_PLANKS, 4);
    let actor = scene(&mut context, session, inventory, ActorLifecycle::Active);
    context.preload_ready_chunk(ready_chunk(
        overworld_key(BlockPos::new(0, 63, 0)),
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (BlockPos::new(0, 64, 0), AIR),
            (BlockPos::new(0, 63, 0), WORKBENCH_BLOCK),
        ],
    ));
    let chest_pos = BlockPos::new(0, 65, -1);
    let mut chest = Chunk {
        sections: vec![
            ContainerSnapshot {
                kind: StorageKind::Single,
                bits: 0,
                single: 0,
                palette: vec![],
                packed: vec![]
            };
            24
        ],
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
    };
    let chest_index = chunk_block_index(chest_pos) as usize;
    chest.sections[chest_index / 4096] = ContainerSnapshot {
        kind: StorageKind::Direct,
        bits: 15,
        single: 0,
        palette: vec![],
        packed: vec![0; 1024],
    };
    chest.sections[chest_index / 4096].packed[(chest_index % 4096) / 4] |= u64::from(CHEST_BLOCK);
    chest.chests[0] = ChestSlot {
        active: true,
        generation: 1,
        block_index: chest_index as u32,
        items: std::array::from_fn(|_| ItemStack::default()),
    };
    context.preload_ready_chunk(
        ReadyChunk::try_new(
            ChunkKey {
                dimension: Dimension::OVERWORLD,
                pos: ChunkPos::new(0, -1),
            },
            1,
            1,
            chest,
        )
        .expect("ready chest chunk"),
    );
    assert!(admit(&mut context, &open_down(session, 1)).is_ok());
    drain(&mut context).expect("open anchors the bench");
    assert_eq!(anchor_of(&context, actor), Some(BlockPos::new(0, 63, 0)),);
    let chest_look = LookAngles::try_new(0.0, 0.0).expect("look");
    let chest_open = envelope(session, 2, Command::OpenContainer(chest_look));
    assert!(
        provider::run(
            &mut context,
            RuleCall {
                phase: RulePhase::PlayerCommand,
                actor: None,
                command: Some(&chest_open),
                internal: None,
            },
        )
        .is_ok(),
        "the crafting provider defers the chest open"
    );
    assert!(
        containers::run(
            &mut context,
            RuleCall {
                phase: RulePhase::PlayerCommand,
                actor: None,
                command: Some(&chest_open),
                internal: None,
            },
        )
        .is_ok(),
        "the container provider defers the chest open"
    );
    let crafting_report = drain(&mut context).expect("crafting refuses the chest open");
    assert_eq!(
        crafting_report.rejected, 1,
        "the chest hit is not the bench arm's"
    );
    let container_report = containers::run(
        &mut context,
        RuleCall {
            phase: RulePhase::ContainerMove,
            actor: None,
            command: None,
            internal: None,
        },
    )
    .expect("container settles the chest open");
    assert_eq!(
        container_report.applied, 1,
        "the chest open stages its lease"
    );
    let lease = ContainerRef::try_new(ChunkPos::new(0, -1), ContainerKind::Chest, 0, 1)
        .expect("chest reference");
    assert_eq!(
        context.read().viewer(session),
        Some(ViewLease::new(session, lease)),
        "the chest lease stages"
    );
    assert_eq!(
        inventory_of(&context, actor).crafting_size,
        CraftingSize::Workbench,
        "the chest open keeps the bench size"
    );
    assert_eq!(
        anchor_of(&context, actor),
        Some(BlockPos::new(0, 63, 0)),
        "the chest open keeps the anchor"
    );
}

#[test]
fn bench_anchor_is_save_blind() {
    let session = player_session(71, "save-blind");
    let mut state = AuthorityState::try_new(limits(), 7).expect("authority");
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let mut inventory = InventoryRecord::empty();
    inventory.slots[0] = stack(ITEM_OAK_PLANKS, 4);
    inventory.slots[1] = stack(ITEM_DIRT, 2);
    let actor = scene(&mut context, session, inventory, ActorLifecycle::Active);
    context.preload_ready_chunk(ready_chunk(
        overworld_key(BlockPos::new(0, 63, 0)),
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (BlockPos::new(0, 64, 0), AIR),
            (BlockPos::new(0, 63, 0), WORKBENCH_BLOCK),
        ],
    ));
    assert!(admit(&mut context, &open_down(session, 1)).is_ok());
    drain(&mut context).expect("open anchors the bench");
    move_view(&mut context, session, 2, 10, 4);
    let bench = BlockPos::new(0, 63, 0);
    assert_eq!(anchor_of(&context, actor), Some(bench), "live anchor set");
    let record = context.read().actor(actor).expect("actor").clone();
    let ActorBody::Player(save) = record.body.clone() else {
        panic!("player keeps a player body");
    };
    let bytes = encode_player(&save).expect("save encodes");
    let loaded = decode_player(save.player_id, &bytes).expect("save decodes");
    assert_eq!(
        loaded.inventory, save.inventory,
        "the roundtrip keeps the grid-carrying inventory"
    );
    assert_eq!(loaded.health, save.health);
    assert_eq!(loaded.respawn_present, save.respawn_present);
    assert_eq!(anchor_of(&context, actor), Some(bench));
}

#[test]
fn bench_sneaking_raw_compatibility_preserves_grid_anchor_and_lease() {
    let session = player_session(112, "sneaking-bench");
    let mut state = AuthorityState::try_new(limits(), 7).unwrap();
    let mut context = TickContext::harness(&mut state, TickBudget::full());
    let actor = scene(
        &mut context,
        session,
        InventoryRecord::empty(),
        ActorLifecycle::Active,
    );
    context.preload_ready_chunk(ready_chunk(
        overworld_key(BlockPos::new(0, 63, 0)),
        &[
            (BlockPos::new(0, 65, 0), AIR),
            (BlockPos::new(0, 64, 0), AIR),
            (BlockPos::new(0, 63, 0), WORKBENCH_BLOCK),
        ],
    ));
    admit(&mut context, &open_down(session, 1)).unwrap();
    drain(&mut context).unwrap();
    let mut runtime = context.read().runtime(actor).unwrap().clone();
    runtime.controls = Some(domain::PlayerControl::new(domain::PlayerControlParts {
        movement: domain::Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look: LookAngles::try_new(0.0, -FRAC_PI_2).unwrap(),
        actions: domain::HeldActions {
            primary: false,
            eating: false,
            sprinting: false,
            sneaking: true,
        },
    }));
    context.stage(RuleEffect::Runtime(runtime)).unwrap();
    stage_lease(&mut context, session);
    let inventory = inventory_of(&context, actor);
    let anchor = anchor_of(&context, actor);
    let lease = context.read().viewer(session);
    admit(&mut context, &open_down(session, 2)).unwrap();
    let report = drain(&mut context).unwrap();
    assert_eq!(report.examined, 3);
    assert_eq!((report.applied, report.carried, report.rejected), (0, 0, 2));
    assert_eq!(inventory_of(&context, actor), inventory);
    assert_eq!(anchor_of(&context, actor), anchor);
    assert_eq!(context.read().viewer(session), lease);
}
