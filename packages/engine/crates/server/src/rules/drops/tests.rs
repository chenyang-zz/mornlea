use super::*;
use crate::core::command_outcome::CommandDisposition;
use crate::core::contracts::{ServerLimits, TickBudget};
use crate::core::state::AuthorityState;
use domain::{CommandEnvelopeParts, ContainerKind, ContainerRef, StackSource};

#[test]
fn inline_drop_adapter_ownership_and_readiness() {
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
    for command in [
        Command::DropSelectedItem,
        Command::DropStack(StackSource::try_new(StackView::Inventory, 0).unwrap()),
        Command::DropStack(StackSource::try_new(StackView::Crafting, 0).unwrap()),
    ] {
        assert_eq!(
            admit_inline(&mut context, &make(command)),
            Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady))
        );
        assert_eq!(
            settle_inline_command(&mut context, &make(command)),
            if matches!(command, Command::DropSelectedItem) {
                Ok(CommandDisposition::Refused(RejectReason::PlayerNotReady))
            } else {
                Err(ServerError::Internal {
                    invariant: "inline drop owner",
                })
            }
        );
    }
    let reference =
        ContainerRef::try_new(ChunkPos::new(0, -1), ContainerKind::Chest, 0, 1).unwrap();
    for command in [
        Command::CloseContainer,
        Command::DropStack(StackSource::try_new(StackView::Container(reference), 36).unwrap()),
    ] {
        assert_eq!(
            admit_inline(&mut context, &make(command)),
            Ok(CommandDisposition::Unowned)
        );
        assert_eq!(
            settle_inline_command(&mut context, &make(command)),
            Ok(CommandDisposition::Unowned)
        );
    }
    assert!(context.events().is_empty());
    assert!(context.deferred(RulePhase::Interaction).is_empty());
}
