//! MenuClick and chat command payload contracts for `domain`.

use domain::{
    CHEST_MENU_SLOTS, ChatIntent, ChunkPos, Command, CommandText, ContainerKind, ContainerRef,
    DomainError, DragMode, FURNACE_MENU_SLOTS, HeldActions, HotbarSlot, INVENTORY_MENU_SLOTS,
    LookAngles, MenuAction, MenuClick, MenuTarget, Movement, PlacementIntent, PlayerControl,
    PlayerControlParts, ResyncIntent, WORKBENCH_MENU_SLOTS,
};

fn furnace_ref() -> ContainerRef {
    ContainerRef::try_new(ChunkPos::new(-2, 5), ContainerKind::Furnace, 7, 3).unwrap()
}

fn chest_ref() -> ContainerRef {
    ContainerRef::try_new(ChunkPos::new(4, -9), ContainerKind::Chest, 5, 11).unwrap()
}

#[test]
fn menu_click_slot_bounds_follow_horizon_layouts() {
    let cases = [
        (MenuTarget::Inventory, INVENTORY_MENU_SLOTS),
        (MenuTarget::Workbench, WORKBENCH_MENU_SLOTS),
        (MenuTarget::Container(chest_ref()), CHEST_MENU_SLOTS),
        (MenuTarget::Container(furnace_ref()), FURNACE_MENU_SLOTS),
    ];
    for (target, count) in cases {
        assert_eq!(target.slot_count(), count);
        let last = count - 1;
        assert!(
            MenuClick::try_new(
                target,
                MenuAction::Pickup {
                    slot: last,
                    primary: true
                }
            )
            .is_ok()
        );
        assert_eq!(
            MenuClick::try_new(
                target,
                MenuAction::Pickup {
                    slot: count,
                    primary: true
                }
            ),
            Err(DomainError::InvalidSlot)
        );
        assert!(MenuClick::try_new(target, MenuAction::QuickMove { slot: last }).is_ok());
        assert_eq!(
            MenuClick::try_new(target, MenuAction::QuickMove { slot: count }),
            Err(DomainError::InvalidSlot)
        );
        assert!(
            MenuClick::try_new(
                target,
                MenuAction::Swap {
                    slot: last,
                    hotbar: HotbarSlot::new(8).unwrap(),
                }
            )
            .is_ok()
        );
        assert_eq!(
            MenuClick::try_new(
                target,
                MenuAction::ThrowSlot {
                    slot: count,
                    whole: false
                }
            ),
            Err(DomainError::InvalidSlot)
        );
        assert_eq!(
            MenuClick::try_new(target, MenuAction::QuickCraftAdd { slot: count }),
            Err(DomainError::InvalidSlot)
        );
        assert_eq!(
            MenuClick::try_new(target, MenuAction::PickupAll { slot: count }),
            Err(DomainError::InvalidSlot)
        );
        assert!(MenuClick::try_new(target, MenuAction::ThrowCarried { primary: true }).is_ok());
        assert!(
            MenuClick::try_new(
                target,
                MenuAction::QuickCraftStart {
                    mode: DragMode::EvenSplit,
                }
            )
            .is_ok()
        );
        assert!(MenuClick::try_new(target, MenuAction::QuickCraftEnd).is_ok());
    }
    assert_eq!(MenuTarget::Inventory.container(), None);
    assert_eq!(MenuTarget::Workbench.container(), None);
    assert_eq!(
        MenuTarget::Container(chest_ref()).container(),
        Some(chest_ref())
    );
}

#[test]
fn command_carries_every_variant_and_stays_distinct() {
    let look = LookAngles::try_new(0.5, -0.25).unwrap();
    let control = PlayerControl::new(PlayerControlParts {
        movement: Movement {
            move_x: 1,
            move_z: -1,
            jump: true,
        },
        look,
        actions: HeldActions {
            primary: true,
            eating: false,
            sprinting: false,
            sneaking: false,
        },
    });
    let commands = [
        Command::PlayerInput(control),
        Command::PlaceBlock(PlacementIntent::try_new(look, 8).unwrap()),
        Command::Resync(ResyncIntent::try_new(1, ChunkPos::new(-1, 2), 0).unwrap()),
        Command::SelectHotbar(HotbarSlot::new(3).unwrap()),
        Command::OpenContainer(look),
        Command::TillSoil(look),
        Command::BoneMeal(look),
        Command::CollectWater(look),
        Command::PlaceWater(look),
        Command::MenuClick(
            MenuClick::try_new(
                MenuTarget::Inventory,
                MenuAction::Pickup {
                    slot: 0,
                    primary: true,
                },
            )
            .unwrap(),
        ),
        Command::CloseContainer,
        Command::DropSelectedItem,
        Command::EquipArmor,
    ];
    assert_eq!(commands.len(), 13);
    for left in 0..commands.len() {
        for right in (left + 1)..commands.len() {
            assert_ne!(commands[left], commands[right]);
        }
    }
}

#[test]
fn chat_intent_retains_text_verbatim() {
    let intent =
        ChatIntent::try_new(CommandText::try_from_canonical("@Bob 停止".to_string()).unwrap())
            .unwrap();
    assert_eq!(intent.text().as_str(), "@Bob 停止");
    assert_eq!(
        CommandText::try_from_canonical(String::new()),
        Err(DomainError::InvalidText)
    );
    assert_eq!(
        CommandText::try_from_canonical(" mine ".to_string()),
        Err(DomainError::InvalidText)
    );
    assert_eq!(
        CommandText::try_from_canonical("mi\u{0001}ne".to_string()),
        Err(DomainError::InvalidText)
    );
    assert_eq!(
        CommandText::try_from_canonical("x".repeat(1025)),
        Err(DomainError::InvalidText)
    );
}
