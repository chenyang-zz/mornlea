use super::*;

/// 相机视图投影与视锥查询（client ABI v16 新增的无状态纯计算出口）：以相机
/// 位姿求解列主序视图投影矩阵与 6 平面视锥（左、右、下、上、近、远），分别
/// 写进 `out_viewproj`（16 个 `f32`）与 `out_frustum`（24 个 `f32`）；数值
/// 与 Go `Camera::ViewProj`＋`core::FrustumFrom` 同语义。
///
/// 校验顺序镜像既有入口（ABI 版本→指针）：`pos_xyz`（3 个 `f32`）、
/// `out_viewproj`、`out_frustum` 均须非空且对齐；失败不写任何输出。计算是
/// 纯数学、无句柄、无线程局部状态，`panic` 只经 `catch` 折叠为状态码。
#[unsafe(no_mangle)]
pub(super) unsafe extern "C" fn mornlea_client_camera_viewproj(
    abi_version: u32,
    pos_xyz: *const f32,
    yaw: f32,
    pitch: f32,
    fov_y: f32,
    aspect: f32,
    near: f32,
    far: f32,
    out_viewproj: *mut f32,
    out_frustum: *mut f32,
) -> u32 {
    if abi_version != CLIENT_ABI_VERSION {
        return MORNLEA_CLIENT_STATUS_ABI_VERSION;
    }
    if pos_xyz.is_null() || out_viewproj.is_null() || out_frustum.is_null() {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    if !pos_xyz.is_aligned()
        || pos_xyz.addr().checked_add(3 * 4).is_none()
        || !out_viewproj.is_aligned()
        || out_viewproj.addr().checked_add(16 * 4).is_none()
        || !out_frustum.is_aligned()
        || out_frustum.addr().checked_add(24 * 4).is_none()
    {
        return MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT;
    }
    catch(|| {
        // SAFETY: 三指针非空、对齐且地址范围已校验，调用方保证对应长度
        // 可读/可写；只在同步调用期间借用，不保存 pointer。
        let pos = unsafe { std::slice::from_raw_parts(pos_xyz, 3) };
        let view_proj = crate::camera::view_proj(
            [pos[0], pos[1], pos[2]],
            yaw,
            pitch,
            fov_y,
            aspect,
            near,
            far,
        );
        let frustum = crate::camera::frustum_from(view_proj);
        let mut flat = [0.0f32; 24];
        for (index, plane) in frustum.iter().enumerate() {
            flat[index * 4..index * 4 + 4].copy_from_slice(plane);
        }
        // SAFETY: 输出指针已判非空、对齐且容量充足，只在完整成功后各写一次。
        unsafe {
            std::ptr::copy_nonoverlapping(view_proj.as_ptr(), out_viewproj, 16);
            std::ptr::copy_nonoverlapping(flat.as_ptr(), out_frustum, 24);
        }
        MORNLEA_CLIENT_STATUS_OK
    })
}
