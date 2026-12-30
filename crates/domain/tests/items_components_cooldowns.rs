use std::collections::HashSet;
use std::sync::Arc;

use domain::items::{
    ITEM_APPLE, ITEM_BREAD, ITEM_IRON_HELMET, ITEM_IRON_SWORD, ITEM_NONE, ITEM_STONE,
};
use domain::{
    ArmorTrim, ComponentValue, CooldownGroup, DomainError, ItemComponents, ItemCooldown,
    ItemCooldowns, ItemCustomName, ItemStack, MAX_ACTIVE_COOLDOWNS, MAX_CONTAINER_DEPTH,
    MAX_COOLDOWN_TICKS, PotionContents, ResourceId, RgbColor, StatusEffectInstance, UseCooldown,
};

fn rid(raw: &str) -> ResourceId {
    ResourceId::try_new(raw).expect("valid resource id")
}

#[test]
fn resource_id_rgb_and_custom_name_enforce_bounds() {
    for valid in ["sharpness", "mornlea:sharpness", "a/b_c-1.2"] {
        assert_eq!(ResourceId::try_new(valid).unwrap().as_str(), valid);
    }
    for invalid in [
        "",
        "Upper",
        "a:b:c",
        ":path",
        "ns:",
        "bad space",
        "non\u{00e9}",
    ] {
        assert_eq!(
            ResourceId::try_new(invalid),
            Err(DomainError::InvalidComponents)
        );
    }
    assert_eq!(RgbColor::try_new(0x00FF_FFFF).unwrap().get(), 0x00FF_FFFF);
    assert_eq!(RgbColor::from_rgb(0x12, 0x34, 0x56).get(), 0x0012_3456);
    assert_eq!(
        RgbColor::try_new(0x0100_0000),
        Err(DomainError::InvalidComponents)
    );
    assert_eq!(
        ItemCustomName::try_new("").err(),
        Some(DomainError::InvalidComponents)
    );
    assert_eq!(
        ItemCustomName::try_new("a\nb").err(),
        Some(DomainError::InvalidComponents)
    );
    assert_eq!(
        ItemCustomName::try_new("a".repeat(51)).err(),
        Some(DomainError::InvalidComponents)
    );
    assert!(ItemCustomName::try_new("星辰之剑").is_ok());
}

#[test]
fn stack_normalizes_empty_components_and_rejects_invalid_component_states() {
    let normalized = ItemStack::try_new_with_components(
        ITEM_STONE,
        1,
        0,
        Some(Arc::new(ItemComponents::default())),
    )
    .unwrap();
    assert!(normalized.components().is_none());
    assert_eq!(normalized, ItemStack::try_new(ITEM_STONE, 1, 0).unwrap());

    assert_eq!(
        ItemStack::try_new_with_components(
            ITEM_NONE,
            0,
            0,
            Some(Arc::new(ItemComponents::default())),
        ),
        Err(DomainError::InvalidComponents)
    );

    let zero_enchant = ItemComponents::default().with_enchantment(rid("sharpness"), 0);
    assert_eq!(
        ItemStack::try_new(ITEM_IRON_SWORD, 1, 250)
            .unwrap()
            .with_components(zero_enchant),
        Err(DomainError::InvalidComponents)
    );

    let empty_potion = ItemComponents::default().with_potion_contents(PotionContents::default());
    assert_eq!(
        ItemStack::try_new(ITEM_STONE, 1, 0)
            .unwrap()
            .with_components(empty_potion),
        Err(DomainError::InvalidComponents)
    );

    let empty_nested = ItemComponents::default().with_container_slot(0, ItemStack::EMPTY);
    assert_eq!(
        ItemStack::try_new(ITEM_STONE, 1, 0)
            .unwrap()
            .with_components(empty_nested),
        Err(DomainError::InvalidComponents)
    );

    let mut nested = ItemStack::try_new(ITEM_STONE, 1, 0).unwrap();
    for _ in 0..=MAX_CONTAINER_DEPTH {
        let components = ItemComponents::default().with_container_slot(0, nested.clone());
        let next = ItemStack::try_new_with_components(ITEM_STONE, 1, 0, Some(Arc::new(components)));
        if let Ok(ok) = next {
            nested = ok;
        } else {
            assert_eq!(next, Err(DomainError::InvalidComponents));
            return;
        }
    }
    panic!("nesting past MAX_CONTAINER_DEPTH must be rejected");
}

