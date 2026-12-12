use super::*;

/// reallocate 在一个池上为区段的新数据挑选分配,策略与既有 `upload_section`
/// 逐步等价:
///
/// - `required == 0` → 归还旧块并返回 `Some(None)`(该侧本次没有数据);
/// - 旧块够大 → 原地复用,不动池;
/// - 旧块不够 → 先尝试在**不归还**旧块的情况下分配(避免碎片化时白白丢块),
///   失败再归还旧块重试。
///
/// 返回 `None` 表示池容量确实不足,此时旧块已归还,调用方需回收 origin 槽位。
pub(super) fn reallocate(
    pool: &mut Pool,
    old: Option<Alloc>,
    required: u32,
) -> Option<Option<Alloc>> {
    if required == 0 {
        if let Some(old) = old {
            pool.free(old);
        }
        return Some(None);
    }
    let Some(old) = old else {
        return pool.alloc(required).map(Some);
    };
    if required <= old.size {
        return Some(Some(old));
    }
    if let Some(fresh) = pool.alloc(required) {
        pool.free(old);
        return Some(Some(fresh));
    }
    pool.free(old);
    pool.alloc(required).map(Some)
}
