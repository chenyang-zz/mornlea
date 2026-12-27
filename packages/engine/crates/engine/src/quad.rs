use crate::native::contracts::MeshQuad;

const SHIFT_X: u32 = 0;
const SHIFT_Y: u32 = 4;
const SHIFT_Z: u32 = 8;
const SHIFT_W: u32 = 12;
const SHIFT_H: u32 = 16;
const SHIFT_FACE: u32 = 20;
const SHIFT_MATERIAL: u32 = 23;
const SHIFT_AO: u32 = 39;
const SHIFT_LIGHT: u32 = 47;
/// Bit shifts for corner heights 2 and 3.
///
/// Bits 55..62 are the remaining spare bits in the 64-bit quad layout (bit 63
/// stays reserved/zero). Corner-height quads (fluids and short blocks) never
/// greedy-merge, so `w` and `h` are always 1 and bits 12..19 hold corners 0..1
/// while bits 55..62 hold corners 2..3 (four 4-bit raw heights total):
///
/// | Bits | Field |
/// |---|---|
/// | 12..15 | Corner 0 height |
/// | 16..19 | Corner 1 height |
/// | 55..58 | Corner 2 height |
/// | 59..62 | Corner 3 height |
///
/// Each packed quad remains an 8-byte `u64`.
const SHIFT_CORNER2: u32 = 55;
const SHIFT_CORNER3: u32 = 59;
/// Back-face flag bit for crossed plant quads.
///
/// Plant quads never greedy-merge (`w` and `h` are always 1) and reuse bits
/// 12..19: bit 12 stores front/back, while bits 13..19 are reserved and must
/// be zero so `pack` and `unpack` reject malformed encodings.
///
/// | Bits | Plant quad field |
/// |---|---|
/// | 12 | 0 = front, 1 = back |
/// | 13..19 | Reserved, must be 0 |
/// | 20..22 | Face: 6 = diagonal A, 7 = diagonal B |
///
/// Each packed quad remains an 8-byte `u64` with bit 63 unused.
const SHIFT_PLANT_BACK: u32 = SHIFT_W;
/// Mask over reserved bits 13..19, checked on unpack (pack never sets them).
#[cfg(test)]
const PLANT_RESERVED_MASK: u64 = (0xff << SHIFT_W) ^ (1 << SHIFT_PLANT_BACK);

/// Plant material set: `material in [FIRST, LAST] U {SHORT_GRASS, SAPLING}`.
///
/// Plant identity is determined purely by material layer rather than consuming
/// quad bits (bit 63 stays reserved) or adding a registry entry field. The
/// contiguous range `31..=54` covers 24 crop growth stages (wheat, potato, and
/// carrot, 8 stages each), plus discrete layers for short grass (`68`) and
/// saplings (`164`).
pub(crate) const PLANT_MATERIAL_FIRST: u16 = 31;
pub(crate) const PLANT_MATERIAL_LAST: u16 = 54;
pub(crate) const PLANT_MATERIAL_SHORT_GRASS: u16 = 68;
/// Sapling layer ID, allocated as a discrete entry outside the crop range.
pub(crate) const PLANT_MATERIAL_SAPLING: u16 = 164;

/// Reports whether a material layer belongs to the crossed-plant set.
pub(crate) fn plant_material(material: u16) -> bool {
    (PLANT_MATERIAL_FIRST..=PLANT_MATERIAL_LAST).contains(&material)
        || material == PLANT_MATERIAL_SHORT_GRASS
        || material == PLANT_MATERIAL_SAPLING
}

/// Full-cell raw fluid height used when fluid also occupies the cell above: `(15 + 1) / 16 = 1`.
pub(crate) const FULL_FLUID_HEIGHT: u8 = 15;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Face {
    NegX = 0,
    PosX = 1,
    NegY = 2,
    PosY = 3,
    NegZ = 4,
    PosZ = 5,
    /// First crossed-plant diagonal running horizontally from `(x, z)` to `(x + 1, z + 1)`.
    ///
    /// Uses spare 3-bit `face` values 6 and 7 so the 64-bit quad layout stays
    /// unchanged. These faces are non-axial (`face >> 1` and `face & 1` do not apply).
    PlantDiagA = 6,
    /// Second crossed-plant diagonal running horizontally from `(x + 1, z)` to `(x, z + 1)`.
    PlantDiagB = 7,
}

