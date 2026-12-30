use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use crate::native::contracts::light::{
    LIGHT_MAX_Y, LightOpticalCell, LightOpticalTable, LightSection, LightWorldAccess, RelightSlot,
};

use super::{ALL_DIRS_U8, DIR_DOWN_U8, DIR_UP_U8, section_cell_index, section_index};

const SLOT_NONE: u32 = u32::MAX;
const UNIFORM_UNKNOWN: u8 = 0xFE;
const UNIFORM_MIXED: u8 = 0xFF;

pub(super) struct RelightSession<'w, 's, W: LightWorldAccess + ?Sized> {
    pub(super) world: &'w mut W,
    slots: &'s mut Vec<RelightSlot>,
    index: &'s mut HashMap<(i32, usize, i32), u32>,
    last: ((i32, usize, i32), u32),
}

impl<W: LightWorldAccess + ?Sized> Drop for RelightSession<'_, '_, W> {
    fn drop(&mut self) {
        self.slots.clear();
        self.index.clear();
    }
}

impl<'w, 's, W: LightWorldAccess + ?Sized> RelightSession<'w, 's, W> {
    pub(super) fn new(
        world: &'w mut W,
        slots: &'s mut Vec<RelightSlot>,
        index: &'s mut HashMap<(i32, usize, i32), u32>,
    ) -> Self {
        slots.clear();
        index.clear();
        Self {
            world,
            slots,
            index,
            last: ((i32::MIN, usize::MAX, i32::MIN), SLOT_NONE),
        }
    }

    #[inline(always)]
    pub(super) fn slot(&mut self, x: i32, y: i32, z: i32) -> Option<usize> {
        let s = section_index(y)?;
        let key = (x >> 4, s, z >> 4);
        if self.last.0 != key {
            self.last = (key, self.load(key));
        }
        (self.last.1 != SLOT_NONE).then_some(self.last.1 as usize)
    }

    fn load(&mut self, key: (i32, usize, i32)) -> u32 {
        if let Some(&slot) = self.index.get(&key) {
            return slot;
        }
        let slot = match self.world.chunk_light(key.0, key.2) {
            Some(col) => {
                self.slots.push(RelightSlot {
                    key,
                    base: Arc::clone(col.section(key.1)),
                    dirty: None,
                    has_emitters: 0,
                    uniform_opt: UNIFORM_UNKNOWN,
                });
                (self.slots.len() - 1) as u32
            }
            None => SLOT_NONE,
        };
        self.index.insert(key, slot);
        slot
    }

    #[inline(always)]
    pub(super) fn level_at(&self, slot_idx: usize, sky: bool, cell: usize) -> u8 {
        let slot = &self.slots[slot_idx];
        let packed = match &slot.dirty {
            Some(values) => values[cell],
            None => slot.base.packed(cell),
        };
        if sky { packed >> 4 } else { packed & 0x0F }
    }

    #[inline(always)]
    pub(super) fn set_level_at(&mut self, slot_idx: usize, sky: bool, cell: usize, value: u8) {
        let slot = &mut self.slots[slot_idx];
        let values = slot.dirty.get_or_insert_with(|| slot.base.to_array());
        let old = values[cell];
        values[cell] = if sky {
            (old & 0x0F) | (value << 4)
        } else {
            (old & 0xF0) | value
        };
    }

    #[inline]
    pub(super) fn may_emit(&mut self, slot_idx: usize) -> bool {
        let slot = &mut self.slots[slot_idx];
        if slot.has_emitters == 0 {
            let (cx, s, cz) = slot.key;
            slot.has_emitters = if self.world.section_has_emitters(cx, cz, s) {
                2
            } else {
                1
            };
        }
        slot.has_emitters == 2
    }

    #[inline]
    pub(super) fn optical_at(
        &mut self,
        slot_idx: usize,
        cell: usize,
        table: &LightOpticalTable,
    ) -> LightOpticalCell {
        let slot = &mut self.slots[slot_idx];
        let cached = slot.uniform_opt;
        if cached < UNIFORM_UNKNOWN {
            return LightOpticalCell::from_raw(cached);
        }
        let (cx, s, cz) = slot.key;
        if cached == UNIFORM_UNKNOWN {
            if let Some(block) = self.world.section_uniform_block(cx, cz, s) {
                let opt = table.get(block);
                slot.uniform_opt = opt.raw();
                return opt;
            }
            slot.uniform_opt = UNIFORM_MIXED;
        }
        table.get(self.world.block_at(cx, cz, s, cell))
    }

