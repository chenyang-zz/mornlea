//! Cached immutable slice tables mapping every block state ID to precomputed box arrays.

use std::sync::LazyLock;

use domain::blocks::{BLOCK_ID_MAX, state_of};
use engine::native::contracts::collision::Aabb;
use engine::native::contracts::mesh::SubBox;
use engine::native::contracts::raycast::RayBox;

use super::geometry::{RawBox, append_collision_boxes, append_mesh_boxes, append_outline_boxes};
use super::is_non_full_arch_block;

struct ShapeTables {
    collision: Vec<Aabb>,
    collision_ranges: Vec<(u32, u8)>,
    outline: Vec<RayBox>,
    outline_ranges: Vec<(u32, u8)>,
    collider_ray: Vec<RayBox>,
    collider_ray_ranges: Vec<(u32, u8)>,
    mesh: Vec<SubBox>,
    mesh_ranges: Vec<(u32, u8)>,
}

const PX_F32: f32 = 1.0 / 16.0;
const PX_F64: f64 = 1.0 / 16.0;

fn to_aabb(b: RawBox) -> Aabb {
    Aabb {
        minimum: [
            f32::from(b.min[0]) * PX_F32,
            f32::from(b.min[1]) * PX_F32,
            f32::from(b.min[2]) * PX_F32,
        ],
        maximum: [
            f32::from(b.max[0]) * PX_F32,
            f32::from(b.max[1]) * PX_F32,
            f32::from(b.max[2]) * PX_F32,
        ],
    }
}

fn to_ray_box(b: RawBox) -> RayBox {
    RayBox::new(
        [
            f64::from(b.min[0]) * PX_F64,
            f64::from(b.min[1]) * PX_F64,
            f64::from(b.min[2]) * PX_F64,
        ],
        [
            f64::from(b.max[0]) * PX_F64,
            f64::from(b.max[1]) * PX_F64,
            f64::from(b.max[2]) * PX_F64,
        ],
    )
}

fn to_sub_box(b: RawBox) -> SubBox {
    SubBox::new(b.min, b.max)
}

static TABLES: LazyLock<ShapeTables> = LazyLock::new(|| {
    let count = usize::from(BLOCK_ID_MAX);
    let mut collision = Vec::new();
    let mut collision_ranges = Vec::with_capacity(count);
    let mut outline = Vec::new();
    let mut outline_ranges = Vec::with_capacity(count);
    let mut collider_ray = Vec::new();
    let mut collider_ray_ranges = Vec::with_capacity(count);
    let mut mesh = Vec::new();
    let mut mesh_ranges = Vec::with_capacity(count);
    let mut scratch = Vec::with_capacity(12);

    for id in 0..BLOCK_ID_MAX {
        if !is_non_full_arch_block(id) {
            collision_ranges.push((0, 0));
            outline_ranges.push((0, 0));
            collider_ray_ranges.push((0, 0));
            mesh_ranges.push((0, 0));
            continue;
        }
        let state = state_of(id).expect("registered architectural state");

        scratch.clear();
        append_collision_boxes(state, &mut scratch);
        let c_start = collision.len() as u32;
        collision.extend(scratch.iter().copied().map(to_aabb));
        collision_ranges.push((c_start, scratch.len() as u8));
        let cr_start = collider_ray.len() as u32;
        collider_ray.extend(scratch.iter().copied().map(to_ray_box));
        collider_ray_ranges.push((cr_start, scratch.len() as u8));

        scratch.clear();
        append_outline_boxes(state, &mut scratch);
        let o_start = outline.len() as u32;
        outline.extend(scratch.iter().copied().map(to_ray_box));
        outline_ranges.push((o_start, scratch.len() as u8));

        scratch.clear();
        append_mesh_boxes(state, &mut scratch);
        let m_start = mesh.len() as u32;
        mesh.extend(scratch.iter().copied().map(to_sub_box));
        mesh_ranges.push((m_start, scratch.len() as u8));
    }

    ShapeTables {
        collision,
        collision_ranges,
        outline,
        outline_ranges,
        collider_ray,
        collider_ray_ranges,
        mesh,
        mesh_ranges,
    }
});

fn slice_of<'a, T>(items: &'a [T], ranges: &[(u32, u8)], id: u16) -> &'a [T] {
    let Some(&(start, len)) = ranges.get(usize::from(id)) else {
        return &[];
    };
    if len == 0 {
        return &[];
    }
    let s = start as usize;
    &items[s..s + usize::from(len)]
}

pub(super) fn collision_boxes(id: u16) -> &'static [Aabb] {
    slice_of(&TABLES.collision, &TABLES.collision_ranges, id)
}

pub(super) fn outline_boxes(id: u16) -> &'static [RayBox] {
    slice_of(&TABLES.outline, &TABLES.outline_ranges, id)
}

pub(super) fn collider_ray_boxes(id: u16) -> &'static [RayBox] {
    slice_of(&TABLES.collider_ray, &TABLES.collider_ray_ranges, id)
}

pub(super) fn mesh_boxes(id: u16) -> &'static [SubBox] {
    slice_of(&TABLES.mesh, &TABLES.mesh_ranges, id)
}
