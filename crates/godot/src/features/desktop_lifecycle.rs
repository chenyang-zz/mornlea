use std::cell::Cell;
use std::rc::Rc;

use ::client::presentation::frame::{FamilyRecords, LifecycleTransition, PresentationFrame};
use godot::classes::notify::NodeNotification;
use godot::classes::{INode, Node};
use godot::prelude::*;

use crate::bridge::MornleaClientBridge;
use crate::host::feature_host::MornleaFeatureHost;
use crate::host::ui_mode::DesktopUiMode;

pub(crate) fn transition_label(transition: Option<LifecycleTransition>) -> &'static str {
    match transition {
        None => "",
        Some(LifecycleTransition::Open) => "open",
        Some(LifecycleTransition::Reset) => "reset",
        Some(LifecycleTransition::Close) => "close",
        Some(LifecycleTransition::Invalidate) => "invalidate",
    }
}

/// Pure desktop lifecycle state tracking monotonic generations and invalidations.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct DesktopLifecycleState {
    active: bool,
    epoch: i64,
    generation: u64,
    invalidation_count: u64,
    invalidated_resources: u64,
    open_count: u64,
    reset_count: u64,
    close_count: u64,
    last_transition: Option<LifecycleTransition>,
    close_requested: bool,
}

impl DesktopLifecycleState {
    pub(crate) fn activate(&mut self, epoch: i64) {
        self.active = true;
        self.epoch = epoch;
        self.close_requested = false;
    }

    pub(crate) fn reset(&mut self, epoch: i64) {
        self.epoch = epoch;
        self.close_requested = false;
    }

    pub(crate) fn deactivate(&mut self) {
        self.active = false;
        self.epoch = 0;
        self.close_requested = false;
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn invalidation_count(&self) -> u64 {
        self.invalidation_count
    }

    #[cfg(test)]
    pub(crate) fn invalidated_resources(&self) -> u64 {
        self.invalidated_resources
    }

    pub(crate) fn last_transition(&self) -> Option<LifecycleTransition> {
        self.last_transition
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) {
        if !self.active {
            return;
        }
        for family in frame.families() {
            let FamilyRecords::Lifecycle(records) = family.records() else {
                continue;
            };
            for record in records {
                // Enforce monotonic generation ordering; ignore stale records.
                if record.generation() < self.generation {
                    continue;
                }
                self.generation = record.generation();
                let transition = record.transition();
                self.last_transition = Some(transition);
                match transition {
                    LifecycleTransition::Open => {
                        self.open_count = self.open_count.saturating_add(1);
                    }
                    LifecycleTransition::Reset => {
                        self.reset_count = self.reset_count.saturating_add(1);
                    }
                    LifecycleTransition::Close => {
                        self.close_count = self.close_count.saturating_add(1);
                    }
                    LifecycleTransition::Invalidate => {
                        self.invalidation_count = self.invalidation_count.saturating_add(1);
                        self.invalidated_resources = self
                            .invalidated_resources
                            .saturating_add(record.resource_order().len() as u64);
                    }
                }
            }
        }
    }

    /// Returns true once when a window close request should disconnect and quit.
    pub(crate) fn on_close_request(&mut self) -> bool {
        if !self.active || self.close_requested {
            return false;
        }
        self.close_requested = true;
        true
    }

    /// Returns true when losing application focus should pause active gameplay.
    pub(crate) fn should_pause_on_focus_out(&self, admitted: bool, mode: &DesktopUiMode) -> bool {
        self.active && admitted && !self.close_requested && *mode == DesktopUiMode::Playing
    }
}

#[derive(GodotClass)]
#[class(base=Node)]
pub(crate) struct MornleaDesktopLifecycle {
    bridge: Option<Gd<MornleaClientBridge>>,
    state: DesktopLifecycleState,
    #[base]
    base: Base<Node>,
}

#[godot_api]
impl INode for MornleaDesktopLifecycle {
    fn init(base: Base<Node>) -> Self {
        Self {
            bridge: None,
            state: DesktopLifecycleState::default(),
            base,
        }
    }

