use super::*;

impl OffscreenRenderer {
    /// 创建离屏渲染器;无适配器时返回 [`RenderCreateError::Adapter`]。
    pub fn new(width: u32, height: u32) -> Result<Self, RenderCreateError> {
        // 离屏渲染不需要 display handle。
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        Self::build_renderer(instance, None, width, height)
    }

    /// 创建窗口模式渲染器:从共享窗口建 wgpu surface 并按 FIFO 配置
    /// (镜像 Go surface 配置),其余管线与离屏一致。
    pub fn new_windowed(
        window: std::sync::Arc<winit::window::Window>,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderCreateError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance
            .create_surface(window.clone())
            .map_err(|_| RenderCreateError::Device)?;
        Self::build_renderer(instance, Some((surface, window)), width, height)
    }

    fn build_renderer(
        instance: wgpu::Instance,
        windowed: Option<(
            wgpu::Surface<'static>,
            std::sync::Arc<winit::window::Window>,
        )>,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderCreateError> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: windowed.as_ref().map(|(surface, _)| surface),
        }))
        .map_err(|_| RenderCreateError::Adapter)?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("mornlea renderer"),
            ..Default::default()
        }))
        .map_err(|_| RenderCreateError::Device)?;

        // 目标负责 surface/纹理的创建与所有权;renderer 只接收可绘制视图。
        let target = match windowed {
            Some((surface, _window)) => RenderTarget::windowed(surface, &device, width, height),
            None => RenderTarget::offscreen(&device, width, height),
        };

        let make_target = |format, usage, label: &str| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let depth = make_target(
            DEPTH_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            "offscreen depth",
        );
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());

        use wgpu::BufferUsages as BU;
        let make_buffer = |size: u64, usage, label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let faces = make_buffer(
            u64::from(POOL_FACES) * BYTES_PER_POOL_FACE,
            BU::STORAGE | BU::COPY_DST | BU::COPY_SRC,
            "terrain face pool",
        );
        let instances = make_buffer(
            u64::from(POOL_FACES) * BYTES_PER_VISIBLE_FACE,
            BU::STORAGE | BU::COPY_DST,
            "terrain visible instances",
        );
        let water_instances = make_buffer(
            u64::from(WATER_POOL_INSTANCES) * BYTES_PER_VISIBLE_FACE,
            BU::STORAGE | BU::COPY_DST,
            "water surface instances",
        );
        let origins = make_buffer(
            u64::from(ORIGIN_SLOTS) * 16,
            BU::STORAGE | BU::COPY_DST,
            "terrain section origins",
        );
        let camera = make_buffer(80, BU::UNIFORM | BU::COPY_DST, "terrain camera");
        let sky_camera = make_buffer(112, BU::UNIFORM | BU::COPY_DST, "sky uniform");
        let indirect = make_buffer(
            20,
            BU::INDIRECT | BU::STORAGE | BU::COPY_DST,
            "terrain indirect args",
        );
        let index = make_buffer(24, BU::INDEX | BU::COPY_DST, "terrain quad indices");
        queue.write_buffer(&index, 0, &u32s_to_bytes(&[0, 1, 2, 0, 2, 3]));
        let zero_args = make_buffer(
            20,
            BU::COPY_SRC | BU::COPY_DST,
            "terrain zero indirect template",
        );
        queue.write_buffer(&zero_args, 0, &u32s_to_bytes(&[6, 0, 0, 0, 0]));

        // terrain pipeline 与 bind group layout,镜像 Go `terrain layout`。
        let terrain_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("terrain layout"),
            entries: &[
                buffer_layout_entry(
                    0,
                    wgpu::ShaderStages::VERTEX,
                    wgpu::BufferBindingType::Uniform,
                ),
                buffer_layout_entry(
                    1,
                    wgpu::ShaderStages::VERTEX,
                    wgpu::BufferBindingType::Storage { read_only: true },
                ),
                buffer_layout_entry(
                    2,
                    wgpu::ShaderStages::VERTEX,
                    wgpu::BufferBindingType::Storage { read_only: true },
                ),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let terrain_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("terrain"),
            source: wgpu::ShaderSource::Wgsl(shaders::TERRAIN.into()),
        });
        let terrain_pipeline = make_render_pipeline(
            &device,
            "terrain",
            &terrain_module,
            &terrain_layout,
            true,
            wgpu::BlendState::REPLACE,
        );
        // water pass 复用 terrain 的 bind group layout(camera / 实例 / origin /
        // atlas / sampler 五项完全相同),只换实例缓冲与管线状态。
        let water_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("water"),
            source: wgpu::ShaderSource::Wgsl(shaders::WATER.into()),
        });
        let water_pipeline = make_render_pipeline(
            &device,
            "water",
            &water_module,
            &terrain_layout,
            false,
            wgpu::BlendState::ALPHA_BLENDING,
        );
        // 采样器参数与 Go `block-sampler` 一致。
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("block-sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        // sky pipeline,镜像 Go `sky layout`(uniform 对 VS+FS 可见,不写深度)。
        let sky_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sky layout"),
            entries: &[buffer_layout_entry(
                0,
                wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                wgpu::BufferBindingType::Uniform,
            )],
        });
        let sky_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sky"),
            source: wgpu::ShaderSource::Wgsl(shaders::SKY.into()),
        });
        let sky_pipeline = make_render_pipeline(
            &device,
            "sky",
            &sky_module,
            &sky_layout,
            false,
            wgpu::BlendState::REPLACE,
        );
        let sky_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sky resources"),
            layout: &sky_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: sky_camera.as_entire_binding(),
            }],
        });

        // 远环 pass:世界坐标壳 quad 管线;bind group 随材质 atlas 建立。
        let lod_pass = LodPass::new(&device, COLOR_FORMAT);

        // cull compute 的三段确定性紧凑(计数 → 前缀和 → 定槽写入),三个入口
        // 共享同一 layout 与 bind group;binding 6 的 counts 缓冲承载阶段间的
        // 每 section 可见数/排他基址。
        let cull_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("terrain cull layout"),
            entries: &[
                buffer_layout_entry(
                    0,
                    wgpu::ShaderStages::COMPUTE,
                    wgpu::BufferBindingType::Uniform,
                ),
                buffer_layout_entry(
                    1,
                    wgpu::ShaderStages::COMPUTE,
                    wgpu::BufferBindingType::Storage { read_only: true },
                ),
                buffer_layout_entry(
                    2,
                    wgpu::ShaderStages::COMPUTE,
                    wgpu::BufferBindingType::Storage { read_only: true },
                ),
                buffer_layout_entry(
                    3,
                    wgpu::ShaderStages::COMPUTE,
                    wgpu::BufferBindingType::Storage { read_only: false },
                ),
                buffer_layout_entry(
                    4,
                    wgpu::ShaderStages::COMPUTE,
                    wgpu::BufferBindingType::Storage { read_only: false },
                ),
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                buffer_layout_entry(
                    6,
                    wgpu::ShaderStages::COMPUTE,
                    wgpu::BufferBindingType::Storage { read_only: false },
                ),
            ],
        });
        let cull_count_pipeline = make_compute_pipeline(
            &device,
            "terrain cull count",
            shaders::CULL,
            &cull_layout,
            "cs_count",
        );
        let cull_scan_pipeline = make_compute_pipeline(
            &device,
            "terrain cull scan",
            shaders::CULL,
            &cull_layout,
            "cs_scan",
        );
        let cull_place_pipeline = make_compute_pipeline(
            &device,
            "terrain cull place",
            shaders::CULL,
            &cull_layout,
            "cs_place",
        );
        let cull_uniforms = make_buffer(128, BU::UNIFORM | BU::COPY_DST, "cull uniforms");
        let cull_sections = make_buffer(
            u64::from(ORIGIN_SLOTS) * SECTION_RECORD_BYTES as u64,
            BU::STORAGE | BU::COPY_DST,
            "cull candidate sections",
        );
        // 每 section 可见数(阶段一写入)→ 排他基址(阶段二就地改写),槽位数
        // 与候选 section 上界一致。只有 GPU 读写,CPU 不写,不需 COPY_DST。
        let cull_counts = make_buffer(
            u64::from(ORIGIN_SLOTS) * 4,
            BU::STORAGE,
            "cull section counts",
        );
        // 1×1 值为 1.0 的 dummy HiZ,禁用帧绑定它(镜像 Go dummyHiZ)。
        let dummy_hiz = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cull dummy hi-z"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &dummy_hiz,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &1.0f32.to_le_bytes(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let dummy_hiz_view = dummy_hiz.create_view(&wgpu::TextureViewDescriptor::default());

        let passes = DrawPasses::new(&device, &queue);

        let hiz = HiZ::new(&device, &queue, width, height);
        let cull_bind = make_cull_bind(
            &device,
            &cull_layout,
            &cull_uniforms,
            &cull_sections,
            &faces,
            &instances,
            &indirect,
            &cull_counts,
            &dummy_hiz_view,
        );

        Ok(Self {
            device,
            queue,
            width,
            height,
            target,
            prepared_benchmark_batch: None,
            render_world: RenderWorld::default(),
            depth_view,
            faces,
            instances,
            water_instances,
            origins,
            camera,
            sky_camera,
            indirect,
            index,
            zero_args,
            terrain_layout,
            terrain_pipeline,
            terrain_bind: None,
            water_pipeline,
            water_bind: None,
            sampler,
            sky_pipeline,
            sky_bind,
            lod_pass,
            cull_count_pipeline,
            cull_scan_pipeline,
            cull_place_pipeline,
            cull_layout,
            cull_uniforms,
            cull_sections,
            cull_counts,
            cull_bind,
            dummy_hiz_view,
            cull_uses_hiz: false,
            hiz,
            passes,

            hud_atlas: None,
            pool: Pool::new(POOL_FACES),
            water_pool: Pool::new(WATER_POOL_INSTANCES),
            water_scratch: Vec::new(),
            water_draws: Vec::new(),
            sections: HashMap::new(),
            next_origin: 0,
            free_origins: Vec::new(),
            have_last_camera: false,
            last_pos: [0.0; 3],
            last_view_proj: [0.0; 16],
        })
    }
}
