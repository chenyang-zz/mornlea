use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::combat_hit::MAX_HEALTH;
use crate::error::ProtocolError;
use domain::Dimension;

/// Exclusive upper bound of `day_phase_offset`.
pub const DAY_PHASE_TICKS_MAX: u16 = 24000;

pub const MAX_OXYGEN_TICKS: u16 = 300;

pub const MAX_HUNGER: u8 = 20;

pub const MAX_ARMOR_POINTS: u8 = 20;

pub const WEATHER_CLEAR: u8 = 0;
pub const WEATHER_RAIN: u8 = 1;
pub const WEATHER_THUNDER: u8 = 2;

pub const SEASON_SPRING: u8 = 0;
pub const SEASON_SUMMER: u8 = 1;
pub const SEASON_AUTUMN: u8 = 2;
pub const SEASON_WINTER: u8 = 3;

pub const PLAYER_STATE_WIRE_BYTES: usize = 100;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl BlockPos {
    pub const ZERO: Self = Self { x: 0, y: 0, z: 0 };

    fn is_zero(self) -> bool {
        self == Self::ZERO
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayerState {
    pub server_tick: u64,
    pub last_input_sequence: u64,
    pub dimension: Dimension,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
    pub ready: bool,
    pub reset: bool,
    pub mining_active: bool,
    pub mining_target: BlockPos,
    pub mining_progress: f32,
    pub mining_harvestable: bool,
    pub health: u8,
    pub oxygen: u16,
    pub hunger: u8,
    pub saturation_zero: bool,
    pub day_phase_offset: u16,
    pub world_time_ticks: u64,
    pub weather_kind: u8,
    pub season: u8,
    pub season_progress: u8,
    pub temperature: i8,
    pub armor_points: u8,
    pub pose: u8,
    pub locomotion_flags: u8,
    pub no_jump_delay: u8,
    pub sprint_trigger: u8,
    pub mining_destroy_delay: u8,
    pub attack_ticker: u8,
    pub freeze_ticks: u8,
}

impl PlayerState {
    pub const PACKET_ID: u32 = 3;

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        server_tick: u64,
        last_input_sequence: u64,
        dimension: Dimension,
        position: [f32; 3],
        velocity: [f32; 3],
        yaw: f32,
        pitch: f32,
        on_ground: bool,
        ready: bool,
        reset: bool,
        mining_active: bool,
        mining_target: BlockPos,
        mining_progress: f32,
        mining_harvestable: bool,
        health: u8,
        oxygen: u16,
        hunger: u8,
        saturation_zero: bool,
        day_phase_offset: u16,
        world_time_ticks: u64,
        weather_kind: u8,
        season: u8,
        season_progress: u8,
        temperature: i8,
        armor_points: u8,
        pose: u8,
        locomotion_flags: u8,
        no_jump_delay: u8,
        sprint_trigger: u8,
        mining_destroy_delay: u8,
        attack_ticker: u8,
        freeze_ticks: u8,
    ) -> Result<Self, ProtocolError> {
        let state = Self {
            server_tick,
            last_input_sequence,
            dimension,
            position,
            velocity,
            yaw,
            pitch,
            on_ground,
            ready,
            reset,
            mining_active,
            mining_target,
            mining_progress,
            mining_harvestable,
            health,
            oxygen,
            hunger,
            saturation_zero,
            day_phase_offset,
            world_time_ticks,
            weather_kind,
            season,
            season_progress,
            temperature,
            armor_points,
            pose,
            locomotion_flags,
            no_jump_delay,
            sprint_trigger,
            mining_destroy_delay,
            attack_ticker,
            freeze_ticks,
        };
        state.validate()?;
        Ok(state)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        if !self
            .position
            .iter()
            .chain(self.velocity.iter())
            .all(|value| value.is_finite())
            || !self.yaw.is_finite()
            || !self.pitch.is_finite()
            || !self.mining_progress.is_finite()
        {
            return Err(ProtocolError::InvalidFloat);
        }
        if self.health > MAX_HEALTH {
            return Err(ProtocolError::InvalidRange);
        }
        if self.oxygen > MAX_OXYGEN_TICKS || self.hunger > MAX_HUNGER {
            return Err(ProtocolError::InvalidRange);
        }
        if self.day_phase_offset >= DAY_PHASE_TICKS_MAX {
            return Err(ProtocolError::InvalidRange);
        }
        if self.weather_kind > WEATHER_THUNDER || self.season > SEASON_WINTER {
            return Err(ProtocolError::InvalidEnum);
        }
        if self.armor_points > MAX_ARMOR_POINTS {
            return Err(ProtocolError::InvalidRange);
        }
        if self.attack_ticker > domain::combat::MAX_ATTACK_TICKER
            || self.freeze_ticks > domain::survival::MAX_FREEZE_TICKS as u8
        {
            return Err(ProtocolError::InvalidRange);
        }
        domain::LocomotionState::from_wire(
            self.pose,
            self.locomotion_flags,
            self.no_jump_delay,
            self.sprint_trigger,
        )
        .map_err(|_| ProtocolError::InvalidRange)?;
        if self.mining_destroy_delay > domain::mining::MINING_DESTROY_DELAY {
            return Err(ProtocolError::InvalidRange);
        }
        if !self.mining_active {
            if !self.mining_target.is_zero()
                || self.mining_progress.to_bits() != 0
                || self.mining_harvestable
            {
                return Err(ProtocolError::InvalidRange);
            }
        } else if self.mining_progress <= 0.0
            || self.mining_progress >= 1.0
            || self.mining_destroy_delay != 0
        {
            return Err(ProtocolError::InvalidRange);
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.validate()?;
        Ok(PLAYER_STATE_WIRE_BYTES)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u64(self.server_tick);
            writer.u64(self.last_input_sequence);
            writer.i32(i32::from(self.dimension.get()));
            for value in self.position {
                writer.f32(value);
            }
            for value in self.velocity {
                writer.f32(value);
            }
            writer.f32(self.yaw);
            writer.f32(self.pitch);
            writer.boolean(self.on_ground);
            writer.boolean(self.ready);
            writer.boolean(self.reset);
            writer.boolean(self.mining_active);
            writer.i32(self.mining_target.x);
            writer.i32(self.mining_target.y);
            writer.i32(self.mining_target.z);
            writer.f32(self.mining_progress);
            writer.boolean(self.mining_harvestable);
            writer.u8(self.health);
            writer.u16(self.oxygen);
            writer.u8(self.hunger);
            writer.boolean(self.saturation_zero);
            writer.u16(self.day_phase_offset);
            writer.u64(self.world_time_ticks);
            writer.u8(self.weather_kind);
            writer.u8(self.season);
            writer.u8(self.season_progress);
            writer.i8(self.temperature);
            writer.u8(self.armor_points);
            writer.u8(self.pose);
            writer.u8(self.locomotion_flags);
            writer.u8(self.no_jump_delay);
            writer.u8(self.sprint_trigger);
            writer.u8(self.mining_destroy_delay);
            writer.u8(self.attack_ticker);
            writer.u8(self.freeze_ticks);
        })
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        let length = self.encoded_len()?;
        let mut wire = vec![0u8; length];
        let written = self.encode_into(&mut wire)?;
        wire.truncate(written);
        Ok(wire)
    }

    pub fn decode(payload: &[u8]) -> Result<Self, ProtocolError> {
        let mut decoder = ByteDecoder::new(payload);
        let server_tick = decoder.u64()?;
        let last_input_sequence = decoder.u64()?;
        let dimension = Dimension::new(u8::try_from(decoder.i32()?).unwrap_or(u8::MAX))
            .map_err(|_| ProtocolError::InvalidEnum)?;
        let mut position = [0f32; 3];
        for value in &mut position {
            *value = decoder.f32()?;
        }
        let mut velocity = [0f32; 3];
        for value in &mut velocity {
            *value = decoder.f32()?;
        }
        let yaw = decoder.f32()?;
        let pitch = decoder.f32()?;
        let on_ground = decoder.boolean()?;
        let ready = decoder.boolean()?;
        let reset = decoder.boolean()?;
        let mining_active = decoder.boolean()?;
        let mining_target = BlockPos {
            x: decoder.i32()?,
            y: decoder.i32()?,
            z: decoder.i32()?,
        };
        let mining_progress = decoder.f32()?;
        let mining_harvestable = decoder.boolean()?;
        let health = decoder.u8()?;
        let oxygen = decoder.u16()?;
        let hunger = decoder.u8()?;
        let saturation_zero = decoder.boolean()?;
        let day_phase_offset = decoder.u16()?;
        let world_time_ticks = decoder.u64()?;
        let weather_kind = decoder.u8()?;
        let season = decoder.u8()?;
        let season_progress = decoder.u8()?;
        let temperature = decoder.i8()?;
        let armor_points = decoder.u8()?;
        let pose = decoder.u8()?;
        let locomotion_flags = decoder.u8()?;
        let no_jump_delay = decoder.u8()?;
        let sprint_trigger = decoder.u8()?;
        let mining_destroy_delay = decoder.u8()?;
        let attack_ticker = decoder.u8()?;
        let freeze_ticks = decoder.u8()?;
        decoder.done()?;
        Self::new(
            server_tick,
            last_input_sequence,
            dimension,
            position,
            velocity,
            yaw,
            pitch,
            on_ground,
            ready,
            reset,
            mining_active,
            mining_target,
            mining_progress,
            mining_harvestable,
            health,
            oxygen,
            hunger,
            saturation_zero,
            day_phase_offset,
            world_time_ticks,
            weather_kind,
            season,
            season_progress,
            temperature,
            armor_points,
            pose,
            locomotion_flags,
            no_jump_delay,
            sprint_trigger,
            mining_destroy_delay,
            attack_ticker,
            freeze_ticks,
        )
    }
}
