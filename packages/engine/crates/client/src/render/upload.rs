use super::*;

impl OffscreenRenderer {
    /// 只更新尚未接管绘制的派生世界缓存。
    pub(crate) fn apply_render_world_updates(&mut self, bytes: &[u8]) -> bool {
        self.render_world.apply_update_batch(bytes).is_ok()
    }

    /// 上传材质 atlas:`pixels` 为逐 layer、逐 mip 拼接的 RGBA 字节
    /// (与 Go `Registry.UploadTo` 写入 GPU 的字节完全一致)。
    pub fn upload_atlas(&mut self, layers: u32, pixels: &[u8]) -> bool {
        if self.prepared_benchmark_batch.is_some() {
            return false;
        }
        let bytes_per_layer: usize = (0..ATLAS_MIPS)
            .map(|mip| {
                let size = (ATLAS_TEX_SIZE >> mip).max(1) as usize;
                size * size * 4
            })
            .sum();
        if layers == 0 || pixels.len() != bytes_per_layer * layers as usize {
            return false;
        }
        let atlas = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("block-textures"),
            size: wgpu::Extent3d {
                width: ATLAS_TEX_SIZE,
                height: ATLAS_TEX_SIZE,
                depth_or_array_layers: layers,
            },
            mip_level_count: ATLAS_MIPS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut offset = 0usize;
        for layer in 0..layers {
            for mip in 0..ATLAS_MIPS {
                let size = (ATLAS_TEX_SIZE >> mip).max(1);
                let bytes = (size * size * 4) as usize;
                self.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &atlas,
                        mip_level: mip,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: layer,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &pixels[offset..offset + bytes],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(size * 4),
                        rows_per_image: Some(size),
                    },
                    wgpu::Extent3d {
                        width: size,
                        height: size,
                        depth_or_array_layers: 1,
                    },
                );
                offset += bytes;
            }
        }
        let atlas_view = atlas.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        // 远环与近环共用同一图集与采样器:世界坐标 UV 才能跨远/近环连续。
        self.lod_pass
            .rebuild_bind(&self.device, &atlas_view, &self.sampler);
        // 裂纹 overlay 与 terrain/water/lod 共用同一图集与采样器:atlas
        // 上传即随之重建绑定,帧内不再创建任何绑定资源。
        self.passes
            .crack_pass
            .rebuild_bind(&self.device, &atlas_view, &self.sampler);
        // 实体三 pass(avatar/drop/轮廓)与 terrain 共用同一方块图集:纯色
        // 分支不采样但绑定必须存在,牛身贴图分支经材质层号采样。
        self.passes
            .avatar_pass
            .rebuild_bind(&self.device, &atlas_view, &self.sampler);
        self.passes
            .drop_pass
            .rebuild_bind(&self.device, &atlas_view, &self.sampler);
        self.passes
            .outline_pass
            .rebuild_bind(&self.device, &atlas_view, &self.sampler);
        self.passes
            .viewmodel_pass
            .rebuild_bind(&self.device, &atlas_view, &self.sampler);
        self.passes
            .weather_pass
            .rebuild_bind(&self.device, &atlas_view, &self.sampler);
        self.passes
            .projectile_pass
            .rebuild_bind(&self.device, &atlas_view, &self.sampler);
        self.terrain_bind = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("terrain resources"),
            layout: &self.terrain_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.camera.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.instances.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.origins.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        }));
        // water bind 与 terrain 同 layout、同 atlas,只把 binding 1 的实例缓冲
        // 换成 water_instances。两者在 atlas 上传时一次性建好,帧内不再创建
        // 任何绑定资源。
        self.water_bind = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water resources"),
            layout: &self.terrain_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.camera.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.water_instances.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.origins.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        }));
        true
    }

    /// 上传/替换一个 section 的两条 packed face 流(均为 8 字节/面,已 Pack):
    /// `opaque` 走 GPU culling 与单次 indirect terrain draw,`water` 走独立的
    /// 半透明 water pass。两条都为空等价于 drop。
    ///
    /// 返回 false 表示某个池或 origin 槽位不足;此时该区段已完全退回未上传态,
    /// 不留半条流。
    pub fn upload_section(&mut self, pos: (i32, i32, i32), opaque: &[u8], water: &[u8]) -> bool {
        if self.prepared_benchmark_batch.is_some() {
            return false;
        }
        debug_assert_eq!(opaque.len() % 8, 0);
        debug_assert_eq!(water.len() % 8, 0);
        if opaque.is_empty() && water.is_empty() {
            self.drop_section(pos);
            return true;
        }
        let need_opaque = (opaque.len() / 8) as u32;
        let need_water = (water.len() / 8) as u32;
        // 先摘出旧记录:两条流各自 realloc,任一失败都要把另一条也回滚。
        let previous = self.sections.remove(&pos);
        let origin_idx = match &previous {
            Some(slot) => slot.origin_idx,
            None => match self.take_origin() {
                Some(idx) => idx,
                None => return false,
            },
        };
        let old_opaque = previous.as_ref().and_then(|slot| slot.alloc);
        let old_water = previous.as_ref().and_then(|slot| slot.water);
        let Some(alloc) = reallocate(&mut self.pool, old_opaque, need_opaque) else {
            if let Some(old) = old_water {
                self.water_pool.free(old);
            }
            self.free_origins.push(origin_idx);
            return false;
        };
        let Some(water_alloc) = reallocate(&mut self.water_pool, old_water, need_water) else {
            if let Some(new) = alloc {
                self.pool.free(new);
            }
            self.free_origins.push(origin_idx);
            return false;
        };

        if let Some(alloc) = alloc {
            self.queue.write_buffer(
                &self.faces,
                u64::from(alloc.offset) * BYTES_PER_POOL_FACE,
                opaque,
            );
        }
        if let Some(alloc) = water_alloc {
            // water pass 不接 culling,没有 cull compute 替它展开 origin,
            // 因此这里就把 8 字节的 quad 补成与 cull 输出同布局的 16 字节实例:
            // `vec4u(lo, hi, origin_idx, 0)`。水面几何只在区段重新网格化时变,
            // 这份展开随之只做一次,帧内零工作。
            self.water_scratch.clear();
            self.water_scratch
                .reserve(water.len() / 8 * BYTES_PER_VISIBLE_FACE as usize);
            for quad in water.chunks_exact(8) {
                self.water_scratch.extend_from_slice(quad);
                self.water_scratch
                    .extend_from_slice(&origin_idx.to_le_bytes());
                self.water_scratch.extend_from_slice(&0u32.to_le_bytes());
            }
            self.queue.write_buffer(
                &self.water_instances,
                u64::from(alloc.offset) * BYTES_PER_VISIBLE_FACE,
                &self.water_scratch,
            );
        }
        let origin = section_origin(pos);
        let mut origin_bytes = [0u8; 16];
        for (i, v) in origin.iter().enumerate() {
            origin_bytes[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        self.queue
            .write_buffer(&self.origins, u64::from(origin_idx) * 16, &origin_bytes);
        self.sections.insert(
            pos,
            SectionSlot {
                alloc,
                origin_idx,
                face_count: need_opaque,
                water: water_alloc,
                water_count: need_water,
            },
        );
        true
    }

    fn take_origin(&mut self) -> Option<u32> {
        if let Some(idx) = self.free_origins.pop() {
            return Some(idx);
        }
        if self.next_origin >= ORIGIN_SLOTS {
            return None;
        }
        let idx = self.next_origin;
        self.next_origin += 1;
        Some(idx)
    }

    /// 丢弃一个 section;不存在时为幂等空操作。两条流的分配都要归还。
    pub fn drop_section(&mut self, pos: (i32, i32, i32)) -> bool {
        if self.prepared_benchmark_batch.is_some() {
            return false;
        }
        if let Some(slot) = self.sections.remove(&pos) {
            if let Some(alloc) = slot.alloc {
                self.pool.free(alloc);
            }
            if let Some(alloc) = slot.water {
                self.water_pool.free(alloc);
            }
            self.free_origins.push(slot.origin_idx);
        }
        true
    }

    /// 上传/替换一个远环 tile 的壳 quad 字节流(20 字节/quad;空等价
    /// drop)。整 tile 替换语义:重复上传同 tile 即整体替换。失败时
    /// 不触碰任何既有 tile;失败原因见 [`lod::LodUploadError`]。
    pub fn upload_lod_tile(
        &mut self,
        tile: (i32, i32),
        quads: &[u8],
    ) -> Result<(), lod::LodUploadError> {
        if self.prepared_benchmark_batch.is_some() {
            return Err(lod::LodUploadError::Invalid);
        }
        self.lod_pass
            .upload_tile(&self.device, &self.queue, tile, quads)
    }

    /// 丢弃一个远环 tile;不存在时为幂等空操作。
    pub fn drop_lod_tile(&mut self, tile: (i32, i32)) -> bool {
        if self.prepared_benchmark_batch.is_some() {
            return false;
        }
        self.lod_pass.drop_tile(tile);
        true
    }

    /// 设置远环距离雾参数(start 起雾距离、full 全雾距离,block);校验
    /// 契约与 FFI setter 出口一致(start > 0 且 full > start,NaN 拒绝),
    /// 非法参数返回 false 且不改变状态。默认 768/1152 锚定
    /// lodFarMultiplier=3 的默认几何;5.2 接线按配置推导后调用。
    pub fn set_lod_fog(&mut self, start: f32, full: f32) -> bool {
        if self.prepared_benchmark_batch.is_some() {
            return false;
        }
        self.lod_pass.set_fog(start, full)
    }

    /// 已上传远环 tile 数,供测试断言替换/丢弃语义。
    pub fn lod_tile_count(&self) -> usize {
        self.lod_pass.tile_count()
    }

    /// 上传字形图集的一块 R8 矩形;越界或长度不符返回 false。
    /// 内容必须与 Go `GlyphAtlas` 写入自身纹理的字节一致(单源约定)。
    pub fn upload_glyph_rect(&mut self, x: u32, y: u32, w: u32, h: u32, pixels: &[u8]) -> bool {
        if self.prepared_benchmark_batch.is_some() {
            return false;
        }
        if w == 0
            || h == 0
            || x.checked_add(w).is_none_or(|edge| edge > GLYPH_ATLAS_SIZE)
            || y.checked_add(h).is_none_or(|edge| edge > GLYPH_ATLAS_SIZE)
            || pixels.len() != (w * h) as usize
        {
            return false;
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.passes.glyph_atlas,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        true
    }

    /// 上传 HUD 图集(一次性 RGBA;重复上传替换);长度不符返回 false。
    pub fn upload_hud_atlas(&mut self, width: u32, height: u32, pixels: &[u8]) -> bool {
        if self.prepared_benchmark_batch.is_some() {
            return false;
        }
        if width == 0 || height == 0 || pixels.len() != (width * height * 4) as usize {
            return false;
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hotbar texture atlas"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let hud_view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.passes
            .hud_pass
            .rebuild_bind(&self.device, &self.passes.glyph_view, Some(&hud_view));
        self.hud_atlas = Some(texture);
        true
    }
}
