use super::state::{BlockProps, BlockState};
use super::types::BlockId;
use super::{BLOCK_ID_MAX, FIRE, FIRE_AGE_EXTRA_BASE, NETHERRACK, SOUL_FIRE};

impl BlockState {
    pub const fn fire(age: u8) -> Option<Self> {
        if age > 15 {
            return None;
        }
        Some(Self {
            block: BlockId::Fire,
            props: BlockProps::Aged16(age),
        })
    }
}

pub(super) const fn encode_fire_state(state: BlockState) -> u16 {
    match state.block() {
        BlockId::Fire => match state.age() {
            Some(0) => FIRE,
            Some(age) => FIRE_AGE_EXTRA_BASE + (age as u16 - 1),
            None => unreachable!(),
        },
        BlockId::SoulFire => SOUL_FIRE,
        BlockId::Netherrack => NETHERRACK,
        _ => unreachable!(),
    }
}

pub(super) const fn fill_fire_states(
    table: &mut [BlockState; BLOCK_ID_MAX as usize],
    mut cursor: usize,
) -> usize {
    assert!(cursor == FIRE_AGE_EXTRA_BASE as usize);
    let mut age = 1u8;
    while age <= 15 {
        table[cursor] = match BlockState::fire(age) {
            Some(state) => state,
            None => panic!("invalid fire age in compile-time table"),
        };
        cursor += 1;
        age += 1;
    }

    assert!(cursor == SOUL_FIRE as usize);
    table[cursor] = BlockState::default_of(BlockId::SoulFire);
    cursor += 1;

    assert!(cursor == NETHERRACK as usize);
    table[cursor] = BlockState::default_of(BlockId::Netherrack);
    cursor + 1
}