    pub(super) fn finish(self) {
        for slot in self.slots.drain(..) {
            let Some(values) = slot.dirty else {
                continue;
            };
            let new_sec = LightSection::from_array(values);
            if *slot.base == new_sec {
                continue;
            }
            drop(slot.base);
            let (cx, s, cz) = slot.key;
            if let Some(col) = self.world.chunk_light_mut(cx, cz) {
                col.set_section(s, Arc::new(new_sec));
            }
        }
    }
}

pub(super) fn run_decrease_bfs<W: LightWorldAccess + ?Sized>(
    session: &mut RelightSession<'_, '_, W>,
    sky: bool,
    decrease: &mut VecDeque<([i32; 3], u8)>,
    cleared: &mut Vec<[i32; 3]>,
    increase: &mut [Vec<([i32; 3], u8)>; 14],
) {
    while let Some((p, from)) = decrease.pop_front() {
        let Some(from_slot) = session.slot(p[0], p[1], p[2]) else {
            continue;
        };
        let from_cell = section_cell_index(p[0], p[1], p[2]);
        let (lx, ly, lz) = (from_cell & 15, from_cell >> 8, (from_cell >> 4) & 15);
        let clear_sky_down = sky && from == 15;

        macro_rules! step_dec {
            ($d:expr, $q:expr, $same_sec:expr, $same_cell:expr, $is_down:expr) => {{
                let q = $q;
                let resolved = if $same_sec {
                    Some((from_slot, $same_cell))
                } else {
                    session
                        .slot(q[0], q[1], q[2])
                        .map(|s| (s, section_cell_index(q[0], q[1], q[2])))
                };
                if let Some((to_slot, to_cell)) = resolved {
                    let l = session.level_at(to_slot, sky, to_cell);
                    if l != 0 {
                        if l < from || ($is_down && clear_sky_down && l == 15) {
                            session.set_level_at(to_slot, sky, to_cell, 0);
                            cleared.push(q);
                            decrease.push_back((q, l));
                        } else if l > 1 {
                            increase[(l - 2) as usize].push((q, 1u8 << ($d ^ 1)));
                        }
                    }
                }
            }};
        }

        step_dec!(0, [p[0], p[1] - 1, p[2]], ly > 0, from_cell - 256, true);
        step_dec!(1, [p[0], p[1] + 1, p[2]], ly < 15, from_cell + 256, false);
        if lz > 0 || p[2] > i32::MIN {
            step_dec!(2, [p[0], p[1], p[2] - 1], lz > 0, from_cell - 16, false);
        }
        if lz < 15 || p[2] < i32::MAX {
            step_dec!(3, [p[0], p[1], p[2] + 1], lz < 15, from_cell + 16, false);
        }
        if lx > 0 || p[0] > i32::MIN {
            step_dec!(4, [p[0] - 1, p[1], p[2]], lx > 0, from_cell - 1, false);
        }
        if lx < 15 || p[0] < i32::MAX {
            step_dec!(5, [p[0] + 1, p[1], p[2]], lx < 15, from_cell + 1, false);
        }
    }
}

pub(super) fn reseed_cleared_block<W: LightWorldAccess + ?Sized>(
    session: &mut RelightSession<'_, '_, W>,
    table: &LightOpticalTable,
    cleared: &[[i32; 3]],
    increase: &mut [Vec<([i32; 3], u8)>; 14],
) {
    for &p in cleared {
        let Some(slot_idx) = session.slot(p[0], p[1], p[2]) else {
            continue;
        };
        if !session.may_emit(slot_idx) {
            continue;
        }
        let cell = section_cell_index(p[0], p[1], p[2]);
        let em = session.optical_at(slot_idx, cell, table).emission();
        if em > session.level_at(slot_idx, false, cell) {
            session.set_level_at(slot_idx, false, cell, em);
            if em > 1 {
                increase[(em - 2) as usize].push((p, ALL_DIRS_U8));
            }
        }
    }
}

