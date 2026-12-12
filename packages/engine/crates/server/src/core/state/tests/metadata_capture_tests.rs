use super::*;

#[test]
fn exhausted_metadata_sequence_preserves_last_captured_target() {
    let mut authority = AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        42,
    )
    .unwrap();
    authority.metadata_sequence = u64::MAX;
    let before = authority.metadata_snapshot();
    assert_eq!(authority.try_metadata_snapshot().unwrap(), before);
    authority.advance_tick(TickBudget::full()).unwrap();
    assert_eq!(
        authority.try_metadata_snapshot(),
        Err(ServerError::Internal {
            invariant: "metadata sequence space",
        })
    );
    assert_eq!(authority.metadata_snapshot(), before);
    assert_eq!(authority.metadata_sequence, u64::MAX);
}
