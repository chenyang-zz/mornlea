use super::super::*;
use super::*;

/// Renders the actor identity union.
pub(super) fn actor_id(id: &::client_core::presentation::frame::ActorId) -> BoundaryValue {
    use ::client_core::presentation::frame::ActorId;
    match id {
        ActorId::RemotePlayer(player) => {
            BoundaryValue::tagged("RemotePlayer", hex_text(&player.bytes()))
        }
        ActorId::Drop(drop) => BoundaryValue::tagged(
            "Drop",
            BoundaryValue::fields([
                ("dimension", BoundaryValue::Int(i64::from(drop.dimension()))),
                ("slot", BoundaryValue::Int(i64::from(drop.slot()))),
                (
                    "generation",
                    BoundaryValue::Int(i64::from(drop.generation())),
                ),
                (
                    "chunk",
                    BoundaryValue::fields([
                        ("x", BoundaryValue::Int(i64::from(drop.chunk().x()))),
                        ("z", BoundaryValue::Int(i64::from(drop.chunk().z()))),
                    ]),
                ),
            ]),
        ),
        ActorId::Hostile(id) => BoundaryValue::tagged("Hostile", u64_text(id.get())),
        ActorId::Passive(id) => BoundaryValue::tagged("Passive", u64_text(id.get())),
        ActorId::Projectile(id) => BoundaryValue::tagged("Projectile", u64_text(id.get())),
        ActorId::Companion(id) => BoundaryValue::tagged("Companion", hex_text(&id.bytes())),
    }
}

/// Renders the actor dimension union.
pub(super) fn actor_dimension(
    dimension: &::client_core::presentation::frame::ActorDimension,
) -> BoundaryValue {
    match dimension {
        ::client_core::presentation::frame::ActorDimension::Known(known) => {
            BoundaryValue::tagged("Known", BoundaryValue::Int(i64::from(known.get())))
        }
        ::client_core::presentation::frame::ActorDimension::DropRaw(raw) => {
            BoundaryValue::tagged("DropRaw", BoundaryValue::Int(i64::from(*raw)))
        }
    }
}

/// Renders the actor detail union.
pub(super) fn actor_detail(
    detail: &::client_core::presentation::frame::ActorDetail,
) -> BoundaryValue {
    use ::client_core::presentation::frame::ActorDetail;
    match detail {
        ActorDetail::RemotePlayer {
            display_name,
            reset,
        } => BoundaryValue::tagged(
            "RemotePlayer",
            BoundaryValue::fields([
                (
                    "display_name",
                    display_name.as_ref().map_or(BoundaryValue::Null, |text| {
                        BoundaryValue::Text(text.as_str().to_string())
                    }),
                ),
                (
                    "reset",
                    reset.map_or(BoundaryValue::Null, BoundaryValue::Bool),
                ),
            ]),
        ),
        ActorDetail::Drop {
            block_index,
            stack: drop_stack,
        } => BoundaryValue::tagged(
            "Drop",
            BoundaryValue::fields([
                ("block_index", BoundaryValue::Int(i64::from(*block_index))),
                ("stack", stack(drop_stack)),
            ]),
        ),
        ActorDetail::Hostile { archetype, health } => BoundaryValue::tagged(
            "Hostile",
            BoundaryValue::fields([
                ("archetype", BoundaryValue::Int(i64::from(*archetype))),
                ("health", BoundaryValue::Int(i64::from(*health))),
            ]),
        ),
        ActorDetail::Passive {
            health,
            grazing,
            despawn_reason,
        } => BoundaryValue::tagged(
            "Passive",
            BoundaryValue::fields([
                (
                    "health",
                    health.map_or(BoundaryValue::Null, |v| BoundaryValue::Int(i64::from(v))),
                ),
                (
                    "grazing",
                    grazing.map_or(BoundaryValue::Null, |v| BoundaryValue::Int(i64::from(v))),
                ),
                (
                    "despawn_reason",
                    despawn_reason.map_or(BoundaryValue::Null, |reason| {
                        BoundaryValue::Text(format!("{reason:?}"))
                    }),
                ),
            ]),
        ),
        ActorDetail::Projectile { archetype } => BoundaryValue::tagged(
            "Projectile",
            BoundaryValue::fields([(
                "archetype",
                archetype.map_or(BoundaryValue::Null, |v| BoundaryValue::Int(i64::from(v))),
            )]),
        ),
        ActorDetail::Companion { name, reset } => BoundaryValue::tagged(
            "Companion",
            BoundaryValue::fields([
                (
                    "name",
                    name.as_ref().map_or(BoundaryValue::Null, |text| {
                        BoundaryValue::Text(text.as_str().to_string())
                    }),
                ),
                (
                    "reset",
                    reset.map_or(BoundaryValue::Null, BoundaryValue::Bool),
                ),
            ]),
        ),
    }
}
