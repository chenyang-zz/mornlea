//! 远环 LOD 壳 pass(client ABI v6)。
//!
//! 远环由 engine `mornlea_lod_shell` 生产的确定性纯地表壳构成:每 tile
//! (4×4 chunk = 64×64 列)一条 20 字节/quad 的世界坐标 quad 流。本模块
//! 在 CPU 侧把 quad 流装配为世界坐标顶点缓冲(不复用近环 section 的
//! 4-bit 局部网格编码——装不下世界坐标大 quad),GPU 侧用独立管线绘制:
//! 顶点按世界坐标推导 terrain UV(与近环 `terrain.wgsl` 的 `face_uv`
//! 同源),片元按相机距离做距离雾并向天空色 mix(最外缘带全雾)。
//!
//! 帧序裁决:天空 → 远环 → 近环 terrain → 实体/HUD;远环写深度,近环
//! 以更近的深度自然覆盖。剔除:v1 仅 tile 级 CPU 视锥剔除(每帧 ≤ 数十
//! tile),不进 HiZ/GPU culling——远环深度只会让下一帧 HiZ 的遮挡判定
//! 更保守(更少剔除),不会误剔除近环 section。

use std::collections::BTreeMap;

use super::shaders;

/// 壳流中单个 quad 的字节数,与 engine `lod.rs` 的 `encode_shell` 定稿
/// 布局逐字对齐:x i32(0)| z i32(4)| y i32(8)| w u16(12)| d u16(14)|
/// face u8(16)| material u16(17)| shade u8(19)。
pub const LOD_QUAD_BYTES: usize = 20;

/// tile 世界边长(block):4×4 chunk = 64×64 列,与 engine `mornlea_lod_shell`
/// 的 tile 原点语义一致(tile 覆盖 [tile_x×64, tile_x×64+64) 列)。
pub const LOD_TILE_WORLD_BLOCKS: i32 = 64;

/// tile 表容量上界。Go 调度(`internal/lod` 的 QueueRing/DropOutside)按
/// **切比雪夫方环**(而非圆环)入队,容量必须覆盖最大合法配置的全方环:
/// viewDistance 合法上限 64 chunk × `lodFarMultiplier` 合法上限 8 =
/// 512 chunk 远环半径,每 tile 4×4 chunk → tile 半径 512/4 = 128,全方环
/// (2×128+1)² = 66049(即 257²;方环角块数远超同半径圆环
/// π×128² ≈ 51.5k,按圆环论证会漏掉角区——终审第一段按 viewDistance=32
/// 推导的旧值 32768 也因漏看合法上限 64 而不足)。取 131072(2^17,对
/// 66049 约 2 倍余量,同时保持 2 的幂);5.2 全方播种时峰值上传数不触顶。
/// 超出仍视为编程错误,返回容量不足由 FFI 层转为 CAPACITY。
pub const MAX_LOD_TILES: usize = 131072;

/// 单顶点字节数:world vec3f(12)| layer u32 | shade u32 | axis u32。
const LOD_VERTEX_BYTES: usize = 24;

/// 远环相机 uniform:布局与近环 terrain camera 同源(view_proj +
/// pos/daylight),额外携带雾目标色(= 本帧天空色,随昼夜变化,不新增
/// 独立昼夜状态)与雾距离参数(Ruling 14 参数化)。字节推导:mat4x4f
/// (64)+ vec4f cam_pos(16)+ vec4f fog_color(16)+ vec2f fog(8)= 104,
/// WGSL uniform 结构按最大成员对齐(mat4x4f 的 16)补齐到 112。
const LOD_UNIFORM_BYTES: usize = 112;

/// 默认起雾距离(block):0.5 × 1536。默认几何下近环半径 viewDistance
/// 32 chunk = 512 block,远环半径 lodFarMultiplier 3 × 512 = 1536 block;
/// 半径中点起雾,内侧保持清晰。非默认倍率不做配置面推导——5.2 接线按
/// lodFarMultiplier 计算后经 [`LodPass::set_fog`] / FFI setter 设置。
const DEFAULT_FOG_START: f32 = 768.0;
/// 默认全雾距离(block):0.75 × 1536,全雾带 [1152,1536] 恰为默认半径的
/// 最外 25%,远环外缘完全融入天空色,隐藏壳分辨率边界。
const DEFAULT_FOG_FULL: f32 = 1152.0;

mod geometry;
pub(crate) use geometry::build_tile_vertices;

/// 从列主序 view_proj(mgl32 内存布局,m[c×4+r] = 第 r 行第 c 列)提取
/// 六个视锥平面(Gribb–Hartmann 行组合)。平面约定 a·x+b·y+c·z+d ≥ 0
/// 为内侧;near 面取 z ≥ −1,比 wgpu 的 NDC z ∈ [0,1] 更宽松,只会
/// 少剔除、不会误剔除可见 tile。
pub struct Frustum {
    planes: [[f32; 4]; 6],
}

