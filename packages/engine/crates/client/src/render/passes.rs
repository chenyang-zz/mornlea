use super::*;

pub(super) struct DrawPasses {
    /// avatar pass(11 具身体 × 6 部件容量)。
    pub(super) avatar_pass: EntityPass,
    /// 掉落物 pass(800 实例容量,与 avatar 同 shader)。
    pub(super) drop_pass: EntityPass,
    /// 方块轮廓 pass(12 实例,透明只读深度)。
    pub(super) outline_pass: EntityPass,
    /// 采掘裂纹 overlay pass(恰 1 实例容量,透明只读深度,bind 随 atlas
    /// 上传重建)。
    pub(super) crack_pass: CrackPass,
    /// 第一人称双手 viewmodel 叠加 pass(恒 ≤264 实例,复用 avatar 实例布局
    /// 与材质分支的不透明变体,bind 随 atlas 上传重建)。
    pub(super) viewmodel_pass: EntityPass,
    /// 降水粒子叠加 pass(恒 ≤256 实例,复用 avatar 实例布局与材质分支的
    /// 不透明变体,bind 随 atlas 上传重建)。
    pub(super) weather_pass: EntityPass,
    /// 权威投射物 pass(恒 ≤128 实例,复用 avatar 实例布局与材质分支的不
    /// 透明变体,bind 随 atlas 上传重建)。
    pub(super) projectile_pass: EntityPass,
    /// 伤害红边 uniform(16B,strength@0)。
    pub(super) overlay_uniform: wgpu::Buffer,
    pub(super) water_tint_uniform: wgpu::Buffer,
    /// 伤害红边全屏管线(无深度附件,alpha blend)。
    pub(super) overlay_pipeline: wgpu::RenderPipeline,
    pub(super) overlay_bind: wgpu::BindGroup,
    pub(super) water_tint_bind: wgpu::BindGroup,

    /// 名牌 billboard pass(双流:背景 + 字形)。
    pub(super) name_tag_pass: QuadPass,
    /// HUD pass(hotbar 家族;bind 在 HUD 图集上传后建立)。
    pub(super) hud_pass: QuadPass,
    /// 调试面板 pass。
    pub(super) debug_pass: QuadPass,

    /// 字形图集(R8,增量矩形上传);内容全部来自 Go 光栅化 worker。
    pub(super) glyph_atlas: wgpu::Texture,
    /// 字形图集视图,供文本类 pass 共享。
    pub(super) glyph_view: wgpu::TextureView,
}

