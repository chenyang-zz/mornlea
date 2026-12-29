use crate::combat::MAX_ATTACK_TICKER;
use crate::dimension::Dimension;
use crate::event::locomotion::{LocomotionState, PlayerPose};
use crate::identity::DomainError;
use crate::locations::BlockPos;
use crate::mining::MINING_DESTROY_DELAY;
use crate::survival::MAX_FREEZE_TICKS;
use crate::values::{FiniteVec3, LookAngles};

pub(crate) const MAX_HEALTH: u8 = 20;

const MAX_OXYGEN: u16 = 300;

const MAX_HUNGER: u8 = 20;

const MAX_ARMOR_POINTS: u8 = 20;

const MAX_FREEZE_TICKS_U8: u8 = MAX_FREEZE_TICKS as u8;

const DAY_LENGTH: u16 = 24000;
const DAY_LENGTH_TICKS: u32 = DAY_LENGTH as u32;
const HALF_DAY_TICKS: u32 = DAY_LENGTH_TICKS / 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Weather {
    Clear,
    Rain,
    Thunder,
}

impl Weather {
    /// Decodes a raw wire weather ID.
    pub fn try_new(id: u8) -> Result<Self, DomainError> {
        match id {
            0 => Ok(Self::Clear),
            1 => Ok(Self::Rain),
            2 => Ok(Self::Thunder),
            _ => Err(DomainError::InvalidWeather),
        }
    }

