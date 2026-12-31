use super::*;

impl SourceProjectionWork {
    pub(super) fn prepare(
        state: &mut AuthorityState,
        tick: u64,
        outcome: &TickOutcome,
    ) -> Result<Self, ServerError> {
        let speakers = state.active_speakers();
        if speakers.is_empty() && state.trusted_observer_count() == 0 {
            return Ok(Self {
                tick,
                actors: Vec::new(),
                entities: classify_entities(&[]),
                inventories: BTreeMap::new(),
                projectiles: Vec::new(),
                falling_blocks: Vec::new(),
                primed_tnts: Vec::new(),
                drops: Vec::new(),
                speakers,
                observers: Vec::new(),
                invalidated_containers: BTreeMap::new(),
                views: state.take_session_views(),
                view_list: Vec::new(),
                early_visibilities: Vec::new(),
                passive_deaths: BTreeSet::new(),
                deltas: Vec::new(),
                refused_sessions: Vec::new(),
                early: Vec::new(),
            });
        }
        let invalidated_containers = state.invalidate_container_views();
        let actors = state.resident_actors().to_vec();
        let entities = classify_entities(&actors);
        let inventories = state.resident_inventories().clone();
        let projectiles = state.resident_projectiles().to_vec();
        let falling_blocks = state.resident_falling_blocks().to_vec();
        let primed_tnts = state.resident_primed_tnts().to_vec();
        let drops = source_drop_values(state, &actors, &entities, &speakers);
        let mut observers: Vec<Observer> = speakers
            .iter()
            .map(|speaker| {
                observer_of(
                    &actors,
                    speaker,
                    &entities,
                    state.session_view_radius(speaker.session),
                    outcome.source_inputs.as_ref(),
                )
            })
            .collect::<Result<_, _>>()?;
        if let Some((session, dimension, center, radius)) = state.trusted_observer_view_facts()
            && let Ok(wanted) = wanted_square(dimension, center, radius)
        {
            observers.push(Observer {
                session,
                wanted,
                center: Some(ChunkKey {
                    dimension,
                    pos: center,
                }),
                has_actor: false,
                trusted: true,
            });
        }
        let mut views = state.take_session_views();
        let mut view_list: Vec<SessionView> = observers
            .iter()
            .map(|observer| views.remove(&observer.session).unwrap_or_default())
            .collect();
        let visibility_inputs = VisibilityInputs {
            actors: &actors,
            entities: &entities,
            speakers: &speakers,
            projectiles: &projectiles,
            falling_blocks: &falling_blocks,
            primed_tnts: &primed_tnts,
            drops: &drops,
        };
        let early_visibilities: Vec<Visibility> = observers
            .iter()
            .zip(&view_list)
            .map(|(observer, view)| visibility_of(observer, view, &visibility_inputs, None))
            .collect();
        apply_resync_requests(&mut view_list, &observers, state, outcome);
        let mut passive_deaths = BTreeSet::new();
        for actor in &actors {
            if actor.lifecycle != ActorLifecycle::Dead {
                continue;
            }
            if let ActorKey::Passive(id) = actor.key
                && !outcome.quiet_passive_removals.contains(&id)
            {
                passive_deaths.insert(id);
            }
        }
        let mut events = Vec::new();
        emit_despawns(&mut view_list, &observers, &early_visibilities, &mut events);
        emit_forgets(&mut view_list, &observers, &mut events);
        let (deltas, refused_sessions) =
            classify_block_batches(&mut view_list, &observers, outcome);
        Ok(Self {
            tick,
            actors,
            entities,
            inventories,
            projectiles,
            falling_blocks,
            primed_tnts,
            drops,
            speakers,
            observers,
            invalidated_containers,
            views,
            view_list,
            early_visibilities,
            passive_deaths,
            deltas,
            refused_sessions,
            early: events,
        })
    }
    pub(super) fn finish_tail(
        mut self,
        state: &mut AuthorityState,
        outcome: &TickOutcome,
        snapshots: &BTreeSet<(SessionKey, ChunkKey)>,
        events: &mut Vec<RoutedEvent>,
    ) {
        if self.speakers.is_empty() && state.trusted_observer_count() == 0 {
            let _ = state.take_pending_cooldown_clears();
            self.restore(state);
            return;
        }
        let Self {
            tick,
            ref actors,
            ref entities,
            ref inventories,
            ref projectiles,
            ref falling_blocks,
            ref primed_tnts,
            ref drops,
            ref speakers,
            ref observers,
            ref invalidated_containers,
            ref mut view_list,
            ref early_visibilities,
            ref passive_deaths,
            ref mut deltas,
            ..
        } = self;
        let visibility_inputs = VisibilityInputs {
            actors,
            entities,
            speakers,
            projectiles,
            falling_blocks,
            primed_tnts,
            drops,
        };
        let inputs = WorldInputs {
            actors,
            runtimes: state.resident_runtimes(),
            entities,
            speakers,
            tick,
            passive_deaths,
        };
        emit_block_batches(observers, std::mem::take(deltas), snapshots, events);
        let visibilities: Vec<Visibility> = observers
            .iter()
            .zip(view_list.iter())
            .map(|(observer, view)| {
                visibility_of(observer, view, &visibility_inputs, Some(snapshots))
            })
            .collect();
        let configured_names = state.configured_chat_names();
        emit_companions(
            view_list,
            observers,
            &visibilities,
            early_visibilities,
            &inputs,
            &configured_names,
            events,
        );
        emit_remotes(
            view_list,
            observers,
            &visibilities,
            early_visibilities,
            &inputs,
            events,
        );
        emit_hostiles(view_list, observers, &visibilities, &inputs, events);
        emit_projectiles(
            view_list,
            observers,
            &visibilities,
            projectiles,
            tick,
            events,
        );
        emit_falling_blocks(
            view_list,
            observers,
            &visibilities,
            falling_blocks,
            tick,
            events,
        );
        emit_primed_tnts(
            view_list,
            observers,
            &visibilities,
            primed_tnts,
            tick,
            events,
        );
        emit_passives(view_list, observers, &visibilities, &inputs, events);
        emit_drops(view_list, observers, &visibilities, drops, tick, events);
        state.emit_chat(entities, events);
        state.emit_pending_cooldown_clears(events);
        state.emit_records(
            observers,
            inventories,
            invalidated_containers,
            outcome,
            view_list,
            events,
        );
        self.restore(state);
    }
    pub(super) fn restore(mut self, state: &mut AuthorityState) {
        for (observer, mut view) in self.observers.iter().zip(self.view_list) {
            view.wanted.clone_from(&observer.wanted);
            view.chunks.retain(|key, _| observer.wanted.contains(key));
            for key in &observer.wanted {
                view.chunks.entry(*key).or_default();
            }
            self.views.insert(observer.session, view);
        }
        state.restore_session_views(self.views);
    }
}
