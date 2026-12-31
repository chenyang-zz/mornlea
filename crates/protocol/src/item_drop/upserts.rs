use std::sync::Arc;

use super::id::{self, DROP_ID_WIRE_BYTES, DropId, MAX_ITEM_DROP_BATCH};
use crate::batch::UvarintCountBatch;
use crate::block::MAX_CHUNK_BLOCK_INDEX;
use crate::bytes::ByteDecoder;
use crate::bytes::publish_packet;
use crate::error::ProtocolError;
use crate::item_stack;
use crate::login::MAX_SMALL_PAYLOAD_BYTES;
use crate::varint::canonical_uvarint_length;

pub const ITEM_DROP_WIRE_BYTES: usize = DROP_ID_WIRE_BYTES + 4 + 5;

const BATCH_TICK_WIRE_BYTES: usize = 8;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ItemDrop {
    pub id: DropId,
    pub block_index: u32,
    pub item: u16,
    pub count: u8,
    pub durability: u16,
    pub components: Option<Arc<domain::ItemComponents>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ItemDropUpserts {
    pub server_tick: u64,
    pub drops: Vec<ItemDrop>,
}

impl ItemDropUpserts {
    pub const PACKET_ID: u32 = 11;

    pub fn new(server_tick: u64, drops: Vec<ItemDrop>) -> Result<Self, ProtocolError> {
        let batch = Self { server_tick, drops };
        batch.valid()?;
        Ok(batch)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.valid()
    }

    fn valid(&self) -> Result<(), ProtocolError> {
        if self.drops.is_empty() || self.drops.len() > MAX_ITEM_DROP_BATCH as usize {
            return Err(ProtocolError::InvalidRange);
        }
        let mut previous: Option<DropId> = None;
        for drop in &self.drops {
            if drop.block_index >= MAX_CHUNK_BLOCK_INDEX {
                return Err(ProtocolError::InvalidRange);
            }
            item_stack::checked_with_components(
                drop.item,
                drop.count,
                drop.durability,
                drop.components.clone(),
            )?;
            if previous.is_some_and(|last| last >= drop.id) {
                return Err(ProtocolError::InvalidRange);
            }
            previous = Some(drop.id);
        }
        Ok(())
    }

    pub fn batch_header_wire_len(count: usize) -> usize {
        BATCH_TICK_WIRE_BYTES + canonical_uvarint_length(count as u32)
    }

    pub fn record_wire_len(stack: &domain::ItemStack) -> Result<usize, ProtocolError> {
        let stack_len = item_stack::encoded_len(stack)?;
        DROP_ID_WIRE_BYTES
            .checked_add(4)
            .and_then(|base| base.checked_add(stack_len))
            .ok_or(ProtocolError::Allocation)
    }

    pub fn encoded_len(&self) -> Result<usize, ProtocolError> {
        self.valid()?;
        let mut length = Self::batch_header_wire_len(self.drops.len());
        for drop in &self.drops {
            let stack = item_stack::checked_with_components(
                drop.item,
                drop.count,
                drop.durability,
                drop.components.clone(),
            )?;
            let record = Self::record_wire_len(&stack)?;
            length = length
                .checked_add(record)
                .ok_or(ProtocolError::Allocation)?;
        }
        if length > MAX_SMALL_PAYLOAD_BYTES {
            return Err(ProtocolError::Allocation);
        }
        Ok(length)
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        let length = self.encoded_len()?;
        publish_packet(length, dst, |writer| {
            writer.u64(self.server_tick);
            writer.uvarint(self.drops.len() as u32);
            for drop in &self.drops {
                let stack = item_stack::checked_with_components(
                    drop.item,
                    drop.count,
                    drop.durability,
                    drop.components.clone(),
                )
                .expect("validated item drop is encodable");
                id::write_into(drop.id, writer);
                writer.u32(drop.block_index);
                item_stack::write_into(&stack, writer);
            }
        })
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        let length = self.encoded_len()?;
        let mut wire = vec![0u8; length];
        let written = self.encode_into(&mut wire)?;
        wire.truncate(written);
        Ok(wire)
    }

    pub fn decode(payload: &[u8]) -> Result<Self, ProtocolError> {
        let mut decoder = ByteDecoder::new(payload);
        let batch = UvarintCountBatch::read(&mut decoder, MAX_ITEM_DROP_BATCH)?;
        batch.require_minimum_records(&decoder, ITEM_DROP_WIRE_BYTES)?;
        let mut drops = Vec::with_capacity(batch.count as usize);
        for _ in 0..batch.count {
            let id = id::read(&mut decoder)?;
            let block_index = decoder.u32()?;
            let stack = item_stack::read(&mut decoder)?;
            drops.push(ItemDrop {
                id,
                block_index,
                item: stack.item(),
                count: stack.count(),
                durability: stack.durability(),
                components: stack.components_arc().cloned(),
            });
        }
        decoder.done()?;
        Self::new(batch.server_tick, drops)
    }
}
