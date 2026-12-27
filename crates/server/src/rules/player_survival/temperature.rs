use domain::blocks::{BlockId, block_id};
use domain::items::{ARMOR_SLOTS, armor_slot_for_item};
use domain::survival::{FREEZE_DAMAGE_INTERVAL_TICKS, FREEZING_TEMPERATURE_C, MAX_FREEZE_TICKS};
use domain::{BlockPos, Dimension};
use storage::ItemStack;

use super::SurvivalDifficulty;
use crate::core::state::AuthorityReadView;

pub const HEAT_SOURCE_RADIUS: i32 = 4;
pub const HEAT_SOURCE_MIN_DY: i32 = -2;
pub const HEAT_SOURCE_MAX_DY: i32 = 3;
pub const FURNACE_HEAT_BONUS_C: i8 = 16;
pub const TORCH_HEAT_BONUS_C: i8 = 12;
pub const LIGHT_BLOCK_HEAT_BONUS_C: i8 = 10;
pub const ARMOR_INSULATION_PER_PIECE_C: i8 = 3;
pub const FREEZE_DAMAGE: f32 = 1.0;
pub const THAW_TICKS_PER_TICK: u16 = 2;

const WORLD_MIN_Y: i32 = -64;
const WORLD_MAX_Y: i32 = 319;
const MIN_TEMPERATURE_C: i8 = -40;
const MAX_TEMPERATURE_C: i8 = 45;

pub fn block_heat_bonus_c(block: u16) -> i8 {
    match block_id(block) {
        Some(BlockId::Furnace) => FURNACE_HEAT_BONUS_C,
        Some(BlockId::Torch) => TORCH_HEAT_BONUS_C,
        Some(BlockId::LightBlock) => LIGHT_BLOCK_HEAT_BONUS_C,
        _ => 0,
    }
}

fn floor_block_coord(value: f32) -> Option<i32> {
    let floored = f64::from(value).floor();
    if !floored.is_finite() || !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&floored) {
        return None;
    }
    Some(floored as i32)
}

/// Returns the strongest single heat-source bonus within the player's warmth box.
pub fn nearby_heat_bonus_c(
    view: &AuthorityReadView<'_>,
    dimension: Dimension,
    position: [f32; 3],
) -> i8 {
    let (Some(bx), Some(by), Some(bz)) = (
        floor_block_coord(position[0]),
        floor_block_coord(position[1]),
        floor_block_coord(position[2]),
    ) else {
        return 0;
    };
    let min_y = by.saturating_add(HEAT_SOURCE_MIN_DY).max(WORLD_MIN_Y);
    let max_y = by.saturating_add(HEAT_SOURCE_MAX_DY).min(WORLD_MAX_Y);
    if min_y > max_y {
        return 0;
    }
    let min_x = bx.saturating_sub(HEAT_SOURCE_RADIUS);
    let max_x = bx.saturating_add(HEAT_SOURCE_RADIUS);
    let min_z = bz.saturating_sub(HEAT_SOURCE_RADIUS);
    let max_z = bz.saturating_add(HEAT_SOURCE_RADIUS);
    let mut best = 0_i8;
    for y in min_y..=max_y {
        for z in min_z..=max_z {
            for x in min_x..=max_x {
                let Some(block) = view.block(dimension, BlockPos::new(x, y, z)) else {
                    continue;
                };
                let bonus = block_heat_bonus_c(block);
                if bonus > best {
                    best = bonus;
                    if best >= FURNACE_HEAT_BONUS_C {
                        return best;
                    }
                }
            }
        }
    }
    best
}

pub fn intact_armor_pieces(worn: &[ItemStack; ARMOR_SLOTS]) -> u8 {
    let mut count = 0_u8;
    for (slot, stack) in worn.iter().enumerate() {
        let mapped = armor_slot_for_item(stack.item).is_some_and(|(expected, _)| expected == slot);
        let intact = domain::durability_max(stack.item)
            .is_some_and(|max| stack.count >= 1 && (1..=max).contains(&stack.durability));
        if mapped && intact {
            count += 1;
        }
    }
    count
}

