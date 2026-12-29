mod pool;
mod project;
mod scanline;

use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};

use super::far::FarSurface;
use crate::bridge::ATLAS_LAYER_BYTES;
use crate::quad_decode::ExpandedVertex;
use pool::{MAX_POOL_THREADS, StripJob, run_parallel_strips};
use project::{
    PixelBounds, Vertex, axial_face_culled, bounds_outside_frustum, camera_world_position,
    emit_quad_triangles, multiply_view_proj, section_matrix, surface_distance_sq,
};
use scanline::{
    FogParams, PIXEL_BYTES, PreparedTriangle, RasterContext, TriangleShade, aces_tone_map,
    linear_lut, log2_lut, rasterize_strip,
};

#[cfg(test)]
use project::pixel_bounds_to_ndc;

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
    pub cull_face: u8,
}

impl Quad {
    pub(super) fn from_vertices(vertices: &[ExpandedVertex; 4], cull_face: u8) -> Self {
        let first = vertices[0];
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

pub(super) struct Surface<'a> {
    pub origin: [f32; 3],
    pub bounds: Option<([f32; 3], [f32; 3])>,
    pub quads: &'a [Quad],
    pub cutout: bool,
}

#[derive(PartialEq)]
pub(super) struct Camera {
    pub width: usize,
    pub height: usize,
    pub view: [[f32; 4]; 3],
    pub projection: [[f32; 4]; 4],
    pub daylight: f32,
    pub fog_color: [f32; 3],
    pub fog_density: f32,
    pub fog_start: f32,
    pub fog_end: f32,
}

#[derive(Default)]
pub(super) struct Scratch {
    tris: Vec<PreparedTriangle>,
    bins: Vec<Vec<u32>>,
    strip_outputs: Vec<Mutex<Vec<u8>>>,
    caller_buf: Vec<[f32; 4]>,
}

pub(super) fn atlas_layers_arc(atlas: &[u8]) -> Arc<[[u8; ATLAS_LAYER_BYTES]]> {
    Arc::from(atlas.as_chunks::<ATLAS_LAYER_BYTES>().0)
}

fn fog_from_camera(camera: &Camera) -> FogParams {
    let density = if camera.fog_density.is_finite() && camera.fog_density > 0.0 {
        camera.fog_density
    } else {
        0.0
    };
    let (start, end) = if camera.fog_start.is_finite()
        && camera.fog_end.is_finite()
        && camera.fog_end > camera.fog_start
    {
        (camera.fog_start.max(0.0), camera.fog_end)
    } else {
        (0.0, 0.0)
    };
    let color = camera.fog_color.map(|c| {
        if c.is_finite() {
            c.clamp(0.0, 1.0)
        } else {
            0.0
        }
    });
    FogParams {
        color,
        density,
        start,
        end,
        enabled: density > 0.0 || end > start,
    }
}

#[cfg(test)]
pub(super) fn render(
    camera: &Camera,
    surfaces: &[Surface<'_>],
    atlas: &[u8],
    output: &mut [[f32; 4]],
) -> Option<[f32; 4]> {
    render_with_far(camera, surfaces, &[], atlas, output)
}

#[cfg(test)]
pub(super) fn render_with_far(
    camera: &Camera,
    surfaces: &[Surface<'_>],
    far_surfaces: &[FarSurface<'_>],
    atlas: &[u8],
    output: &mut [[f32; 4]],
) -> Option<[f32; 4]> {
    let mut scratch = Scratch::default();
    let mut bytes = vec![0u8; output.len() * PIXEL_BYTES];
    let layers = atlas_layers_arc(atlas);
    let rect = render_to_bytes_with_scratch(
        camera,
        surfaces,
        far_surfaces,
        &layers,
        &mut bytes,
        &mut scratch,
    );
    for (dst, chunk) in output.iter_mut().zip(bytes.as_chunks::<PIXEL_BYTES>().0) {
        *dst = [
            f32::from_ne_bytes(chunk[0..4].try_into().unwrap()),
            f32::from_ne_bytes(chunk[4..8].try_into().unwrap()),
            f32::from_ne_bytes(chunk[8..12].try_into().unwrap()),
            f32::from_ne_bytes(chunk[12..16].try_into().unwrap()),
        ];
    }
    rect
}

pub(super) fn render_to_bytes_with_scratch(
    camera: &Camera,
    surfaces: &[Surface<'_>],
    far_surfaces: &[FarSurface<'_>],
    layers: &Arc<[[u8; ATLAS_LAYER_BYTES]]>,
    out_bytes: &mut [u8],
    scratch: &mut Scratch,
) -> Option<[f32; 4]> {
    let max_threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .clamp(1, MAX_POOL_THREADS);
    render_to_bytes_with_threads(
        camera,
        surfaces,
        far_surfaces,
        layers,
        out_bytes,
        scratch,
        max_threads,
    )
}

fn render_to_bytes_with_threads(
    camera: &Camera,
    surfaces: &[Surface<'_>],
    far_surfaces: &[FarSurface<'_>],
    layers_arc: &Arc<[[u8; ATLAS_LAYER_BYTES]]>,
    out_bytes: &mut [u8],
    scratch: &mut Scratch,
    max_threads: usize,
) -> Option<[f32; 4]> {
    let layers = layers_arc.as_ref();
    if (layers.is_empty() && far_surfaces.is_empty()) || camera.width == 0 || camera.height == 0 {
        out_bytes.fill(0);
        return None;
    }
    let level = if camera.daylight.is_finite() {
        camera.daylight.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let gate = ((level - 0.15) / 0.35).clamp(0.0, 1.0);
    let day = gate * gate * (3.0 - 2.0 * gate);
    let ambient = 0.3 + 0.7 * day;
    let exposure = 0.5 + 0.5 * day;
    let view = camera.view.map(|row| row.map(f64::from));
    let projection = camera.projection.map(|row| row.map(f64::from));
    let vp = multiply_view_proj(&view, &projection);
    let cam_world = camera_world_position(&camera.view);
    let linear = linear_lut();

    scratch.tris.clear();
    let mut pixel_bounds = PixelBounds::empty();

    if !layers.is_empty() {
        let mut sections: Vec<_> = surfaces
            .iter()
            .filter_map(|surface| {
                let m = section_matrix(&vp, surface.origin);
                if let Some((min, max)) = surface.bounds
                    && bounds_outside_frustum(min, max, &m)
                {
                    return None;
                }
                let distance = surface_distance_sq(&camera.view, surface.origin, surface.bounds);
                Some((distance, m, surface))
            })
            .collect();
        sections.sort_by(|a, b| a.0.total_cmp(&b.0));

        let max_layer = layers.len() - 1;
        for (_, m, surface) in sections {
            let cam_local = cam_world.map(|cw| {
                [
                    cw[0] - surface.origin[0],
                    cw[1] - surface.origin[1],
                    cw[2] - surface.origin[2],
                ]
            });
            for quad in surface.quads {
                if !surface.cutout
                    && let Some(local) = cam_local
                    && axial_face_culled(quad.cull_face, local, quad.corners[0].position)
                {
                    continue;
                }
                let sky = 0.08 + (level - 0.08) * (f32::from(quad.sky) / 15.0);
                let base = (sky * ambient).max(f32::from(quad.block) / 15.0) * exposure;
                let corners = quad.corners.map(|v| {
                    let [px, py, pz] = v.position.map(f64::from);
                    Vertex {
                        clip: m.map(|[r0, r1, r2, r3]| r0 * px + r1 * py + r2 * pz + r3),
                        uv_light: [v.uv[0], v.uv[1], v.shade * base],
                    }
                });
                // The decode permits every u16. A sampler2DArray clamps the
                // layer index even when its UV addressing mode is repeat.
                let layer = usize::from(quad.layer).min(max_layer) as u16;
                emit_quad_triangles(
                    corners,
                    camera.width,
                    camera.height,
                    TriangleShade::Textured {
                        layer,
                        cutout: surface.cutout,
                    },
                    &mut scratch.tris,
                    &mut pixel_bounds,
                );
            }
        }
    }

    if !far_surfaces.is_empty() {
        let mut far_ordered: Vec<_> = far_surfaces
            .iter()
            .filter_map(|surface| {
                let m = section_matrix(&vp, surface.origin);
                if let Some((min, max)) = surface.bounds
                    && bounds_outside_frustum(min, max, &m)
                {
                    return None;
                }
                let distance = surface_distance_sq(&camera.view, surface.origin, surface.bounds);
                Some((distance, m, surface))
            })
            .collect();
        far_ordered.sort_by(|a, b| a.0.total_cmp(&b.0));

        for (_, m, surface) in far_ordered {
            let cam_local = cam_world.map(|cw| {
                [
                    cw[0] - surface.origin[0],
                    cw[1] - surface.origin[1],
                    cw[2] - surface.origin[2],
                ]
            });
            for quad in surface.quads {
                if let Some(local) = cam_local
                    && axial_face_culled(quad.cull_face, local, quad.corners[0])
                {
                    continue;
                }
                let linear_rgb = quad
                    .atlas_layer
                    .and_then(|idx| layers.get(usize::from(idx)))
                    .map(|layer| {
                        let [r, g, b, _] = layer.as_chunks::<4>().0[340];
                        [linear[r as usize], linear[g as usize], linear[b as usize]]
                    })
                    .unwrap_or(quad.fallback_linear_rgb);
                let base = (level * ambient).max(f32::from(quad.block_light) / 15.0) * exposure;
                let shaded_rgb = aces_tone_map(linear_rgb, quad.shade * base);
                let corners = quad.corners.map(|pos| {
                    let [px, py, pz] = pos.map(f64::from);
                    Vertex {
                        clip: m.map(|[r0, r1, r2, r3]| r0 * px + r1 * py + r2 * pz + r3),
                        uv_light: [0.0; 3],
                    }
                });
                emit_quad_triangles(
                    corners,
                    camera.width,
                    camera.height,
                    TriangleShade::Flat { rgb: shaded_rgb },
                    &mut scratch.tris,
                    &mut pixel_bounds,
                );
            }
        }
    }

    if scratch.tris.is_empty() {
        out_bytes.fill(0);
        return None;
    }

    let width = camera.width;
    let height = camera.height;
    let strip_count = height.div_ceil(STRIP_ROWS);
    let strip_pixels = STRIP_ROWS.min(height) * width;
    let threads = max_threads.clamp(1, MAX_POOL_THREADS).min(strip_count);
    let fog = fog_from_camera(camera);

    if scratch.bins.len() < strip_count {
        scratch.bins.resize_with(strip_count, Vec::new);
    }
    for bin in &mut scratch.bins[..strip_count] {
        bin.clear();
    }
    for (idx, tri) in scratch.tris.iter().enumerate() {
        let first = tri.start as usize / STRIP_ROWS;
        let last = (tri.end as usize - 1) / STRIP_ROWS;
        for bin in &mut scratch.bins[first..=last] {
            bin.push(idx as u32);
        }
    }

    let strip_bytes = STRIP_ROWS * width * PIXEL_BYTES;
    if threads == 1 {
        if scratch.caller_buf.len() < strip_pixels {
            scratch.caller_buf.resize(strip_pixels, [0.0; 4]);
        }
        let ctx = RasterContext {
            width,
            layers,
            linear,
            log2_table: log2_lut(),
            fog,
        };
        for (strip, out_chunk) in out_bytes
            .chunks_mut(strip_bytes)
            .enumerate()
            .take(strip_count)
        {
            let row_start = strip * STRIP_ROWS;
            let row_end = (row_start + STRIP_ROWS).min(height);
            rasterize_strip(
                &mut scratch.caller_buf,
                out_chunk,
                row_start..row_end,
                &scratch.bins[strip],
                &scratch.tris,
                &ctx,
            );
        }
        return pixel_bounds.to_ndc(width, height);
    }

    if scratch.strip_outputs.len() < strip_count {
        scratch
            .strip_outputs
            .resize_with(strip_count, || Mutex::new(Vec::new()));
    }
    let job = StripJob {
        width,
        height,
        strip_rows: STRIP_ROWS,
        strip_count,
        fog,
        layers: Arc::clone(layers_arc),
        tris: std::mem::take(&mut scratch.tris),
        bins: std::mem::take(&mut scratch.bins),
        strip_outputs: std::mem::take(&mut scratch.strip_outputs),
        next_strip: AtomicUsize::new(0),
    };
    let finished = run_parallel_strips(threads, job, &mut scratch.caller_buf);
    scratch.tris = finished.tris;
    scratch.bins = finished.bins;
    scratch.strip_outputs = finished.strip_outputs;

    for (strip, out_chunk) in out_bytes
        .chunks_mut(strip_bytes)
        .enumerate()
        .take(strip_count)
    {
        if scratch.bins[strip].is_empty() {
            out_chunk.fill(0);
        } else {
            let src = scratch.strip_outputs[strip]
                .get_mut()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            out_chunk.copy_from_slice(&src[..out_chunk.len()]);
        }
    }
    pixel_bounds.to_ndc(width, height)
}

#[cfg(test)]
mod tests;
