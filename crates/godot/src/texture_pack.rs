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
    ApplyOutcome, active_pixels, discover_names, enabled_packs, generation, last_error, poll,
    read_pack_name, request_apply, start_saved_selection, user_data_dir,
};
