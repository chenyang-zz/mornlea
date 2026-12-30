use super::super::commands::settle_command;
use super::*;
use crate::contracts::{InventoryRecord, ServerLimits, TickBudget};
use crate::state::AuthorityState;
use domain::{ContainerRef, HotbarSlot};
use storage::ItemStack;

#[test]
fn lifecycle_stale_compound_preserves_trusted_failure_identity() {
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let mut context = TickContext::harness(&mut authority, TickBudget::full());
    let session = SessionKey::from_raw(1).unwrap();
    let actor = ActorKey::Player(session);
    let before = InventoryRecord::empty();
    let current = before.clone().with_selected(HotbarSlot::new(2).unwrap());
    let after = before.clone().with_selected(HotbarSlot::new(1).unwrap());
    context.preload_inventory(actor, current.clone());
    let failure = stage_lifecycle_effects(
        &mut context,
        vec![
            RuleEffect::Inventory(InventoryPatch::try_new(actor, before, after).unwrap()),
            RuleEffect::Viewer {
                session,
                view: None,
            },
        ],
    )
    .unwrap_err();
    assert_eq!(failure.into_raw(), RuleReject::StaleObservation);
    assert_eq!(
        failure.into_live(),
        Err(ServerError::Internal {
            invariant: "container lifecycle staging"
        })
    );
    assert_eq!(context.read().inventory(actor), Some(&current));
    assert!(context.read().viewer(session).is_none());
    assert!(context.events().is_empty());
}

#[test]
fn transfer_adapter_ownership_and_missing_actor() {
    use domain::CommandEnvelopeParts;
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let mut context = TickContext::harness(&mut authority, TickBudget::full());
    let make = |command| {
        CommandEnvelope::try_new(CommandEnvelopeParts {
            tick: 0,
            session: 1,
            sequence: 1,
            arrival_index: 1,
            command,
        })
        .unwrap()
    };
    let click = domain::MenuClick::try_new(
        domain::MenuTarget::Container(
            ContainerRef::try_new(domain::ChunkPos::new(0, -1), ContainerKind::Chest, 0, 1)
                .unwrap(),
        ),
        domain::MenuAction::Pickup {
            slot: 0,
            primary: true,
        },
    )
    .unwrap();
    assert_eq!(
        settle_command(&mut context, &make(Command::MenuClick(click))),
        Err(RuleReject::Wire(RejectReason::PlayerNotReady))
    );
    assert_eq!(
        settle_command(&mut context, &make(Command::CloseContainer)),
        Ok(PhaseReport {
            examined: 1,
            applied: 1,
            carried: 0,
            rejected: 0,
        })
    );
    assert!(context.events().is_empty());
}

#[test]
fn drop_adapter_ownership_and_preparation_readiness() {
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let context = TickContext::harness(&mut authority, TickBudget::full());
    let session = SessionKey::from_raw(1).unwrap();
    assert!(matches!(
        drops::prepare_player_drop_checked(
            &context,
            session,
            1,
            ItemStack {
                components: None,
                item: 2,
                count: 5,
                durability: 0
            }
        ),
        Err(drops::PlayerDropFailure::Refused(
            RejectReason::PlayerNotReady
        ))
    ));
    assert!(context.events().is_empty());
}
