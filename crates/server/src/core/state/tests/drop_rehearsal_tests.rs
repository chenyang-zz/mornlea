use super::*;
use domain::{BlockPos, ChunkPos, FiniteVec3, HostileId, chunk_block_index};
use storage::{DropSlot, ItemStack};

fn stack(item: u16, count: u8) -> ItemStack {
    ItemStack {
        components: None,
        item,
        count,
        durability: 0,
    }
}

fn batch(stacks: Vec<ItemStack>) -> DropBatch {
    DropBatch::try_new(
        DropSource::Death {
            actor: ActorKey::Hostile(HostileId::try_new(1).unwrap()),
            tick: 0,
        },
        Dimension::OVERWORLD,
        FiniteVec3::try_new([0.5, 1.5, 0.5]).unwrap(),
        stacks,
        40,
    )
    .unwrap()
}

#[test]
fn failed_merge_and_split_leave_cumulative_scratch_and_base_unchanged() {
    let key = ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(0, 0),
    };
    let mut slots = std::array::from_fn(|_| DropSlot::default());
    for (index, slot) in slots.iter_mut().take(31).enumerate() {
        *slot = DropSlot {
            generation: index as u32 + 1,
            active: true,
            stack: stack(1, 64),
            block_index: chunk_block_index(BlockPos::new(0, 70, 0)),
            age_ticks: 100,
            pickup_delay_ticks: 2,
        };
    }
    slots[0].stack = stack(3, 62);
    slots[0].block_index = chunk_block_index(BlockPos::new(0, 1, 0));
    slots[31].generation = 40;
    let base = BTreeMap::from([(key, DropState::new(key, slots.clone()))]);
    let ready = BTreeMap::new();
    let mut rehearsal = DropRehearsal {
        acquisition: None,
        drops: &base,
        ready: &ready,
        pending: BTreeMap::new(),
    };
    rehearsal.try_insert(&batch(vec![stack(3, 1)])).unwrap();
    let accepted = rehearsal.pending[&key].slots.clone();
    let accepted_records = rehearsal.pending[&key].records().to_vec();
    assert_eq!(
        rehearsal.try_insert(&batch(vec![stack(3, 2), stack(4, 1)])),
        Err(RuleReject::Wire(RejectReason::DropCapacity)),
    );
    assert_eq!(rehearsal.pending[&key].slots, accepted);
    assert_eq!(rehearsal.pending[&key].records(), accepted_records);
    assert!(rehearsal.pending[&key].dirty);
    rehearsal.try_insert(&batch(vec![stack(4, 1)])).unwrap();
    let final_slots = &rehearsal.pending[&key].slots;
    assert_eq!(final_slots[0].stack, stack(3, 63));
    assert_eq!(final_slots[0].age_ticks, 0);
    assert_eq!(final_slots[31].generation, 41);
    assert_eq!(final_slots[31].stack, stack(4, 1));
    assert_eq!(final_slots[31].age_ticks, 0);
    assert_eq!(base[&key].slots, slots);
    assert!(!base[&key].dirty);
    assert_eq!(rehearsal.pending.len(), 1);
}
