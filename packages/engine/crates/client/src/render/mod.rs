//! Rust client 的 wgpu 世界渲染器。
//!
//! 本模块同时承载交互 windowed surface 与 offscreen capture/benchmark 的生产
//! GPU 后端；全部 GPU pass 由 Rust client 持有。Go `internal/render` 保留 CPU
//! mesh、visibility 与 frame input 准备，不是生产 GPU renderer；offscreen 路径
//! 仍由 Go 侧现有逐字节图像对照测试验证。GPU 数据流逐一镜像 Go 版:全局 face 池(packed u64 face)、
//! origin 槽位、32 字节 section record、cull compute 写 visible instances
//! 与 indirect args、单次 indexed indirect draw、sky 全屏三角与 HiZ
//! 金字塔遮挡。uniform 布局、clear 值与 pass 顺序保持一致,保证同输入
//! 同图像。远环 LOD 壳 pass(v6)绘制在天空与近环 terrain 之间:世界
//! 坐标大 quad + 距离雾 + tile 级 CPU 视锥剔除,不进 HiZ/GPU culling。
//! 菜单层已迁进程内 WKWebView(client ABI v12):本模块不含任何菜单 pass。
//!
//! 约束:
//! - color `Bgra8UnormSrgb`(Go capture 同格式),depth `Depth32Float`;
//! - mesh packed face 字节只在 section 变脏时过境一次;
//! - 每帧一次 [`OffscreenRenderer::render_frame`],帧内无逐 pass FFI。

mod allocation;
use allocation::reallocate;
mod depth;
mod frame;
mod pipelines;
mod record;
mod setup;
mod upload;
use pipelines::{
    buffer_layout_entry, make_compute_pipeline, make_cull_bind, make_render_pipeline,
    mat_approx_equal, section_origin, sub3, u32s_to_bytes, vec3_len, write_f32s,
};

pub mod crack;
#[cfg(test)]
mod cull_tests;
pub mod entity;
#[cfg(test)]
mod farmland_tests;
pub mod lod;
mod passes;
#[cfg(test)]
mod plant_tests;
pub mod pool;
pub mod projectile;
pub mod quads;
pub mod shaders;
#[cfg(test)]
mod side_tests;
use passes::DrawPasses;
mod target;
pub mod viewmodel;
#[cfg(test)]
mod water_tests;
pub mod weather;
mod world;
#[cfg(test)]
mod world_tests;

use std::collections::HashMap;

use self::world::RenderWorld;
use crack::CrackPass;
use entity::{EntityPass, EntityPipelineKind};
use lod::{Frustum, LodPass};
use pool::{Alloc, Pool};
use quads::{QuadPass, QuadPassConfig};
use target::RenderTarget;

/// 离屏 color 格式,必须与 Go capture 的 `FormatBGRA8UnormSrgb` 一致。
pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
/// 深度格式,与 Go 渲染器的 `FormatDepth32Float` 一致。
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// benchmark 单批固定录制的最大帧数。
pub const BENCHMARK_BATCH_MAX_REPETITIONS: u32 = 256;