impl Face {
    /// Reports whether this face is a crossed-plant diagonal.
    pub(crate) fn plant(self) -> bool {
        matches!(self, Face::PlantDiagA | Face::PlantDiagB)
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) struct Quad {
    pub x: u8,
    pub y: u8,
    pub z: u8,
    pub w: u8,
    pub h: u8,
    pub face: Face,
    pub material: u16,
    pub ao: u8,
    pub light: u8,
    /// Four 4-bit raw vertex heights for corner-height quads (fluids and short
    /// blocks), ordered like `compute_ao`: `(du, dv)` = `(-1,-1), (1,-1), (1,1), (-1,1)`,
    /// i.e. local `(u, v)` = `(0,0), (1,0), (1,1), (0,1)`.
    ///
    /// Only vertices on the cell's top plane carry heights; bottom vertices
    /// (lower edge of side faces, all four vertices of `NegY`) are 0. Plain
    /// cubes and plants leave all four entries at 0.
    ///
    /// Corner 2 always lies on the top plane for any face carrying heights,
    /// and its raw height is always non-zero (fluids `>= 7`, short blocks
    /// `1..=14`), so `bits 55..58 != 0` uniquely identifies a corner-height
    /// quad on unpack without an extra flag bit.
    pub corners: [u8; 4],
    /// Front (`false`) vs. back (`true`) side of a crossed-plant diagonal.
    ///
    /// Geometry is identical; the opposite normal lets face culling keep one
    /// instance per diagonal from any horizontal view direction.
    pub back: bool,
}

impl Quad {
    /// Validates every field domain the packed encoding relies on.
    ///
    /// The byte ABI lane keeps packing through `pack`'s panic (a caught panic
    /// is status 9); the staged native lane calls this first so the same
    /// violation becomes a typed `OutputInvariant` before any destination slot
    /// is published. The checks run in the order the packing asserts used to,
    /// so the first reported violation never changes.
    ///
    /// One constraint is deliberately one-way: a plant material on an axial
    /// face is rejected — a greedy-merged plant face would otherwise reach the
    /// shader, which discriminates cross quads by `face >= 6`, and be painted
    /// as a plain slab — while a cross face carrying a non-plant material is
    /// legal because the standing torch shares that encoding. The Go
    /// `quad.go` packer treats the same direction as part of the format.
    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        if !(1..=16).contains(&self.w) || !(1..=16).contains(&self.h) {
            return Err("quad 宽高必须落在 1..=16");
        }
        if self.x > 15 || self.y > 15 || self.z > 15 {
            return Err("quad 坐标必须落在 0..=15");
        }
        if self.face.plant() {
            if self.w != 1 || self.h != 1 {
                return Err("植物 quad 必须是 1×1");
            }
            if self.corners != [0; 4] {
                return Err("植物 quad 不得带角高度");
            }
            return Ok(());
        }
        if self.corners == [0; 4] {
            if plant_material(self.material) {
                return Err("植物 material 只允许出现在 face 6/7 上");
            }
            if self.back {
                return Err("非植物 quad 不得设置 back");
            }
            return Ok(());
        }
        if self.w != 1 || self.h != 1 {
            return Err("带角高度的 quad 必须是 1×1");
        }
        if plant_material(self.material) {
            return Err("植物 material 只允许出现在 face 6/7 上");
        }
        if self.back {
            return Err("非植物 quad 不得设置 back");
        }
        if self.corners.iter().any(|&corner| corner > 15) {
            return Err("quad 角高度必须落在 0..=15");
        }
        Ok(())
    }

