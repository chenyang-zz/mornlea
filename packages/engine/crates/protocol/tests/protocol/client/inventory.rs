//! Client inventory command packet families: MenuClick, CloseContainer, DropSelectedItem, EquipArmor.

use protocol::{
    CloseContainer, ContainerRef, DropSelectedItem, EquipArmor, MENU_ACTION_PICKUP,
    MENU_ACTION_QUICK_CRAFT_END, MENU_ACTION_QUICK_CRAFT_START, MENU_ACTION_QUICK_MOVE,
    MENU_ACTION_SWAP, MENU_CLICK_WIRE_BYTES, MENU_TARGET_CONTAINER, MENU_TARGET_INVENTORY,
    MENU_TARGET_WORKBENCH, MenuClick, ProtocolError,
};

const SENTINEL: u8 = 0xa5;

#[test]
fn menu_click_round_trips_and_validates_bounds() {
    let chest = ContainerRef {
        dimension: 0,
        chunk_x: 1,
        chunk_z: -2,
        kind: protocol::CONTAINER_KIND_CHEST,
        slot: 3,
        generation: 9,
    };
    let valid_cases = [
        MenuClick::new(
            7,
            MENU_TARGET_INVENTORY,
            ContainerRef::NONE,
            MENU_ACTION_PICKUP,
            44,
            1,
        )
        .unwrap(),
        MenuClick::new(
            8,
            MENU_TARGET_WORKBENCH,
            ContainerRef::NONE,
            MENU_ACTION_QUICK_MOVE,
            45,
            0,
        )
        .unwrap(),
        MenuClick::new(9, MENU_TARGET_CONTAINER, chest, MENU_ACTION_SWAP, 62, 8).unwrap(),
        MenuClick::new(
            10,
            MENU_TARGET_INVENTORY,
            ContainerRef::NONE,
            MENU_ACTION_QUICK_CRAFT_START,
            0,
            1,
        )
        .unwrap(),
        MenuClick::new(
            11,
            MENU_TARGET_INVENTORY,
            ContainerRef::NONE,
            MENU_ACTION_QUICK_CRAFT_END,
            0,
            0,
        )
        .unwrap(),
    ];
    for record in valid_cases {
        let encoded = record.encode().unwrap();
        assert_eq!(encoded.len(), MENU_CLICK_WIRE_BYTES);
        let decoded = MenuClick::decode(&encoded).unwrap();
        assert_eq!(decoded, record);
        assert_eq!(decoded.to_domain().is_ok(), true);

        let mut short = vec![SENTINEL; MENU_CLICK_WIRE_BYTES - 1];
        assert!(matches!(
            record.encode_into(&mut short),
            Err(ProtocolError::OutputTooSmall { .. })
        ));
        assert!(short.iter().all(|b| *b == SENTINEL));

        let mut trailing = encoded.clone();
        trailing.push(0);
        assert_eq!(
            MenuClick::decode(&trailing),
            Err(ProtocolError::TrailingBytes)
        );
    }

    assert!(
        MenuClick::new(
            1,
            MENU_TARGET_INVENTORY,
            ContainerRef::NONE,
            MENU_ACTION_PICKUP,
            45,
            0
        )
        .is_err()
    );
    assert!(MenuClick::new(1, MENU_TARGET_INVENTORY, chest, MENU_ACTION_PICKUP, 0, 0).is_err());
    assert!(
        MenuClick::new(
            1,
            MENU_TARGET_INVENTORY,
            ContainerRef::NONE,
            MENU_ACTION_SWAP,
            0,
            9
        )
        .is_err()
    );
}

#[test]
fn sequence_only_inventory_commands_round_trip() {
    let close = CloseContainer::new(0);
    assert_eq!(
        CloseContainer::decode(&close.encode().unwrap()).unwrap(),
        close
    );
    let drop = DropSelectedItem::new(0);
    assert_eq!(
        DropSelectedItem::decode(&drop.encode().unwrap()).unwrap(),
        drop
    );
    let armor = EquipArmor::new(0);
    assert_eq!(EquipArmor::decode(&armor.encode().unwrap()).unwrap(), armor);
}
