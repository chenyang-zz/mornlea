//! MenuClick container-target wire validation (replaces legacy stack_views suite).

use protocol::{
    CONTAINER_KIND_CHEST, CONTAINER_KIND_FURNACE, ContainerRef, MENU_ACTION_PICKUP,
    MENU_ACTION_QUICK_MOVE, MENU_TARGET_CONTAINER, MenuClick, ProtocolError,
};

#[test]
fn menu_click_container_target_enforces_chest_and_furnace_bounds() {
    let chest = ContainerRef {
        dimension: 0,
        chunk_x: -1,
        chunk_z: 2,
        kind: CONTAINER_KIND_CHEST,
        slot: 15,
        generation: 4,
    };
    let furnace = ContainerRef {
        dimension: 0,
        chunk_x: 3,
        chunk_z: 4,
        kind: CONTAINER_KIND_FURNACE,
        slot: 31,
        generation: 1,
    };
    assert!(MenuClick::new(1, MENU_TARGET_CONTAINER, chest, MENU_ACTION_PICKUP, 62, 1).is_ok());
    assert_eq!(
        MenuClick::new(1, MENU_TARGET_CONTAINER, chest, MENU_ACTION_PICKUP, 63, 1),
        Err(ProtocolError::InvalidRange)
    );
    assert!(
        MenuClick::new(
            1,
            MENU_TARGET_CONTAINER,
            furnace,
            MENU_ACTION_QUICK_MOVE,
            38,
            0
        )
        .is_ok()
    );
    assert_eq!(
        MenuClick::new(
            1,
            MENU_TARGET_CONTAINER,
            furnace,
            MENU_ACTION_QUICK_MOVE,
            39,
            0
        ),
        Err(ProtocolError::InvalidRange)
    );
    assert_eq!(
        MenuClick::new(
            1,
            MENU_TARGET_CONTAINER,
            ContainerRef::NONE,
            MENU_ACTION_QUICK_MOVE,
            0,
            0
        ),
        Err(ProtocolError::InvalidRange)
    );
}