// 容量与 Go 渲染器默认值一致(pool 面数、origin 槽位)。
const POOL_FACES: u32 = 4_500_000;
/// 水面实例池容量(条)。水面不贪心合并、按 1×1 出面,主导项是海面的顶面:
/// 视距 32 → 视半径 33 → (2×33+1)² = 4489 个区块,每区块 16×16 = 256 列,
/// 全海世界的顶面上界 4489×256 ≈ 1.15M 条;岸线与水下地形边缘再贡献侧面。
/// 取 2Mi 条 = 32 MiB 固定显存,约为该上界的 1.8 倍。
///
/// 这个值曾是 512Ki,依据是"一个区段的水面上界 6×256 = 1536 条"——那个算式
/// 错了(区段有 16³ = 4096 格,不是 256 格),而且区段上界本来就推不出整视距的
/// 总量。fluidEnabled 默认打开后,默认世界的实测峰值就在 50 万条上方、恰好
/// 越过 512Ki,抓帧在加载阶段直接以 STATUS_CAPACITY 崩溃。
///
/// 池仍是**一次性**创建的固定容量——water pass MUST NOT 引入每帧动态资源
/// (`voxel-visual-presentation` MODIFIED 写死的边界);上限本身是硬约束,
/// 超出时 upload_section 返回 false 并由调用方以 STATUS_CAPACITY 报错,
/// 不做静默截断。
const WATER_POOL_INSTANCES: u32 = 2 * 1024 * 1024;
const ORIGIN_SLOTS: u32 = 128 * 1024;
/// 每个 pool face 8 字节(packed u64);cull 后每个可见实例 16 字节。
const BYTES_PER_POOL_FACE: u64 = 8;
const BYTES_PER_VISIBLE_FACE: u64 = 16;
/// section record 布局:origin vec4<i32> + face_offset/count/origin_idx/pad。
const SECTION_RECORD_BYTES: usize = 32;
/// 材质 atlas:16×16 像素、5 级 mip,与 Go `internal/assets` 一致。
pub const ATLAS_TEX_SIZE: u32 = 16;
/// atlas mip 层数。
pub const ATLAS_MIPS: u32 = 5;
/// section Y 槽位的世界基准:SectionPos.Y 从 0 起,世界 Y 从 core.MinY 起。
const WORLD_MIN_Y: i32 = -64;
/// 字形图集边长(像素,R8),与 Go `glyphAtlasSize` 一致。
pub const GLYPH_ATLAS_SIZE: u32 = 1024;

/// 一帧渲染的结果:输入违约、surface 不可用跳帧、或成功。
#[derive(Debug, PartialEq, Eq)]
pub enum FrameResult {
    /// 输入违约,未触碰任何 GPU 状态。
    Invalid,
    /// 结构化 UI 输出队列容量不足，本帧事件未入队。
    Capacity,
    /// 窗口 surface 获取失败(遮挡/过期),本帧跳过。
    Skipped,
    /// 渲染完成(窗口模式已 present)。
    Rendered,
}

/// 渲染器创建失败的稳定原因,FFI 层转错误状态码。
#[derive(Debug)]
pub enum RenderCreateError {
    /// 本机无可用 GPU 适配器(CI 容器常见),调用方应跳过而非失败。
    Adapter,
    /// 设备创建失败。
    Device,
}

/// 一帧渲染输入:相机、昼夜与 Go 侧算好的可见 section 列表。
/// 字段语义与 Go `render.Camera` 一致。
#[derive(Default, Clone)]
pub struct FrameInput {
    /// 视图投影矩阵(列主序,与 mgl32 内存布局一致)。
    pub view_proj: [f32; 16],
    /// 视图投影逆矩阵,sky pass 使用。
    pub view_proj_inv: [f32; 16],
    /// 相机世界位置。
    pub pos: [f32; 3],
    /// 昼夜亮度 `0..1`。
    pub daylight: f32,
    /// 太阳方向。
    pub sun_direction: [f32; 3],
    /// 星空可见度。
    pub star_visibility: f32,
    /// 天空背景色(render pass clear 值)。
    pub sky_color: [f32; 4],
    /// 云宏观偏移(u32 环绕计数)。
    pub cloud_macro_x: u32,
    /// 云局部偏移。
    pub cloud_local: f32,
    /// 可见 section 位置(BFS+frustum 结果),渲染按此构建候选 record。
    pub visible: Vec<(i32, i32, i32)>,
    /// avatar instance 字节流(布局与 Go encodeAvatarPartsInto 一致);
    /// 空表示本帧无 avatar。
    pub avatar_instances: Vec<u8>,
    /// 掉落物 instance 字节流(与 avatar 同布局);空表示本帧无掉落物。
    pub drop_instances: Vec<u8>,
    /// 目标方块轮廓参数字节;空表示本帧无轮廓。
    pub outline: Vec<u8>,
    /// 采掘裂纹 overlay 实例流(80 字节/实例:mat4 + atlas 层号 f32 + 零
    /// 填充,布局与 Go `EncodeBlockCrackInstances` 一致);空表示本帧无裂纹。
    pub crack_instances: Vec<u8>,
    /// 第一人称双手 viewmodel 实例流(96 字节/实例:与 avatar 同布局,Go
    /// `render` 包编码);空表示本帧无双手。本版本只解码入结构,绘制由后续
    /// change 的相机空间叠加 pass 承担。
    pub viewmodel_instances: Vec<u8>,
    /// 天气灰度(0 表示晴天):Go 侧按权威天气的固定因子编码,经 sky uniform
    /// 预留位灰化天空与云;晴天恒为零。
    pub weather_gray: f32,
    /// 降水 instance 字节流(96 字节/实例:与 avatar 同布局,形态已由 Go 侧按
    /// 高度相对雪线选形);空表示本帧无降水(晴天)。
    pub precip_instances: Vec<u8>,
    /// 权威投射物 instance 字节流(96 字节/实例:与 avatar 同布局,长轴取向与
    /// 弹种配色已由 Go 侧烘焙);空表示本帧无投射物。
    pub projectile_instances: Vec<u8>,
    /// 伤害红边强度(0 表示不绘制)。
    pub overlay_strength: f32,
    /// 相机浸没时的全屏水色叠加 RGBA(A <= 0 表示不绘制)。
    ///
    /// 它与 `overlay_strength` 共用同一条全屏三角管线,只是 uniform 的 edge 位
    /// 不同(水色全屏均匀,红边走边缘渐变),因此不新增任何绘制管线。
    pub water_tint: [f32; 4],
    /// 名牌 billboard 顶点流;空表示本帧无名牌。
    pub name_tag_vertices: Vec<u8>,
    /// HUD 屏幕空间顶点流;空表示本帧无 HUD。
    pub hud_vertices: Vec<u8>,
    /// 调试面板顶点流;空表示本帧无面板。
    pub debug_vertices: Vec<u8>,
}

