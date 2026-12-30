#[path = "../../../tests/runtime_corpus.rs"]
pub(crate) mod runtime_corpus;

#[path = "protocol/support.rs"]
mod support;

#[path = "protocol/admission.rs"]
mod admission;

#[path = "protocol/chat_event.rs"]
mod chat_event;

#[path = "protocol/client/mod.rs"]
mod client;

#[path = "protocol/companions.rs"]
mod companions;

#[path = "protocol/control.rs"]
mod control;

#[path = "protocol/corpus.rs"]
mod corpus;

#[path = "protocol/drops.rs"]
mod drops;

#[path = "protocol/falling_blocks.rs"]
mod falling_blocks;

#[path = "protocol/frame.rs"]
mod frame;

#[path = "protocol/hostiles.rs"]
mod hostiles;

#[path = "protocol/inventory_publication.rs"]
mod inventory_publication;

#[path = "protocol/item_components_cooldown.rs"]
mod item_components_cooldown;

#[path = "protocol/passives.rs"]
mod passives;

#[path = "protocol/player_outcomes.rs"]
mod player_outcomes;

#[path = "protocol/primed_tnt.rs"]
mod primed_tnt;

#[path = "protocol/projectiles.rs"]
mod projectiles;

#[path = "protocol/registry.rs"]
mod registry;

#[path = "protocol/remote_players.rs"]
mod remote_players;

#[path = "protocol/semantic.rs"]
mod semantic;

#[path = "protocol/snapshot.rs"]
mod snapshot;

#[path = "protocol/values.rs"]
mod values;

#[path = "protocol/world_delta.rs"]
mod world_delta;
