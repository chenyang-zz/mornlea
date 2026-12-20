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

#[derive(Clone, Debug, PartialEq)]
pub enum ActorAux {
    Player {
        respawn: Option<(Dimension, BlockPos)>,
        /// Transient workbench anchor: the hit block of the latest settled
        /// bench open, meaningful only while `crafting_size` is Workbench.
        /// The anchor is a runtime overlay staged beside the neutral fields,
        /// never serialized, and stale values stay inert because every read
        /// gates on the bench size first.
        workbench: Option<BlockPos>,
    },
    Companion {
        generation: u64,
        attempt: u64,
        task: StoredCompanionTask,
        /// Held target survives progress interruption until an explicit release.
        /// This is transient authority state and never enters companion saves.
        mining_target: Option<BlockPos>,
    },
    Hostile {
        distant_ticks: u16,
        shoot_cooldown: u32,
        fresh: bool,
    },
    Passive {
        home: BlockPos,
        flee_ticks: u16,
        flee_from: Option<FiniteVec3>,
        graze_ticks: u16,
        graze_at: Option<BlockPos>,
        fresh: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActorRuntime {
    pub key: ActorKey,
    pub controls: Option<PlayerControl>,
    pub has_view: bool,
    pub reset: bool,
    pub attack_cooldown: u32,
    pub hurt_cooldown: u32,
    pub burn_cooldown: u32,
    pub oxygen: u16,
    pub peak_y: f32,
    pub exhaustion_milli: u32,
    pub saturation_milli: u32,
    pub since_damage_ticks: u32,
    pub drown_ticks: u32,
    pub starvation_ticks: u32,
    pub eating: Option<EatingProgress>,
    pub bow: Option<BowProgress>,
    pub path: Option<PathState>,
    pub aux: ActorAux,
}

/// Checked simulation snapshot. Eye height is stored beside physics because
/// the numerical tuning value has no eye-height field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RuleTunables {
    physics: PhysicsTuning,
    regen_delay: u32,
    regen_interval: u32,
    drown_interval: u32,
    starvation_interval: u32,
    regen_hunger_threshold: u8,
    exhaustion_threshold: u16,
    eating_ticks: u16,
    furnace_burn_ticks: u16,
    furnace_smelt_ticks: u8,
    fluid_delay: u64,
    random_attempts: u8,
    crop_growth_percent: u8,
    interaction_reach: f32,
    eye_height: f32,
    drop_pickup_delay_ticks: u8,
    player_drop_pickup_delay_ticks: u8,
    drop_lifetime_ticks: u32,
    drop_pickup_range: f32,
}

impl RuleTunables {
    // The tunable fields mirror the authoritative Go snapshot one-to-one; a
    // grouped struct would fork the single checked parameter source.
    #[allow(clippy::too_many_arguments)]
    pub fn try_new(
        physics: PhysicsTuning,
        regen_delay: u32,
        regen_interval: u32,
        drown_interval: u32,
        starvation_interval: u32,
        regen_hunger_threshold: u8,
        exhaustion_threshold: u16,
        eating_ticks: u16,
        furnace_burn_ticks: u16,
        furnace_smelt_ticks: u8,
        fluid_delay: u64,
        random_attempts: u8,
        crop_growth_percent: u8,
        interaction_reach: f32,
        eye_height: f32,
        drop_pickup_delay_ticks: u8,
        player_drop_pickup_delay_ticks: u8,
        drop_lifetime_ticks: u32,
        drop_pickup_range: f32,
    ) -> Result<Self, ServerError> {
        if !physics_finite(physics)
            || !interaction_reach.is_finite()
            || !eye_height.is_finite()
            || !drop_pickup_range.is_finite()
        {
            return Err(ServerError::InvalidInput { field: "tunables" });
        }
        if drop_lifetime_ticks > MAX_DROP_LIFETIME
            || random_attempts > MAX_RANDOM_ATTEMPTS
            || crop_growth_percent > MAX_CROP_GROWTH_PERCENT
            || furnace_smelt_ticks > MAX_FURNACE_SMELT
            || furnace_burn_ticks > MAX_FURNACE_BURN
        {
            return Err(ServerError::InvalidInput { field: "tunables" });
        }
        Ok(Self {
            physics,
            regen_delay,
            regen_interval,
            drown_interval,
            starvation_interval,
            regen_hunger_threshold,
            exhaustion_threshold,
            eating_ticks,
            furnace_burn_ticks,
            furnace_smelt_ticks,
            fluid_delay,
            random_attempts,
            crop_growth_percent,
            interaction_reach,
            eye_height,
            drop_pickup_delay_ticks,
            player_drop_pickup_delay_ticks,
            drop_lifetime_ticks,
            drop_pickup_range,
        })
    }

