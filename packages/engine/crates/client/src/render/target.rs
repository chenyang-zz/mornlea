//! GPU output target ownership: surface frames for the interactive window or a
//! reusable texture for offscreen capture and benchmarks.

use wgpu::{Device, Queue, Texture, TextureView};

use super::COLOR_FORMAT;

/// The resources whose lifetime differs between windowed and offscreen rendering.
pub(super) enum RenderTarget {
    Offscreen {
        color: Texture,
        color_view: TextureView,
    },
    Windowed {
        surface: wgpu::Surface<'static>,
        config: wgpu::SurfaceConfiguration,
    },
}

/// A renderable view plus the acquired surface image that must be presented.
pub(super) struct TargetFrame {
    view: TextureView,
    surface_frame: Option<wgpu::SurfaceTexture>,
}

impl TargetFrame {
    pub(super) fn view(&self) -> &TextureView {
        &self.view
    }

    pub(super) fn present(self) {
        if let Some(frame) = self.surface_frame {
            frame.present();
        }
    }
}

impl RenderTarget {
    pub(super) fn offscreen(device: &Device, width: u32, height: u32) -> Self {
        let color = color_texture(device, width, height);
        let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());
        Self::Offscreen { color, color_view }
    }

    pub(super) fn windowed(
        surface: wgpu::Surface<'static>,
        device: &Device,
        width: u32,
        height: u32,
    ) -> Self {
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: COLOR_FORMAT,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: vec![],
        };
        surface.configure(device, &config);
        Self::Windowed { surface, config }
    }

    pub(super) fn acquire(&self) -> Option<TargetFrame> {
        match self {
            Self::Offscreen { color_view, .. } => Some(TargetFrame {
                view: color_view.clone(),
                surface_frame: None,
            }),
            Self::Windowed { surface, .. } => match surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(frame)
                | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                    let view = frame
                        .texture
                        .create_view(&wgpu::TextureViewDescriptor::default());
                    Some(TargetFrame {
                        view,
                        surface_frame: Some(frame),
                    })
                }
                _ => None,
            },
        }
    }

    pub(super) fn offscreen_view(&self) -> Option<&TextureView> {
        match self {
            Self::Offscreen { color_view, .. } => Some(color_view),
            Self::Windowed { .. } => None,
        }
    }

    pub(super) fn resize(&mut self, device: &Device, width: u32, height: u32) {
        match self {
            Self::Offscreen { color, color_view } => {
                *color = color_texture(device, width, height);
                *color_view = color.create_view(&wgpu::TextureViewDescriptor::default());
            }
            Self::Windowed { surface, config } => {
                config.width = width;
                config.height = height;
                surface.configure(device, config);
            }
        }
    }

    pub(super) fn readback(
        &self,
        device: &Device,
        queue: &Queue,
        width: u32,
        height: u32,
        out: &mut [u8],
    ) -> bool {
        let Self::Offscreen { color, .. } = self else {
            return false;
        };
        debug_assert_eq!(out.len(), (width * height * 4) as usize);
        let unpadded = width * 4;
        let padded = unpadded.div_ceil(256) * 256;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(padded) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("readback"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);

        let slice = buffer.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        receiver
            .recv()
            .expect("readback map 回调丢失")
            .expect("readback map 失败");
        let data = slice.get_mapped_range();
        for row in 0..height as usize {
            let src = row * padded as usize;
            let dst = row * unpadded as usize;
            out[dst..dst + unpadded as usize].copy_from_slice(&data[src..src + unpadded as usize]);
        }
        drop(data);
        buffer.unmap();
        true
    }
}

fn color_texture(device: &Device, width: u32, height: u32) -> Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen color"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: COLOR_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}
