use std::ops::Range;

use storage::StorageKind;

use super::ReadyChunk;

impl ReadyChunk {
    pub(crate) fn fill_box_y_fast(
        &self,
        origin: [i32; 3],
        size: [u32; 3],
        wx_range: Range<i64>,
        wy_range: Range<i64>,
        wz_range: Range<i64>,
        dst: &mut [u16],
    ) {
        if wx_range.is_empty() || wy_range.is_empty() || wz_range.is_empty() {
            return;
        }
        let ox = i64::from(origin[0]);
        let oy = i64::from(origin[1]);
        let oz = i64::from(origin[2]);
        let size_y = size[1] as usize;
        let size_z = size[2] as usize;
        let first_sec = ((wy_range.start + 64) >> 4) as usize;
        let last_sec = ((wy_range.end - 1 + 64) >> 4) as usize;
        for sec in first_sec..=last_sec {
            let sec_y_lo = (sec as i64) * 16 - 64;
            let sy_lo = wy_range.start.max(sec_y_lo);
            let sy_hi = wy_range.end.min(sec_y_lo + 16);
            let ly_lo = (sy_lo - oy) as usize;
            let ly_hi = (sy_hi - oy) as usize;
            if self.pages.is_none() {
                let section = &self.base.sections[sec];
                match section.kind {
                    StorageKind::Single => {
                        let block = section.single;
                        for wx in wx_range.clone() {
                            let x_base = ((wx - ox) as usize) * size_z;
                            for wz in wz_range.clone() {
                                let col = (x_base + (wz - oz) as usize) * size_y;
                                dst[col + ly_lo..col + ly_hi].fill(block);
                            }
                        }
                    }
                    StorageKind::Indexed | StorageKind::Direct => {
                        let bits = usize::from(section.bits);
                        let per_word = 64 / bits;
                        let mask = (1u64 << bits) - 1;
                        let indexed = section.kind == StorageKind::Indexed;
                        let packed = &section.packed;
                        let palette = &section.palette;
                        for wx in wx_range.clone() {
                            let x_base = ((wx - ox) as usize) * size_z;
                            let cx = (wx & 15) as usize;
                            for wz in wz_range.clone() {
                                let cz_cx = ((wz & 15) as usize) * 16 + cx;
                                let col = (x_base + (wz - oz) as usize) * size_y;
                                for wy in sy_lo..sy_hi {
                                    let sec_idx = ((wy - sec_y_lo) as usize) * 256 + cz_cx;
                                    let raw = ((packed[sec_idx / per_word]
                                        >> ((sec_idx % per_word) * bits))
                                        & mask)
                                        as u16;
                                    let block = if indexed {
                                        palette[usize::from(raw)]
                                    } else {
                                        raw
                                    };
                                    dst[col + (wy - oy) as usize] = block;
                                }
                            }
                        }
                    }
                }
            } else {
                let sec_base = sec * 4096;
                for wx in wx_range.clone() {
                    let x_base = ((wx - ox) as usize) * size_z;
                    let cx = (wx & 15) as usize;
                    for wz in wz_range.clone() {
                        let cz_cx = ((wz & 15) as usize) * 16 + cx;
                        let col = (x_base + (wz - oz) as usize) * size_y;
                        for wy in sy_lo..sy_hi {
                            let idx = sec_base + ((wy - sec_y_lo) as usize) * 256 + cz_cx;
                            dst[col + (wy - oy) as usize] = self.block_index(idx);
                        }
                    }
                }
            }
        }
    }
}
