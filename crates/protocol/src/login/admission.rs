use super::start::{InboundLoginStart, LOGIN_VIEW_DISTANCE_MAX, LOGIN_VIEW_DISTANCE_MIN};
use domain::{DisplayName, PlayerId, trim_pinned_whitespace};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LoginAdmissionError {
    /// Identity bytes are not UUIDv4, or the trimmed name is not a canonical display name.
    InvalidIdentity,
    /// Declared view distance is outside `2..=64`.
    ProtocolViolation,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdmittedLogin {
    player_id: PlayerId,
    display_name: DisplayName,
    view_distance: u8,
}

impl AdmittedLogin {
    pub fn player_id(&self) -> PlayerId {
        self.player_id
    }

    pub fn display_name(&self) -> &DisplayName {
        &self.display_name
    }

    pub fn view_distance(&self) -> u8 {
        self.view_distance
    }
}

/// Validates a decoded [`InboundLoginStart`] in order: identity, trimmed canonical display name, then view distance.
pub fn admit_login(start: InboundLoginStart) -> Result<AdmittedLogin, LoginAdmissionError> {
    let player_id = PlayerId::try_from_bytes(*start.player_id())
        .map_err(|_| LoginAdmissionError::InvalidIdentity)?;
    let display_name =
        DisplayName::try_from_canonical(trim_pinned_whitespace(start.display_name()).to_owned())
            .map_err(|_| LoginAdmissionError::InvalidIdentity)?;
    let view_distance = start.view_distance();
    if !(LOGIN_VIEW_DISTANCE_MIN..=LOGIN_VIEW_DISTANCE_MAX).contains(&view_distance) {
        return Err(LoginAdmissionError::ProtocolViolation);
    }
    Ok(AdmittedLogin {
        player_id,
        display_name,
        view_distance,
    })
}
