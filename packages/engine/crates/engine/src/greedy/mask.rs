use super::QuadStage;
use super::face_from_u8;
use crate::quad::Quad;

pub(super) struct SliceMask {
    keys: [u32; 256],
    corners: [[u8; 4]; 256],
    row_used: [u16; 16],
    non_mergeable: [u16; 16],
}

impl SliceMask {
    pub(super) fn new() -> Self {
        Self {
            keys: [0; 256],
            corners: [[0; 4]; 256],
            row_used: [0; 16],
            non_mergeable: [0; 16],
        }
    }

    #[inline]
    pub(super) fn clear(&mut self) {
        self.row_used = [0; 16];
        self.non_mergeable = [0; 16];
    }

    #[inline]
    pub(super) fn set(
        &mut self,
        vi: usize,
        ui: usize,
        key: u32,
        non_merge: bool,
        corners: [u8; 4],
    ) {
        let bit = 1_u16 << ui;
        let idx = vi * 16 + ui;
        self.row_used[vi] |= bit;
        self.keys[idx] = key;
        if non_merge {
            self.non_mergeable[vi] |= bit;
            self.corners[idx] = corners;
        }
    }

    pub(super) fn flush<const FACE: u8, S: QuadStage>(
        &mut self,
        slice: u8,
        stage: &mut S,
    ) -> Result<(), S::Error> {
        let face = face_from_u8(FACE);
        for vi in 0..16 {
            while self.row_used[vi] != 0 {
                let ui = self.row_used[vi].trailing_zeros() as usize;
                let bit = 1_u16 << ui;
                let idx = vi * 16 + ui;
                let key = self.keys[idx];
                let mut width = 1_usize;
                let mut height = 1_usize;
                let corners = if self.non_mergeable[vi] & bit != 0 {
                    self.row_used[vi] &= !bit;
                    self.corners[idx]
                } else {
                    let mergeable = self.row_used[vi] & !self.non_mergeable[vi];
                    while ui + width < 16
                        && mergeable & (1_u16 << (ui + width)) != 0
                        && self.keys[idx + width] == key
                    {
                        width += 1;
                    }
                    let span_mask = (((1_u32 << width) - 1) << ui) as u16;
                    'grow: while vi + height < 16 {
                        let row_idx = vi + height;
                        let row_mergeable = self.row_used[row_idx] & !self.non_mergeable[row_idx];
                        if (row_mergeable & span_mask) != span_mask {
                            break;
                        }
                        let row_base = row_idx * 16 + ui;
                        for offset in 0..width {
                            if self.keys[row_base + offset] != key {
                                break 'grow;
                            }
                        }
                        height += 1;
                    }
                    for dv in 0..height {
                        self.row_used[vi + dv] &= !span_mask;
                    }
                    [0; 4]
                };
                let (x, y, z) = match FACE {
                    0 | 1 => (slice, ui as u8, vi as u8),
                    2 | 3 => (vi as u8, slice, ui as u8),
                    _ => (ui as u8, vi as u8, slice),
                };
                stage.push(Quad {
                    x,
                    y,
                    z,
                    w: width as u8,
                    h: height as u8,
                    face,
                    material: key as u16,
                    ao: (key >> 16) as u8,
                    light: (key >> 24) as u8,
                    corners,
                    back: false,
                })?;
            }
        }
        Ok(())
    }
}
