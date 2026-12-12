use super::*;

/// The complete scan remains in its bounded session owner after activation.
pub(crate) fn advance(
    book: &mut SourcePlayerBook,
    context: &mut TickContext<'_>,
) -> Result<(), ServerError> {
    for (session, entry) in &mut book.entries {
        if !context.source_player_session_active(*session) {
            continue;
        }
        let key = ActorKey::Player(*session);
        let effects = {
            let view = context.read();
            let actor = view.actor(key).ok_or(ServerError::Internal {
                invariant: "source player registration",
            })?;
            if actor.lifecycle == ActorLifecycle::Active {
                if !entry.ever_spawned {
                    return Err(ServerError::Internal {
                        invariant: "source player registration",
                    });
                }
                continue;
            }
            if actor.lifecycle != ActorLifecycle::Pending {
                continue;
            }
            let runtime = view.runtime(key).ok_or(ServerError::Internal {
                invariant: "source player runtime",
            })?;
            let environment = view.environment().ok_or(ServerError::Internal {
                invariant: "source player environment",
            })?;
            let super::super::pending_restore::RestoreProgress::Activated(chosen) =
                entry
                    .restore
                    .advance(&view, environment.tunables.eye_height())?
            else {
                continue;
            };
            let mut actor = actor.clone();
            actor.dimension = chosen.dimension;
            actor.lifecycle = ActorLifecycle::Active;
            actor.motion = MotionState::new(MotionStateParts {
                position: FiniteVec3::try_new(chosen.position).map_err(|_| {
                    ServerError::Internal {
                        invariant: "source player activation",
                    }
                })?,
                velocity: FiniteVec3::try_new([0.0; 3]).map_err(|_| ServerError::Internal {
                    invariant: "source player activation",
                })?,
                on_ground: chosen.on_ground,
            });
            let mut runtime = runtime.clone();
            runtime.controls = None;
            runtime.peak_y = chosen.position[1];
            runtime.reset = true;
            vec![RuleEffect::Actor(actor), RuleEffect::Runtime(runtime)]
        };
        // One constant-size compound publishes both prepared owners or neither.
        context
            .stage(RuleEffect::Compound(effects))
            .map_err(|_| ServerError::Internal {
                invariant: "source player activation",
            })?;
        entry.ever_spawned = true;
    }
    Ok(())
}

/// Restarts the same captured scan only after the indexed pair enters Pending.
/// Advancement already ran this tick; recovery never activates immediately.
pub(crate) fn recover(
    book: &mut SourcePlayerBook,
    context: &mut TickContext<'_>,
    session: SessionKey,
) -> Result<bool, ServerError> {
    let Some(entry) = book.entries.get_mut(&session) else {
        return Ok(false);
    };
    if !context.source_player_session_active(session) {
        return Ok(false);
    }
    if !entry.ever_spawned {
        return Err(ServerError::Internal {
            invariant: "source player registration",
        });
    }
    let Some(dimension) = context.recover_source_player(session, &entry.restore)? else {
        return Ok(false);
    };
    entry.snow = SourceSnowTracker::default();
    entry.restore.restart_player(dimension, Vec::new())?;
    Ok(true)
}

/// Settles live source deaths in session order and restarts each same captured scan.
/// Advancement already ran; accepted prefix mutations survive the first typed failure.
pub(crate) fn settle_deaths(
    book: &mut SourcePlayerBook,
    context: &mut TickContext<'_>,
) -> Result<(), ServerError> {
    for (session, entry) in &mut book.entries {
        if !entry.ever_spawned || !context.source_player_death_deferred(*session) {
            continue;
        }
        if let Some(reset) = context.settle_source_player_death(*session, &entry.restore)? {
            entry.snow = SourceSnowTracker::default();
            entry
                .restore
                .restart_player(reset.dimension, reset.candidate.into_iter().collect())?;
        }
    }
    Ok(())
}

/// Qualifies the existing per-player Safe sample without moving its retained scan owner.
pub(crate) fn checkpoint_safe(
    book: &SourcePlayerBook,
    context: &mut TickContext<'_>,
    session: SessionKey,
) -> Result<(), ServerError> {
    if !book
        .entries
        .get(&session)
        .is_some_and(|entry| entry.ever_spawned)
    {
        return Ok(());
    }
    context.checkpoint_source_player_safe(session)
}
