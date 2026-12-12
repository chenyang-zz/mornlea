use super::*;

/// Companion spawns, then the persisting state batch split at the
/// companion wire cap. Newly spawned identities are excluded from the state
/// batch of their spawn tick.
pub(super) fn emit_companions(
    view_list: &mut [SessionView],
    observers: &[Observer],
    visibilities: &[Visibility],
    early_visibilities: &[Visibility],
    inputs: &WorldInputs<'_>,
    configured: &BTreeMap<CompanionId, CompanionName>,
    events: &mut Vec<RoutedEvent>,
) {
    for (((observer, view), visibility), early) in observers
        .iter()
        .zip(view_list.iter_mut())
        .zip(visibilities)
        .zip(early_visibilities)
    {
        // A planned early departure requires a fresh arrival after the foot snapshot.
        for id in visibility
            .companions
            .iter()
            .filter(|id| !view.visible_companions.contains(*id) || !early.companions.contains(*id))
        {
            let Some((_, index)) = inputs
                .entities
                .companions
                .iter()
                .find(|(candidate, _)| candidate == id)
            else {
                continue;
            };
            let actor = &inputs.actors[*index];
            // Configured companions publish their configured chat name; the
            // derived form stays the fallback for unconfigured fixtures.
            let Some(name) = configured
                .get(id)
                .cloned()
                .or_else(|| companion_display_name(*id))
            else {
                continue;
            };
            if let Ok(spawn) = CompanionSpawn::try_new(CompanionSpawnParts {
                id: *id,
                name,
                server_tick: inputs.tick,
                dimension: actor.dimension,
                position: actor.motion.position(),
                look: actor.look,
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::CompanionSpawn(spawn),
                ));
            }
        }
        let mut states = Vec::new();
        for id in visibility
            .companions
            .intersection(&view.visible_companions)
            .filter(|id| early.companions.contains(*id))
            .copied()
            .collect::<Vec<_>>()
        {
            let Some((_, index)) = inputs
                .entities
                .companions
                .iter()
                .find(|(candidate, _)| candidate == &id)
            else {
                continue;
            };
            let actor = &inputs.actors[*index];
            if let Ok(record) = CompanionState::try_new(CompanionStateParts {
                id,
                dimension: actor.dimension,
                position: actor.motion.position(),
                look: actor.look,
                reset: inputs
                    .runtimes
                    .get(&actor.key)
                    .is_some_and(|runtime| runtime.reset),
            }) {
                states.push(record);
            }
        }
        for group in states.chunks(COMPANION_STATES_CAP) {
            if let Ok(batch) = CompanionStates::try_new(CompanionStatesParts {
                server_tick: inputs.tick,
                states: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::CompanionStates(batch),
                ));
            }
        }
    }
}

/// Remote-player spawns, then one persisting state batch per
/// observer split at the remote wire cap.
pub(super) fn emit_remotes(
    view_list: &mut [SessionView],
    observers: &[Observer],
    visibilities: &[Visibility],
    early_visibilities: &[Visibility],
    inputs: &WorldInputs<'_>,
    events: &mut Vec<RoutedEvent>,
) {
    for (((observer, view), visibility), early) in observers
        .iter()
        .zip(view_list.iter_mut())
        .zip(visibilities)
        .zip(early_visibilities)
    {
        for (id, session) in &visibility.remotes {
            // The early cut is lookahead only; admitted books still own delivery history.
            if view.visible_remotes.get(id) == Some(session)
                && early.remotes.get(id) == Some(session)
            {
                continue;
            }
            let Some(speaker) = inputs
                .speakers
                .iter()
                .find(|speaker| speaker.player_id == *id && speaker.session == *session)
            else {
                continue;
            };
            let Some(index) = inputs
                .entities
                .players
                .iter()
                .copied()
                .find(|&index| inputs.actors[index].key == ActorKey::Player(speaker.session))
            else {
                continue;
            };
            let actor = &inputs.actors[index];
            events.push(RoutedEvent::new(
                EventRecipient::Session(observer.session.get()),
                Event::RemotePlayerSpawn(RemotePlayerSpawn::new(RemotePlayerSpawnParts {
                    player_id: *id,
                    display_name: speaker.display_name.clone(),
                    server_tick: inputs.tick,
                    dimension: actor.dimension,
                    position: actor.motion.position(),
                    look: actor.look,
                })),
            ));
        }
        let mut states = Vec::new();
        for (&id, &session) in &visibility.remotes {
            if view.visible_remotes.get(&id) != Some(&session)
                || early.remotes.get(&id) != Some(&session)
            {
                continue;
            }
            let Some(speaker) = inputs
                .speakers
                .iter()
                .find(|speaker| speaker.player_id == id && speaker.session == session)
            else {
                continue;
            };
            let Some(index) = inputs
                .entities
                .players
                .iter()
                .copied()
                .find(|&index| inputs.actors[index].key == ActorKey::Player(speaker.session))
            else {
                continue;
            };
            let actor = &inputs.actors[index];
            states.push(RemotePlayerState::new(RemotePlayerStateParts {
                player_id: id,
                dimension: actor.dimension,
                position: actor.motion.position(),
                look: actor.look,
                reset: inputs
                    .runtimes
                    .get(&actor.key)
                    .is_some_and(|runtime| runtime.reset),
            }));
        }
        for group in states.chunks(REMOTE_STATES_CAP) {
            if let Ok(batch) = RemotePlayerStates::try_new(RemotePlayerStatesParts {
                server_tick: inputs.tick,
                states: group.to_vec().into_boxed_slice(),
            }) {
                events.push(RoutedEvent::new(
                    EventRecipient::Session(observer.session.get()),
                    Event::RemotePlayerStates(batch),
                ));
            }
        }
    }
}