    /// Converts one emitted quad into the frozen staging record after the same
    /// field-domain validation `pack` runs.
    ///
    /// The staged native lane stores contract records rather than packed
    /// words, so a malformed emission is reported as a typed result instead of
    /// unwinding across the ABI boundary.
    pub(crate) fn staged(self) -> Result<MeshQuad, &'static str> {
        self.validate()?;
        Ok(MeshQuad {
            x: self.x,
            y: self.y,
            z: self.z,
            w: self.w,
            h: self.h,
            face: self.face as u8,
            material: self.material,
            ao: self.ao,
            light: self.light,
            corners: self.corners,
            back: self.back,
        })
    }

    pub(crate) fn pack(self) -> u64 {
        if let Err(violation) = self.validate() {
            panic!("{violation}");
        }
        // Both corner-height and plant quads repurpose the 8 w/h bits and
        // never greedy-merge, so both must be 1x1.
        let (low, high) = if self.face.plant() {
            (u64::from(self.back) << SHIFT_PLANT_BACK, 0)
        } else if self.corners == [0; 4] {
            (
                u64::from(self.w - 1) << SHIFT_W | u64::from(self.h - 1) << SHIFT_H,
                0,
            )
        } else {
            (
                u64::from(self.corners[0]) << SHIFT_W | u64::from(self.corners[1]) << SHIFT_H,
                u64::from(self.corners[2]) << SHIFT_CORNER2
                    | u64::from(self.corners[3]) << SHIFT_CORNER3,
            )
        };
        u64::from(self.x) << SHIFT_X
            | u64::from(self.y) << SHIFT_Y
            | u64::from(self.z) << SHIFT_Z
            | low
            | (self.face as u64) << SHIFT_FACE
            | u64::from(self.material) << SHIFT_MATERIAL
            | u64::from(self.ao) << SHIFT_AO
            | u64::from(self.light) << SHIFT_LIGHT
            | high
    }

    /// Inverse of `pack`, for tests and debugging.
    ///
    /// Discriminates in order: `face in {6, 7}` is a plant quad (bits 12..19
    /// hold the back flag and zero-checked reserved bits); otherwise a non-zero
    /// corner 2 (bits 55..58) selects a corner-height quad; everything else is
    /// a plain merged quad.
    #[cfg(test)]
    pub(crate) fn unpack(packed: u64) -> Self {
        assert_eq!(packed >> 63, 0, "quad 占用了必须留空的 bit 63");
        let face = match (packed >> SHIFT_FACE) & 7 {
            0 => Face::NegX,
            1 => Face::PosX,
            2 => Face::NegY,
            3 => Face::PosY,
            4 => Face::NegZ,
            5 => Face::PosZ,
            6 => Face::PlantDiagA,
            _ => Face::PlantDiagB,
        };
        if face.plant() {
            assert_eq!(
                packed & PLANT_RESERVED_MASK,
                0,
                "植物 quad 的保留位 13..19 必须为 0"
            );
            return Self {
                x: (packed & 0xf) as u8,
                y: ((packed >> SHIFT_Y) & 0xf) as u8,
                z: ((packed >> SHIFT_Z) & 0xf) as u8,
                w: 1,
                h: 1,
                face,
                material: ((packed >> SHIFT_MATERIAL) & 0xffff) as u16,
                ao: ((packed >> SHIFT_AO) & 0xff) as u8,
                light: ((packed >> SHIFT_LIGHT) & 0xff) as u8,
                corners: [0; 4],
                back: (packed >> SHIFT_PLANT_BACK) & 1 == 1,
            };
        }
        let corner2 = ((packed >> SHIFT_CORNER2) & 0xf) as u8;
        let (w, h, corners) = if corner2 == 0 {
            (
                ((packed >> SHIFT_W) & 0xf) as u8 + 1,
                ((packed >> SHIFT_H) & 0xf) as u8 + 1,
                [0; 4],
            )
        } else {
            (
                1,
                1,
                [
                    ((packed >> SHIFT_W) & 0xf) as u8,
                    ((packed >> SHIFT_H) & 0xf) as u8,
                    corner2,
                    ((packed >> SHIFT_CORNER3) & 0xf) as u8,
                ],
            )
        };
        Self {
            x: (packed & 0xf) as u8,
            y: ((packed >> SHIFT_Y) & 0xf) as u8,
            z: ((packed >> SHIFT_Z) & 0xf) as u8,
            w,
            h,
            face,
            material: ((packed >> SHIFT_MATERIAL) & 0xffff) as u16,
            ao: ((packed >> SHIFT_AO) & 0xff) as u8,
            light: ((packed >> SHIFT_LIGHT) & 0xff) as u8,
            corners,
            back: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Face, PLANT_MATERIAL_SAPLING, Quad, plant_material};

    #[test]
    fn plant_material_set_is_discontinuous() {
        assert!((31..=54).all(plant_material));
        assert!((55..=67).all(|material| !plant_material(material)));
        assert!(plant_material(68), "短草材质层 68 必须属于植物集合");
        assert!(!plant_material(69));
        assert!(
            plant_material(PLANT_MATERIAL_SAPLING),
            "树苗材质层 164 必须属于植物集合"
        );
        assert!(!plant_material(PLANT_MATERIAL_SAPLING - 1));
        assert!(!plant_material(PLANT_MATERIAL_SAPLING + 1));
    }

    #[test]
    fn pack_matches_go_layout() {
        let quad = Quad {
            x: 3,
            y: 4,
            z: 5,
            w: 6,
            h: 7,
            face: Face::PosY,
            material: 0x1234,
            ao: 0xa5,
            light: 0xbc,
            corners: [0; 4],
            back: false,
        };
        let want = 3u64
            | 4u64 << 4
            | 5u64 << 8
            | 5u64 << 12
            | 6u64 << 16
            | (Face::PosY as u64) << 20
            | 0x1234u64 << 23
            | 0xa5u64 << 39
            | 0xbcu64 << 47;
        assert_eq!(quad.pack(), want);
        assert_eq!(Quad::unpack(want), quad);
    }

    /// Exhaustive `pack`/`unpack` round-trip across all valid corner-height
    /// tuples from `{0, 7..=15}` with non-zero corner 2, verifying every bit
    /// shift and that bit 63 stays zero.
    #[test]
    fn corner_heights_survive_pack_unpack_round_trip() {
        let values = [0u8, 7, 8, 9, 10, 11, 12, 13, 14, 15];
        let mut checked = 0;
        for &c0 in &values {
            for &c1 in &values {
                for &c2 in &values {
                    for &c3 in &values {
                        if c2 == 0 {
                            continue;
                        }
                        let quad = Quad {
                            x: 1,
                            y: 2,
                            z: 3,
                            w: 1,
                            h: 1,
                            face: Face::PosY,
                            material: 0xbeef,
                            ao: 0x5a,
                            light: 0xa5,
                            corners: [c0, c1, c2, c3],
                            back: false,
                        };
                        let packed = quad.pack();
                        assert_eq!(Quad::unpack(packed), quad, "corners={:?}", quad.corners);
                        // Packed quads stay 8 bytes with bit 63 reserved at 0.
                        assert_eq!(packed >> 63, 0, "corners={:?}", quad.corners);
                        checked += 1;
                    }
                }
            }
        }
        assert_eq!(checked, 10 * 10 * 9 * 10);
    }

    /// A plant material on an axial face must panic immediately so a
    /// greedy-merged plant face can never reach the renderer as a flat slab.
    #[test]
    #[should_panic(expected = "植物 material 只允许出现在 face 6/7 上")]
    fn plant_material_on_an_axial_face_is_rejected() {
        Quad {
            x: 1,
            y: 2,
            z: 3,
            w: 5,
            h: 4,
            face: Face::PosY,
            material: super::PLANT_MATERIAL_FIRST,
            ao: 0,
            light: 0,
            corners: [0; 4],
            back: false,
        }
        .pack();
    }

    /// Plain quads share bits 12..19 with corner heights and must unpack back
    /// to full 16x16 dimensions with zeroed corners.
    #[test]
    fn plain_quads_keep_width_and_height_semantics() {
        let quad = Quad {
            x: 0,
            y: 0,
            z: 0,
            w: 16,
            h: 16,
            face: Face::PosY,
            material: 7,
            ao: 0,
            light: 0,
            corners: [0; 4],
            back: false,
        };
        assert_eq!(Quad::unpack(quad.pack()), quad);
    }
}
