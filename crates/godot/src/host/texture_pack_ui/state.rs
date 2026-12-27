//! Pure state machine and row projection for the Texture Packs overlay.

use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PackRow {
    pub(crate) folder: String,
    pub(crate) label: String,
    pub(crate) enabled: bool,
    pub(crate) can_move_up: bool,
    pub(crate) can_move_down: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TexturePackUiState {
    pub(crate) visible: bool,
    pub(crate) from_pause: bool,
    pub(crate) loading: bool,
    pub(crate) scanning: bool,
    pub(crate) close_on_apply: bool,
    discovered: Vec<String>,
    display_names: BTreeMap<String, String>,
    applied: Vec<String>,
    draft: Vec<String>,
    pub(crate) status: String,
}

impl TexturePackUiState {
    pub(crate) fn open(
        &mut self,
        discovered: Vec<String>,
        display_names: BTreeMap<String, String>,
        applied: Vec<String>,
        last_error: Option<String>,
        from_pause: bool,
        scanning: bool,
    ) {
        self.visible = true;
        self.from_pause = from_pause;
        self.close_on_apply = false;
        self.scanning = scanning;
        self.discovered = discovered;
        self.display_names = display_names;
        self.applied = applied.clone();
        self.draft = applied;
        self.status = if self.loading {
            "Loading...".to_string()
        } else if let Some(err) = last_error {
            err
        } else if scanning {
            "Scanning...".to_string()
        } else {
            String::new()
        };
    }

    pub(crate) fn on_catalog_loaded(
        &mut self,
        discovered: Vec<String>,
        display_names: BTreeMap<String, String>,
    ) {
        self.discovered = discovered;
        self.display_names = display_names;
        self.scanning = false;
        if self.status == "Scanning..." {
            self.status.clear();
        }
    }

    pub(crate) fn rows(&self) -> Vec<PackRow> {
        let mut rows = Vec::with_capacity(self.draft.len() + self.discovered.len());
        let len = self.draft.len();
        for (i, folder) in self.draft.iter().enumerate() {
            let label = self
                .display_names
                .get(folder)
                .cloned()
                .unwrap_or_else(|| folder.clone());
            rows.push(PackRow {
                folder: folder.clone(),
                label,
                enabled: true,
                can_move_up: i > 0,
                can_move_down: i + 1 < len,
            });
        }
        for folder in &self.discovered {
            if self.draft.iter().any(|enabled| enabled == folder) {
                continue;
            }
            let label = self
                .display_names
                .get(folder)
                .cloned()
                .unwrap_or_else(|| folder.clone());
            rows.push(PackRow {
                folder: folder.clone(),
                label,
                enabled: false,
                can_move_up: false,
                can_move_down: false,
            });
        }
        rows
    }

    pub(crate) fn toggle(&mut self, folder: &str) {
        if self.loading {
            return;
        }
        if let Some(pos) = self.draft.iter().position(|name| name == folder) {
            self.draft.remove(pos);
        } else if self.discovered.iter().any(|name| name == folder) {
            // Newly enabled packs start at the top of the priority stack.
            self.draft.insert(0, folder.to_string());
        }
        self.status.clear();
    }

    pub(crate) fn move_by(&mut self, folder: &str, delta: i64) {
        if self.loading {
            return;
        }
        let Some(pos) = self.draft.iter().position(|name| name == folder) else {
            return;
        };
        let target = if delta < 0 {
            pos.checked_sub(1)
        } else if delta > 0 && pos + 1 < self.draft.len() {
            Some(pos + 1)
        } else {
            None
        };
        if let Some(target) = target {
            self.draft.swap(pos, target);
            self.status.clear();
        }
    }

    /// Returns `Some(draft)` if an async apply should start, or `None` if already closed/unchanged.
    pub(crate) fn begin_done(&mut self) -> Option<Vec<String>> {
        if self.loading {
            return None;
        }
        if self.draft == self.applied {
            self.visible = false;
            self.scanning = false;
            self.status.clear();
            return None;
        }
        self.loading = true;
        self.scanning = false;
        self.close_on_apply = true;
        self.status = "Loading...".to_string();
        Some(self.draft.clone())
    }

    pub(crate) fn cancel(&mut self) -> bool {
        if self.loading {
            return false;
        }
        self.draft = self.applied.clone();
        self.scanning = false;
        self.status.clear();
        self.visible = false;
        true
    }

    pub(crate) fn on_apply_succeeded(&mut self, enabled: Vec<String>) -> bool {
        self.loading = false;
        self.applied = enabled.clone();
        self.draft = enabled;
        self.status.clear();
        let should_close = std::mem::take(&mut self.close_on_apply);
        if should_close {
            self.visible = false;
        }
        should_close
    }

    pub(crate) fn on_apply_failed(&mut self, error: String, reverted_to: Vec<String>) {
        self.loading = false;
        self.close_on_apply = false;
        self.applied = reverted_to.clone();
        self.draft = reverted_to;
        self.status = error;
    }

    pub(crate) fn set_status(&mut self, message: String) {
        self.status = message;
    }
}

#[cfg(test)]
mod tests {
    use super::TexturePackUiState;
    use std::collections::BTreeMap;

    #[test]
    fn toggle_reorder_apply_and_revert_follow_stack_priority() {
        let mut state = TexturePackUiState::default();
        state.open(
            Vec::new(),
            BTreeMap::new(),
            vec!["alpha".to_string()],
            None,
            false,
            true,
        );
        assert!(state.scanning);
        assert_eq!(state.status, "Scanning...");

        let discovered = vec!["alpha".to_string(), "beta".to_string(), "gamma".to_string()];
        let mut names = BTreeMap::new();
        names.insert("alpha".to_string(), "Alpha Pack".to_string());
        state.on_catalog_loaded(discovered, names);
        assert!(!state.scanning);
        assert!(state.status.is_empty());

        assert_eq!(state.rows()[0].label, "Alpha Pack");
        assert!(state.rows()[0].enabled);
        assert!(!state.rows()[0].can_move_up);
        assert!(!state.rows()[0].can_move_down);
        assert_eq!(state.rows()[1].folder, "beta");
        assert!(!state.rows()[1].enabled);

        state.toggle("beta");
        assert_eq!(state.rows()[0].folder, "beta");
        assert!(state.rows()[0].can_move_down);
        assert_eq!(state.rows()[1].folder, "alpha");
        assert!(state.rows()[1].can_move_up);

        state.move_by("beta", 1);
        assert_eq!(state.rows()[0].folder, "alpha");
        assert_eq!(state.rows()[1].folder, "beta");

        let requested = state.begin_done().expect("changed draft triggers apply");
        assert_eq!(requested, vec!["alpha".to_string(), "beta".to_string()]);
        assert!(state.loading);
        assert!(!state.cancel());

        state.on_apply_failed("bad size".to_string(), vec!["alpha".to_string()]);
        assert!(!state.loading);
        assert!(state.visible);
        assert_eq!(state.status, "bad size");
        assert_eq!(state.rows()[0].folder, "alpha");
        assert!(!state.rows()[1].enabled);

        assert!(state.begin_done().is_none());
        assert!(!state.visible);
    }
}