impl Frustum {
    /// 从 view_proj 提取视锥。
    pub(crate) fn from_view_proj(view_proj: &[f32; 16]) -> Self {
        let row = |r: usize| {
            [
                view_proj[r],
                view_proj[4 + r],
                view_proj[8 + r],
                view_proj[12 + r],
            ]
        };
        let r0 = row(0);
        let r1 = row(1);
        let r2 = row(2);
        let r3 = row(3);
        let mut planes = [[0f32; 4]; 6];
        for i in 0..4 {
            planes[0][i] = r3[i] + r0[i]; // left
            planes[1][i] = r3[i] - r0[i]; // right
            planes[2][i] = r3[i] + r1[i]; // bottom
            planes[3][i] = r3[i] - r1[i]; // top
            planes[4][i] = r3[i] + r2[i]; // near
            planes[5][i] = r3[i] - r2[i]; // far
        }
        Self { planes }
    }

    /// AABB 相交测试:p-vertex(逐轴取平面法向正侧的角点)在任一平面
    /// 外侧即整个盒子在视锥外。
    pub(crate) fn intersects_aabb(&self, min: [f32; 3], max: [f32; 3]) -> bool {
        for plane in &self.planes {
            let px = if plane[0] > 0.0 { max[0] } else { min[0] };
            let py = if plane[1] > 0.0 { max[1] } else { min[1] };
            let pz = if plane[2] > 0.0 { max[2] } else { min[2] };
            if plane[0] * px + plane[1] * py + plane[2] * pz + plane[3] < 0.0 {
                return false;
            }
        }
        true
    }
}

/// 一个已上传的远环 tile:顶点缓冲、顶点数与 Y 界(X/Z 界由 tile 坐标
/// 推导,见 [`LodPass::record`])。
struct LodTile {
    vertices: wgpu::Buffer,
    vertex_count: u32,
    min_y: f32,
    max_y: f32,
}

/// 远环 tile 上传失败原因,FFI 层转为对应 status。
#[derive(Debug, PartialEq, Eq)]
pub enum LodUploadError {
    /// 壳流非法(长度非 20 倍数或 face 越界)。
    Invalid,
    /// tile 表容量耗尽(超出 [`MAX_LOD_TILES`])。
    Capacity,
}

/// 远环 pass 的 GPU 资源与 tile 表。bind group 在材质 atlas 上传后经
/// [`LodPass::rebuild_bind`] 建立(与近环 terrain 同一图集、同一采样器,
/// 保证远/近环贴图连续)。
pub struct LodPass {
    pipeline: wgpu::RenderPipeline,
    bind: Option<wgpu::BindGroup>,
    uniform: wgpu::Buffer,
    /// 距离雾参数(起雾/全雾距离,block),随 [`LodPass::set_fog`] 更新,
    /// 每帧由 `write_camera` 写入 uniform;默认值锚定 multiplier=3 的
    /// 默认几何(见 [`DEFAULT_FOG_START`]/[`DEFAULT_FOG_FULL`])。
    fog_start: f32,
    fog_full: f32,
    /// BTreeMap保证 tile 遍历序确定(坐标升序),同输入同录制序;
    /// 不透明深度写入的最终图像本就与 draw 顺序无关,这里是双保险。
    tiles: BTreeMap<(i32, i32), LodTile>,
}

