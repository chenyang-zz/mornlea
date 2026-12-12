use super::*;

impl AuthorityState {
    /// Projects one tick's publication families for every admitted session.
    ///
    /// The family order inside one tick mirrors the Go authority's per-session
    /// publication order and is frozen: remote and companion despawns, forget
    /// batches, snapshots (a session's resync-flagged columns first, then its
    /// first sends), block deltas, companion spawns and states, remote spawns
    /// and states, the hostile, projectile and passive families, item drops,
    /// chat, then the owner-only record states. Families are grouped per
    /// session in ascending session order, and within one family a session's
    /// events follow the sub-order above. Provider-acknowledged events keep
    /// their existing positions instead: `PlaceBlockSucceeded` and
    /// `CommandRejected` are staged by their providers during dispatch, and
    /// `PlayerState` and `CombatHit` follow this projection unchanged.
    ///
    /// Companion despawns are interest-exit diffs alone: this slice has no
    /// companion death path, so a companion leaves a mirror only by leaving
    /// the observer's wanted columns. Passive despawns publish the died
    /// reason for resident death-settlement removals (even under a
    /// simultaneous interest exit) and the vanished reason for live view
    /// exits, missing actors and quiet movement terminations. An
    /// entity whose checked record cannot be constructed is not published and
    /// stays out of the session's visible set, so the next tick retries its
    /// spawn instead of failing the tick. With no active sessions the
    /// projection publishes nothing.
    pub(crate) fn project_source_publication(
        &mut self,
        tick: u64,
        outcome: &TickOutcome,
    ) -> Result<SourceProjection, ServerError> {
        let mut work = SourceProjectionWork::prepare(self, tick, outcome)?;
        let mut events = std::mem::take(&mut work.early);
        let before_snapshots = events.len();
        let (snapshots, ordered_refusals) = emit_snapshots(
            &mut work.view_list,
            &work.observers,
            self,
            &mut events,
            &work.refused_sessions,
        );
        let refused_sessions = work.refused_sessions.clone();
        work.finish_tail(self, outcome, &snapshots, &mut events);
        Ok(SourceProjection {
            events,
            refused_sessions,
            before_snapshots,
            ordered_refusals,
        })
    }

    #[cfg(test)]
    pub(crate) fn project_tick_publication(
        &mut self,
        tick: u64,
        outcome: &TickOutcome,
    ) -> Vec<RoutedEvent> {
        let projection = self
            .project_source_publication(tick, outcome)
            .expect("valid fixture subscription");
        assert!(
            projection.refused_sessions.is_empty() && projection.ordered_refusals.is_empty(),
            "normal fixtures must not discard source refusals"
        );
        projection.events
    }

    /// Chat: drains the decided chat facts and emits one chat event per fact.
    ///
    /// Admission, queue-full, stop, and lifecycle outcomes were decided at
    /// the tick boundary before provider dispatch; this family only assigns
    /// the monotonic event ids in decided order at the existing family slot.
    /// Accepted and lifecycle facts broadcast while sender-only rejections
    /// address the issuing session. The pre-tick budget proves id headroom,
    /// so allocation cannot run out. Source-invalid restatements consume their
    /// allocated id but emit nothing; later valid facts and task mutations survive.
    pub(super) fn emit_chat(&mut self, _entities: &Entities, events: &mut Vec<RoutedEvent>) {
        for fact in self.take_decided_chat_facts() {
            let Some(event_id) = self.allocate_chat_event_id() else {
                break;
            };
            let Ok(chat) = ChatEvent::try_new(ChatEventParts {
                event_id,
                player_id: fact.player_id,
                player_name: fact.player_name,
                body: fact.body,
            }) else {
                // Saved task text is broader than wire chat text; Go skips invalid facts too.
                continue;
            };
            let event = Event::Chat(chat);
            let recipient = match fact.recipient {
                // Broadcast routing consults the same table for observers.
                None => EventRecipient::Broadcast,
                Some(session)
                    if self.is_trusted_observer(session)
                        && !trusted_observer_receives(PublicationCategory::Chat) =>
                {
                    continue;
                }
                Some(session) => EventRecipient::Session(session.get()),
            };
            events.push(RoutedEvent::new(recipient, event));
        }
    }

    /// Owner records follow inventory, crafting, furnace, chest and close.
    /// Valid physical views publish complete state every tick. The ephemeral
    /// close facts name only final invalidations, never explicit releases.
    ///
    /// The inventory state and the crafting state are the two families with
    /// an explicit command intent beside their record diffs: a session whose
    /// accepted inventory, crafting or container commands marked the
    /// tick-local dirty lane still publishes exactly one final owner state
    /// even when the
    /// settled wire record equals the last published snapshot (the select
    /// round trip, accepted armor swap, crafting round trip, or a bite followed
    /// by an identical pickup). Pending actors preserve both owner mirrors.
    pub(super) fn emit_records(
        &mut self,
        observers: &[Observer],
        inventories: &BTreeMap<ActorKey, InventoryRecord>,
        invalidated_containers: &BTreeMap<SessionKey, ContainerRef>,
        outcome: &TickOutcome,
        view_list: &mut [SessionView],
        events: &mut Vec<RoutedEvent>,
    ) {
        for (observer, view) in observers.iter().zip(view_list.iter_mut()) {
            if !receives(observer, PublicationCategory::PlayerRecord) {
                continue;
            }
            let actor = ActorKey::Player(observer.session);
            let owner = EventRecipient::Session(observer.session.get());
            let record = inventories.get(&actor).copied();
            let inventory_dirty =
                observer.has_actor && outcome.inventory_dirty.contains(&observer.session);
            let crafting_dirty =
                observer.has_actor && outcome.crafting_dirty.contains(&observer.session);
            // Record selection observes admitted mirrors; the FIFO owns their updates.
            // The inventory state comes first.
            if observer.has_actor
                && let Some(record) = record
            {
                let inventory = inventory_event(&record);
                if view.last_inventory.as_ref() != Some(&inventory) || inventory_dirty {
                    events.push(RoutedEvent::new(owner, Event::InventoryState(inventory)));
                }
            }
            // Crafting precedes both container kinds in the source wire order.
            if observer.has_actor
                && let Some(record) = record
            {
                let crafting = (record.crafting, record.crafting_size);
                if view.last_crafting.as_ref() != Some(&crafting) || crafting_dirty {
                    let extent = crate::rules::crafting::grid_extent(record.crafting_size);
                    let matched = crate::rules::crafting::match_grid(extent, &record.crafting)
                        .map(|(_, output)| domain_stack(output))
                        .unwrap_or(ItemStack::EMPTY);
                    if let Ok(state) = CraftingState::try_new(CraftingStateParts {
                        size: record.crafting_size,
                        slots: domain_stacks(&record.crafting),
                        output: matched,
                    }) {
                        events.push(RoutedEvent::new(owner, Event::CraftingState(state)));
                    }
                }
            }
            if let Some(lease) = self.committed_lease(observer.session) {
                let reference = lease.reference();
                if let Some(held) = self.resident_container(reference)
                    && let Some(event) = container_event(reference, &held.slots)
                {
                    events.push(RoutedEvent::new(owner, event));
                }
            }
            if let Some(&reference) = invalidated_containers.get(&observer.session) {
                events.push(RoutedEvent::new(
                    owner,
                    Event::ContainerClosed(ContainerClosed::new(reference)),
                ));
            }
        }
    }
}
