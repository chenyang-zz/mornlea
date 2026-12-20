use super::*;
use crate::native::contracts::pathfind::MAX_GRID_CELLS;

const INDEX_BITS: u32 = 17;
const ORDINAL_BITS: u32 = 17;
const F_SHIFT: u32 = INDEX_BITS + ORDINAL_BITS;
pub(super) const MAX_HEAP_F: u32 = (1u32 << (64 - F_SHIFT)) - 1;

const INDEX_MASK: u64 = (1u64 << INDEX_BITS) - 1;
const ORDINAL_INDEX_MASK: u64 = (1u64 << F_SHIFT) - 1;

const _: () = assert!(MAX_GRID_CELLS == (1usize << INDEX_BITS));
const _: () = assert!(F_SHIFT + 30 == 64);
const _: () = assert!(MAX_HEAP_ENTRIES <= (1usize << ORDINAL_BITS));
const _: () = assert!(MAX_EXPANSIONS * 8 < (1usize << ORDINAL_BITS));

#[inline]
fn pack_heap(f: u32, ordinal: u32, index: u32) -> u64 {
    debug_assert!((index as usize) < MAX_GRID_CELLS);
    debug_assert!((ordinal as usize) < (1usize << ORDINAL_BITS));
    (u64::from(f.min(MAX_HEAP_F)) << F_SHIFT)
        | (u64::from(ordinal) << INDEX_BITS)
        | u64::from(index)
}

#[inline]
fn entry_index(entry: u64) -> u32 {
    (entry & INDEX_MASK) as u32
}

#[inline]
pub(super) fn sift_up(space: &mut SearchSpace, mut slot: usize) {
    let entry = space.heap[slot];
    while slot > 0 {
        let parent = (slot - 1) >> 1;
        let parent_entry = space.heap[parent];
        if entry < parent_entry {
            space.heap[slot] = parent_entry;
            space.entries[entry_index(parent_entry) as usize].heap_slot = HeapSlot::from_slot(slot);
            slot = parent;
        } else {
            break;
        }
    }
    space.heap[slot] = entry;
    space.entries[entry_index(entry) as usize].heap_slot = HeapSlot::from_slot(slot);
}

#[inline]
pub(super) fn heap_pop(space: &mut SearchSpace) -> Option<u32> {
    let top = entry_index(*space.heap.first()?);
    let last = space.heap.pop().expect("nonempty heap has a last entry");
    space.entries[top as usize].heap_slot = HeapSlot::CLOSED;
    let len = space.heap.len();
    if len > 0 {
        let mut slot = 0;
        loop {
            let left = (slot << 1) + 1;
            if left >= len {
                break;
            }
            let right = left + 1;
            let smallest = if right < len && space.heap[right] < space.heap[left] {
                right
            } else {
                left
            };
            let child = space.heap[smallest];
            if child < last {
                space.heap[slot] = child;
                space.entries[entry_index(child) as usize].heap_slot = HeapSlot::from_slot(slot);
                slot = smallest;
            } else {
                break;
            }
        }
        space.heap[slot] = last;
        space.entries[entry_index(last) as usize].heap_slot = HeapSlot::from_slot(slot);
    }
    Some(top)
}

#[inline]
pub(super) fn heap_insert(space: &mut SearchSpace, index: u32, cost: u32, f: u32, parent: u32) {
    let ordinal = space.insertions;
    space.insertions = ordinal + 1;
    let slot = space.heap.len();
    space.entries[index as usize] = CellEntry {
        generation: space.current,
        cost,
        parent,
        heap_slot: HeapSlot::from_slot(slot),
    };
    space.heap.push(pack_heap(f, ordinal, index));
    sift_up(space, slot);
}

#[inline]
pub(super) fn heap_decrease(space: &mut SearchSpace, index: u32, cost: u32, f: u32, parent: u32) {
    let entry = &mut space.entries[index as usize];
    entry.cost = cost;
    entry.parent = parent;
    let slot = entry.heap_slot.as_usize();
    space.heap[slot] =
        (u64::from(f.min(MAX_HEAP_F)) << F_SHIFT) | (space.heap[slot] & ORDINAL_INDEX_MASK);
    sift_up(space, slot);
}
