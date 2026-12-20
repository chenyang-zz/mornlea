use super::{ClientError, registered_label, registered_label_text};
use crate::presentation::{BoundedText, TextKind};

/// The exact id→label pairs against the Go source values, including the
/// first and last registered ids and one from each registered family.
#[test]
fn registered_label_matches_go_table() {
    let expected: [(u16, &str); 10] = [
        (0, "空气"),
        (2, "石头"),
        (4, "草方块"),
        (9, "熔炉"),
        (11, "箱子"),
        (27, "水源"),
        (45, "工作台"),
        (62, "木门下半_南关"),
        (76, "床尾_南"),
        (89, "橡树树苗"),
    ];
    for (id, label) in expected {
        assert_eq!(registered_label(id), Some(label), "id {id} label");
    }
    // The registry ends at the last real block; the domain gate and the
    // table agree on the bound.
    assert!(registered_label(88).is_some());
    assert_eq!(registered_label(89), Some("橡树树苗"));
}

/// The no-target/unknown-id path: the sentinel id the Go `RegisteredBlock`
/// gate excludes and everything above it have no label, and the checked
/// text form keeps that absence instead of inventing text.
#[test]
fn registered_label_unknown_ids_are_absent() {
    assert_eq!(registered_label(90), None);
    assert_eq!(registered_label(91), None);
    assert_eq!(registered_label(u16::MAX), None);
    assert_eq!(registered_label_text(90), Ok(None));
    assert_eq!(registered_label_text(u16::MAX), Ok(None));
    // A registered id checks through the Target boundary.
    let checked = registered_label_text(2)
        .expect("registered id checks")
        .expect("label");
    assert_eq!(checked.as_str(), "石头");
    assert_eq!(checked.kind(), &TextKind::Target);
}

/// The typed rejection at the `BoundedText` boundary: labels are all
/// short, so the overlong row uses the checked constructor directly, like
/// the sibling boundary rows do.
#[test]
fn bounded_text_target_rejects_overlong_label() {
    assert!(registered_label(2).expect("registered").len() <= 64);
    let overlong = "x".repeat(65);
    assert_eq!(
        BoundedText::try_new(overlong, TextKind::Target),
        Err(ClientError::InvalidInput)
    );
    // The 64-byte bound itself is admitted.
    assert!(BoundedText::try_new("x".repeat(64), TextKind::Target).is_ok());
}
