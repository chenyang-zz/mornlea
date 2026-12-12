use super::*;

impl OffscreenRenderer {
    pub(super) fn record_frame(
        &mut self,
        input: &FrameInput,
        validated: &ValidatedFrame<'_>,
        frame_view: &wgpu::TextureView,
        encoder: &mut wgpu::CommandEncoder,
    ) -> FrameResult {
        // 构建候选 record(编码镜像 Go sectionRecords)。
        let mut records: Vec<u8> = Vec::with_capacity(input.visible.len() * SECTION_RECORD_BYTES);
        let mut candidates = 0u32;
        for pos in &input.visible {
            let Some(slot) = self.sections.get(pos) else {
                continue;
            };
            // 只有水面的区段对不透明 draw 没有贡献,不进候选 record。
            let Some(alloc) = slot.alloc else {
                continue;
            };
            for v in section_origin(*pos) {
                records.extend_from_slice(&v.to_le_bytes());
            }
            records.extend_from_slice(&alloc.offset.to_le_bytes());
            records.extend_from_slice(&slot.face_count.to_le_bytes());
            records.extend_from_slice(&slot.origin_idx.to_le_bytes());
            records.extend_from_slice(&0u32.to_le_bytes());
            candidates += 1;
        }
        if !records.is_empty() {
            self.queue.write_buffer(&self.cull_sections, 0, &records);
        }
        // camera / sky uniform(布局镜像 writeCameraBytes / writeSkyCameraBytes)。
        let mut camera_data = [0u8; 80];
        write_f32s(&mut camera_data, 0, &input.view_proj);
        write_f32s(
            &mut camera_data,
            64,
            &[input.pos[0], input.pos[1], input.pos[2], input.daylight],
        );
        self.queue.write_buffer(&self.camera, 0, &camera_data);
        let mut sky_data = [0u8; 112];
        write_f32s(&mut sky_data, 0, &input.view_proj_inv);
        write_f32s(
            &mut sky_data,
            64,
            &[
                input.sun_direction[0],
                input.sun_direction[1],
                input.sun_direction[2],
                input.daylight,
                input.star_visibility,
            ],
        );
        sky_data[84..88].copy_from_slice(&input.cloud_macro_x.to_le_bytes());
        // 天气灰度进 sky uniform 预留位:总量仍为 112 字节,既有字段偏移不动,
        // 沿用同一份 fullscreen sky draw(见 `weather::write_sky_weather`)。
        weather::write_sky_weather(&mut sky_data, input.weather_gray);
        write_f32s(
            &mut sky_data,
            96,
            &[input.pos[0], input.pos[1], input.pos[2], input.cloud_local],
        );
        self.queue.write_buffer(&self.sky_camera, 0, &sky_data);

        // HiZ 启用条件镜像 Go:金字塔有效且相机稳定(保守:任何可辨认的
        // 变化都禁用一帧,只会少剔除,不会制造破洞)。
        let camera_stable = self.have_last_camera
            && vec3_len(sub3(input.pos, self.last_pos)) <= 1.0
            && mat_approx_equal(&input.view_proj, &self.last_view_proj, 1e-5);
        let use_hiz = self.hiz.valid && camera_stable;

        // cull uniform:布局由 `CullUniforms`(cull.wgsl)定义。flags.x 是 HiZ
        // 启用位;flags.y 是候选 section 数,`cs_scan` 靠它划前缀和边界。
        let mut cull_data = [0u8; 128];
        write_f32s(&mut cull_data, 0, &input.pos);
        write_f32s(&mut cull_data, 16, &input.view_proj);
        write_f32s(
            &mut cull_data,
            80,
            &[
                self.hiz.viewport_w as f32,
                self.hiz.viewport_h as f32,
                (self.hiz.levels - 1) as f32,
            ],
        );
        write_f32s(
            &mut cull_data,
            96,
            &[
                self.hiz.viewport_w as f32 / self.hiz.padded_w as f32,
                self.hiz.viewport_h as f32 / self.hiz.padded_h as f32,
            ],
        );
        if use_hiz {
            cull_data[112..116].copy_from_slice(&1u32.to_le_bytes());
        }
        cull_data[116..120].copy_from_slice(&candidates.to_le_bytes());
        self.queue.write_buffer(&self.cull_uniforms, 0, &cull_data);

        // cull bind:启用 HiZ 绑真金字塔,否则绑 dummy(镜像 rebuildBind)。
        if use_hiz != self.cull_uses_hiz {
            let hiz_view = if use_hiz {
                &self.hiz.full_view
            } else {
                &self.dummy_hiz_view
            };
            self.cull_bind = make_cull_bind(
                &self.device,
                &self.cull_layout,
                &self.cull_uniforms,
                &self.cull_sections,
                &self.faces,
                &self.instances,
                &self.indirect,
                &self.cull_counts,
                hiz_view,
            );
            self.cull_uses_hiz = use_hiz;
        }

        // 远环:无 tile 时完全跳过(uniform 与视锥都不产生),禁用远环的
        // 帧路径与既有行为一致;有 tile 时写相机 uniform 并提取视锥供
        // pass 内的 tile 级 CPU 剔除。
        let lod_frustum = if self.lod_pass.is_empty() {
            None
        } else {
            self.lod_pass.write_camera(
                &self.queue,
                &input.view_proj,
                &input.pos,
                input.daylight,
                &input.sky_color,
            );
            Some(Frustum::from_view_proj(&input.view_proj))
        };

        encoder.copy_buffer_to_buffer(&self.zero_args, 0, &self.indirect, 0, 20);
        // cull 三段确定性紧凑(计数 → 前缀和 → 定槽写入),三段各占一个
        // compute pass,靠 pass 边界保证上一段的 storage 写对下一段可见。
        // 实例槽位顺序 MUST NOT 依赖 invocation 完成顺序(曾经的原子追加让
        // 远处等深度重叠面的胜者随进程启动随机翻转,golden 门禁逐像素比对
        // 直接拦截);候选为 0 时三段全跳过,`zero_args` 模板已把
        // instance_count 置 0。
        if candidates > 0 {
            for (label, pipeline, groups) in [
                (
                    "terrain cull count pass",
                    &self.cull_count_pipeline,
                    candidates,
                ),
                ("terrain cull scan pass", &self.cull_scan_pipeline, 1),
                (
                    "terrain cull place pass",
                    &self.cull_place_pipeline,
                    candidates,
                ),
            ] {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some(label),
                    timestamp_writes: None,
                });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &self.cull_bind, &[]);
                pass.dispatch_workgroups(groups, 1, 1);
            }
        }
        // 相机浸没时的背景替换:天空 pass 整个跳过,terrain pass 的 clear 色由
        // 天空色换成水色。water_visible 同时决定后面那层全屏水色叠加是否绘制,
        // 两处**必须**是同一个布尔:背景换成水色却不叠加(或反过来)都会让画面
        // 出现前后不一致的色偏。
        //
        // 这是"压低远处可见度"能读成**浑浊**而不是**一堵墙**的关键。可见半径在
        // 水下被压到几个区段,被裁掉的地方不画任何地形;而 clear 色原本是天空色、
        // 其上还盖着一整块天空三角,于是水下抬头看到的是晴空、云、太阳和星星,
        // 切边成为一条硬边。换成水色之后,裁掉的区域与远景水色连成一片,切边只
        // 剩"地形与水色之间的残余对比",由随后那层全屏水色叠加继续压低。
        //
        // 代价:浸没时看不到水面之上的天空(浅水抬头也是一片水色)。这是刻意接受
        // 的——水下能见度低本来就意味着看不见远处,而保留天空就必然保留那条硬边。
        let water_visible = input.water_tint[3] > 0.0;
        let clear_color = if water_visible {
            [
                input.water_tint[0],
                input.water_tint[1],
                input.water_tint[2],
                1.0,
            ]
        } else {
            input.sky_color
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("terrain pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: frame_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(clear_color[0]),
                            g: f64::from(clear_color[1]),
                            b: f64::from(clear_color[2]),
                            a: f64::from(clear_color[3]),
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            if !water_visible {
                pass.set_pipeline(&self.sky_pipeline);
                pass.set_bind_group(0, &self.sky_bind, &[]);
                pass.draw(0..3, 0..1);
                // 帧序裁决:天空 → 远环 → 近环 terrain。远环写深度,近环以
                // 更近的深度自然覆盖;远环深度只会让下一帧 HiZ 的遮挡判定
                // 更保守(更少剔除),不会误剔除近环 section。
                // 水下(water tint 激活)时天空被全屏水色替换,远环远景同样
                // 不可见,与天空一并跳过——远环壳不得从水色里透出。
                if let Some(frustum) = &lod_frustum {
                    self.lod_pass.record(&mut pass, frustum);
                }
            }
            if let Some(bind) = &self.terrain_bind {
                pass.set_pipeline(&self.terrain_pipeline);
                pass.set_bind_group(0, bind, &[]);
                pass.set_index_buffer(self.index.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed_indirect(&self.indirect, 0);
            }
        }
        // water pass:排在 terrain pass 之后、HiZ build 之前(design D3)。
        //
        // 三条状态由管线固定:alpha blend、深度测试开、**深度写关**。深度写关是
        // 为了让视线上前后两片水面都可见——互相 depth-cull 会留下明显空洞。
        //
        // 排序粒度**止于区段**:按区段中心到相机的距离平方由远及近,区段内部按
        // 上传顺序绘制,MUST NOT 逐面排序(逐面排序是每帧的动态工作,与"预热后
        // 零分配"冲突)。water 不接 GPU culling,走普通 draw_indexed。
        //
        // water_draws 跨帧复用(take/放回只是为了避开 self 的借用冲突),预热后
        // 不再有堆分配。
        let mut draws = std::mem::take(&mut self.water_draws);
        draws.clear();
        for pos in &input.visible {
            let Some(slot) = self.sections.get(pos) else {
                continue;
            };
            let (Some(alloc), true) = (slot.water, slot.water_count > 0) else {
                continue;
            };
            let origin = section_origin(*pos);
            let center = [
                origin[0] as f32 + 8.0,
                origin[1] as f32 + 8.0,
                origin[2] as f32 + 8.0,
            ];
            let offset = sub3(center, input.pos);
            let distance2 = offset[0] * offset[0] + offset[1] * offset[1] + offset[2] * offset[2];
            draws.push((distance2, alloc, slot.water_count));
        }
        if let (Some(bind), false) = (&self.water_bind, draws.is_empty()) {
            sort_water_draws(&mut draws);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("water pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: frame_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.water_pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.set_index_buffer(self.index.slice(..), wgpu::IndexFormat::Uint32);
            for &(_, alloc, count) in &draws {
                // first_instance 直接就是实例在水面池中的起始下标:WebGPU 的
                // `@builtin(instance_index)` 从 firstInstance 起算。
                pass.draw_indexed(0..6, 0, alloc.offset..alloc.offset + count);
            }
        }
        self.water_draws = draws;
        self.hiz.build(&self.device, encoder, &self.depth_view);
        // 实体 pass:顺序镜像 app_frame(avatar → item drop),空段跳过。
        if !input.avatar_instances.is_empty() {
            self.passes.avatar_pass.upload(
                &self.queue,
                &input.view_proj,
                input.daylight,
                &input.avatar_instances,
            );
            self.passes
                .avatar_pass
                .record(encoder, frame_view, &self.depth_view, "avatar pass");
        }
        if !input.drop_instances.is_empty() {
            self.passes.drop_pass.upload(
                &self.queue,
                &input.view_proj,
                input.daylight,
                &input.drop_instances,
            );
            self.passes
                .drop_pass
                .record(encoder, frame_view, &self.depth_view, "item drop pass");
        }
        // 轮廓 pass(帧序:drop 之后、裂纹之前)。
        if !input.outline.is_empty() {
            self.passes.outline_pass.upload(
                &self.queue,
                &input.view_proj,
                input.daylight,
                &input.outline,
            );
            self.passes.outline_pass.record(
                encoder,
                frame_view,
                &self.depth_view,
                "block outline pass",
            );
        }
        // 裂纹 pass(帧序:轮廓 → 裂纹 → 双手 → 名牌;世界实体之后、HUD 之前,与
        // outline 同带)。atlas 未上传时 record 内部整段跳过(与 terrain_bind
        // 的 Option 跳过同语义),不开始任何 render pass。
        if !input.crack_instances.is_empty() {
            self.passes.crack_pass.upload(
                &self.queue,
                &input.view_proj,
                input.daylight,
                &input.crack_instances,
            );
            self.passes
                .crack_pass
                .record(encoder, frame_view, &self.depth_view, "crack pass");
        }
        // 双手 viewmodel(帧序:裂纹之后、名牌之前)。相机空间叠加层:世界
        // pass 之后、名牌与全屏叠加、HUD、调试面板之前绘制,不遮挡名牌、
        // 准星与面板;空段跳过录制,无段帧的 draw 选择与变更前一致。超限已
        // 在 validate_frame 整帧拒绝,此处只处理合法非空流,不做任何摆动
        // 推测(相位由 Go 编码侧烘焙进实例变换)。
        if viewmodel::wants_draw(&input.viewmodel_instances) {
            debug_assert!(viewmodel::instances_valid(&input.viewmodel_instances));
            self.passes.viewmodel_pass.upload(
                &self.queue,
                &input.view_proj,
                input.daylight,
                &input.viewmodel_instances,
            );
            self.passes.viewmodel_pass.record(
                encoder,
                frame_view,
                &self.depth_view,
                viewmodel::VIEWMODEL_PASS_LABEL,
            );
        }
        // 降水粒子(帧序:双手之后、名牌之前)。世界空间不透明叠加层:名牌与
        // 全屏叠加、HUD、调试面板之前绘制,不遮挡名牌、准星与面板;空段跳过
        // 录制,晴天帧的 draw 选择与变更前一致。超限已在 validate_frame 整帧
        // 拒绝,此处只处理合法非空流,不做任何天气推测(形态已由 Go 编码侧烘焙
        // 进实例变换)。
        if weather::wants_draw(&input.precip_instances) {
            debug_assert!(weather::instances_valid(&input.precip_instances));
            self.passes.weather_pass.upload(
                &self.queue,
                &input.view_proj,
                input.daylight,
                &input.precip_instances,
            );
            self.passes.weather_pass.record(
                encoder,
                frame_view,
                &self.depth_view,
                weather::WEATHER_PASS_LABEL,
            );
        }
        // 权威投射物(帧序:avatar → 掉落物 → 轮廓 → 裂纹 → 双手 → 降水之
        // 后、名牌之前)。世界空间不透明叠加层的末端:高速小目标不被降水粒
        // 子整片遮盖,又先于名牌/全屏叠加/HUD 等屏幕空间层;空段跳过录制,
        // 无段帧的 draw 选择与变更前一致。超限已在 validate_frame 整帧拒
        // 绝,此处只处理合法非空流,不做任何弹道推测(取向与配色已由 Go 编
        // 码侧烘焙进实例变换)。复用实体通道录制,不新增 render pass 调用
        // 点,半透明阶段预算门禁计数不变。
        if projectile::wants_draw(&input.projectile_instances) {
            debug_assert!(projectile::instances_valid(&input.projectile_instances));
            self.passes.projectile_pass.upload(
                &self.queue,
                &input.view_proj,
                input.daylight,
                &input.projectile_instances,
            );
            self.passes.projectile_pass.record(
                encoder,
                frame_view,
                &self.depth_view,
                projectile::PROJECTILE_PASS_LABEL,
            );
        }
        self.record_overlays(input, validated, frame_view, encoder, water_visible);

        // 菜单层由进程内 WebView 承担,不在本渲染帧内;上行事件由桥队列
        // 直供 drain 出口,与渲染帧解耦。
        self.last_pos = input.pos;
        self.last_view_proj = input.view_proj;
        self.have_last_camera = true;
        FrameResult::Rendered
    }
}
