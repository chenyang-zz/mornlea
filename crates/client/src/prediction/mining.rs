use super::{
    BorrowedEnvironment, ClientError, ConfirmedRevision, DEFAULT_EYE_HEIGHT, LookAngles, PlayerPose,
};
use domain::mining::{
    MiningKey, MiningMode, MiningStepInput, MiningStepOutcome, MiningSwing, block_mining_spec,
    can_mine_block, crack_stage, step_mining,
};
use domain::{ActiveMining, ActiveMiningParts, BlockPos, HotbarSlot, MiningState};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MiningFeedback {
    #[default]
    Idle,
    Crack {
        target: BlockPos,
        stage: u8,
    },
    Broken {
        target: BlockPos,
    },
}

impl From<MiningState> for MiningFeedback {
    fn from(mining: MiningState) -> Self {
        match mining {
            MiningState::Idle | MiningState::Cooldown(_) => Self::Idle,
            MiningState::Active(a) => Self::Crack {
                target: a.target(),
                stage: crack_stage(a.progress()),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum PredictedMining {
    #[default]
    Idle,
    Cooldown(u8),
    Active(MiningSwing),
    Broken {
        target: BlockPos,
        block: u16,
        destroy_delay: u8,
    },
}

pub(super) struct AdvanceInput {
    pub(super) active: bool,
    pub(super) look: LookAngles,
    pub(super) tool_slot: HotbarSlot,
    pub(super) held: u16,
    pub(super) mode: MiningMode,
    pub(super) position: [f32; 3],
    pub(super) pose: PlayerPose,
    pub(super) on_ground: bool,
    pub(super) revision: ConfirmedRevision,
}

impl PredictedMining {
    pub(super) fn from_confirmed(
        state: MiningState,
        tool_slot: HotbarSlot,
        held: u16,
        environment: BorrowedEnvironment<'_>,
    ) -> Self {
        match state {
            MiningState::Idle => Self::Idle,
            MiningState::Cooldown(delay) => Self::Cooldown(delay),
            MiningState::Active(active) => {
                let target = active.target();
                let Some(block) = environment.block(target) else {
                    return Self::Idle;
                };
                if block_mining_spec(block).hardness < 0.0 {
                    return Self::Idle;
                }
                Self::Active(MiningSwing {
                    key: MiningKey {
                        target,
                        block,
                        tool_slot,
                        tool_item: held,
                    },
                    progress: active.progress(),
                    last_delta: 0.0,
                    harvestable: active.harvestable(),
                    ticks: 1,
                })
            }
        }
    }

    pub(super) fn identity(self) -> Option<(BlockPos, u16)> {
        match self {
            Self::Active(swing) => Some((swing.key.target, swing.key.block)),
            Self::Broken { target, block, .. } => Some((target, block)),
            Self::Idle | Self::Cooldown(_) => None,
        }
    }

    pub(super) fn feedback(self) -> MiningFeedback {
        match self {
            Self::Idle | Self::Cooldown(_) => MiningFeedback::Idle,
            Self::Active(swing) => MiningFeedback::Crack {
                target: swing.key.target,
                stage: crack_stage(swing.progress),
            },
            Self::Broken { target, .. } => MiningFeedback::Broken { target },
        }
    }

    pub(super) fn as_mining_state(self) -> MiningState {
        match self {
            Self::Idle => MiningState::Idle,
            Self::Cooldown(delay) => MiningState::Cooldown(delay),
            Self::Active(swing) => ActiveMining::try_new(ActiveMiningParts {
                target: swing.key.target,
                progress: swing.progress,
                harvestable: swing.harvestable,
            })
            .map_or(MiningState::Idle, MiningState::Active),
            Self::Broken { destroy_delay, .. } => {
                if destroy_delay > 0 {
                    MiningState::Cooldown(destroy_delay)
                } else {
                    MiningState::Idle
                }
            }
        }
    }

    pub(super) fn reconcile_world(self, environment: BorrowedEnvironment<'_>) -> Self {
        match self {
            Self::Active(swing) if environment.block(swing.key.target) != Some(swing.key.block) => {
                Self::Idle
            }
            Self::Broken {
                target,
                block,
                destroy_delay,
            } if environment.block(target) != Some(block) => {
                if destroy_delay > 0 {
                    Self::Cooldown(destroy_delay)
                } else {
                    Self::Idle
                }
            }
            other => other,
        }
    }

    pub(super) fn retain_if_matching(self, expected: Option<(BlockPos, u16)>) -> Self {
        match self {
            Self::Cooldown(_) => self,
            _ if self.identity() == expected => self,
            _ => Self::Idle,
        }
    }

    pub(super) fn advance(
        self,
        input: AdvanceInput,
        environment: BorrowedEnvironment<'_>,
    ) -> Result<Self, ClientError> {
        let reconciled = self.reconcile_world(environment);
        let eye = [
            input.position[0],
            input.position[1] + input.pose.eye_height(DEFAULT_EYE_HEIGHT),
            input.position[2],
        ];
        if let Self::Broken {
            target,
            block,
            destroy_delay,
        } = reconciled
        {
            if !input.active {
                return Ok(Self::Broken {
                    target,
                    block,
                    destroy_delay: 0,
                });
            }
            if destroy_delay > 0 {
                return Ok(Self::Broken {
                    target,
                    block,
                    destroy_delay: destroy_delay - 1,
                });
            }
            if let Some(hit) = environment.target(eye, input.look, input.revision)?
                && hit.position() == target
            {
                return Ok(Self::Broken {
                    target,
                    block,
                    destroy_delay: 0,
                });
            }
        }
        let (prior_swing, delay) = match reconciled {
            Self::Active(swing) => (Some(swing), 0),
            Self::Cooldown(delay) => (None, delay),
            Self::Idle | Self::Broken { .. } => (None, 0),
        };
        if !input.active {
            return Ok(Self::Idle);
        }
        if delay > 0 {
            return Ok(if delay > 1 {
                Self::Cooldown(delay - 1)
            } else {
                Self::Idle
            });
        }
        let Some(hit) = environment.target(eye, input.look, input.revision)? else {
            return Ok(Self::Idle);
        };
        let target = hit.position();
        let Some(block) = environment.block(target) else {
            return Ok(Self::Idle);
        };
        if !can_mine_block(block, input.held, input.mode) {
            return Ok(Self::Idle);
        }
        let eye_in_water = environment.eye_in_water(input.position, input.pose)?;
        Ok(
            match step_mining(
                prior_swing,
                0,
                MiningStepInput {
                    active: true,
                    target: Some((target, block)),
                    tool_slot: input.tool_slot,
                    tool_item: input.held,
                    on_ground: input.on_ground,
                    eye_in_water,
                    mode: input.mode,
                },
            ) {
                MiningStepOutcome::Idle { destroy_delay: 0 } => Self::Idle,
                MiningStepOutcome::Idle { destroy_delay } => Self::Cooldown(destroy_delay),
                MiningStepOutcome::InProgress(swing) => Self::Active(swing),
                MiningStepOutcome::Completed {
                    swing,
                    next_destroy_delay,
                } => Self::Broken {
                    target: swing.key.target,
                    block: swing.key.block,
                    destroy_delay: next_destroy_delay,
                },
            },
        )
    }
}
