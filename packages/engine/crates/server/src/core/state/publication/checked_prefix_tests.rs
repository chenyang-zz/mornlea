use super::CheckedPrefix;

#[test]
fn prefix_requires_nonempty_input_and_rejects_capacity_overflow() {
    assert!(CheckedPrefix::<u8, 2>::from_iter(std::iter::empty()).is_none());
    assert_eq!(
        CheckedPrefix::<u8, 2>::from_iter([4, 9].into_iter())
            .unwrap()
            .into_prefix()
            .collect::<Vec<_>>(),
        [4, 9],
    );
    assert!(CheckedPrefix::<u8, 2>::from_iter([4, 9, 12].into_iter()).is_none());
    assert!(CheckedPrefix::<u8, 0>::from_iter([4].into_iter()).is_none());
}
