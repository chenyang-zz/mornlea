use super::{ClientError, registered_label, registered_label_text};
use crate::presentation::{BoundedText, TextKind};
use domain::blocks::{
    Axis, BLOCK_ID_MAX, BlockState, ChestType, DoorHalf, DoorHinge, HorizontalFacing,
};

#[test]
fn registered_label_matches_legacy_and_extended_block_states() {
    let expected: [(u16, &str); 22] = [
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
        (BlockState::oak_log(Axis::X).id(), "橡木原木"),
        (
            BlockState::furnace(HorizontalFacing::South, false).id(),
            "熔炉",
        ),
        (
            BlockState::furnace(HorizontalFacing::South, true).id(),
            "燃烧中的熔炉",
        ),
        (
            BlockState::chest(HorizontalFacing::East, ChestType::Left).id(),
            "箱子",
        ),
        (BlockState::leaves(7, true).unwrap().id(), "树叶"),
        (
            BlockState::door(
                HorizontalFacing::West,
                DoorHalf::Lower,
                DoorHinge::Right,
                true,
            )
            .id(),
            "木门下半",
        ),
        (
            BlockState::door(
                HorizontalFacing::West,
                DoorHalf::Upper,
                DoorHinge::Right,
                true,
            )
            .id(),
            "木门上半",
        ),
    ];
    for (id, label) in expected {
        assert_eq!(registered_label(id), Some(label), "id {id} label");
    }
    for id in 0..BLOCK_ID_MAX {
        let label = registered_label(id).expect("registered block label");
        assert!(label.len() <= 64, "id {id} label exceeds 64 bytes");
        let checked = registered_label_text(id)
            .expect("registered id checks")
            .expect("label");
        assert_eq!(checked.as_str(), label, "id {id}");
        assert_eq!(checked.kind(), &TextKind::Target);
    }
}

#[test]
fn registered_label_unknown_ids_are_absent() {
    assert_eq!(registered_label(BLOCK_ID_MAX), None);
    assert_eq!(registered_label(BLOCK_ID_MAX + 1), None);
    assert_eq!(registered_label(u16::MAX), None);
    assert_eq!(registered_label_text(BLOCK_ID_MAX), Ok(None));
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