    fn on_notification(&mut self, what: NodeNotification) {
        match what {
            NodeNotification::WM_CLOSE_REQUEST => {
                if !self.state.on_close_request() {
                    return;
                }
                // Defer host disconnect so this node releases its &mut self borrow before
                // MornleaFeatureHost::request_disconnect() calls deactivate_feature on us.
                let host = self
                    .base()
                    .get_parent()
                    .and_then(|parent| parent.try_cast::<MornleaFeatureHost>().ok());
                let tree = self.base().get_tree_or_null();
                let ran = Rc::new(Cell::new(false));
                let callable = Callable::from_fn("mornlea_desktop_close", move |_| {
                    if ran.replace(true) {
                        return;
                    }
                    if let Some(mut host) = host.clone()
                        && host.is_instance_valid()
                    {
                        host.bind_mut().request_disconnect();
                    }
                    if let Some(mut tree) = tree.clone()
                        && tree.is_instance_valid()
                    {
                        tree.set_auto_accept_quit(true);
                        tree.quit();
                    }
                });
                callable.call_deferred(&[]);
            }
            NodeNotification::APPLICATION_FOCUS_OUT => {
                if let Some(mut host) = self
                    .base()
                    .get_parent()
                    .and_then(|parent| parent.try_cast::<MornleaFeatureHost>().ok())
                {
                    let mut host_ref = host.bind_mut();
                    if self
                        .state
                        .should_pause_on_focus_out(host_ref.is_admitted(), host_ref.ui_mode())
                    {
                        host_ref.set_ui_mode(DesktopUiMode::Paused);
                    }
                }
            }
            _ => {}
        }
    }

    fn exit_tree(&mut self) {
        self.restore_auto_accept_quit();
        self.state.deactivate();
        self.bridge = None;
    }
}

#[godot_api]
impl MornleaDesktopLifecycle {
    #[func]
    fn validate_feature(&self, feature_id: GString) -> GString {
        if feature_id == "platform.desktop.lifecycle" {
            GString::new()
        } else {
            GString::from("unexpected desktop-lifecycle feature ID")
        }
    }

    #[func]
    fn bind_host(&mut self, services_path: GString) -> GString {
        let Some(bridge) = self
            .base()
            .try_get_node_as::<MornleaClientBridge>(services_path.to_string().as_str())
        else {
            return GString::from("typed bridge service node is missing");
        };
        self.bind_bridge(bridge);
        GString::new()
    }

    #[func]
    fn activate_feature(&mut self, epoch: i64) -> GString {
        self.activate(epoch);
        GString::new()
    }

    #[func]
    fn reset_feature(&mut self, epoch: i64) {
        self.reset(epoch);
    }

    #[func]
    fn deactivate_feature(&mut self) {
        self.deactivate();
    }

    #[func]
    fn current_generation(&self) -> i64 {
        self.state.generation() as i64
    }

    #[func]
    fn invalidation_count(&self) -> i64 {
        self.state.invalidation_count() as i64
    }

    #[func]
    fn last_transition(&self) -> GString {
        GString::from(transition_label(self.state.last_transition()))
    }
}

impl MornleaDesktopLifecycle {
    pub(crate) fn bind_bridge(&mut self, bridge: Gd<MornleaClientBridge>) {
        self.bridge = Some(bridge);
    }

    pub(crate) fn activate(&mut self, epoch: i64) {
        self.state.activate(epoch);
        if let Some(mut tree) = self.base().get_tree_or_null() {
            tree.set_auto_accept_quit(false);
        }
    }

    pub(crate) fn reset(&mut self, epoch: i64) {
        self.state.reset(epoch);
    }

    pub(crate) fn deactivate(&mut self) {
        self.restore_auto_accept_quit();
        self.state.deactivate();
        self.bridge = None;
    }

    pub(crate) fn apply_frame(&mut self, frame: &PresentationFrame) {
        self.state.apply_frame(frame);
    }

