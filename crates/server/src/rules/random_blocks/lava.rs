use domain::blocks::{AIR, FIRE};
use domain::{BlockPos, Dimension};

use super::{EnvironmentState, TickContext, roll, write};

const LAVA_IGNITE_SALT: u64 = 0x4c41_5641_4947_4e49;
const LAVA_IGNITE_FLAT_SALT: u64 = 0x4c41_5641_464c_4154;
const SIX_NEIGHBORS: [(i32, i32, i32); 6] = [
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-1, 0, 0),
    (1, 0, 0),
];

pub(super) fn settle_lava_ignition(
    ctx: &mut TickContext<'_>,
    env: &EnvironmentState,
    dim: Dimension,
    pos: BlockPos,
) -> usize {
    let height = dim.facts().height();
    let passes = (roll(env.seed, env.next_tick, dim, pos, LAVA_IGNITE_SALT) % 3) as usize;
    if passes > 0 {
        let mut test = pos;
        for step in 0..passes {
            let h = roll(
                env.seed,
                env.next_tick,
                dim,
                pos,
                LAVA_IGNITE_SALT ^ ((step as u64) + 1),
            );
            let dx = (h % 3) as i32 - 1;
            let dz = ((h >> 8) % 3) as i32 - 1;
            let (Some(nx), Some(ny), Some(nz)) = (
                test.x().checked_add(dx),
                test.y().checked_add(1),
                test.z().checked_add(dz),
            ) else {
                return 0;
            };
            if !height.contains_logical(ny) {
                return 0;
            }
            test = BlockPos::new(nx, ny, nz);
            let Some(obs) = ctx.read().observation(dim, test) else {
                return 0;
            };
            if obs.block == AIR {
                let has_flammable = {
                    let view = ctx.read();
                    SIX_NEIGHBORS.iter().any(|&(ox, oy, oz)| {
                        let (Some(mx), Some(my), Some(mz)) = (
                            test.x().checked_add(ox),
                            test.y().checked_add(oy),
                            test.z().checked_add(oz),
                        ) else {
                            return false;
                        };
                        height.contains_logical(my)
                            && view
                                .block(dim, BlockPos::new(mx, my, mz))
                                .is_some_and(world::is_lava_flammable)
                    })
                };
                if has_flammable {
                    return usize::from(write(ctx, obs, FIRE));
                }
            } else if world::blocks_lava_fire_spread(obs.block) {
                return 0;
            }
        }
        0
    } else {
        let mut applied = 0usize;
        for attempt in 0..3u64 {
            let h = roll(
                env.seed,
                env.next_tick,
                dim,
                pos,
                LAVA_IGNITE_FLAT_SALT ^ attempt,
            );
            let dx = (h % 3) as i32 - 1;
            let dz = ((h >> 8) % 3) as i32 - 1;
            let (Some(tx), Some(tz), Some(ay)) = (
                pos.x().checked_add(dx),
                pos.z().checked_add(dz),
                pos.y().checked_add(1),
            ) else {
                continue;
            };
            let test = BlockPos::new(tx, pos.y(), tz);
            let Some(test_block) = ctx.read().block(dim, test) else {
                return applied;
            };
            if !height.contains_logical(ay) || !world::is_lava_flammable(test_block) {
                continue;
            }
            let above = BlockPos::new(tx, ay, tz);
            let Some(above_obs) = ctx.read().observation(dim, above) else {
                continue;
            };
            if above_obs.block == AIR && write(ctx, above_obs, FIRE) {
                applied += 1;
            }
        }
        applied
    }
}
