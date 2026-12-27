//! Layered texture-pack discovery, validation, composition, and live reload state.

mod broken;
mod compose;
mod probe;
mod slots;
mod source;
mod state;
#[cfg(test)]
mod tests;

pub(crate) use source::packs_root;
pub(crate) use state::{
    ApplyOutcome, active_pixels, enabled_packs, generation, last_error, poll, poll_catalog,
    request_apply, request_catalog_refresh, start_saved_selection, user_data_dir,
};