type QuadSegment<'a> = (&'a [u8], &'a [u8], &'a [u8]);

struct ValidatedFrame<'a> {
    name_tag_segment: Option<QuadSegment<'a>>,
    hud_segment: Option<QuadSegment<'a>>,
    debug_segment: Option<QuadSegment<'a>>,
}

impl FrameInput {
    /// 纯地形帧(v1 语义):全部 pass 段为空。
    pub fn empty_passes(&self) -> bool {
        self.avatar_instances.is_empty()
            && self.drop_instances.is_empty()
            && self.outline.is_empty()
            && self.crack_instances.is_empty()
            && self.viewmodel_instances.is_empty()
            && self.weather_gray == 0.0
            && self.precip_instances.is_empty()
            && self.projectile_instances.is_empty()
            && self.overlay_strength == 0.0
            && self.water_tint[3] == 0.0
            && self.name_tag_vertices.is_empty()
            && self.hud_vertices.is_empty()
            && self.debug_vertices.is_empty()
    }
}

/// 一个已上传 section:两条流各自的池内分配、共用的 origin 槽位与条数。
///
/// 不透明面与水面分属两个池:前者接 GPU culling 走单次 indirect draw,后者
/// 走独立的半透明 water pass。任一侧可以为空——只有水面的区段(地形在相邻
/// 区段)完全正常,不得被当成空区段丢弃。
struct SectionSlot {
    /// 不透明面在 `faces` 池中的分配;只有水面的区段为 None。
    alloc: Option<Alloc>,
    origin_idx: u32,
    face_count: u32,
    /// 水面实例在 `water_instances` 池中的分配;无水面为 None。
    water: Option<Alloc>,
    water_count: u32,
}

/// HiZ 金字塔,镜像 Go `hiz.go`。
struct HiZ {
    full_view: wgpu::TextureView,
    views: Vec<wgpu::TextureView>,
    copy_pipeline: wgpu::ComputePipeline,
    build_pipeline: wgpu::ComputePipeline,
    copy_uniforms: wgpu::Buffer,
    copy_layout: wgpu::BindGroupLayout,
    build_binds: Vec<wgpu::BindGroup>,
    viewport_w: u32,
    viewport_h: u32,
    padded_w: u32,
    padded_h: u32,
    levels: u32,
    valid: bool,
}

