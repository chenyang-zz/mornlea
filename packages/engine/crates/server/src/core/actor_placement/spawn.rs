use super::*;

/// Checked source enumeration is bounded before allocation and nearest-first.
pub fn spawn_columns(anchor: ChunkPos, radius: u8) -> Result<Vec<SpawnColumn>, ServerError> {
    if !(1..=64).contains(&radius) {
        return Err(ServerError::InvalidInput {
            field: "spawn_radius",
        });
    }
    let ax = i64::from(anchor.x()) * 16;
    let az = i64::from(anchor.z()) * 16;
    let radius = i64::from(radius);
    for endpoint in [ax, az, ax - radius, ax + radius, az - radius, az + radius] {
        if i32::try_from(endpoint).is_err() {
            return Err(ServerError::InvalidInput {
                field: "spawn_anchor",
            });
        }
    }
    let side = (radius * 2 + 1) as usize;
    let mut columns = Vec::with_capacity(side * side);
    for x in ax - radius..=ax + radius {
        for z in az - radius..=az + radius {
            columns.push(SpawnColumn {
                x: x as i32,
                z: z as i32,
            });
        }
    }
    columns.sort_unstable_by_key(|c| {
        let dx = i64::from(c.x) - ax;
        let dz = i64::from(c.z) - az;
        (dx * dx + dz * dz, c.x, c.z)
    });
    Ok(columns)
}

/// Arbitrary supplied columns retain the input cap, rather than a square's key cap.
pub fn spawn_chunk_keys(
    dimension: Dimension,
    columns: &[SpawnColumn],
) -> Result<Vec<ChunkKey>, ServerError> {
    if columns.len() > MAX_COLUMNS {
        return Err(ServerError::InvalidInput {
            field: "spawn_columns",
        });
    }
    let mut keys: Vec<_> = columns
        .iter()
        .map(|c| ChunkKey {
            dimension,
            pos: ChunkPos::new(c.x >> 4, c.z >> 4),
        })
        .collect();
    keys.sort_unstable();
    keys.dedup();
    Ok(keys)
}

/// A complete Ready non-air certificate skips only source loaded-air row branches.
/// Readers without it execute every source row; unknown rows discard downgrades.
pub fn scan_spawn_column(
    world: &impl PlacementWorld,
    dimension: Dimension,
    column: SpawnColumn,
    eye_height: f32,
) -> Result<ColumnSpawn, ServerError> {
    if !eye_height.is_finite() {
        return Err(ServerError::InvalidInput {
            field: "eye_height",
        });
    }
    let start = match world.ready_column_height(dimension, column.x, column.z) {
        None => 319,
        Some(-65) => {
            return Ok(ColumnSpawn {
                ready: true,
                site: None,
            });
        }
        Some(height @ -64..=319) => height,
        Some(_) => {
            return Err(ServerError::Internal {
                invariant: "actor placement height",
            });
        }
    };
    let mut best: Option<SpawnSite> = None;
    for y in (-64..=start).rev() {
        let Some(block) = world.block_at(dimension, BlockPos::new(column.x, y, column.z)) else {
            return Ok(ColumnSpawn {
                ready: false,
                site: None,
            });
        };
        let cell = collision_cell(block)?;
        let mut tops = [0.0; 8];
        let count = cell.boxes().len();
        for (index, b) in cell.boxes().iter().enumerate() {
            let mut insert = index;
            while insert > 0 && tops[insert - 1] < b.maximum[1] {
                tops[insert] = tops[insert - 1];
                insert -= 1;
            }
            tops[insert] = b.maximum[1];
        }
        for top in &tops[..count] {
            let position = [column.x as f32 + 0.5, y as f32 + top, column.z as f32 + 0.5];
            let space = body_space(world, dimension, position)?;
            if !space.ready {
                return Ok(ColumnSpawn {
                    ready: false,
                    site: None,
                });
            }
            if !space.free || !support_contact(world, dimension, position)?.complete {
                continue;
            }
            let tier = spawn_tier(world, dimension, position, eye_height)?;
            let site = SpawnSite { position, tier };
            if tier == SpawnTier::Dry {
                return Ok(ColumnSpawn {
                    ready: true,
                    site: Some(site),
                });
            }
            if best.is_none_or(|previous| tier_rank(tier) < tier_rank(previous.tier)) {
                best = Some(site);
            }
        }
    }
    Ok(ColumnSpawn {
        ready: true,
        site: best,
    })
}

fn tier_rank(tier: SpawnTier) -> u8 {
    match tier {
        SpawnTier::Dry => 0,
        SpawnTier::EyeDry => 1,
        SpawnTier::Submerged => 2,
    }
}

fn spawn_tier(
    world: &impl PlacementWorld,
    dimension: Dimension,
    position: [f32; 3],
    eye_height: f32,
) -> Result<SpawnTier, ServerError> {
    let eye = BlockPos::new(
        checked_floor(position[0])?,
        checked_floor(position[1] + eye_height)?,
        checked_floor(position[2])?,
    );
    let eye_fluid = is_fluid(world.block_at(dimension, eye));
    let shape = geometry(position)?;
    // Source fluid sampling alone clamps empty upper spans to their lower cell.
    let xs = shape.x.lower..=shape.x.upper.max(shape.x.lower);
    let ys = shape.y.lower..=shape.y.upper.max(shape.y.lower);
    let zs = shape.z.lower..=shape.z.upper.max(shape.z.lower);
    let mut body_fluid = false;
    'body: for y in ys {
        for x in xs.clone() {
            for z in zs.clone() {
                if is_fluid(world.block_at(dimension, BlockPos::new(x as i32, y as i32, z as i32)))
                {
                    body_fluid = true;
                    break 'body;
                }
            }
        }
    }
    Ok(if eye_fluid {
        SpawnTier::Submerged
    } else if body_fluid {
        SpawnTier::EyeDry
    } else {
        SpawnTier::Dry
    })
}
