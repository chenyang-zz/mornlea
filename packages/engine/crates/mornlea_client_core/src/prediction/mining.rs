use super::{BorrowedEnvironment, ClientError, ConfirmedRevision, PlayerControl};
use domain::mining::{DEFAULT_EYE_HEIGHT, mining_rule};
use domain::{BlockPos, MiningState};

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

impl MiningFeedback {
    fn at(target: BlockPos, progress: u16, required: u16) -> Self {
        if progress >= required {
            return Self::Broken { target };
        }
        Self::Crack {
            target,
            stage: (u32::from(progress) * 10 / u32::from(required)) as u8,
        }
    }
}

impl From<MiningState> for MiningFeedback {
    fn from(mining: MiningState) -> Self {
        match mining {
            MiningState::Idle => Self::Idle,
            MiningState::Active(a) => Self::at(a.target(), a.progress(), a.required()),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Swing {
    target: BlockPos,
    block: u16,
    held: u16,
    progress: u16,
    required: u16,
}

impl Swing {
    pub(super) fn confirmed(
        state: MiningState,
        held: u16,
        environment: BorrowedEnvironment<'_>,
    ) -> Option<Self> {
        let MiningState::Active(active) = state else {
            return None;
        };
        let target = active.target();
        let block = environment.block(target)?;
        let required = active.required();
        (mining_rule(block, held).0 != 0).then_some(Self {
            target,
            block,
            held,
            progress: active.progress(),
            required,
        })
    }

    pub(super) fn identity(self) -> (BlockPos, u16) {
        (self.target, self.block)
    }

    pub(super) fn feedback(self) -> MiningFeedback {
        MiningFeedback::at(self.target, self.progress, self.required)
    }

    pub(super) fn applies(self, environment: BorrowedEnvironment<'_>) -> bool {
        environment.block(self.target) == Some(self.block)
    }

    pub(super) fn advance(
        previous: Option<Self>,
        control: &PlayerControl,
        held: u16,
        mut position: [f32; 3],
        environment: BorrowedEnvironment<'_>,
        revision: ConfirmedRevision,
    ) -> Result<Option<Self>, ClientError> {
        if let Some(swing) = previous
            && swing.progress == swing.required
            && swing.applies(environment)
        {
            return Ok(previous);
        }
        if !control.actions().primary || !matches!(environment, BorrowedEnvironment::World(..)) {
            return Ok(None);
        }
        position[1] += DEFAULT_EYE_HEIGHT;
        let Some(hit) = environment.target(position, control.look(), revision)? else {
            return Ok(None);
        };
        let target = hit.position();
        let Some(block) = environment.block(target) else {
            return Ok(None);
        };
        let (required, _) = mining_rule(block, held);
        if required == 0 {
            return Ok(None);
        }
        let progress = previous
            .filter(|s| {
                s.target == target && s.block == block && s.held == held && s.required == required
            })
            .map_or(1, |s| s.progress + 1);
        Ok(Some(Self {
            target,
            block,
            held,
            progress,
            required,
        }))
    }
}
