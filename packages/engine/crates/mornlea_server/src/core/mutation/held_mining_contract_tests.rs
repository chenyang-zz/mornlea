use super::mining_writes::mining_write;
use super::*;
use crate::contracts::{ServerLimits, SessionKey, TickBudget};
use crate::state::{AuthorityState, TickContext};
use domain::{HeldActions, LookAngles, Movement, PlayerControlParts};

#[test]
fn held_mining_contract_missing_basis_and_release() {
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let context = TickContext::harness(&mut authority, TickBudget::full());
    let actor = ActorKey::Player(SessionKey::from_raw(1).unwrap());
    let mut parts = PlayerControlParts {
        movement: Movement {
            move_x: 0,
            move_z: 0,
            jump: false,
        },
        look: LookAngles::try_new(0.0, 0.0).unwrap(),
        actions: HeldActions {
            primary: true,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    };
    let control = PlayerControl::new(parts);
    assert!(matches!(
        resolve_mine_checked(actor, &control, &context.read()),
        Err(MiningResolveFailure::Trusted(RuleReject::StaleObservation))
    ));
    assert!(matches!(
        resolve_mine(actor, &control, &context.read()),
        Err(RuleReject::StaleObservation)
    ));
    parts.actions.primary = false;
    assert!(matches!(
        resolve_mine_checked(actor, &PlayerControl::new(parts), &context.read()),
        Ok(None)
    ));
    assert!(context.events().is_empty());
}

#[test]
fn held_mining_contract_derived_write_keeps_wire_error_trusted() {
    // This invalid replacement executes the derived-construction seam only.
    let pos = BlockPos::new(0, 65, 0);
    let observed =
        BlockObservation::try_new(chunk_key(Dimension::OVERWORLD, pos), 1, 1, pos, 2).unwrap();
    assert_eq!(
        mining_write(observed, u16::MAX),
        Err(MiningResolveFailure::Trusted(RuleReject::Wire(
            RejectReason::InvalidBlock
        )))
    );
    assert_eq!(
        mining_write(observed, AIR),
        Ok(BlockWrite::try_new(observed, AIR).unwrap())
    );
}
