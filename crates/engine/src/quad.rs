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
const SHIFT_CORNER2: u32 = 55;
const SHIFT_CORNER3: u32 = 59;
const SHIFT_PLANT_BACK: u32 = SHIFT_W;
#[cfg(test)]
const PLANT_RESERVED_MASK: u64 = (0xff << SHIFT_W) ^ (1 << SHIFT_PLANT_BACK);

pub(crate) const PLANT_MATERIAL_FIRST: u16 = 31;
pub(crate) const PLANT_MATERIAL_LAST: u16 = 54;
pub(crate) const PLANT_MATERIAL_SHORT_GRASS: u16 = 68;
pub(crate) const PLANT_MATERIAL_SAPLING: u16 = 164;
pub(crate) const PLANT_MATERIAL_FLORA_FIRST: u16 = 226;
pub(crate) const PLANT_MATERIAL_FLORA_LAST: u16 = 245;
pub(crate) const PLANT_MATERIAL_FIRE: u16 = 255;
pub(crate) const PLANT_MATERIAL_SOUL_FIRE: u16 = 452;

pub(crate) fn plant_material(material: u16) -> bool {
    (PLANT_MATERIAL_FIRST..=PLANT_MATERIAL_LAST).contains(&material)
        || material == PLANT_MATERIAL_SHORT_GRASS
        || material == PLANT_MATERIAL_SAPLING
        || (PLANT_MATERIAL_FLORA_FIRST..=PLANT_MATERIAL_FLORA_LAST).contains(&material)
        || material == PLANT_MATERIAL_FIRE
        || material == PLANT_MATERIAL_SOUL_FIRE
}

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
    PlantDiagA = 6,
    PlantDiagB = 7,
}

impl Face {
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
    pub corners: [u8; 4],
    pub back: bool,
}

impl Quad {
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
            sub_bounds: None,
        })
    }

    pub(crate) fn pack(self) -> u64 {
        if let Err(violation) = self.validate() {
            panic!("{violation}");
        }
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
    use super::{
        Face, PLANT_MATERIAL_FIRE, PLANT_MATERIAL_FLORA_FIRST, PLANT_MATERIAL_FLORA_LAST,
        PLANT_MATERIAL_SAPLING, PLANT_MATERIAL_SOUL_FIRE, Quad, plant_material,
    };

    #[test]
    fn plant_material_set_is_discontinuous() {
        assert!((31..=54).all(plant_material));
        assert!((55..=67).all(|material| !plant_material(material)));
        assert!(
            plant_material(68),
            "short grass material 68 must be a plant"
        );
        assert!(!plant_material(69));
        assert!(
            plant_material(PLANT_MATERIAL_SAPLING),
            "sapling material 164 must be a plant"
        );
        assert!(!plant_material(PLANT_MATERIAL_SAPLING - 1));
        assert!(!plant_material(PLANT_MATERIAL_SAPLING + 1));
        assert!(
            (PLANT_MATERIAL_FLORA_FIRST..=PLANT_MATERIAL_FLORA_LAST).all(plant_material),
            "overworld flora material range 226..=245 must belong to plant set"
        );
        assert!(!plant_material(PLANT_MATERIAL_FLORA_FIRST - 1));
        assert!(!plant_material(PLANT_MATERIAL_FLORA_LAST + 1));
        assert!(
            plant_material(PLANT_MATERIAL_FIRE),
            "fire material 255 must belong to plant set"
        );
        assert!(!plant_material(PLANT_MATERIAL_FIRE - 1));
        assert!(!plant_material(PLANT_MATERIAL_FIRE + 1));
        assert!(
            plant_material(PLANT_MATERIAL_SOUL_FIRE),
            "soul fire material 452 must belong to plant set"
        );
        assert!(!plant_material(PLANT_MATERIAL_SOUL_FIRE - 1));
        assert!(!plant_material(PLANT_MATERIAL_SOUL_FIRE + 1));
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
                        assert_eq!(packed >> 63, 0, "corners={:?}", quad.corners);
                        checked += 1;
                    }
                }
            }
        }
        assert_eq!(checked, 10 * 10 * 9 * 10);
    }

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