/// sort_water_draws 把本帧的水面绘制表排成**由远及近**。
///
/// 三个约束都在这一行里:
///
/// - **方向**:`b` 在前、`a` 在后,即距离平方**降序**。alpha blend 下最后画的那层
///   主导,由远及近才能让近处的水覆在远处之上;反过来排会直接违反
///   `fluid-presentation` 的「MUST 按由远及近的顺序绘制」。
/// - **不分配**:必须是 `sort_unstable_by`。稳定排序(driftsort)在几百条以上会申请
///   一次临时缓冲,而 `voxel-visual-presentation` MODIFIED 写死了「预热后 MUST 不
///   产生每帧动态资源创建或堆分配」。守卫见 `water_draw_sort_does_not_allocate`。
/// - **确定性**:不稳定排序不保证等价元素的相对次序,因此用池内 `offset` 兜底比较。
///   等距区段的绘制次序于是仍然固定,capture golden 不会在两次运行之间抖动。
///
/// `total_cmp` 是 f32 上的全序,不会因 NaN 触发排序 panic。
fn sort_water_draws(draws: &mut [(f32, Alloc, u32)]) {
    draws.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.offset.cmp(&b.1.offset)));
}

/// 已录制但尚未提交的离屏 benchmark 批次。
///
/// command buffer 保留 renderer GPU 资源的引用；提交前不得改写这些资源。
struct PreparedBenchmarkBatch {
    main: wgpu::CommandBuffer,
}

/// 离屏世界渲染器。
pub struct OffscreenRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    width: u32,
    height: u32,
    target: RenderTarget,
    /// 已录制但尚未提交的离屏 benchmark 批次；同一 renderer 最多保留一个。
    prepared_benchmark_batch: Option<PreparedBenchmarkBatch>,
    /// 尚未接管绘制的 renderer 派生世界缓存。
    #[allow(dead_code)]
    render_world: RenderWorld,
    depth_view: wgpu::TextureView,

    faces: wgpu::Buffer,
    instances: wgpu::Buffer,
    /// 水面实例缓冲(16 字节/条,布局与 cull 输出的 visible 实例一致:
    /// `vec4u(lo, hi, origin_idx, 0)`),由 CPU 在上传时一次写入。
    water_instances: wgpu::Buffer,
    origins: wgpu::Buffer,
    camera: wgpu::Buffer,
    sky_camera: wgpu::Buffer,
    indirect: wgpu::Buffer,
    index: wgpu::Buffer,
    zero_args: wgpu::Buffer,

    terrain_layout: wgpu::BindGroupLayout,
    terrain_pipeline: wgpu::RenderPipeline,
    terrain_bind: Option<wgpu::BindGroup>,
    /// water pass 管线:alpha blend、深度测试开、深度写关。
    water_pipeline: wgpu::RenderPipeline,
    /// water pass 的 bind group(与 terrain 同 layout,实例缓冲换成
    /// water_instances);None 表示 atlas 尚未上传。
    water_bind: Option<wgpu::BindGroup>,
    sampler: wgpu::Sampler,
    sky_pipeline: wgpu::RenderPipeline,
    sky_bind: wgpu::BindGroup,

    /// 远环 LOD pass(client ABI v6):世界坐标壳 quad + 距离雾,
    /// 帧序位于天空之后、近环 terrain 之前。
    lod_pass: LodPass,

    /// cull 三入口各一管线,共享同一 bind group(`cull_bind`)。
    cull_count_pipeline: wgpu::ComputePipeline,
    cull_scan_pipeline: wgpu::ComputePipeline,
    cull_place_pipeline: wgpu::ComputePipeline,
    cull_layout: wgpu::BindGroupLayout,
    cull_uniforms: wgpu::Buffer,
    cull_sections: wgpu::Buffer,
    /// 每 section 可见数/排他基址缓冲(见 `cs_count`/`cs_scan`)。
    cull_counts: wgpu::Buffer,
    cull_bind: wgpu::BindGroup,
    dummy_hiz_view: wgpu::TextureView,
    cull_uses_hiz: bool,

    hiz: HiZ,

    passes: DrawPasses,

    /// HUD 图集;None 表示尚未上传。
    hud_atlas: Option<wgpu::Texture>,

    pool: Pool,
    /// 水面实例池;与 `pool` 同一分配器,单位是实例条数。
    water_pool: Pool,
    /// 水面实例编码 scratch,跨上传复用以避免逐次堆分配。
    water_scratch: Vec<u8>,
    /// 本帧参与 water pass 的区段(距离平方,水面分配,条数),按由远及近排序;
    /// 跨帧复用,预热后不再分配。
    water_draws: Vec<(f32, Alloc, u32)>,
    sections: HashMap<(i32, i32, i32), SectionSlot>,
    next_origin: u32,
    free_origins: Vec<u32>,

    have_last_camera: bool,
    last_pos: [f32; 3],
    last_view_proj: [f32; 16],
}