#[test]
fn full_components_equality_and_hash_agree_across_distinct_arcs() {
    let build = || {
        ItemComponents::default()
            .with_enchantment(rid("mornlea:sharpness"), 5)
            .with_stored_enchantment(rid("mornlea:unbreaking"), 3)
            .with_custom_name(ItemCustomName::try_new("Dawnblade").unwrap())
            .with_repair_cost(7)
            .with_potion_contents(PotionContents {
                potion: Some(rid("mornlea:healing")),
                custom_color: Some(RgbColor::from_rgb(200, 40, 80)),
                custom_effects: vec![
                    StatusEffectInstance::try_new(
                        rid("mornlea:regeneration"),
                        1,
                        100,
                        false,
                        true,
                        true,
                    )
                    .unwrap(),
                ],
                custom_name: Some(ItemCustomName::try_new("Elixir").unwrap()),
            })
            .with_container_slot(2, ItemStack::try_new(ITEM_APPLE, 3, 0).unwrap())
            .with_trim(ArmorTrim::new(rid("mornlea:gold"), rid("mornlea:spire")))
            .with_dyed_color(RgbColor::from_rgb(16, 128, 240))
            .with_use_cooldown(UseCooldown::from_seconds(1.5, Some(rid("mornlea:snacks"))).unwrap())
            .with_custom(rid("mornlea:tag"), ComponentValue::Text("relic".into()))
    };
    let a = ItemStack::try_new(ITEM_IRON_HELMET, 1, 165)
        .unwrap()
        .with_components(build())
        .unwrap();
    let b = ItemStack::try_new(ITEM_IRON_HELMET, 1, 165)
        .unwrap()
        .with_components(build())
        .unwrap();
    let cloned = a.clone();
    assert_eq!(a, b);
    assert_eq!(a, cloned);
    assert!(Arc::ptr_eq(
        a.components_arc().unwrap(),
        cloned.components_arc().unwrap()
    ));
    assert!(a.same_stack_kind(&b));
    assert_eq!(a.custom_name(), Some("Dawnblade"));

    let mut set = HashSet::new();
    set.insert(a.clone());
    assert!(set.contains(&b));

    let plain = ItemStack::try_new(ITEM_IRON_HELMET, 1, 165).unwrap();
    assert!(!a.same_stack_kind(&plain));
}

#[test]
fn cooldowns_group_sharing_percent_expiry_clear_and_bounds() {
    let shared = rid("mornlea:snacks");
    let apple = ItemStack::try_new(ITEM_APPLE, 1, 0)
        .unwrap()
        .with_components(
            ItemComponents::default()
                .with_use_cooldown(UseCooldown::try_new(20, Some(shared.clone())).unwrap()),
        )
        .unwrap();
    let bread = ItemStack::try_new(ITEM_BREAD, 1, 0)
        .unwrap()
        .with_components(
            ItemComponents::default()
                .with_use_cooldown(UseCooldown::try_new(10, Some(shared.clone())).unwrap()),
        )
        .unwrap();
    let group = CooldownGroup::for_stack(&apple).unwrap();
    assert_eq!(group, CooldownGroup::for_stack(&bread).unwrap());
    assert_eq!(group, CooldownGroup::Named(shared.clone()));

    let mut cooldowns = ItemCooldowns::new();
    assert!(cooldowns.add(group.clone(), 20).unwrap());
    assert!(cooldowns.is_stack_on_cooldown(&apple));
    assert!(cooldowns.is_stack_on_cooldown(&bread));
    assert_eq!(cooldowns.percent(&group, 0.0), 1.0);
    for _ in 0..10 {
        assert!(cooldowns.tick().is_empty());
    }
    assert_eq!(cooldowns.percent(&group, 0.0), 0.5);
    assert_eq!(cooldowns.percent(&group, 0.5), 0.475);
    assert_eq!(cooldowns.remaining_ticks(&group), 10);
    for _ in 0..9 {
        assert!(cooldowns.tick().is_empty());
    }
    assert_eq!(cooldowns.tick(), vec![group.clone()]);
    assert!(!cooldowns.is_on_cooldown(&group));
    assert!(cooldowns.is_empty());

    assert_eq!(
        cooldowns.add(group.clone(), MAX_COOLDOWN_TICKS + 1),
        Err(DomainError::InvalidCooldown)
    );
    assert_eq!(
        ItemCooldown::try_new(group.clone(), MAX_COOLDOWN_TICKS + 1),
        Err(DomainError::InvalidCooldown)
    );
    assert!(cooldowns.add(group.clone(), 15).unwrap());
    assert_eq!(cooldowns.clear(), vec![group]);
    assert!(cooldowns.is_empty());

    for index in 0..MAX_ACTIVE_COOLDOWNS {
        let g = CooldownGroup::Named(rid(&format!("mornlea:g{index}")));
        cooldowns.add(g, 5).unwrap();
    }
    assert_eq!(
        cooldowns.add(CooldownGroup::Named(rid("mornlea:overflow")), 5),
        Err(DomainError::BatchTooLarge)
    );
}