impl DrawPasses {
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let avatar_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("avatar"),
            source: wgpu::ShaderSource::Wgsl(shaders::AVATAR.into()),
        });
        let avatar_pass = EntityPass::new(
            device,
            queue,
            &avatar_module,
            "avatar",
            entity::AVATAR_MAX_INSTANCES,
            EntityPipelineKind::Opaque,
            COLOR_FORMAT,
            DEPTH_FORMAT,
        );
        let drop_pass = EntityPass::new(
            device,
            queue,
            &avatar_module,
            "item drop",
            entity::DROP_MAX_INSTANCES,
            EntityPipelineKind::Opaque,
            COLOR_FORMAT,
            DEPTH_FORMAT,
        );

        let outline_pass = EntityPass::new(
            device,
            queue,
            &avatar_module,
            "block outline",
            12,
            EntityPipelineKind::OutlineTranslucent,
            COLOR_FORMAT,
            DEPTH_FORMAT,
        );

        // 采掘裂纹 overlay pass:恰 1 实例容量的常驻资源,自身解析
        // `shaders::CRACK`;bind 随 atlas 上传重建,未上传前不绘制。
        let crack_pass = CrackPass::new(device, queue, COLOR_FORMAT, DEPTH_FORMAT);

        // 第一人称双手 viewmodel 叠加 pass:恒 ≤264 实例的常驻资源,复用
        // avatar 的 shader 模块与不透明管线状态(实例布局与材质分支纪律
        // 与 avatar 同源);bind 随 atlas 上传重建,未上传前不绘制。
        let viewmodel_pass = EntityPass::new(
            device,
            queue,
            &avatar_module,
            viewmodel::VIEWMODEL_PASS_LABEL,
            viewmodel::VIEWMODEL_MAX_INSTANCES,
            EntityPipelineKind::Opaque,
            COLOR_FORMAT,
            DEPTH_FORMAT,
        );

        // 降水粒子叠加 pass:恒 ≤256 实例的常驻资源,复用 avatar 的 shader
        // 模块与不透明管线状态(实例布局与材质分支纪律与 avatar 同源);bind
        // 随 atlas 上传重建,未上传前不绘制。
        let weather_pass = EntityPass::new(
            device,
            queue,
            &avatar_module,
            weather::WEATHER_PASS_LABEL,
            weather::WEATHER_MAX_INSTANCES,
            EntityPipelineKind::Opaque,
            COLOR_FORMAT,
            DEPTH_FORMAT,
        );

        // 权威投射物 pass:恒 ≤128 实例的常驻资源,复用 avatar 的 shader
        // 模块与不透明管线状态(实例布局与材质分支纪律与 avatar 同源);bind
        // 随 atlas 上传重建,未上传前不绘制。
        let projectile_pass = EntityPass::new(
            device,
            queue,
            &avatar_module,
            projectile::PROJECTILE_PASS_LABEL,
            projectile::PROJECTILE_MAX_INSTANCES,
            EntityPipelineKind::Opaque,
            COLOR_FORMAT,
            DEPTH_FORMAT,
        );

        // 全屏叠加:无深度附件的全屏三角管线,镜像 Go damage_overlay.go。
        // 伤害红边与水下水色共用这一条管线与这一份 layout,各自持有一块 32 字节
        // uniform(vec4 颜色 + edge 位 + 三个 pad):同一帧里两者可能都要画,
        // 而一次提交内对同一块 buffer 的两次 write_buffer 只有最后一次生效,
        // 所以必须是两块 buffer,不是两条管线。
        let make_uniform = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 32,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let overlay_uniform = make_uniform("screen tint uniform");
        let water_tint_uniform = make_uniform("water tint uniform");
        let overlay_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("screen tint layout"),
            entries: &[buffer_layout_entry(
                0,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::BufferBindingType::Uniform,
            )],
        });
        let overlay_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("damage overlay"),
            source: wgpu::ShaderSource::Wgsl(shaders::DAMAGE_OVERLAY.into()),
        });
        let overlay_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(&overlay_layout)],
                immediate_size: 0,
            });
        let overlay_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("damage overlay"),
            layout: Some(&overlay_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &overlay_module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &overlay_module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOR_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let overlay_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("damage overlay resources"),
            layout: &overlay_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: overlay_uniform.as_entire_binding(),
            }],
        });
        let water_tint_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water tint resources"),
            layout: &overlay_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: water_tint_uniform.as_entire_binding(),
            }],
        });

        let glyph_atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glyph-atlas"),
            size: wgpu::Extent3d {
                width: GLYPH_ATLAS_SIZE,
                height: GLYPH_ATLAS_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let glyph_view = glyph_atlas.create_view(&wgpu::TextureViewDescriptor::default());
        // 三个双流 quad pass;容量只作上界校验,不参与图像输出。
        let name_tag_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("name-tag"),
            source: wgpu::ShaderSource::Wgsl(shaders::NAME_TAG.into()),
        });
        let mut name_tag_pass = QuadPass::new(
            device,
            &name_tag_module,
            QuadPassConfig {
                label: "name-tag pass",
                uniform_bytes: 96,
                instance_bytes: 64,
                stream_a_cap: 12,
                stream_b_cap: 12 * 32,
                entry_a: ("background_vs", "background_fs"),
                entry_b: ("glyph_vs", "glyph_fs"),
                uses_depth: true,
                second_texture: false,
                nearest_sampler: false,
                swap_streams: true,
            },
            COLOR_FORMAT,
            DEPTH_FORMAT,
        );
        name_tag_pass.rebuild_bind(device, &glyph_view, None);
        let hud_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("hotbar"),
            source: wgpu::ShaderSource::Wgsl(shaders::HUD_HOTBAR.into()),
        });
        let hud_pass = QuadPass::new(
            device,
            &hud_module,
            QuadPassConfig {
                label: "hotbar pass",
                uniform_bytes: 16,
                instance_bytes: 48,
                stream_a_cap: 4096,
                stream_b_cap: 8192,
                entry_a: ("quad_vs", "quad_fs"),
                entry_b: ("glyph_vs", "glyph_fs"),
                uses_depth: false,
                second_texture: true,
                nearest_sampler: true,
                swap_streams: false,
            },
            COLOR_FORMAT,
            DEPTH_FORMAT,
        );
        let debug_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("debug panel"),
            source: wgpu::ShaderSource::Wgsl(shaders::DEBUG_PANEL.into()),
        });
        let mut debug_pass = QuadPass::new(
            device,
            &debug_module,
            QuadPassConfig {
                label: "debug panel pass",
                uniform_bytes: 16,
                instance_bytes: 48,
                stream_a_cap: 256,
                stream_b_cap: 8192,
                entry_a: ("quad_vs", "quad_fs"),
                entry_b: ("glyph_vs", "glyph_fs"),
                uses_depth: false,
                second_texture: false,
                nearest_sampler: false,
                swap_streams: false,
            },
            COLOR_FORMAT,
            DEPTH_FORMAT,
        );
        debug_pass.rebuild_bind(device, &glyph_view, None);
        Self {
            avatar_pass,
            drop_pass,
            outline_pass,
            crack_pass,
            viewmodel_pass,
            weather_pass,
            projectile_pass,
            name_tag_pass,
            hud_pass,
            debug_pass,
            overlay_uniform,
            water_tint_uniform,
            overlay_pipeline,
            overlay_bind,
            water_tint_bind,
            glyph_atlas,
            glyph_view,
        }
    }
}

