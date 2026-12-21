use super::*;

/// Fixed-size helpers: one place owns the byte accounting for the record
/// payloads, keeping `validated_size` checked and deterministic.
fn owned_bytes_of_header(header: &RecordHeader) -> usize {
    header.owned_bytes()
}

pub(super) fn session_record_bytes(record: &SessionRecord) -> usize {
    let terminal = record
        .terminal()
        .map(|reason| match reason {
            CloseReason::LocalClose
            | CloseReason::Timeout
            | CloseReason::Capacity
            | CloseReason::Internal => 1,
            CloseReason::RemoteDisconnect(text) | CloseReason::LoginRejected(text) => {
                1 + 1 + text.as_str().len()
            }
        })
        .unwrap_or(0);
    owned_bytes_of_header(record.header()) + 1 + record.player_id().map_or(0, |_| 1 + 16) + terminal
}

pub(super) fn input_record_bytes(record: &InputRecord) -> usize {
    owned_bytes_of_header(record.header())
        + 1
        + record.local_sequence().map_or(0, |_| 8)
        + 1
        + match record.receipt() {
            InputReceiptState::Queued => 1,
            InputReceiptState::Rejected { .. } => 1 + 1,
            InputReceiptState::Confirmed { server_tick } => 1 + 1 + server_tick.map_or(0, |_| 8),
        }
}

fn terrain_key_bytes(key: &TerrainKey) -> usize {
    1 + match key {
        TerrainKey::Section(_) => 8 + 1,
        TerrainKey::LodTile(_) => 4 + 4,
    }
}

pub(super) fn terrain_record_bytes(record: &TerrainRecord) -> usize {
    owned_bytes_of_header(record.header())
        + 1
        + terrain_key_bytes(record.key())
        + 8
        + 8
        + 1
        + 1
        + 2
        + record.resource().map_or(0, |_| {
            1 + 8 + 1 + terrain_key_bytes(record.key()) + 8 + 8 + 8
        })
}

fn actor_identity_bytes(id: &ActorId) -> usize {
    1 + match id {
        ActorId::RemotePlayer(_) | ActorId::Companion(_) => 16,
        ActorId::Hostile(_) | ActorId::Passive(_) | ActorId::Projectile(_) => 8,
        ActorId::Drop(_) => 4 + 8 + 1 + 4,
    }
}

pub(super) fn actor_record_bytes(record: &ActorRecord) -> usize {
    owned_bytes_of_header(record.header())
        + 1
        + actor_identity_bytes(record.id())
        + 1
        + match record.dimension() {
            ActorDimension::Known(_) => 1,
            ActorDimension::DropRaw(_) => 4,
        }
        + record.position().map_or(0, |_| 1 + 24)
        + record.yaw().map_or(0, |_| 1 + 8)
        + record.pitch().map_or(0, |_| 1 + 8)
        + record.velocity().map_or(0, |_| 1 + 24)
        + record
            .detail()
            .map(|detail| {
                1 + match detail {
                    ActorDetail::RemotePlayer {
                        display_name,
                        reset,
                    } => {
                        display_name
                            .as_ref()
                            .map_or(0, |text| 1 + text.as_str().len())
                            + reset.map_or(0, |_| 1)
                    }
                    ActorDetail::Drop { .. } => 4 + 1 + 2 + 1 + 2,
                    ActorDetail::Hostile { .. } => 2,
                    ActorDetail::Passive { .. } => 3,
                    ActorDetail::Projectile { .. } => 1,
                    ActorDetail::Companion { name, reset } => {
                        name.as_ref().map_or(0, |text| 1 + text.as_str().len())
                            + reset.map_or(0, |_| 1)
                    }
                }
            })
            .unwrap_or(0)
}

pub(super) fn player_view_record_bytes(record: &PlayerViewRecord) -> usize {
    owned_bytes_of_header(record.header())
        + 24
        + 8
        + 8
        + record.predicted_pose().map_or(0, |_| 40)
        + record.look_ray().map_or(0, |_| 1 + 24 + 8 + 4)
        + 1
        + record.movement().control().map_or(0, |_| 1 + 6 + 8 + 4)
        + 1
        + record.correction().map_or(0, |_| 1 + 8 + 1)
        + match record.mining() {
            MiningState::Idle => 1,
            MiningState::Cooldown(_) => 2,
            MiningState::Active(_) => 1 + 1 + 12 + 4 + 1,
        }
        + match record.mining_feedback() {
            MiningFeedback::Idle => 1,
            MiningFeedback::Crack { .. } => 1 + 12 + 1,
            MiningFeedback::Broken { .. } => 1 + 12,
        }
        + 1
        + 4
}

