use super::*;

/// 解码后的单个壳 quad(字段为渲染装配所需的数值形式)。
struct DecodedQuad {
    x: f32,
    y: f32,
    z: f32,
    w: f32,
    d: f32,
    face: u8,
    material: u16,
    shade: u8,
}

/// 解码一个 20 字节壳 quad;face 超出 0..=4 返回 None(engine 定稿只有
/// 顶面 + 四向侧裙共 5 值,其余取值视为非法流)。
fn decode_quad(bytes: &[u8]) -> Option<DecodedQuad> {
    let face = bytes[16];
    if face > 4 {
        return None;
    }
    Some(DecodedQuad {
        x: i32::from_le_bytes(bytes[0..4].try_into().unwrap()) as f32,
        y: i32::from_le_bytes(bytes[8..12].try_into().unwrap()) as f32,
        z: i32::from_le_bytes(bytes[4..8].try_into().unwrap()) as f32,
        w: u16::from_le_bytes(bytes[12..14].try_into().unwrap()) as f32,
        d: u16::from_le_bytes(bytes[14..16].try_into().unwrap()) as f32,
        face,
        material: u16::from_le_bytes(bytes[17..19].try_into().unwrap()),
        shade: bytes[19],
    })
}

/// quad 四角的世界坐标与 UV 面轴(与近环 `face_uv` 的 axis 语义一致:
/// X 面 0、Y 面(顶面)1、Z 面 2)。
///
/// 平面语义(与 engine `build_shell` 的生成逻辑互逆):
/// - 顶面覆盖方块列 [x, x+w) × [z, z+d),可见平面在 Y = y+1;
/// - 侧裙是竖直墙面:PosX 在 X = x+1、NegX 在 X = x(编码 x 是裙边所在
///   边界面的方块列),Z 向墙面镜像;水平跨度 w 沿墙的行方向,竖直跨度
///   d 自 y(低侧 top+1)延伸到 y+d(高侧地表平面)。
fn quad_corners(quad: &DecodedQuad) -> Option<([[f32; 3]; 4], u32)> {
    let (x, y, z) = (quad.x, quad.y, quad.z);
    let (w, d) = (quad.w, quad.d);
    match quad.face {
        0 => Some((
            [
                [x, y + 1.0, z],
                [x + w, y + 1.0, z],
                [x + w, y + 1.0, z + d],
                [x, y + 1.0, z + d],
            ],
            1,
        )),
        1 => Some((
            [[x, y, z], [x, y, z + w], [x, y + d, z + w], [x, y + d, z]],
            0,
        )),
        2 => Some((
            [
                [x + 1.0, y, z],
                [x + 1.0, y, z + w],
                [x + 1.0, y + d, z + w],
                [x + 1.0, y + d, z],
            ],
            0,
        )),
        3 => Some((
            [[x, y, z], [x + w, y, z], [x + w, y + d, z], [x, y + d, z]],
            2,
        )),
        4 => Some((
            [
                [x, y, z + 1.0],
                [x + w, y, z + 1.0],
                [x + w, y + d, z + 1.0],
                [x, y + d, z + 1.0],
            ],
            2,
        )),
        _ => None,
    }
}

/// 追加一个顶点:world vec3f + layer/shade/axis 各 u32(LE)。
fn push_vertex(out: &mut Vec<u8>, world: [f32; 3], layer: u32, shade: u32, axis: u32) {
    for value in world {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&layer.to_le_bytes());
    out.extend_from_slice(&shade.to_le_bytes());
    out.extend_from_slice(&axis.to_le_bytes());
}

/// 把壳 quad 流装配为顶点缓冲字节(每 quad 两个三角形共 6 顶点)并推导
/// tile 的 Y 界(X/Z 界由 tile 坐标推导,不需要扫流)。流非法(长度非
/// 20 的倍数或 face 越界)返回 None,调用方拒绝上传且不触碰 GPU 状态。
pub(crate) fn build_tile_vertices(quads: &[u8]) -> Option<(Vec<u8>, [f32; 2])> {
    if !quads.len().is_multiple_of(LOD_QUAD_BYTES) {
        return None;
    }
    let mut vertices = Vec::with_capacity(quads.len() / LOD_QUAD_BYTES * 6 * LOD_VERTEX_BYTES);
    let mut bounds = [f32::INFINITY, f32::NEG_INFINITY];
    for quad_bytes in quads.chunks_exact(LOD_QUAD_BYTES) {
        let quad = decode_quad(quad_bytes)?;
        let (corners, axis) = quad_corners(&quad)?;
        for index in [0usize, 1, 2, 0, 2, 3] {
            push_vertex(
                &mut vertices,
                corners[index],
                u32::from(quad.material),
                u32::from(quad.shade),
                axis,
            );
        }
        // Y 界:顶面是 y+1 平面;侧裙自 y 延伸到 y+d。
        let (lo, hi) = if quad.face == 0 {
            (quad.y + 1.0, quad.y + 1.0)
        } else {
            (quad.y, quad.y + quad.d)
        };
        bounds[0] = bounds[0].min(lo);
        bounds[1] = bounds[1].max(hi);
    }
    Some((vertices, bounds))
}