impl OffscreenRenderer {
    pub(super) fn record_overlays(
        &mut self,
        input: &FrameInput,
        validated: &ValidatedFrame<'_>,
        frame_view: &wgpu::TextureView,
        encoder: &mut wgpu::CommandEncoder,
        water_visible: bool,
    ) {
        // 名牌(帧序:双手之后、overlay 之前)。
        if let Some((uniform, backgrounds, glyphs)) = validated.name_tag_segment {
            self.passes.name_tag_pass.upload_and_record(
                &self.queue,
                encoder,
                frame_view,
                Some(&self.depth_view),
                uniform,
                backgrounds,
                glyphs,
            );
        }
        // 全屏叠加(Go 顺序:名牌之后、HUD 之前):水下水色与伤害红边**共用一条
        // render pass 与一条管线**,只是各自的 uniform 不同。
        //
        // 两者合并成一个 pass 是有意的:src/render 下的 render pass 起始调用点
        // 总数是 water_tests 的一条硬门禁(voxel-visual-presentation 只放宽了恰好
        // 一个额外的半透明阶段),水下视觉不该消费那份额度。
        //
        // 绘制次序是「先水色、后红边」:水色是环境效果,必须垫在受伤反馈下面,
        // 否则红边会被水色冲淡。
        let damage_visible = input.overlay_strength > 0.0;
        if water_visible || damage_visible {
            if water_visible {
                let mut uniform = [0u8; 32];
                for (index, value) in input.water_tint.iter().enumerate() {
                    let clamped = value.clamp(0.0, 1.0);
                    uniform[index * 4..index * 4 + 4].copy_from_slice(&clamped.to_le_bytes());
                }
                // edge = 0:全屏均匀覆盖,不走边缘渐变。
                uniform[16..20].copy_from_slice(&0.0f32.to_le_bytes());
                self.queue
                    .write_buffer(&self.passes.water_tint_uniform, 0, &uniform);
            }
            if damage_visible {
                // 固定红色、0.30 上限与 edge = 1 的边缘渐变:与本文件历史行为逐位
                // 一致,只是颜色与 edge 位从 shader 常量搬进了 uniform。
                // strength 钳制到 1(镜像 Go)。
                let strength = input.overlay_strength.min(1.0);
                let mut uniform = [0u8; 32];
                uniform[0..4].copy_from_slice(&0.65f32.to_le_bytes());
                uniform[12..16].copy_from_slice(&(0.30f32 * strength).to_le_bytes());
                uniform[16..20].copy_from_slice(&1.0f32.to_le_bytes());
                self.queue
                    .write_buffer(&self.passes.overlay_uniform, 0, &uniform);
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("screen tint pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: frame_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.passes.overlay_pipeline);
            if water_visible {
                pass.set_bind_group(0, &self.passes.water_tint_bind, &[]);
                pass.draw(0..3, 0..1);
            }
            if damage_visible {
                pass.set_bind_group(0, &self.passes.overlay_bind, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        // HUD 与调试面板(Go 顺序:overlay 之后,面板最后)。
        if let Some((uniform, quads, glyphs)) = validated.hud_segment {
            self.passes.hud_pass.upload_and_record(
                &self.queue,
                encoder,
                frame_view,
                None,
                uniform,
                quads,
                glyphs,
            );
        }
        if let Some((uniform, quads, glyphs)) = validated.debug_segment {
            self.passes.debug_pass.upload_and_record(
                &self.queue,
                encoder,
                frame_view,
                None,
                uniform,
                quads,
                glyphs,
            );
        }
    }
}