fn stack_bytes() -> usize {
    2 + 1 + 2
}

pub(super) fn inventory_ui_record_bytes(record: &InventoryUiRecord) -> usize {
    owned_bytes_of_header(record.header())
        + 1
        + match record.view() {
            InventoryUiView::Inventory(state) => {
                1 + (state.hotbar().len() + state.backpack().len()) * stack_bytes()
            }
            InventoryUiView::Crafting(state) => {
                1 + state.slots().len() * stack_bytes() + stack_bytes() + 1
            }
            InventoryUiView::Furnace(_state) => 1 + stack_bytes() * 3 + 1 + 2,
            InventoryUiView::Chest(state) => 1 + state.items().len() * stack_bytes(),
            InventoryUiView::Closed(_) => 1 + 1 + 8 + 1 + 4,
            InventoryUiView::Rejected(_) => 1 + 8 + 1,
        }
        + record.token().map_or(0, |_| 1 + 8 + 1 + 8 + 1 + 4 + 8)
        + record.outcome().map_or(0, |outcome| match outcome {
            UiOutcome::Rejected { .. } => 1 + 1 + 8 + 1,
            UiOutcome::PlacementAccepted { .. } => 1 + 1 + 8,
        })
}

pub(super) fn world_ui_record_bytes(record: &WorldUiRecord) -> usize {
    owned_bytes_of_header(record.header())
        + 1
        + match record.view() {
            crate::presentation::WorldUiView::Environment(_) => 1 + 2 + 8 + 1 + 1 + 1 + 1,
            crate::presentation::WorldUiView::Survival(_) => 1 + 1 + 2 + 1 + 1 + 1,
            crate::presentation::WorldUiView::Chat(event) => {
                1 + 8 + 16 + event.player_name().as_str().len() + chat_body_bytes(event.body())
            }
            crate::presentation::WorldUiView::Task(task) => {
                1 + 8 + 8 + 4 + 16 + task.command().as_str().len() + 1
            }
            crate::presentation::WorldUiView::Prompt(prompt) => prompt
                .as_ref()
                .map_or(1, |view| 1 + 1 + 12 + 1 + view.label().as_str().len()),
        }
}

fn chat_body_bytes(body: &ChatBody) -> usize {
    // The event value itself is owned: id, player identity, name and the
    // closed body union with its restated or speech text.
    1 + match body {
        ChatBody::Accepted { command, .. } | ChatBody::QueueFull { command, .. } => {
            16 + 1 + command.as_str().len()
        }
        ChatBody::InvalidFormat => 0,
        ChatBody::UnknownCompanion { name } => 1 + name.as_str().len(),
        ChatBody::NotFollowing { command, .. } => 16 + 1 + command.as_str().len(),
        ChatBody::Task { command, .. } => 16 + 1 + command.as_str().len(),
        ChatBody::Speech { text, .. } => 16 + 1 + text.as_str().len(),
    }
}

pub(super) fn audio_cue_record_bytes(record: &AudioCueRecord) -> usize {
    owned_bytes_of_header(record.header())
        + 2
        + match record.provenance() {
            CueProvenance::Confirmed {
                authoritative_event_id,
                ..
            } => 1 + 8 + 8 + 4 + 1 + authoritative_event_id.map_or(0, |_| 8),
            CueProvenance::Predicted { .. } => 1 + 8,
            CueProvenance::Local { .. } => 1 + 8,
        }
        + 1
        + record.position().map_or(0, |_| 1 + 24)
        + 4
        + 4
}

pub(super) fn lifecycle_record_bytes(record: &LifecycleRecord) -> usize {
    owned_bytes_of_header(record.header())
        + 1
        + 8
        + 8
        + record
            .resource_order()
            .iter()
            .map(|key| 1 + resource_key_bytes(key))
            .sum::<usize>()
}

fn resource_key_bytes(key: &ResourceKey) -> usize {
    match key {
        ResourceKey::InputJournal
        | ResourceKey::PreparationQueue
        | ResourceKey::PresentationFrames
        | ResourceKey::BridgeHandles => 1,
        ResourceKey::Feature(_) => 8,
    }
}

pub(super) fn diagnostic_record_bytes(record: &DiagnosticRecord) -> usize {
    owned_bytes_of_header(record.header()) + 20 + 32 + 8 + 7 * 8 + 6 * 8
}