pub fn effective_temperature_c(ambient_c: i8, heat_bonus_c: i8, armor_pieces: u8) -> i8 {
    ambient_c
        .saturating_add(heat_bonus_c)
        .saturating_add((armor_pieces.min(4) as i8) * ARMOR_INSULATION_PER_PIECE_C)
        .clamp(MIN_TEMPERATURE_C, MAX_TEMPERATURE_C)
}

pub fn step_freeze_ticks(
    current: u16,
    effective_c: i8,
    difficulty: SurvivalDifficulty,
    tick: u64,
) -> (u16, f32) {
    if difficulty == SurvivalDifficulty::Peaceful {
        return (current.saturating_sub(THAW_TICKS_PER_TICK), 0.0);
    }
    if effective_c <= FREEZING_TEMPERATURE_C {
        let next = current.saturating_add(1).min(MAX_FREEZE_TICKS);
        let damage =
            if next >= MAX_FREEZE_TICKS && tick.is_multiple_of(FREEZE_DAMAGE_INTERVAL_TICKS) {
                FREEZE_DAMAGE
            } else {
                0.0
            };
        (next, damage)
    } else {
        (current.saturating_sub(THAW_TICKS_PER_TICK), 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::contracts::{
        ActorBody, ActorKey, ActorLifecycle, ActorRecord, BlockObservation, ChunkKey,
        EnvironmentState, InventoryRecord, RuleCall, RuleEffect, RulePhase, RuleTunables,
        ServerLimits, SessionKey, TickBudget, TransportKind,
    };
    use crate::core::state::{AuthorityState, TickContext};
    use crate::rules::environment::ambient_temperature;
    use crate::rules::player_survival;
    use domain::blocks::{
        FURNACE, LIGHT_BLOCK, STONE, TORCH_STANDING, TORCH_WALL_NEG_Z, TORCH_WALL_POS_X,
    };
    use domain::items::{
        ITEM_IRON_BOOTS, ITEM_IRON_CHESTPLATE, ITEM_IRON_HELMET, ITEM_IRON_LEGGINGS,
    };
    use domain::survival::{INITIAL_SATURATION, MAX_AIR_SUPPLY, MAX_HEALTH, MAX_HUNGER};
    use domain::{
        ChunkPos, Event, FiniteVec3, LookAngles, MotionState, MotionStateParts, SurvivalState,
        SurvivalStateParts, Weather,
    };
    use protocol::{LoginStart, admit_login};
    use storage::{Inventory, PlayerId, PlayerLocation, PlayerSave};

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
        let inbound = LoginStart::decode_inbound(&start.encode().expect("encoded")).expect("in");
        admit_login(inbound).expect("admitted")
    }

    fn obs(pos: BlockPos, block: u16) -> BlockObservation {
        let key = ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(pos.x() >> 4, pos.z() >> 4),
        };
        BlockObservation::try_new(key, 1, 1, pos, block).expect("obs")
    }

    fn env_at(world_time: u64, difficulty: u8) -> EnvironmentState {
        EnvironmentState {
            seed: 7,
            next_tick: 1,
            world_time,
            day_phase_offset: 0,
            season_offset: 0,
            weather: Weather::Clear,
            weather_remaining: 1000,
            difficulty,
            tunables: RuleTunables::source_defaults(),
        }
    }

    fn player_actor(session: SessionKey, position: [f32; 3], health: f32) -> ActorRecord {
        let mut id = [0u8; 16];
        id[0] = session.get() as u8;
        id[6] = 0x40;
        id[8] = 0x80;
        ActorRecord::try_new(
            ActorKey::Player(session),
            ActorLifecycle::Active,
            Dimension::OVERWORLD,
            MotionState::new(MotionStateParts {
                position: FiniteVec3::try_new(position).expect("pos"),
                velocity: FiniteVec3::try_new([0.0; 3]).expect("vel"),
                on_ground: true,
            }),
            LookAngles::try_new(0.0, 0.0).expect("look"),
            SurvivalState::try_new(SurvivalStateParts {
                health: domain::survival::health_to_wire(health),
                hunger: MAX_HUNGER,
                oxygen: MAX_AIR_SUPPLY as u16,
                saturation_zero: false,
                armor_points: 0,
                attack_ticker: 32,
                freeze_ticks: 0,
            })
            .expect("survival"),
            ActorBody::Player(PlayerSave {
                player_id: PlayerId::from_bytes(id),
                revision: 1,
                display_name: "Ada".to_owned(),
                current: PlayerLocation {
                    dimension: 0,
                    position,
                },
                yaw: 0.0,
                pitch: 0.0,
                safe: None,
                inventory: Inventory::default(),
                health,
                hunger: MAX_HUNGER,
                saturation: INITIAL_SATURATION,
                exhaustion: 0.0,
                respawn_present: false,
                respawn_position: [0.0; 3],
                respawn_dimension: 0,
                armor: [ItemStack::default(); ARMOR_SLOTS],
            }),
        )
        .expect("player")
    }

    fn full_iron_armor() -> [ItemStack; ARMOR_SLOTS] {
        [
            ItemStack {
                item: ITEM_IRON_HELMET,
                count: 1,
                durability: 165,
            },
            ItemStack {
                item: ITEM_IRON_CHESTPLATE,
                count: 1,
                durability: 240,
            },
            ItemStack {
                item: ITEM_IRON_LEGGINGS,
                count: 1,
                durability: 225,
            },
            ItemStack {
                item: ITEM_IRON_BOOTS,
                count: 1,
                durability: 195,
            },
        ]
    }

    fn survival_call(actor: ActorKey) -> RuleCall<'static> {
        RuleCall {
            phase: RulePhase::PlayerRegenStarvation,
            actor: Some(actor),
            command: None,
            internal: None,
        }
    }

    fn player_health(ctx: &TickContext<'_>, actor: ActorKey) -> f32 {
        match &ctx.read().actor(actor).expect("actor").body {
            ActorBody::Player(save) => save.health,
            _ => unreachable!(),
        }
    }

    #[test]
    fn freeze_threshold_ramp_periodic_damage_and_peaceful_immunity() {
        assert_eq!(
            step_freeze_ticks(0, -10, SurvivalDifficulty::Normal, 1),
            (1, 0.0)
        );
        assert_eq!(
            step_freeze_ticks(10, -9, SurvivalDifficulty::Normal, 1),
            (8, 0.0)
        );
        assert_eq!(
            step_freeze_ticks(1, -9, SurvivalDifficulty::Normal, 1),
            (0, 0.0)
        );

        let mut frozen = 0;
        let mut damage_ticks = Vec::new();
        for tick in 1..=220 {
            let (next, damage) = step_freeze_ticks(
                frozen,
                FREEZING_TEMPERATURE_C,
                SurvivalDifficulty::Normal,
                tick,
            );
            frozen = next;
            if damage > 0.0 {
                assert_eq!(damage, FREEZE_DAMAGE);
                damage_ticks.push(tick);
            }
        }
        assert_eq!(frozen, MAX_FREEZE_TICKS);
        assert_eq!(damage_ticks, vec![160, 200]);

        assert_eq!(
            step_freeze_ticks(
                MAX_FREEZE_TICKS,
                MIN_TEMPERATURE_C,
                SurvivalDifficulty::Peaceful,
                40
            ),
            (MAX_FREEZE_TICKS - THAW_TICKS_PER_TICK, 0.0)
        );
    }

    #[test]
    fn heat_sources_take_non_stacking_max_within_radius_and_ignore_out_of_range() {
        assert_eq!(block_heat_bonus_c(FURNACE), FURNACE_HEAT_BONUS_C);
        assert_eq!(block_heat_bonus_c(TORCH_STANDING), TORCH_HEAT_BONUS_C);
        assert_eq!(block_heat_bonus_c(TORCH_WALL_POS_X), TORCH_HEAT_BONUS_C);
        assert_eq!(block_heat_bonus_c(TORCH_WALL_NEG_Z), TORCH_HEAT_BONUS_C);
        assert_eq!(block_heat_bonus_c(LIGHT_BLOCK), LIGHT_BLOCK_HEAT_BONUS_C);
        assert_eq!(block_heat_bonus_c(STONE), 0);

        let mut state = authority();
        let mut ctx = TickContext::harness(&mut state, TickBudget::full());
        let pos = [0.5, 64.0, 0.5];

        ctx.preload_block(obs(BlockPos::new(5, 64, 0), FURNACE));
        ctx.preload_block(obs(BlockPos::new(0, 68, 0), TORCH_STANDING));
        assert_eq!(
            nearby_heat_bonus_c(&ctx.read(), Dimension::OVERWORLD, pos),
            0
        );
        assert_eq!(
            nearby_heat_bonus_c(&ctx.read(), Dimension::OVERWORLD, [f32::NAN, 64.0, 0.5]),
            0
        );

        ctx.preload_block(obs(BlockPos::new(-4, 62, 4), LIGHT_BLOCK));
        assert_eq!(
            nearby_heat_bonus_c(&ctx.read(), Dimension::OVERWORLD, pos),
            LIGHT_BLOCK_HEAT_BONUS_C
        );
        ctx.preload_block(obs(BlockPos::new(4, 67, -4), TORCH_WALL_POS_X));
        assert_eq!(
            nearby_heat_bonus_c(&ctx.read(), Dimension::OVERWORLD, pos),
            TORCH_HEAT_BONUS_C
        );
        ctx.preload_block(obs(BlockPos::new(1, 64, 1), FURNACE));
        assert_eq!(
            nearby_heat_bonus_c(&ctx.read(), Dimension::OVERWORLD, pos),
            FURNACE_HEAT_BONUS_C
        );
    }

    #[test]
    fn armor_insulation_counts_only_intact_correctly_slotted_pieces() {
        let mut worn = full_iron_armor();
        assert_eq!(intact_armor_pieces(&worn), 4);
        assert_eq!(effective_temperature_c(-18, 0, 4), -6);
        assert_eq!(effective_temperature_c(-40, 0, 0), MIN_TEMPERATURE_C);
        assert_eq!(
            effective_temperature_c(45, FURNACE_HEAT_BONUS_C, 4),
            MAX_TEMPERATURE_C
        );

        worn[0].durability = 0;
        worn[1].durability = 241;
        worn[2].item = ITEM_IRON_HELMET;
        worn[3].count = 0;
        assert_eq!(intact_armor_pieces(&worn), 0);
    }

    #[test]
    fn rain_cools_overworld_but_not_depths() {
        let clear = env_at(0, 0);
        let mut rain = clear.clone();
        rain.weather = Weather::Rain;
        let clear_temp = ambient_temperature(&clear, Dimension::OVERWORLD, 64.0);
        let rain_overworld = ambient_temperature(&rain, Dimension::OVERWORLD, 64.0);
        let clear_depths = ambient_temperature(&clear, Dimension::DEPTHS, 64.0);
        let rain_depths = ambient_temperature(&rain, Dimension::DEPTHS, 64.0);
        assert_eq!(
            (rain_overworld, clear_depths, rain_depths),
            (clear_temp - 4, clear_temp, clear_temp)
        );
    }

    #[test]
    fn survival_tick_freezes_damages_protects_with_heat_or_armor_and_resets_on_death() {
        let winter = env_at(216_000, 0);
        let alpine = env_at(0, 0);
        let winter_c = ambient_temperature(&winter, Dimension::OVERWORLD, 64.0);
        let alpine_c = ambient_temperature(&alpine, Dimension::OVERWORLD, 84.0);
        assert_eq!((winter_c, alpine_c), (-13, -19));

        let mut state = authority();
        for _ in 0..40 {
            state.advance_tick_full().unwrap();
        }
        let session = state
            .admit(admitted(1, "Ada"), TransportKind::Memory)
            .unwrap();
        let actor = ActorKey::Player(session);
        let pos = [0.5, 64.0, 0.5];

        let mut ctx = TickContext::harness_full(&mut state);
        ctx.stage(RuleEffect::Environment(alpine)).unwrap();
        ctx.stage(RuleEffect::Actor(player_actor(
            session,
            [0.5, 84.0, 0.5],
            MAX_HEALTH,
        )))
        .unwrap();
        for expected in 1..=3 {
            player_survival::run(&mut ctx, survival_call(actor)).unwrap();
            assert_eq!(ctx.read().runtime(actor).unwrap().freeze_ticks, expected);
            assert_eq!(player_health(&ctx, actor), MAX_HEALTH);
        }
        drop(ctx);

        let mut ctx = TickContext::harness_full(&mut state);
        ctx.stage(RuleEffect::Environment(winter.clone())).unwrap();
        ctx.stage(RuleEffect::Actor(player_actor(session, pos, MAX_HEALTH)))
            .unwrap();
        let mut rt = player_survival::initial_runtime(ctx.read().actor(actor).unwrap()).unwrap();
        rt.freeze_ticks = MAX_FREEZE_TICKS - 1;
        ctx.stage(RuleEffect::Runtime(rt)).unwrap();
        player_survival::run(&mut ctx, survival_call(actor)).unwrap();
        assert_eq!(
            ctx.read().runtime(actor).unwrap().freeze_ticks,
            MAX_FREEZE_TICKS
        );
        assert_eq!(player_health(&ctx, actor), MAX_HEALTH - FREEZE_DAMAGE);
        assert!(
            ctx.events()
                .iter()
                .any(|e| matches!(e.event(), Event::CombatHit(_)))
        );

        ctx.preload_block(obs(BlockPos::new(2, 64, 0), TORCH_STANDING));
        player_survival::run(&mut ctx, survival_call(actor)).unwrap();
        assert_eq!(
            ctx.read().runtime(actor).unwrap().freeze_ticks,
            MAX_FREEZE_TICKS - THAW_TICKS_PER_TICK
        );
        assert_eq!(player_health(&ctx, actor), MAX_HEALTH - FREEZE_DAMAGE);
        drop(ctx);

        let mut ctx = TickContext::harness_full(&mut state);
        ctx.stage(RuleEffect::Environment(winter.clone())).unwrap();
        ctx.stage(RuleEffect::Actor(player_actor(session, pos, MAX_HEALTH)))
            .unwrap();
        let mut inv = InventoryRecord::empty();
        inv.armor = full_iron_armor();
        ctx.preload_inventory(actor, inv);
        let mut rt = player_survival::initial_runtime(ctx.read().actor(actor).unwrap()).unwrap();
        rt.freeze_ticks = 50;
        ctx.stage(RuleEffect::Runtime(rt)).unwrap();
        player_survival::run(&mut ctx, survival_call(actor)).unwrap();
        assert_eq!(
            ctx.read().runtime(actor).unwrap().freeze_ticks,
            50 - THAW_TICKS_PER_TICK
        );
        assert_eq!(player_health(&ctx, actor), MAX_HEALTH);
        drop(ctx);

        let mut ctx = TickContext::harness_full(&mut state);
        ctx.stage(RuleEffect::Environment(winter)).unwrap();
        ctx.stage(RuleEffect::Actor(player_actor(session, pos, 1.0)))
            .unwrap();
        let mut rt = player_survival::initial_runtime(ctx.read().actor(actor).unwrap()).unwrap();
        rt.freeze_ticks = MAX_FREEZE_TICKS;
        ctx.stage(RuleEffect::Runtime(rt)).unwrap();
        player_survival::run(&mut ctx, survival_call(actor)).unwrap();
        assert_eq!(player_health(&ctx, actor), 0.0);
        player_survival::run(&mut ctx, survival_call(actor)).unwrap();
        assert_eq!(ctx.read().runtime(actor).unwrap().freeze_ticks, 0);
        assert_eq!(
            ctx.read().actor(actor).unwrap().lifecycle,
            ActorLifecycle::Respawning
        );
    }
}
