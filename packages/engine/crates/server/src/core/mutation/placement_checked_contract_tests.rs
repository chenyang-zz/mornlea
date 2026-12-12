use super::placement::placement_write;
use super::*;
use crate::contracts::{PhaseReport, ServerError, ServerLimits, SessionKey, TickBudget};
use crate::core::command_outcome::{CommandDisposition, CommandResult};
use crate::state::{AuthorityState, TickContext};

fn example_consumer(
    actor: ActorKey,
    intent: &PlacementIntent,
    view: &AuthorityReadView<'_>,
) -> CommandResult {
    match resolve_place_checked(actor, intent, view) {
        Ok(_) => Ok(CommandDisposition::Settled(PhaseReport {
            examined: 1,
            applied: 0,
            carried: 1,
            rejected: 0,
        })),
        Err(PlacementResolveFailure::Refused(reason)) => Ok(CommandDisposition::Refused(reason)),
        Err(PlacementResolveFailure::Trusted(_)) => Err(ServerError::Internal {
            invariant: "placement resolver example",
        }),
    }
}

#[test]
fn placement_checked_contract_missing_owned_basis() {
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let context = TickContext::harness(&mut authority, TickBudget::full());
    let actor = ActorKey::Player(SessionKey::from_raw(1).unwrap());
    let intent =
        PlacementIntent::try_new(domain::LookAngles::try_new(0.0, 0.0).unwrap(), 0).unwrap();
    assert_eq!(
        resolve_place_checked(actor, &intent, &context.read()),
        Err(PlacementResolveFailure::Trusted(
            RuleReject::StaleObservation
        ))
    );
    assert_eq!(
        resolve_place(actor, &intent, &context.read()),
        Err(RuleReject::StaleObservation)
    );
    assert_eq!(
        example_consumer(actor, &intent, &context.read()),
        Err(ServerError::Internal {
            invariant: "placement resolver example"
        })
    );
    assert!(context.events().is_empty());
}

#[test]
fn placement_checked_contract_invalid_derived_write() {
    // An invalid derived replacement is trusted even though its raw error has a wire shape.
    let observed = BlockObservation::try_new(
        ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        },
        1,
        1,
        BlockPos::new(0, 65, 0),
        AIR,
    )
    .unwrap();
    assert_eq!(
        placement_write(observed, u16::MAX),
        Err(PlacementResolveFailure::Trusted(RuleReject::Wire(
            RejectReason::InvalidBlock
        )))
    );
}
