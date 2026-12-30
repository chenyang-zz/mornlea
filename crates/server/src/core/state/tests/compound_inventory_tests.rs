use super::*;
use crate::core::mutation::resolve_place as resolve_player_placement;
use domain::{BlockPos, ChunkPos, LookAngles, PlacementIntent, Season, WorldStateParts};
use protocol::{LoginStart, admit_login};
use storage::ItemStack;

fn world() -> WorldState {
    WorldState::try_new(WorldStateParts {
        day_phase_offset: 0,
        world_time_ticks: 0,
        weather: Weather::Clear,
        season: Season::Spring,
        season_progress: 0,
        temperature: 0,
    })
    .unwrap()
}

#[test]
fn mixed_resolved_placement_and_inventory_chain_is_atomic() {
    for ordinary_first in [false, true] {
        for stale in [false, true] {
            let mut authority = AuthorityState::try_new(
                ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
                7,
            )
            .unwrap();
            let player =
                PlayerId::try_from_bytes([1, 0, 0, 0, 0, 0, 64, 0, 128, 0, 0, 0, 0, 0, 0, 1])
                    .unwrap();
            let start = LoginStart::new(player, "Compound", 8).unwrap();
            let inbound = LoginStart::decode_inbound(&start.encode().unwrap()).unwrap();
            let session = authority
                .admit(admit_login(inbound).unwrap(), TransportKind::Memory)
                .unwrap();
            let actor = ActorKey::Player(session);
            let mut save = canonical_player(player, "Compound").unwrap();
            save.current.position = [0.5, 64.0, 0.5];
            save.yaw = std::f32::consts::PI;
            save.inventory.hotbar.slots[0] = ItemStack {
                components: None,
                item: 2,
                count: 2,
                durability: 0,
            };
            let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
            ctx.stage_login(seed_player(session, &save).unwrap());
            ctx.stage(RuleEffect::Environment(EnvironmentState {
                seed: 7,
                next_tick: 0,
                world_time: 0,
                day_phase_offset: 0,
                season_offset: 0,
                weather: Weather::Clear,
                weather_remaining: 0,
                difficulty: 0,
                tunables: RuleTunables::source_defaults(),
            }))
            .unwrap();
            let key = ChunkKey {
                dimension: Dimension::OVERWORLD,
                pos: ChunkPos::new(0, 0),
            };
            for (z, block) in [(0, 0), (1, 0), (2, 2)] {
                ctx.preload_block(
                    BlockObservation::try_new(key, 1, 1, BlockPos::new(0, 65, z), block).unwrap(),
                );
            }
            let before = ctx.read().inventory(actor).unwrap().clone();
            let mut middle = before.clone();
            middle.slots[0].count = 1;
            let mut after = middle.clone();
            after.slots[0] = ItemStack::EMPTY;
            if ordinary_first && !stale {
                ctx.preload_inventory(actor, middle.clone());
            }
            let intent = PlacementIntent::try_new(
                LookAngles::try_new(std::f32::consts::PI, 0.0).unwrap(),
                0,
            )
            .unwrap();
            let resolved = resolve_player_placement(actor, &intent, &ctx.read()).unwrap();
            ctx.preload_inventory(actor, before.clone());
            let block_effect = RuleEffect::Blocks(resolved.into_txn());
            let inventory_effect = if ordinary_first {
                RuleEffect::Inventory(
                    InventoryPatch::try_new(actor, before.clone(), middle.clone()).unwrap(),
                )
            } else {
                RuleEffect::Inventory(
                    InventoryPatch::try_new(
                        actor,
                        if stale {
                            before.clone()
                        } else {
                            middle.clone()
                        },
                        after.clone(),
                    )
                    .unwrap(),
                )
            };
            let effects = if ordinary_first {
                vec![inventory_effect, block_effect]
            } else {
                vec![block_effect, inventory_effect]
            };
            let snapshot = ctx.snapshot_state(world());
            let blocks = ctx.blocks.clone();
            let changed = ctx.changed_blocks();
            let result = ctx.stage(RuleEffect::Compound(effects));
            if stale {
                assert_eq!(
                    result,
                    Err(RuleReject::StaleObservation),
                    "ordinary_first={ordinary_first}"
                );
                assert_eq!(ctx.snapshot_state(world()), snapshot);
                assert_eq!(ctx.blocks, blocks);
                assert_eq!(ctx.changed_blocks(), changed);
            } else {
                result.unwrap();
                assert_eq!(ctx.read().inventory(actor), Some(&after));
                assert_eq!(
                    ctx.read()
                        .block(Dimension::OVERWORLD, BlockPos::new(0, 65, 1)),
                    Some(3)
                );
                assert_eq!(ctx.changed_blocks().len(), 1);
            }
            assert!(ctx.read().drops(key).is_empty());
            assert!(ctx.events().is_empty());
        }
    }
}
