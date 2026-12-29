mod clip;
mod color;
mod cull;
mod sample;
mod scanline;

use std::sync::{Arc, Mutex};

use super::far::FarTileBuffer;
use super::pool::StripPool;
use crate::bridge::ATLAS_LAYER_BYTES;
use crate::quad_decode::{CUTOUT_MATERIAL_GLASS, ExpandedVertex, Face};
use crate::terrain_lod::far_daylight_brightness;
use crate::terrain_resources::SECTION_EDGE_BLOCKS;
use clip::{Vertex, emit_far_quad, emit_quad};
pub(super) use color::QuantizedAtmosphere;
use color::{exp_neg_lut, linear_lut, log2_lut};
use cull::{axial_face_culled, bounds_outside_frustum, multiply_view_proj, section_matrix};
use scanline::{
    FlatTriangle, PreparedTriangle, RasterContext, StripScratch, rasterize_strip_buffers,
};

const STRIP_ROWS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Corner {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub shade: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Quad {
    pub corners: [Corner; 4],
    pub layer: u16,
    pub sky: u8,
    pub block: u8,
    pub cull_face: Option<Face>,
}

impl Quad {
    pub(super) fn from_vertices(
        vertices: &[ExpandedVertex; 4],
        face: Option<Face>,
        double_sided: bool,
    ) -> Self {
        let first = vertices[0];
        let cull_face =
            face.filter(|f| !double_sided && !f.plant() && first.layer != CUTOUT_MATERIAL_GLASS);
        Self {
            corners: vertices.map(|v| Corner {
                position: v.position,
                uv: v.uv,
                shade: v.shade,
            }),
            layer: first.layer,
            sky: first.sky,
            block: first.block,
            cull_face,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::terrain_resources) enum SurfaceKind {
    Opaque,
    Cutout,
    Water,
}

pub(super) struct Surface<'a> {
    pub origin: [f32; 3],
    pub bounds: Option<([f32; 3], [f32; 3])>,
    pub quads: &'a [Quad],
    pub kind: SurfaceKind,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Camera {
    pub width: usize,
    pub height: usize,
    pub eye: [f32; 3],
    pub view: [[f32; 4]; 3],
    pub projection: [[f32; 4]; 4],
    pub atmosphere: QuantizedAtmosphere,
}

impl PartialEq for Camera {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width
            && self.height == other.height
            && self.view == other.view
            && self.projection == other.projection
            && self.atmosphere == other.atmosphere
    }
}

pub(super) struct FrameWork {
    tris: Vec<PreparedTriangle>,
    far_tris: Vec<FlatTriangle>,
    water_tris: Vec<PreparedTriangle>,
    bins: Vec<Vec<u32>>,
    far_bins: Vec<Vec<u32>>,
    water_bins: Vec<Vec<u32>>,
    slots: Vec<Mutex<StripScratch>>,
    atlas: Arc<Vec<u8>>,
    width: usize,
    height: usize,
    strip_count: usize,
    p22: f32,
    p23: f32,
    atmosphere: QuantizedAtmosphere,
}

impl Default for FrameWork {
    fn default() -> Self {
        Self {
            tris: Vec::new(),
            far_tris: Vec::new(),
            water_tris: Vec::new(),
            bins: Vec::new(),
            far_bins: Vec::new(),
            water_bins: Vec::new(),
            slots: Vec::new(),
            atlas: Arc::new(Vec::new()),
            width: 0,
            height: 0,
            strip_count: 0,
            p22: -1.0,
            p23: -0.1,
            atmosphere: QuantizedAtmosphere::default(),
        }
    }
}

pub(super) struct Scratch {
    batch: Vec<(f32, usize)>,
    work: Option<FrameWork>,
    pool: StripPool<FrameWork>,
}

impl Default for Scratch {
    fn default() -> Self {
        let threads = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(4);
        Self::with_threads(threads)
    }
}

impl Scratch {
    pub(super) fn with_threads(threads: usize) -> Self {
        let pool = StripPool::new(threads, |work: &FrameWork, strip| {
            execute_strip(work, strip);
        });
        Self {
            batch: Vec::new(),
            work: Some(FrameWork::default()),
            pool,
        }
    }
}

fn execute_strip(work: &FrameWork, strip: usize) {
    let layers = work.atlas.as_chunks::<ATLAS_LAYER_BYTES>().0;
    if layers.is_empty() {
        return;
    }
    let row_start = strip * STRIP_ROWS;
    let row_end = (row_start + STRIP_ROWS).min(work.height);
    let ctx = RasterContext {
        width: work.width,
        layers,
        linear: linear_lut(),
        log2_table: log2_lut(),
        exp_lut: exp_neg_lut(),
        p22: work.p22,
        p23: work.p23,
        atmosphere: work.atmosphere,
    };
    let mut slot = work.slots[strip].lock().unwrap_or_else(|e| e.into_inner());
    rasterize_strip_buffers(
        &mut slot,
        row_start..row_end,
        &work.bins[strip],
        &work.far_bins[strip],
        &work.water_bins[strip],
        &work.tris,
        &work.far_tris,
        &work.water_tris,
        &ctx,
    );
}

fn bin_triangles<T>(
    tris: &[T],
    bins: &mut Vec<Vec<u32>>,
    strip_count: usize,
    span: impl Fn(&T) -> (u32, u32),
) {
    if bins.len() < strip_count {
        bins.resize_with(strip_count, Vec::new);
    }
    for bin in &mut bins[..strip_count] {
        bin.clear();
    }
    for (idx, tri) in tris.iter().enumerate() {
        let (start, end) = span(tri);
        let first = start as usize / STRIP_ROWS;
        let last = (end as usize - 1) / STRIP_ROWS;
        for bin in &mut bins[first..=last] {
            bin.push(idx as u32);
        }
    }
}

fn build_frame_work(
    work: &mut FrameWork,
    batch: &mut Vec<(f32, usize)>,
    camera: &Camera,
    surfaces: &[Surface<'_>],
    far_tiles: &[&FarTileBuffer],
    atlas: Arc<Vec<u8>>,
) -> bool {
    let layers = atlas.as_chunks::<ATLAS_LAYER_BYTES>().0;
    if layers.is_empty() || camera.width == 0 || camera.height == 0 {
        return false;
    }
    let level = camera.atmosphere.daylight();
    let gate = ((level - 0.15) / 0.35).clamp(0.0, 1.0);
    let day = gate * gate * (3.0 - 2.0 * gate);
    let ambient = 0.3 + 0.7 * day;
    let exposure = 0.5 + 0.5 * day;
    let view = camera.view.map(|row| row.map(f64::from));
    let projection = camera.projection.map(|row| row.map(f64::from));
    let vp = multiply_view_proj(&view, &projection);

    let mut sections: Vec<_> = surfaces
        .iter()
        .filter_map(|surface| {
            let m = section_matrix(&vp, surface.origin);
            if let Some((min, max)) = surface.bounds
                && bounds_outside_frustum(min, max, &m)
            {
                return None;
            }
            let [x, y, z] = surface.origin.map(|n| n + SECTION_EDGE_BLOCKS as f32 * 0.5);
            let distance = camera
                .view
                .iter()
                .map(|[a, b, c, d]| (a * x + b * y + c * z + d).powi(2))
                .sum::<f32>();
            Some((distance, m, surface))
        })
        .collect();
    sections.sort_by(|a, b| a.0.total_cmp(&b.0));

    work.tris.clear();
    work.far_tris.clear();
    work.water_tris.clear();
    let [va, vb, vc, _] = camera.view[2];
    let max_layer = layers.len() - 1;
    let (width, height) = (camera.width, camera.height);

    for (_, m, surface) in sections {
        let cam_local = std::array::from_fn(|i| camera.eye[i] - surface.origin[i]);
        batch.clear();
        batch.extend(
            surface
                .quads
                .iter()
                .enumerate()
                .filter_map(|(index, quad)| {
                    if let Some(face) = quad.cull_face
                        && axial_face_culled(
                            Some(face),
                            quad.corners[0].position[face.axis()],
                            cam_local,
                        )
                    {
                        return None;
                    }
                    let [x, y, z] = quad.corners[0].position;
                    Some((-(va * x + vb * y + vc * z), index))
                }),
        );
        batch.sort_by(|a, b| a.0.total_cmp(&b.0));
        let is_water = surface.kind == SurfaceKind::Water;
        let cutout = surface.kind == SurfaceKind::Cutout;
        let target_tris = if is_water {
            &mut work.water_tris
        } else {
            &mut work.tris
        };
        for &(_, index) in batch.iter() {
            let quad = &surface.quads[index];
            let sky = 0.08_f32 + (level - 0.08_f32) * (f32::from(quad.sky) / 15.0);
            let base = (sky * ambient).max(f32::from(quad.block) / 15.0) * exposure;
            let corners = quad.corners.map(|v| {
                let [px, py, pz] = v.position.map(f64::from);
                Vertex {
                    clip: m.map(|[r0, r1, r2, r3]| r0 * px + r1 * py + r2 * pz + r3),
                    uv_light: [v.uv[0], v.uv[1], v.shade * base],
                }
            });
            if (0..3).any(|i| {
                corners.iter().all(|v| v.clip[i] < -v.clip[3])
                    || corners.iter().all(|v| v.clip[i] > v.clip[3])
            }) {
                continue;
            }
            let layer = usize::from(quad.layer).min(max_layer) as u16;
            emit_quad(corners, width, height, layer, cutout, target_tris);
        }
    }

    let far_brightness = far_daylight_brightness(level);
    for tile in far_tiles {
        let m = section_matrix(&vp, tile.origin);
        if bounds_outside_frustum(tile.min, tile.max, &m) {
            continue;
        }
        let cam_local = std::array::from_fn(|i| camera.eye[i] - tile.origin[i]);
        for quad in &tile.quads {
            if axial_face_culled(quad.cull_face, quad.plane, cam_local) {
                continue;
            }
            let clips = quad.corners.map(|corner| {
                let [px, py, pz] = corner.map(f64::from);
                m.map(|[r0, r1, r2, r3]| r0 * px + r1 * py + r2 * pz + r3)
            });
            if (0..3)
                .any(|i| clips.iter().all(|c| c[i] < -c[3]) || clips.iter().all(|c| c[i] > c[3]))
            {
                continue;
            }
            let rgb = quad.display_rgb.map(|c| c * far_brightness);
            emit_far_quad(clips, width, height, rgb, &mut work.far_tris);
        }
    }

    let strip_count = height.div_ceil(STRIP_ROWS);
    bin_triangles(&work.tris, &mut work.bins, strip_count, |t| {
        (t.start, t.end)
    });
    bin_triangles(&work.far_tris, &mut work.far_bins, strip_count, |t| {
        (t.start, t.end)
    });
    bin_triangles(&work.water_tris, &mut work.water_bins, strip_count, |t| {
        (t.start, t.end)
    });
    if work.slots.len() < strip_count {
        work.slots
            .resize_with(strip_count, || Mutex::new(StripScratch::default()));
    }
    work.atlas = atlas;
    work.width = width;
    work.height = height;
    work.strip_count = strip_count;
    work.p22 = camera.projection[2][2];
    work.p23 = camera.projection[2][3];
    work.atmosphere = camera.atmosphere;
    true
}

fn fill_sky_fallback(
    atmosphere: QuantizedAtmosphere,
    out_color: &mut [u8],
    out_opaque_depth: &mut [u8],
) {
    let sky = atmosphere.sky_rgba8();
    for px in out_color.as_chunks_mut::<4>().0 {
        *px = sky;
    }
    out_opaque_depth.fill(0);
}

pub(super) fn render_scene(
    camera: &Camera,
    surfaces: &[Surface<'_>],
    far_tiles: &[&FarTileBuffer],
    atlas: Arc<Vec<u8>>,
    out_color: &mut [u8],
    out_opaque_depth: &mut [u8],
    scratch: &mut Scratch,
) {
    let mut work = scratch.work.take().unwrap_or_default();
    let ready = build_frame_work(
        &mut work,
        &mut scratch.batch,
        camera,
        surfaces,
        far_tiles,
        atlas,
    );
    if !ready {
        scratch.work = Some(work);
        fill_sky_fallback(camera.atmosphere, out_color, out_opaque_depth);
        return;
    }

    let strip_count = work.strip_count;
    let width = work.width;
    let height = work.height;
    let Some(mut work) = scratch.pool.run(work, strip_count, |w, strip| {
        execute_strip(w, strip);
    }) else {
        fill_sky_fallback(camera.atmosphere, out_color, out_opaque_depth);
        return;
    };
    if work.slots.len() < strip_count {
        scratch.work = Some(work);
        fill_sky_fallback(camera.atmosphere, out_color, out_opaque_depth);
        return;
    }

    let strip_color_bytes = STRIP_ROWS * width * 4;
    let strip_depth_bytes = STRIP_ROWS * width * 2;
    for strip in 0..strip_count {
        let rows = (strip * STRIP_ROWS + STRIP_ROWS).min(height) - strip * STRIP_ROWS;
        let pixels = rows * width;
        let slot = work.slots[strip]
            .get_mut()
            .unwrap_or_else(|e| e.into_inner());
        let (c_need, d_need) = (pixels * 4, pixels * 2);
        if slot.color_out.len() < c_need || slot.opaque_depth_out.len() < d_need {
            scratch.work = Some(work);
            fill_sky_fallback(camera.atmosphere, out_color, out_opaque_depth);
            return;
        }
        let c_start = strip * strip_color_bytes;
        out_color[c_start..c_start + c_need].copy_from_slice(&slot.color_out[..c_need]);
        let d_start = strip * strip_depth_bytes;
        out_opaque_depth[d_start..d_start + d_need]
            .copy_from_slice(&slot.opaque_depth_out[..d_need]);
    }
    scratch.work = Some(work);
}

#[cfg(test)]
pub(super) fn render(
    camera: &Camera,
    surfaces: &[Surface<'_>],
    atlas: &[u8],
    output: &mut [[f32; 4]],
) {
    render_with_far(camera, surfaces, &[], atlas, output);
}

#[cfg(test)]
pub(super) fn render_with_far(
    camera: &Camera,
    surfaces: &[Surface<'_>],
    far_tiles: &[&FarTileBuffer],
    atlas: &[u8],
    output: &mut [[f32; 4]],
) {
    let mut work = FrameWork::default();
    let mut batch = Vec::new();
    let ready = build_frame_work(
        &mut work,
        &mut batch,
        camera,
        surfaces,
        far_tiles,
        Arc::new(atlas.to_vec()),
    );
    if !ready {
        output.fill([0.0; 4]);
        return;
    }
    let layers = work.atlas.as_chunks::<ATLAS_LAYER_BYTES>().0;
    let ctx = RasterContext {
        width: work.width,
        layers,
        linear: linear_lut(),
        log2_table: log2_lut(),
        exp_lut: exp_neg_lut(),
        p22: work.p22,
        p23: work.p23,
        atmosphere: work.atmosphere,
    };
    let strip_pixels = STRIP_ROWS * work.width;
    for strip in 0..work.strip_count {
        let row_start = strip * STRIP_ROWS;
        let row_end = (row_start + STRIP_ROWS).min(work.height);
        let dst = &mut output
            [strip * strip_pixels..strip * strip_pixels + (row_end - row_start) * work.width];
        scanline::rasterize_strip_linear(
            dst,
            row_start..row_end,
            &work.bins[strip],
            &work.far_bins[strip],
            &work.tris,
            &work.far_tris,
            &ctx,
        );
    }
}

#[cfg(test)]
mod tests;
