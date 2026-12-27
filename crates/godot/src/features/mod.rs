pub(crate) mod actors;
pub(crate) mod camera;
pub(crate) mod chat;
pub(crate) mod containers;
pub(crate) mod desktop_audio;
pub(crate) mod desktop_input;
pub(crate) mod desktop_lifecycle;
pub(crate) mod entities;
pub(crate) mod environment;
pub(crate) mod hud_bar;
pub(crate) mod menus;
pub(crate) mod mining_overlay;
pub(crate) mod particles;
pub(crate) mod player_view;
pub(crate) mod remote_players;
pub(crate) mod session;
pub(crate) mod target_outline;
pub(crate) mod viewmodel;
pub(crate) mod weather;
pub(crate) mod world;

#[cfg(test)]
mod tests;

use ::client::SessionPhase;
use ::client::presentation::frame::{FamilyRecords, PresentationFrame};

pub(crate) fn frame_admitted(frame: &PresentationFrame) -> bool {
    for family in frame.families() {
        if let FamilyRecords::Session(items) = family.records() {
            return matches!(
                items.as_slice(),
                [item] if item.phase() == &SessionPhase::Admitted && item.terminal().is_none()
            );
        }
    }
    false
}

pub(crate) fn format_player_uuid(bytes: &[u8; 16]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(36);
    for (index, &byte) in bytes.iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}
