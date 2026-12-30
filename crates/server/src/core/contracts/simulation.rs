use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EatingProgress {
    pub slot: HotbarSlot,
    pub item: u16,
    pub ticks: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BowProgress {
    pub slot: HotbarSlot,
    pub ticks: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathState {
    pub generation: u64,
    pub target: BlockPos,
    pub revisions: Vec<(ChunkKey, u64)>,
    pub waypoints: Vec<BlockPos>,
    pub cursor: usize,
    pub next_repath_tick: u64,
    pub reached: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompletedCompanionMine {
    pub dimension: Dimension,
    pub target: BlockPos,
    pub tick: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostileWanderGoal {
    Stroll(BlockPos),
    FleeSun(BlockPos),
}

impl HostileWanderGoal {
    pub const fn target(self) -> BlockPos {
        match self {
            Self::Stroll(pos) | Self::FleeSun(pos) => pos,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostileAux {
    pub no_action_ticks: u16,
    pub fire_ticks: u16,
    pub attack_time: i32,
    pub bow_draw_ticks: u16,
    pub see_time: i32,
    pub strafe_time: i32,
    pub strafe_clockwise: bool,
    pub strafe_back: bool,
    pub wander: Option<HostileWanderGoal>,
    pub look_ticks: u16,
    pub look_yaw: f32,
    pub fresh: bool,
    pub hurt_by_player: bool,
    pub swell: i16,
    pub swell_dir: i8,
    pub ignited: bool,
    pub charged: bool,
}

impl HostileAux {
    pub const fn restored(no_action_ticks: u16, fire_ticks: u16) -> Self {
        Self {
            no_action_ticks,
            fire_ticks,
            attack_time: -1,
            bow_draw_ticks: 0,
            see_time: 0,
            strafe_time: -1,
            strafe_clockwise: false,
            strafe_back: false,
            wander: None,
            look_ticks: 0,
            look_yaw: 0.0,
            fresh: false,
            hurt_by_player: false,
            swell: 0,
            swell_dir: -1,
            ignited: false,
            charged: false,
        }
    }

    pub const fn fresh() -> Self {
        Self {
            fresh: true,
            ..Self::restored(0, 0)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PassiveAux {
    pub last_hurt_tick: Option<u64>,
    pub panic_target: Option<BlockPos>,
    pub tempt_calm_down: u16,
    pub tempting: bool,
    pub stroll_target: Option<BlockPos>,
    pub look_ticks: u16,
    pub look_yaw: f32,
    pub no_action_ticks: u16,
    pub fresh: bool,
}

impl PassiveAux {
    pub const fn restored() -> Self {
        Self {
            last_hurt_tick: None,
            panic_target: None,
            tempt_calm_down: 0,
            tempting: false,
            stroll_target: None,
            look_ticks: 0,
            look_yaw: 0.0,
            no_action_ticks: 0,
            fresh: false,
        }
    }

    pub const fn fresh() -> Self {
        Self {
            fresh: true,
            ..Self::restored()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ActorAux {
    Player {
        respawn: Option<(Dimension, BlockPos)>,
        /// Transient workbench anchor, meaningful only while `crafting_size` is Workbench.
        workbench: Option<BlockPos>,
    },
    Companion {
        generation: u64,
        attempt: u64,
        task: StoredCompanionTask,
        /// Transient held target; survives progress interruption until explicit release.
        mining_target: Option<BlockPos>,
        /// Transient receipt for a companion mine settled on the recorded tick.
        completed_mine: Option<CompletedCompanionMine>,
    },
    Hostile(HostileAux),
    Passive(PassiveAux),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MenuDragState {
    pub target: MenuTarget,
    pub mode: DragMode,
    pub len: u8,
    pub slots: [u8; 63],
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CombatRuntime {
    pub last_hurt: f32,
    pub attack_ticker: u32,
    pub attack_item: u16,
    pub primary_held: bool,
}

impl CombatRuntime {
    pub const MAX_ATTACK_TICKER: u32 = domain::combat::MAX_ATTACK_TICKER as u32;

    pub const fn charged(item: u16) -> Self {
        Self {
            last_hurt: 0.0,
            attack_ticker: Self::MAX_ATTACK_TICKER,
            attack_item: item,
            primary_held: false,
        }
    }

    pub fn tick_attack(mut self, held_item: u16) -> Self {
        if self.attack_item != held_item {
            self.attack_ticker = 0;
            self.attack_item = held_item;
        } else if self.attack_ticker < Self::MAX_ATTACK_TICKER {
            self.attack_ticker += 1;
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActorRuntime {
    pub key: ActorKey,
    pub controls: Option<PlayerControl>,
    pub locomotion: domain::LocomotionState,
    pub has_view: bool,
    pub reset: bool,
    pub combat: CombatRuntime,
    pub hurt_cooldown: u32,
    pub burn_cooldown: u32,
    pub air_supply: i16,
    pub fall_distance: f32,
    pub exhaustion: f32,
    pub saturation: f32,
    pub food_timer: u16,
    pub peaceful_tick: u8,
    pub freeze_ticks: u16,
    pub eating: Option<EatingProgress>,
    pub bow: Option<BowProgress>,
    pub path: Option<PathState>,
    pub drag: Option<MenuDragState>,
    pub item_cooldowns: domain::ItemCooldowns,
    pub aux: ActorAux,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RuleTunablesParts {
    pub physics: PhysicsTuning,
    pub eating_ticks: u16,
    pub furnace_burn_ticks: u16,
    pub furnace_smelt_ticks: u8,
    pub fluid_delay: u64,
    pub random_attempts: u8,
    pub interaction_reach: f32,
    pub eye_height: f32,
    pub drop_pickup_delay_ticks: u8,
    pub player_drop_pickup_delay_ticks: u8,
    pub drop_lifetime_ticks: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RuleTunables {
    physics: PhysicsTuning,
    eating_ticks: u16,
    furnace_burn_ticks: u16,
    furnace_smelt_ticks: u8,
    fluid_delay: u64,
    random_attempts: u8,
    interaction_reach: f32,
    eye_height: f32,
    drop_pickup_delay_ticks: u8,
    player_drop_pickup_delay_ticks: u8,
    drop_lifetime_ticks: u32,
}

impl RuleTunables {
    pub fn try_new(parts: RuleTunablesParts) -> Result<Self, ServerError> {
        let RuleTunablesParts {
            physics,
            eating_ticks,
            furnace_burn_ticks,
            furnace_smelt_ticks,
            fluid_delay,
            random_attempts,
            interaction_reach,
            eye_height,
            drop_pickup_delay_ticks,
            player_drop_pickup_delay_ticks,
            drop_lifetime_ticks,
        } = parts;
        if !physics_finite(physics) || !interaction_reach.is_finite() || !eye_height.is_finite() {
            return Err(ServerError::InvalidInput { field: "tunables" });
        }
        if drop_lifetime_ticks > MAX_DROP_LIFETIME
            || random_attempts > MAX_RANDOM_ATTEMPTS
            || furnace_smelt_ticks > MAX_FURNACE_SMELT
            || furnace_burn_ticks > MAX_FURNACE_BURN
        {
            return Err(ServerError::InvalidInput { field: "tunables" });
        }
        Ok(Self {
            physics,
            eating_ticks,
            furnace_burn_ticks,
            furnace_smelt_ticks,
            fluid_delay,
            random_attempts,
            interaction_reach,
            eye_height,
            drop_pickup_delay_ticks,
            player_drop_pickup_delay_ticks,
            drop_lifetime_ticks,
        })
    }

    /// Source defaults. Eye height is `1.62`. Drop pickup delays are `10` for
    /// mined drops and `40` for player-dropped items.
    pub fn source_defaults() -> Self {
        Self::try_new(RuleTunablesParts {
            physics: source_physics(),
            eating_ticks: 32,
            furnace_burn_ticks: MAX_FURNACE_BURN,
            furnace_smelt_ticks: MAX_FURNACE_SMELT,
            fluid_delay: 5,
            random_attempts: 3,
            interaction_reach: 6.0,
            eye_height: 1.62,
            drop_pickup_delay_ticks: 10,
            player_drop_pickup_delay_ticks: 40,
            drop_lifetime_ticks: 6000,
        })
        .expect("source defaults are inside the checked ranges")
    }

    pub fn physics(self) -> PhysicsTuning {
        self.physics
    }
    pub fn eating_ticks(self) -> u16 {
        self.eating_ticks
    }
    pub fn furnace_burn_ticks(self) -> u16 {
        self.furnace_burn_ticks
    }
    pub fn furnace_smelt_ticks(self) -> u8 {
        self.furnace_smelt_ticks
    }
    pub fn random_attempts(self) -> u8 {
        self.random_attempts
    }
    pub fn interaction_reach(self) -> f32 {
        self.interaction_reach
    }
    pub fn eye_height(self) -> f32 {
        self.eye_height
    }
    pub fn fluid_delay(self) -> u64 {
        self.fluid_delay
    }
    pub fn drop_pickup_delay_ticks(self) -> u8 {
        self.drop_pickup_delay_ticks
    }
    pub fn player_drop_pickup_delay_ticks(self) -> u8 {
        self.player_drop_pickup_delay_ticks
    }
    pub fn drop_lifetime_ticks(self) -> u32 {
        self.drop_lifetime_ticks
    }
}

fn source_physics() -> PhysicsTuning {
    PhysicsTuning::HORIZON_DEFAULT
}

fn physics_finite(tuning: PhysicsTuning) -> bool {
    tuning.is_finite()
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnvironmentState {
    pub seed: i64,
    pub next_tick: u64,
    pub world_time: u64,
    pub day_phase_offset: u16,
    pub season_offset: u32,
    pub weather: Weather,
    pub weather_remaining: u32,
    pub difficulty: u8,
    pub tunables: RuleTunables,
}
