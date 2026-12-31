use super::*;

impl AuthorityState {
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
                continue;
            };
            let event = Event::Chat(chat);
            let recipient = match fact.recipient {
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

    pub(super) fn emit_pending_cooldown_clears(&mut self, events: &mut Vec<RoutedEvent>) {
        for (session, group) in self.take_pending_cooldown_clears() {
            if !self.session_active(session) {
                continue;
            }
            events.push(RoutedEvent::new(
                EventRecipient::Session(session.get()),
                Event::ItemCooldown(domain::ItemCooldown::clear(group)),
            ));
        }
    }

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
            let record = inventories.get(&actor);
            let inventory_dirty =
                observer.has_actor && outcome.inventory_dirty.contains(&observer.session);
            let crafting_dirty =
                observer.has_actor && outcome.crafting_dirty.contains(&observer.session);
            if observer.has_actor
                && let Some(record) = record
            {
                let inventory = inventory_event(record);
                if view.last_inventory.as_ref() != Some(&inventory) || inventory_dirty {
                    events.push(RoutedEvent::new(owner, Event::InventoryState(inventory)));
                }
            }
            if observer.has_actor
                && let Some(record) = record
            {
                let crafting = (record.crafting.clone(), record.crafting_size);
                if view.last_crafting.as_ref() != Some(&crafting) || crafting_dirty {
                    let extent = crate::rules::crafting::grid_extent(record.crafting_size);
                    let matched = crate::rules::crafting::match_grid_any(extent, &record.crafting)
                        .map(|m| domain_stack(&m.output()))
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