    fn restore_auto_accept_quit(&self) {
        if let Some(mut tree) = self.base().get_tree_or_null() {
            tree.set_auto_accept_quit(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use ::client::contracts::{
        ConfirmedRevision, FAMILY_LIFECYCLE, FamilyKey, FamilyOperation, RecordHeader, SessionEpoch,
    };
    use ::client::presentation::ResourceKey;
    use ::client::presentation::frame::{
        FamilyFrame, FamilyRecords, LifecycleRecord, LifecycleTransition, PresentationFrame,
    };

    use super::{DesktopLifecycleState, transition_label};
    use crate::host::ui_mode::DesktopUiMode;

    fn frame(generation: u64, records: Vec<LifecycleRecord>) -> PresentationFrame {
        let epoch = SessionEpoch::try_new(generation.max(1)).unwrap();
        PresentationFrame::try_new(
            epoch,
            ConfirmedRevision::new(1),
            generation,
            vec![
                FamilyFrame::try_new(
                    FamilyKey::try_new(FAMILY_LIFECYCLE).unwrap(),
                    FamilyRecords::Lifecycle(records),
                )
                .unwrap(),
            ],
        )
        .unwrap()
    }

    fn record(
        generation: u64,
        transition: LifecycleTransition,
        resources: Vec<ResourceKey>,
    ) -> LifecycleRecord {
        let epoch = SessionEpoch::try_new(generation.max(1)).unwrap();
        let header = RecordHeader::try_new(
            epoch,
            ConfirmedRevision::new(1),
            None,
            FamilyOperation::Upsert,
        )
        .unwrap();
        LifecycleRecord::try_new(header, transition, generation, resources).unwrap()
    }

    #[test]
    fn lifecycle_state_tracks_monotonic_generations_invalidations_and_window_hooks() {
        let mut state = DesktopLifecycleState::default();
        assert!(!state.on_close_request());
        assert!(!state.should_pause_on_focus_out(true, &DesktopUiMode::Playing));

        state.activate(1);
        assert!(!state.should_pause_on_focus_out(false, &DesktopUiMode::Playing));
        assert!(state.should_pause_on_focus_out(true, &DesktopUiMode::Playing));
        assert!(!state.should_pause_on_focus_out(true, &DesktopUiMode::Paused));
        assert!(!state.should_pause_on_focus_out(true, &DesktopUiMode::Inventory));

        let f1 = frame(
            1,
            vec![record(
                1,
                LifecycleTransition::Open,
                vec![ResourceKey::InputJournal],
            )],
        );
        state.apply_frame(&f1);
        assert_eq!(state.generation(), 1);
        assert_eq!(transition_label(state.last_transition()), "open");
        assert_eq!(state.invalidation_count(), 0);

        let f2 = frame(
            2,
            vec![
                record(2, LifecycleTransition::Reset, vec![]),
                record(
                    2,
                    LifecycleTransition::Invalidate,
                    vec![
                        ResourceKey::InputJournal,
                        ResourceKey::PreparationQueue,
                        ResourceKey::PresentationFrames,
                    ],
                ),
            ],
        );
        state.apply_frame(&f2);
        assert_eq!(state.generation(), 2);
        assert_eq!(transition_label(state.last_transition()), "invalidate");
        assert_eq!(state.invalidation_count(), 1);
        assert_eq!(state.invalidated_resources(), 3);

        // Stale lower-generation record must not regress generation or counters.
        let stale = frame(1, vec![record(1, LifecycleTransition::Close, vec![])]);
        state.apply_frame(&stale);
        assert_eq!(state.generation(), 2);
        assert_eq!(
            state.last_transition(),
            Some(LifecycleTransition::Invalidate)
        );

        // Close request fires once idempotently and blocks subsequent focus-out pauses.
        assert!(state.on_close_request());
        assert!(!state.on_close_request());
        assert!(!state.should_pause_on_focus_out(true, &DesktopUiMode::Playing));

        state.reset(2);
        assert!(state.should_pause_on_focus_out(true, &DesktopUiMode::Playing));
    }
}
