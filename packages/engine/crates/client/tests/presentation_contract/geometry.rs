use client::contracts::ClientError;
use client::drop_position;
use domain::{ChunkPos, DropId};

fn drop_id(x: i32, z: i32) -> DropId {
    DropId::try_new(7, ChunkPos::new(x, z), 0, 1).expect("checked drop identity")
}

#[test]
fn first_last_block() {
    let first = drop_position(drop_id(-1, 2), 0).expect("index 0 is valid");
    assert_eq!(first, [-16.0, -64.0, 32.0]);

    let last = drop_position(drop_id(-1, 2), 98303).expect("index 98303 is valid");
    assert_eq!(last, [-1.0, 319.0, 47.0]);

    let index = 5 * 4096 + 7 * 256 + 3 * 16 + 11;
    let mid = drop_position(drop_id(3, -4), index).expect("mid index is valid");
    assert_eq!(mid, [59.0, 23.0, -61.0]);
}

#[test]
fn invalid_index() {
    assert_eq!(
        drop_position(drop_id(0, 0), 98304),
        Err(ClientError::InvalidInput)
    );
    assert_eq!(
        drop_position(drop_id(0, 0), u32::MAX),
        Err(ClientError::InvalidInput)
    );
}

#[test]
fn checked_extreme_chunk() {
    let extreme = drop_position(drop_id(i32::MAX, 0), 0).expect("extreme chunk is admitted");
    assert_eq!(extreme[0], 34359738352.0, "exact i64 world x, no narrowing");
    assert_eq!(extreme[1], -64.0);
    assert_eq!(extreme[2], 0.0);

    let negative = drop_position(drop_id(i32::MIN, i32::MIN), 98303)
        .expect("negative extreme chunk is admitted");
    assert_eq!(
        negative[0], -34359738353.0,
        "the negative extreme stays exact in f64"
    );
    assert_eq!(negative[2], -34359738353.0);
    assert_eq!(negative[1], 319.0);

    let id = DropId::try_new(-190, ChunkPos::new(i32::MAX, 0), 0, 1).expect("raw dimension");
    let position = drop_position(id, 0).expect("position resolves");
    assert_eq!(position[0], 34359738352.0);
}