    /// Source defaults. Eye height is the physics snapshot `1.62`. The paired
    /// drop delays are mining `10` and player drop `40`.
    pub fn source_defaults() -> Self {
        Self::try_new(
            source_physics(),
            100,
            40,
            20,
            80,
            18,
            4000,
            32,
            MAX_FURNACE_BURN,
            MAX_FURNACE_SMELT,
            5,
            3,
            50,
            6.0,
            1.62,
            10,
            40,
            6000,
            1.25,
        )
        .expect("source defaults are inside the checked ranges")
    }

    pub fn physics(self) -> PhysicsTuning {
        self.physics
    }
    /// Rule providers consume the stored tick snapshot, never source defaults.
    pub fn regen_delay_ticks(self) -> u32 {
        self.regen_delay
    }
    pub fn regen_interval_ticks(self) -> u32 {
        self.regen_interval
    }
    pub fn drown_interval_ticks(self) -> u32 {
        self.drown_interval
    }
    pub fn starvation_interval_ticks(self) -> u32 {
        self.starvation_interval
    }
    pub fn regen_hunger_threshold(self) -> u8 {
        self.regen_hunger_threshold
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
    pub fn crop_growth_percent(self) -> u8 {
        self.crop_growth_percent
    }
    pub fn interaction_reach(self) -> f32 {
        self.interaction_reach
    }
    pub fn eye_height(self) -> f32 {
        self.eye_height
    }
    pub fn exhaustion_threshold_milli(self) -> u16 {
        self.exhaustion_threshold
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
    pub fn drop_pickup_range(self) -> f32 {
        self.drop_pickup_range
    }
}

fn source_physics() -> PhysicsTuning {
    PhysicsTuning {
        fixed_delta_seconds: 0.05,
        step_height: 0.6,
        walk_speed: 4.3,
        ground_acceleration: 40.0,
        ground_deceleration: 50.0,
        air_acceleration: 8.0,
        jump_speed: 8.4,
        gravity: 32.0,
        terminal_fall_speed: 78.4,
        fluid_gravity: 6.4,
        fluid_sink_speed: 3.0,
        fluid_ascend_speed: 4.0,
        fluid_horizontal_drag: 0.8,
        sprint_speed_multiplier: 1.3,
        sneak_speed_multiplier: 0.3,
    }
}

fn physics_finite(tuning: PhysicsTuning) -> bool {
    [
        tuning.fixed_delta_seconds,
        tuning.step_height,
        tuning.walk_speed,
        tuning.ground_acceleration,
        tuning.ground_deceleration,
        tuning.air_acceleration,
        tuning.jump_speed,
        tuning.gravity,
        tuning.terminal_fall_speed,
        tuning.fluid_gravity,
        tuning.fluid_sink_speed,
        tuning.fluid_ascend_speed,
        tuning.fluid_horizontal_drag,
        tuning.sprint_speed_multiplier,
        tuning.sneak_speed_multiplier,
    ]
    .into_iter()
    .all(|value| value.is_finite())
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
