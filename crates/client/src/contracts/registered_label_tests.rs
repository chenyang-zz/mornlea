use super::{ClientError, registered_label, registered_label_text};
use crate::presentation::{BoundedText, TextKind};

#[test]
fn registered_label_matches_go_table() {
    let expected: [(u16, &str); 15] = [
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
        (90, "岩浆源"),
        (91, "深板岩"),
        (93, "铜矿石"),
        (97, "钻石矿石"),
        (104, "深层钻石矿石"),
    ];
    for (id, label) in expected {
        assert_eq!(registered_label(id), Some(label), "id {id} label");
    }
    assert!(registered_label(88).is_some());
    assert_eq!(registered_label(89), Some("橡树树苗"));
    assert_eq!(registered_label(90), Some("岩浆源"));
    assert_eq!(registered_label(104), Some("深层钻石矿石"));
}

#[test]
fn registered_label_unknown_ids_are_absent() {
    assert_eq!(registered_label(domain::blocks::BLOCK_ID_MAX), None);
    assert_eq!(registered_label(domain::blocks::BLOCK_ID_MAX + 1), None);
    assert_eq!(registered_label(u16::MAX), None);
    assert_eq!(
        registered_label_text(domain::blocks::BLOCK_ID_MAX),
        Ok(None)
    );
    assert_eq!(registered_label_text(u16::MAX), Ok(None));
    let checked = registered_label_text(2)
        .expect("registered id checks")
        .expect("label");
    assert_eq!(checked.as_str(), "石头");
    assert_eq!(checked.kind(), &TextKind::Target);
}

#[test]
fn bounded_text_target_rejects_overlong_label() {
    assert!(registered_label(2).expect("registered").len() <= 64);
    let overlong = "x".repeat(65);
    assert_eq!(
        BoundedText::try_new(overlong, TextKind::Target),
        Err(ClientError::InvalidInput)
    );
    assert!(BoundedText::try_new("x".repeat(64), TextKind::Target).is_ok());
}