pub(super) fn reseed_cleared_sky<W: LightWorldAccess + ?Sized>(
    session: &mut RelightSession<'_, '_, W>,
    table: &LightOpticalTable,
    cleared: &[[i32; 3]],
    increase: &mut [Vec<([i32; 3], u8)>; 14],
) {
    let mut last_xz = (i32::MIN, i32::MIN);
    let mut last_source = LIGHT_MAX_Y;
    for &p in cleared {
        let source = if (p[0], p[2]) == last_xz {
            last_source
        } else {
            let s = session
                .world
                .chunk_light(p[0] >> 4, p[2] >> 4)
                .map_or(LIGHT_MAX_Y, |c| {
                    i32::from(c.sky_source((p[0] & 15) as usize, (p[2] & 15) as usize))
                });
            last_xz = (p[0], p[2]);
            last_source = s;
            s
        };
        if p[1] >= source {
            let Some(slot_idx) = session.slot(p[0], p[1], p[2]) else {
                continue;
            };
            let cell = section_cell_index(p[0], p[1], p[2]);
            if session.level_at(slot_idx, true, cell) < 15 {
                session.set_level_at(slot_idx, true, cell, 15);
                let dirs = if p[1] > source {
                    ALL_DIRS_U8 & !(DIR_UP_U8 | DIR_DOWN_U8)
                } else {
                    ALL_DIRS_U8 & !DIR_UP_U8
                };
                increase[13].push((p, dirs));
            }
        } else if p[1] == LIGHT_MAX_Y - 1 && source == LIGHT_MAX_Y {
            let Some(slot_idx) = session.slot(p[0], p[1], p[2]) else {
                continue;
            };
            let cell = section_cell_index(p[0], p[1], p[2]);
            if !session.optical_at(slot_idx, cell, table).is_opaque()
                && session.level_at(slot_idx, true, cell) < 14
            {
                session.set_level_at(slot_idx, true, cell, 14);
                increase[12].push((p, ALL_DIRS_U8 & !DIR_UP_U8));
            }
        }
    }
}

pub(super) fn run_increase_bfs<W: LightWorldAccess + ?Sized>(
    session: &mut RelightSession<'_, '_, W>,
    table: &LightOpticalTable,
    sky: bool,
    increase: &mut [Vec<([i32; 3], u8)>; 14],
) {
    for b in (0..14).rev() {
        let level = (b + 2) as u8;
        let min_threshold = level - 1;
        let (lower, rest) = increase.split_at_mut(b);
        for &(p, dirs) in &rest[0] {
            let Some(from_slot) = session.slot(p[0], p[1], p[2]) else {
                continue;
            };
            let from_cell = section_cell_index(p[0], p[1], p[2]);
            if session.level_at(from_slot, sky, from_cell) != level {
                continue;
            }
            let (lx, ly, lz) = (from_cell & 15, from_cell >> 8, (from_cell >> 4) & 15);

            macro_rules! step_inc {
                ($d:expr, $q:expr, $same_sec:expr, $same_cell:expr) => {{
                    if dirs & (1u8 << $d) != 0 {
                        let q = $q;
                        let resolved = if $same_sec {
                            Some((from_slot, $same_cell))
                        } else {
                            session
                                .slot(q[0], q[1], q[2])
                                .map(|s| (s, section_cell_index(q[0], q[1], q[2])))
                        };
                        if let Some((to_slot, to_cell)) = resolved {
                            let cur = session.level_at(to_slot, sky, to_cell);
                            if cur < min_threshold {
                                let opt = session.optical_at(to_slot, to_cell, table);
                                if !opt.is_opaque() {
                                    let cost = if sky { 1 } else { opt.block_step_cost() };
                                    if level > cur + cost {
                                        let next = level - cost;
                                        session.set_level_at(to_slot, sky, to_cell, next);
                                        if next > 1 {
                                            lower[(next - 2) as usize]
                                                .push((q, ALL_DIRS_U8 & !(1u8 << ($d ^ 1))));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }};
            }

            step_inc!(0, [p[0], p[1] - 1, p[2]], ly > 0, from_cell - 256);
            step_inc!(1, [p[0], p[1] + 1, p[2]], ly < 15, from_cell + 256);
            if lz > 0 || p[2] > i32::MIN {
                step_inc!(2, [p[0], p[1], p[2] - 1], lz > 0, from_cell - 16);
            }
            if lz < 15 || p[2] < i32::MAX {
                step_inc!(3, [p[0], p[1], p[2] + 1], lz < 15, from_cell + 16);
            }
            if lx > 0 || p[0] > i32::MIN {
                step_inc!(4, [p[0] - 1, p[1], p[2]], lx > 0, from_cell - 1);
            }
            if lx < 15 || p[0] < i32::MAX {
                step_inc!(5, [p[0] + 1, p[1], p[2]], lx < 15, from_cell + 1);
            }
        }
        rest[0].clear();
    }
}