impl LodPass {
    /// 创建 pass:管线状态镜像近环 terrain(TriangleList、CCW、无背面
    /// 剔除、BlendReplace、深度写开 + Less 比较),差别只在顶点布局——
    /// 世界坐标顶点缓冲而非 storage 实例拉取。
    pub fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("lod layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lod"),
            source: wgpu::ShaderSource::Wgsl(shaders::LOD.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lod"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: LOD_VERTEX_BYTES as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        // world vec3f。
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 0,
                            shader_location: 0,
                        },
                        // 材质 layer(u32;WGSL 转 f32)。
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Uint32,
                            offset: 12,
                            shader_location: 1,
                        },
                        // 着色权重原始值(u32;WGSL 除以 255)。
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Uint32,
                            offset: 16,
                            shader_location: 2,
                        },
                        // UV 面轴(0/1/2,与近环 face_uv 的 axis 同语义)。
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Uint32,
                            offset: 20,
                            shader_location: 3,
                        },
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: super::DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lod camera"),
            size: LOD_UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            bind: None,
            uniform,
            fog_start: DEFAULT_FOG_START,
            fog_full: DEFAULT_FOG_FULL,
            tiles: BTreeMap::new(),
        }
    }

    /// 设置距离雾参数(start 起雾距离、full 全雾距离,block)。校验契约
    /// 与 FFI setter 出口一致:start > 0 且 full > start(NaN 与任一比较
    /// 为 false 的取值天然被拒),非法参数返回 false 且不改变既有状态。
    pub fn set_fog(&mut self, start: f32, full: f32) -> bool {
        if !(start > 0.0 && full > start) {
            return false;
        }
        self.fog_start = start;
        self.fog_full = full;
        true
    }

    /// (重)建 bind group:材质图集与采样器直接复用近环 terrain 的对象
    /// (同一图集、同一采样参数,世界坐标 UV 才能跨远/近环连续)。
    pub fn rebuild_bind(
        &mut self,
        device: &wgpu::Device,
        atlas_view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) {
        self.bind = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lod resources"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        }));
    }

    /// tile 表是否为空;空时渲染帧完全跳过本 pass(不写 uniform、不提取
    /// 视锥),保证禁用远环的帧路径与既有行为逐位一致。
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    /// 已上传 tile 数,供测试断言替换/丢弃语义。
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    /// 上传/替换一个 tile 的壳 quad 流:整 tile 替换语义(复用近环 section
    /// 的覆盖语义,重复上传同 tile 即整体替换);空流等价 drop。失败时
    /// 不触碰任何已有 tile。
    pub fn upload_tile(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        tile: (i32, i32),
        quads: &[u8],
    ) -> Result<(), LodUploadError> {
        if quads.is_empty() {
            self.tiles.remove(&tile);
            return Ok(());
        }
        let Some((vertices, bounds)) = build_tile_vertices(quads) else {
            return Err(LodUploadError::Invalid);
        };
        if !self.tiles.contains_key(&tile) && self.tiles.len() >= MAX_LOD_TILES {
            return Err(LodUploadError::Capacity);
        }
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lod tile vertices"),
            size: vertices.len() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buffer, 0, &vertices);
        // 替换语义:insert 覆盖旧 tile,旧缓冲随值替换被 drop 归还。
        self.tiles.insert(
            tile,
            LodTile {
                vertices: buffer,
                vertex_count: (vertices.len() / LOD_VERTEX_BYTES) as u32,
                min_y: bounds[0],
                max_y: bounds[1],
            },
        );
        Ok(())
    }

    /// 丢弃一个 tile;不存在时为幂等空操作。
    pub fn drop_tile(&mut self, tile: (i32, i32)) {
        self.tiles.remove(&tile);
    }

    /// 写入本帧相机 uniform:view_proj、相机位置 + 昼夜亮度(与近环
    /// terrain camera 同一语义)、雾目标色(= 本帧天空色)与当前雾距离
    /// 参数(`set_fog` 状态,默认 768/1152)。
    pub fn write_camera(
        &self,
        queue: &wgpu::Queue,
        view_proj: &[f32; 16],
        pos: &[f32; 3],
        daylight: f32,
        fog_color: &[f32; 4],
    ) {
        let mut data = [0u8; LOD_UNIFORM_BYTES];
        for (i, v) in view_proj.iter().enumerate() {
            data[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        data[64..68].copy_from_slice(&pos[0].to_le_bytes());
        data[68..72].copy_from_slice(&pos[1].to_le_bytes());
        data[72..76].copy_from_slice(&pos[2].to_le_bytes());
        data[76..80].copy_from_slice(&daylight.to_le_bytes());
        for i in 0..4 {
            data[80 + i * 4..84 + i * 4].copy_from_slice(&fog_color[i].to_le_bytes());
        }
        data[96..100].copy_from_slice(&self.fog_start.to_le_bytes());
        data[100..104].copy_from_slice(&self.fog_full.to_le_bytes());
        queue.write_buffer(&self.uniform, 0, &data);
    }

    /// 在既有 render pass 内录制远环绘制:逐 tile CPU 视锥剔除后每 tile
    /// 一次非索引 draw。调用方保证此录制发生在天空之后、近环 terrain
    /// 之前(帧序裁决),且 pass 的深度附件已清空。
    pub fn record(&self, pass: &mut wgpu::RenderPass<'_>, frustum: &Frustum) {
        let Some(bind) = &self.bind else {
            return;
        };
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, bind, &[]);
        let extent = LOD_TILE_WORLD_BLOCKS as f32;
        for ((tile_x, tile_z), tile) in &self.tiles {
            let base_x = (tile_x * LOD_TILE_WORLD_BLOCKS) as f32;
            let base_z = (tile_z * LOD_TILE_WORLD_BLOCKS) as f32;
            // tile 级视锥剔除:X/Z 用 tile 名义范围(壳几何构造上不越界),
            // Y 用装配时扫得的紧界。
            if !frustum.intersects_aabb(
                [base_x, tile.min_y, base_z],
                [base_x + extent, tile.max_y, base_z + extent],
            ) {
                continue;
            }
            pass.set_vertex_buffer(0, tile.vertices.slice(..));
            pass.draw(0..tile.vertex_count, 0..1);
        }
    }
}

#[cfg(test)]
#[path = "lod_tests.rs"]
mod tests;
