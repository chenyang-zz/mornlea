use super::*;

/// Orders two heap entries by `(f, insertion-ordinal)`: lower key first,
/// earlier emission winning every tie, exactly like the oracle pop order.
pub(super) fn heap_less(space: &SearchSpace, a: usize, b: usize) -> bool {
    if space.key[a] != space.key[b] {
        return space.key[a] < space.key[b];
    }
    space.ordinal[a] < space.ordinal[b]
}

/// Moves the entry at `slot` toward the root while the heap order is
/// violated; used for both insertion and decrease-key updates.
pub(super) fn sift_up(space: &mut SearchSpace, mut slot: usize) {
    while slot > 0 {
        let parent = (slot - 1) / 2;
        if heap_less(space, space.heap[slot], space.heap[parent]) {
            space.heap.swap(slot, parent);
            space.position[space.heap[slot]] = slot;
            space.position[space.heap[parent]] = parent;
            slot = parent;
        } else {
            break;
        }
    }
}

/// Removes and returns the minimum heap entry, or `None` when empty.
pub(super) fn heap_pop(space: &mut SearchSpace) -> Option<usize> {
    let top = *space.heap.first()?;
    let last = space.heap.pop().expect("nonempty heap has a last entry");
    if !space.heap.is_empty() {
        space.heap[0] = last;
        space.position[last] = 0;
        let mut slot = 0;
        loop {
            let left = slot * 2 + 1;
            let right = slot * 2 + 2;
            let mut smallest = slot;
            if left < space.heap.len() && heap_less(space, space.heap[left], space.heap[smallest]) {
                smallest = left;
            }
            if right < space.heap.len() && heap_less(space, space.heap[right], space.heap[smallest])
            {
                smallest = right;
            }
            if smallest == slot {
                break;
            }
            space.heap.swap(slot, smallest);
            space.position[space.heap[slot]] = slot;
            space.position[space.heap[smallest]] = smallest;
            slot = smallest;
        }
    }
    space.position[top] = usize::MAX;
    Some(top)
}

/// Queues a fresh address with its cost, parent and next insertion ordinal.
pub(super) fn heap_insert(
    space: &mut SearchSpace,
    grid: &PathGrid,
    goal: PathCell,
    index: usize,
    cost: u32,
    parent: usize,
) -> Result<(), PathError> {
    space.touch(index);
    space.cost[index] = cost;
    space.parent[index] = parent;
    space.state[index] = CellState::Open;
    space.ordinal[index] = space.insertions;
    space.insertions = space
        .insertions
        .checked_add(1)
        .ok_or(PathError::Allocation)?;
    space.key[index] = key_of(space, grid, goal, index).ok_or(PathError::Allocation)?;
    space.heap.push(index);
    let slot = space.heap.len() - 1;
    space.position[index] = slot;
    sift_up(space, slot);
    Ok(())
}

/// Lowers the cost and parent of a queued address, retaining its original
/// insertion ordinal so earlier emission keeps winning later ties.
pub(super) fn heap_decrease(
    space: &mut SearchSpace,
    grid: &PathGrid,
    goal: PathCell,
    index: usize,
    cost: u32,
    parent: usize,
) -> Result<(), PathError> {
    space.cost[index] = cost;
    space.parent[index] = parent;
    space.key[index] = key_of(space, grid, goal, index).ok_or(PathError::Allocation)?;
    let slot = space.position[index];
    sift_up(space, slot);
    Ok(())
}