impl OffscreenRenderer {
    /// 输出图像的精确字节数(width×height×4),FFI 回读长度校验使用。
    pub fn output_bytes(&self) -> usize {
        (self.width * self.height * 4) as usize
    }

    /// 已上传 section 的面总数,供测试断言。
    pub fn total_faces(&self) -> u64 {
        self.sections
            .values()
            .map(|slot| u64::from(slot.face_count))
            .sum()
    }

    /// 是否持有尚未提交的 benchmark 批次，FFI 用它区分容量与冻结拒绝。
    pub(crate) fn has_prepared_benchmark_batch(&self) -> bool {
        self.prepared_benchmark_batch.is_some()
    }

    /// 把 client ABI v12 引入、v14 保留的版本化 JSON UI 事件信封完整排空到 `out`。
    ///
    /// 事件源自 WebView 桥(进程级共享队列):benchmark/capture 等从不创建
    /// WebView 的进程队列为空,排空返回 0 字节——零参与语义在渲染器侧的
    /// 体现。容量不足时队列与 `out` 均保持不变。
    pub fn drain_ui_events(&mut self, out: &mut [u8]) -> Result<usize, crate::bridge::DrainError> {
        crate::bridge::shared_queue().drain_into(out)
    }

    /// 调整输出尺寸:重建 depth 与 HiZ,离屏重建 color,窗口重配 surface;
    /// HiZ 失效一帧(镜像 Go `Resize` 重置 haveLastCamera)。
    pub fn resize(&mut self, width: u32, height: u32) -> bool {
        if self.prepared_benchmark_batch.is_some() {
            return false;
        }
        if width == self.width && height == self.height {
            return true;
        }
        self.width = width;
        self.height = height;
        let make_target = |device: &wgpu::Device, format, usage, label: &str| {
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
            &self.device,
            DEPTH_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            "offscreen depth",
        );
        self.depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
        self.target.resize(&self.device, width, height);
        self.hiz = HiZ::new(&self.device, &self.queue, width, height);
        self.cull_bind = make_cull_bind(
            &self.device,
            &self.cull_layout,
            &self.cull_uniforms,
            &self.cull_sections,
            &self.faces,
            &self.instances,
            &self.indirect,
            &self.cull_counts,
            &self.dummy_hiz_view,
        );
        self.cull_uses_hiz = false;
        self.have_last_camera = false;
        true
    }

    /// 阻塞回读离屏 color(BGRA,逐行紧密拼接);`out` 长度必须恰为
    /// width×height×4(FFI 层校验)。
    pub fn readback(&self, out: &mut [u8]) -> bool {
        self.target
            .readback(&self.device, &self.queue, self.width, self.height, out)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod daylight_tests;

#[cfg(test)]
pub(crate) mod tests_support {
    use super::*;

    /// 测试共享:创建渲染器,无适配器时返回 None(调用方跳过)。
    pub fn renderer_or_skip_pub(width: u32, height: u32) -> Option<OffscreenRenderer> {
        OffscreenRenderer::new(width, height).ok()
    }

    /// 测试共享:恒等矩阵的空帧输入。
    pub fn empty_frame_pub() -> FrameInput {
        let mut identity = [0.0f32; 16];
        for i in 0..4 {
            identity[i * 4 + i] = 1.0;
        }
        FrameInput {
            view_proj: identity,
            view_proj_inv: identity,
            pos: [0.0, 80.0, 0.0],
            daylight: 1.0,
            sun_direction: [0.0, 1.0, 0.0],
            star_visibility: 0.0,
            sky_color: [0.25, 0.5, 1.0, 1.0],
            cloud_macro_x: 0,
            cloud_local: 0.0,
            visible: Vec::new(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod entity_tests;

#[cfg(test)]
mod outline_overlay_tests;

#[cfg(test)]
mod crack_tests;

#[cfg(test)]
mod text_pass_tests;
