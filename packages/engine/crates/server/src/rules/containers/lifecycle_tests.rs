use super::super::commands::{settle_drop_command, settle_transfer};
use super::*;
use crate::contracts::{ServerLimits, TickBudget};
use crate::state::AuthorityState;
use domain::HotbarSlot;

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
    let current = before.with_selected(HotbarSlot::new(2).unwrap());
    let after = before.with_selected(HotbarSlot::new(1).unwrap());
    context.preload_inventory(actor, current);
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
    let movement = ContainerMove::try_new(
        domain::ChunkPos::new(0, -1),
        ContainerKind::Chest,
        0,
        1,
        36,
        0,
    )
    .unwrap();
    assert_eq!(
        settle_transfer(&mut context, &make(Command::MoveContainer(movement))),
        Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady))
    );
    for command in [
        Command::CloseContainer,
        Command::MoveInventory(domain::InventoryMove::try_new(0, 1).unwrap()),
    ] {
        assert_eq!(
            settle_transfer(&mut context, &make(command)),
            Ok(CommandDisposition::Unowned)
        );
    }
    assert!(context.events().is_empty());
}

#[test]
fn drop_adapter_ownership_and_preparation_readiness() {
    use domain::CommandEnvelopeParts;
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap();
    let mut context = TickContext::harness(&mut authority, TickBudget::full());
    let session = SessionKey::from_raw(1).unwrap();
    let reference =
        ContainerRef::try_new(domain::ChunkPos::new(0, -1), ContainerKind::Chest, 0, 1).unwrap();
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
    let source = StackSource::try_new(StackView::Container(reference), 36).unwrap();
    assert_eq!(
        settle_drop_command(&mut context, &make(Command::DropStack(source))),
        Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady))
    );
    for command in [Command::CloseContainer, Command::QuickMove(source)] {
        assert_eq!(
            settle_drop_command(&mut context, &make(command)),
            Ok(CommandDisposition::Unowned)
        );
    }
    assert!(matches!(
        drops::prepare_player_drop_checked(
            &context,
            session,
            1,
            ItemStack {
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
