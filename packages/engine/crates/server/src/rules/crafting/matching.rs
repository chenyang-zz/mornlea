use super::*;

/// Effective grid edge length for one crafting size: a personal grid is 2x2
/// and a bench 3x3 (`CraftingGridSizePersonal` / `CraftingGridSizeWorkbench`
/// in `packages/server/sim/entity/crafting.go`).
pub(crate) fn grid_extent(size: CraftingSize) -> u8 {
    match size {
        CraftingSize::Personal => 2,
        CraftingSize::Workbench => 3,
    }
}
/// Collapses count-zero residue into empty cells and refuses residue beyond
/// the effective size, the shared normalization of `MatchCraftingGrid` and
/// `ConsumeRecipe`: a personal grid keeps its extended cells empty, so a
/// shrunken grid cannot keep matching over stale content.
pub(super) fn normalized_cells(
    size: u8,
    slots: &[ItemStack; CRAFTING_GRID_SLOTS],
) -> Option<[u16; CRAFTING_GRID_SLOTS]> {
    let mut cells = [ITEM_NONE; CRAFTING_GRID_SLOTS];
    for index in 0..CRAFTING_GRID_SLOTS {
        if slots[index].count > 0 {
            cells[index] = slots[index].item;
        }
        if index >= usize::from(size) * usize::from(size) && cells[index] != ITEM_NONE {
            return None;
        }
    }
    Some(cells)
}
/// The non-empty bounding box of one normalized grid at stride `size`; an
/// all-empty grid has no match (`trimPattern` in
/// `packages/shared/core/recipe.go`).
pub(super) fn trimmed_box(
    size: u8,
    cells: &[u16; CRAFTING_GRID_SLOTS],
) -> Option<(usize, usize, usize, usize)> {
    let mut min_x = usize::MAX;
    let mut min_y = usize::MAX;
    let mut max_x = 0;
    let mut max_y = 0;
    let mut found = false;
    for y in 0..usize::from(size) {
        for x in 0..usize::from(size) {
            if cells[y * usize::from(size) + x] == ITEM_NONE {
                continue;
            }
            found = true;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    if !found {
        return None;
    }
    Some((min_x, min_y, max_x - min_x + 1, max_y - min_y + 1))
}
/// Compares one already-trimmed grid against a pattern at the bounding-box
/// origin, reversing the pattern columns for the horizontal mirror attempt
/// (`matchesPattern` in `packages/shared/core/recipe.go`).
pub(super) fn covers(
    size: u8,
    cells: &[u16; CRAFTING_GRID_SLOTS],
    pattern: &RecipePattern,
    origin_x: usize,
    origin_y: usize,
    mirror: bool,
) -> bool {
    for y in 0..pattern.height {
        for x in 0..pattern.width {
            let pattern_x = if mirror { pattern.width - 1 - x } else { x };
            let material = pattern.cells[y * 3 + pattern_x];
            if material != cells[(origin_y + y) * usize::from(size) + origin_x + x] {
                return false;
            }
        }
    }
    true
}
/// Matches one grid against the fixed registry and returns the hit with its
/// complete output (`MatchCraftingGrid` in
/// `packages/shared/core/recipe.go`): size 2 or 3 only, residue outside the
/// effective cells refuses, the trim keeps interior holes, recipes compare
/// in ascending order, and the mirror retries once only where the flag
/// allows it. Rotations and vertical flips are never in the semantics.
/// This is the frozen recipe matcher shared by the take provider and the
/// crafting publication.
pub(crate) enum CraftMatch {
    Shaped { index: usize, output: ItemStack },
    Repair { output: ItemStack },
}

impl CraftMatch {
    pub(crate) fn output(self) -> ItemStack {
        match self {
            Self::Shaped { output, .. } | Self::Repair { output } => output,
        }
    }
}

pub(crate) fn match_repair(
    size: u8,
    slots: &[ItemStack; CRAFTING_GRID_SLOTS],
) -> Option<([usize; 2], ItemStack)> {
    if size != 2 && size != 3 {
        return None;
    }
    let extent = usize::from(size) * usize::from(size);
    let mut found = [0usize; 2];
    let mut count = 0usize;
    for (index, stack) in slots.iter().enumerate() {
        if stack.item == ITEM_NONE || stack.count == 0 {
            continue;
        }
        if index >= extent || count >= 2 {
            return None;
        }
        found[count] = index;
        count += 1;
    }
    if count != 2 {
        return None;
    }
    let first = slots[found[0]];
    let second = slots[found[1]];
    if first.item != second.item || first.count != 1 || second.count != 1 {
        return None;
    }
    let max = domain::durability_max(first.item)?;
    let d1 = u32::from(first.durability).min(u32::from(max));
    let d2 = u32::from(second.durability).min(u32::from(max));
    let bonus = u32::from(max) * 5 / 100;
    let durability = (d1 + d2 + bonus).min(u32::from(max)) as u16;
    if durability == 0 {
        return None;
    }
    Some((
        found,
        ItemStack {
            item: first.item,
            count: 1,
            durability,
        },
    ))
}

pub(crate) fn match_grid_any(
    size: u8,
    slots: &[ItemStack; CRAFTING_GRID_SLOTS],
) -> Option<CraftMatch> {
    if let Some((index, output)) = match_grid(size, slots) {
        return Some(CraftMatch::Shaped { index, output });
    }
    match_repair(size, slots).map(|(_, output)| CraftMatch::Repair { output })
}

pub(crate) fn consume_grid_any(
    size: u8,
    slots: &[ItemStack; CRAFTING_GRID_SLOTS],
) -> Option<([ItemStack; CRAFTING_GRID_SLOTS], ItemStack)> {
    match match_grid_any(size, slots)? {
        CraftMatch::Shaped { index, output } => {
            let next = consume_grid(size, slots, &RECIPES[index])?;
            Some((next, output))
        }
        CraftMatch::Repair { output } => {
            let ([a, b], _) = match_repair(size, slots)?;
            let mut next = *slots;
            next[a] = ItemStack::default();
            next[b] = ItemStack::default();
            Some((next, output))
        }
    }
}

pub(crate) fn match_grid(
    size: u8,
    slots: &[ItemStack; CRAFTING_GRID_SLOTS],
) -> Option<(usize, ItemStack)> {
    if size != 2 && size != 3 {
        return None;
    }
    let cells = normalized_cells(size, slots)?;
    let (origin_x, origin_y, width, height) = trimmed_box(size, &cells)?;
    for (index, pattern) in RECIPES.iter().enumerate() {
        if pattern.width != width || pattern.height != height {
            continue;
        }
        if covers(size, &cells, pattern, origin_x, origin_y, false)
            || (pattern.mirror && covers(size, &cells, pattern, origin_x, origin_y, true))
        {
            return Some((index, pattern.output));
        }
    }
    None
}
/// Decrements every pattern-covered cell of one candidate copy by exactly
/// one, the single-alignment form of `consumeAligned` in
/// `packages/shared/core/inventory.go`. The consume pass is stricter than
/// the match: a pattern hole must hold a true zero stack, a covered cell
/// must hold the material with a positive count, and a durability item is
/// never an ingredient (`ConsumeRecipe`: nonzero-durability items never
/// settle as shape material). Any failed cell abandons the whole attempt.
pub(super) fn consume_aligned(
    candidate: &mut [ItemStack; CRAFTING_GRID_SLOTS],
    size: u8,
    pattern: &RecipePattern,
    origin_x: usize,
    origin_y: usize,
    mirror: bool,
) -> bool {
    for y in 0..pattern.height {
        for x in 0..pattern.width {
            let pattern_x = if mirror { pattern.width - 1 - x } else { x };
            let material = pattern.cells[y * 3 + pattern_x];
            let index = (origin_y + y) * usize::from(size) + origin_x + x;
            let mut stack = candidate[index];
            if material == ITEM_NONE {
                if stack.item != ITEM_NONE || stack.count != 0 {
                    return false;
                }
                continue;
            }
            if stack.item != material
                || stack.count == 0
                || domain::durability_max(stack.item).is_some()
            {
                return false;
            }
            stack.count -= 1;
            candidate[index] = if stack.count == 0 {
                ItemStack::default()
            } else {
                stack
            };
        }
    }
    true
}
/// Consumes one matched shape on a copy of the grid and returns the consumed
/// grid (`ConsumeRecipe` in `packages/shared/core/inventory.go`): the same
/// normalization and alignment as the match, one decrement per covered cell,
/// and the mirror retry in the same order the match ran. Failure returns
/// nothing and leaves the caller's grid untouched.
pub(super) fn consume_grid(
    size: u8,
    slots: &[ItemStack; CRAFTING_GRID_SLOTS],
    pattern: &RecipePattern,
) -> Option<[ItemStack; CRAFTING_GRID_SLOTS]> {
    if size != 2 && size != 3 {
        return None;
    }
    let cells = normalized_cells(size, slots)?;
    let (origin_x, origin_y, width, height) = trimmed_box(size, &cells)?;
    if pattern.width != width || pattern.height != height {
        return None;
    }
    let attempts = usize::from(pattern.mirror) + 1;
    for attempt in 0..attempts {
        let mut candidate = *slots;
        if consume_aligned(
            &mut candidate,
            size,
            pattern,
            origin_x,
            origin_y,
            attempt == 1,
        ) {
            return Some(candidate);
        }
    }
    None
}