    /// Returns the stable wire ID for this weather kind.
    pub fn wire_id(self) -> u8 {
        match self {
            Self::Clear => 0,
            Self::Rain => 1,
            Self::Thunder => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

impl Season {
    /// Decodes a raw wire season ID.
    pub fn try_new(id: u8) -> Result<Self, DomainError> {
        match id {
            0 => Ok(Self::Spring),
            1 => Ok(Self::Summer),
            2 => Ok(Self::Autumn),
            3 => Ok(Self::Winter),
            _ => Err(DomainError::InvalidSeason),
        }
    }

    /// Returns the stable wire ID for this season.
    pub fn wire_id(self) -> u8 {
        match self {
            Self::Spring => 0,
            Self::Summer => 1,
            Self::Autumn => 2,
            Self::Winter => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionState {
    position: FiniteVec3,
    velocity: FiniteVec3,
    on_ground: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionStateParts {
    pub position: FiniteVec3,
    pub velocity: FiniteVec3,
    pub on_ground: bool,
}

impl MotionState {
    pub fn new(parts: MotionStateParts) -> Self {
        Self {
            position: parts.position,
            velocity: parts.velocity,
            on_ground: parts.on_ground,
        }
    }

    pub fn position(self) -> FiniteVec3 {
        self.position
    }

    pub fn velocity(self) -> FiniteVec3 {
        self.velocity
    }

    pub fn on_ground(self) -> bool {
        self.on_ground
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActiveMining {
    target: BlockPos,
    progress: f32,
    harvestable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActiveMiningParts {
    pub target: BlockPos,
    pub progress: f32,
    pub harvestable: bool,
}

impl ActiveMining {
    pub fn try_new(parts: ActiveMiningParts) -> Result<Self, DomainError> {
        if !parts.progress.is_finite() {
            return Err(DomainError::NonFiniteValue);
        }
        if parts.progress <= 0.0 || parts.progress >= 1.0 {
            return Err(DomainError::InvalidMiningState);
        }
        Ok(Self {
            target: parts.target,
            progress: parts.progress,
            harvestable: parts.harvestable,
        })
    }

    pub fn target(self) -> BlockPos {
        self.target
    }

    pub fn progress(self) -> f32 {
        self.progress
    }

    pub fn harvestable(self) -> bool {
        self.harvestable
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MiningState {
    Idle,
    Cooldown(u8),
    Active(ActiveMining),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MiningStateParts {
    pub active: bool,
    pub target: BlockPos,
    pub progress: f32,
    pub harvestable: bool,
    pub destroy_delay: u8,
}

impl MiningState {
    pub fn try_new(parts: MiningStateParts) -> Result<Self, DomainError> {
        if !parts.progress.is_finite() {
            return Err(DomainError::NonFiniteValue);
        }
        if !parts.active {
            if parts.target != BlockPos::ORIGIN
                || parts.progress.to_bits() != 0
                || parts.harvestable
                || parts.destroy_delay > MINING_DESTROY_DELAY
            {
                return Err(DomainError::InvalidMiningState);
            }
            return Ok(if parts.destroy_delay == 0 {
                Self::Idle
            } else {
                Self::Cooldown(parts.destroy_delay)
            });
        }
        if parts.destroy_delay != 0 {
            return Err(DomainError::InvalidMiningState);
        }
        Ok(Self::Active(ActiveMining::try_new(ActiveMiningParts {
            target: parts.target,
            progress: parts.progress,
            harvestable: parts.harvestable,
        })?))
    }

    pub fn cooldown(ticks: u8) -> Result<Self, DomainError> {
        if ticks == 0 || ticks > MINING_DESTROY_DELAY {
            return Err(DomainError::InvalidMiningState);
        }
        Ok(Self::Cooldown(ticks))
    }

    pub fn destroy_delay(self) -> u8 {
        match self {
            Self::Cooldown(ticks) => ticks,
            Self::Idle | Self::Active(_) => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurvivalState {
    health: u8,
    oxygen: u16,
    hunger: u8,
    saturation_zero: bool,
    armor_points: u8,
    attack_ticker: u8,
    freeze_ticks: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurvivalStateParts {
    pub health: u8,
    pub oxygen: u16,
    pub hunger: u8,
    pub saturation_zero: bool,
    pub armor_points: u8,
    pub attack_ticker: u8,
    pub freeze_ticks: u8,
}

impl SurvivalState {
    /// Rejects survival scalars above their authoritative maxima.
    pub fn try_new(parts: SurvivalStateParts) -> Result<Self, DomainError> {
        if parts.health > MAX_HEALTH
            || parts.oxygen > MAX_OXYGEN
            || parts.hunger > MAX_HUNGER
            || parts.armor_points > MAX_ARMOR_POINTS
            || parts.attack_ticker > MAX_ATTACK_TICKER
            || parts.freeze_ticks > MAX_FREEZE_TICKS_U8
        {
            return Err(DomainError::InvalidSurvivalValue);
        }
        Ok(Self {
            health: parts.health,
            oxygen: parts.oxygen,
            hunger: parts.hunger,
            saturation_zero: parts.saturation_zero,
            armor_points: parts.armor_points,
            attack_ticker: parts.attack_ticker,
            freeze_ticks: parts.freeze_ticks,
        })
    }

    pub fn health(self) -> u8 {
        self.health
    }

    pub fn oxygen(self) -> u16 {
        self.oxygen
    }

    pub fn hunger(self) -> u8 {
        self.hunger
    }

    pub fn saturation_zero(self) -> bool {
        self.saturation_zero
    }

    pub fn armor_points(self) -> u8 {
        self.armor_points
    }

    pub fn attack_ticker(self) -> u8 {
        self.attack_ticker
    }

    pub fn freeze_ticks(self) -> u8 {
        self.freeze_ticks
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldState {
    day_phase_offset: u16,
    world_time_ticks: u64,
    weather: Weather,
    season: Season,
    season_progress: u8,
    temperature: i8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldStateParts {
    pub day_phase_offset: u16,
    pub world_time_ticks: u64,
    pub weather: Weather,
    pub season: Season,
    pub season_progress: u8,
    pub temperature: i8,
}

impl WorldState {
    /// Rejects a day phase offset at or above one full day (`24_000` ticks).
    pub fn try_new(parts: WorldStateParts) -> Result<Self, DomainError> {
        if parts.day_phase_offset >= DAY_LENGTH {
            return Err(DomainError::InvalidDayPhaseOffset);
        }
        Ok(Self {
            day_phase_offset: parts.day_phase_offset,
            world_time_ticks: parts.world_time_ticks,
            weather: parts.weather,
            season: parts.season,
            season_progress: parts.season_progress,
            temperature: parts.temperature,
        })
    }

    pub fn day_phase_offset(self) -> u16 {
        self.day_phase_offset
    }

    pub fn world_time_ticks(self) -> u64 {
        self.world_time_ticks
    }

    pub fn weather(self) -> Weather {
        self.weather
    }

    pub fn season(self) -> Season {
        self.season
    }

    pub fn season_progress(self) -> u8 {
        self.season_progress
    }

    pub fn temperature(self) -> i8 {
        self.temperature
    }

    pub fn effective_day_phase(self) -> u16 {
        let day_arc = day_arc_ticks(year_phase_from_season(self.season, self.season_progress));
        effective_day_phase(self.world_time_ticks, self.day_phase_offset, day_arc)
    }
}

pub fn day_arc_ticks(year_phase: f64) -> u16 {
    let fraction = 0.5 + 0.15 * (2.0 * std::f64::consts::PI * year_phase).sin();
    let ticks = (fraction * f64::from(DAY_LENGTH_TICKS)).round() as i64;
    let ticks = if ticks % 2 == 1 { ticks - 1 } else { ticks };
    ticks as u16
}

pub fn effective_day_phase(world_time: u64, offset: u16, day_arc: u16) -> u16 {
    let arc_valid = day_arc != 0 && day_arc <= DAY_LENGTH && day_arc.is_multiple_of(2);
    if !arc_valid {
        return 0;
    }
    let p = ((world_time % u64::from(DAY_LENGTH_TICKS) + u64::from(offset))
        % u64::from(DAY_LENGTH_TICKS)) as u32;
    let arc = u32::from(day_arc);
    if p < arc {
        return (p * HALF_DAY_TICKS / arc) as u16;
    }
    (HALF_DAY_TICKS + (p - arc) * HALF_DAY_TICKS / (DAY_LENGTH_TICKS - arc)) as u16
}

pub fn year_phase_from_season(season: Season, season_progress: u8) -> f64 {
    let season_index = match season {
        Season::Spring => 0,
        Season::Summer => 1,
        Season::Autumn => 2,
        Season::Winter => 3,
    };
    (f64::from(season_index) + f64::from(season_progress) / 256.0) / 4.0
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerStateParts {
    pub server_tick: u64,
    pub last_input_sequence: u64,
    pub dimension: Dimension,
    pub motion: MotionState,
    pub look: LookAngles,
    pub ready: bool,
    pub reset: bool,
    pub mining: MiningState,
    pub survival: SurvivalState,
    pub world: WorldState,
    pub locomotion: LocomotionState,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerState {
    server_tick: u64,
    last_input_sequence: u64,
    dimension: Dimension,
    motion: MotionState,
    look: LookAngles,
    ready: bool,
    reset: bool,
    mining: MiningState,
    survival: SurvivalState,
    world: WorldState,
    locomotion: LocomotionState,
}

impl PlayerState {
    pub fn new(parts: PlayerStateParts) -> Self {
        Self {
            server_tick: parts.server_tick,
            last_input_sequence: parts.last_input_sequence,
            dimension: parts.dimension,
            motion: parts.motion,
            look: parts.look,
            ready: parts.ready,
            reset: parts.reset,
            mining: parts.mining,
            survival: parts.survival,
            world: parts.world,
            locomotion: parts.locomotion,
        }
    }

    pub fn server_tick(self) -> u64 {
        self.server_tick
    }

    pub fn last_input_sequence(self) -> u64 {
        self.last_input_sequence
    }

    pub fn dimension(self) -> Dimension {
        self.dimension
    }

    pub fn motion(self) -> MotionState {
        self.motion
    }

    pub fn look(self) -> LookAngles {
        self.look
    }

    pub fn ready(self) -> bool {
        self.ready
    }

    pub fn reset(self) -> bool {
        self.reset
    }

    pub fn mining(self) -> MiningState {
        self.mining
    }

    pub fn survival(self) -> SurvivalState {
        self.survival
    }

    pub fn world(self) -> WorldState {
        self.world
    }

    pub fn locomotion(self) -> LocomotionState {
        self.locomotion
    }

    pub fn pose(self) -> PlayerPose {
        self.locomotion.pose
    }
}
