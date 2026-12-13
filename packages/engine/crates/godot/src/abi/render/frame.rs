use super::super::*;
use super::*;

/// Renders one whole presentation frame as the owned facade value.
///
/// The rendering validates first: the complete frame must pass the
/// accepted C2 validator (mixed epoch or revision headers, duplicate
/// families, over-cap families and over-cap frames reject) and must
/// carry the session family every C1 publication carries. A frame that
/// fails never reaches the caller and never replaces a prior visible
/// copy, which is the facade's whole-frame atomicity rule.
pub fn render_frame(
    frame: &PresentationFrame,
    limits: &ClientLimits,
) -> Result<BoundaryValue, ClientError> {
    frame.validate(limits)?;
    let has_session = frame
        .families()
        .iter()
        .any(|family| family.key().logical_name == "session");
    if !has_session {
        return Err(ClientError::InvalidInput);
    }
    Ok(typed_frame(frame, |_| true))
}

fn typed_frame(
    frame: &PresentationFrame,
    include: impl Fn(&FamilyRecords) -> bool,
) -> BoundaryValue {
    BoundaryValue::fields([
        (
            "layout_major",
            BoundaryValue::Int(i64::from(frame.layout_major())),
        ),
        (
            "layout_minor",
            BoundaryValue::Int(i64::from(frame.layout_minor())),
        ),
        ("session_epoch", u64_text(frame.session_epoch().get())),
        (
            "confirmed_revision",
            u64_text(frame.confirmed_revision().get()),
        ),
        ("frame_index", u64_text(frame.frame_index())),
        (
            "families",
            BoundaryValue::List(
                frame
                    .families()
                    .iter()
                    .filter(|family| include(family.records()))
                    .map(|family: &FamilyFrame| {
                        BoundaryValue::fields([
                            (
                                "key",
                                BoundaryValue::fields([
                                    (
                                        "logical_name",
                                        BoundaryValue::Text(family.key().logical_name.to_string()),
                                    ),
                                    ("major", BoundaryValue::Int(i64::from(family.key().major))),
                                    ("minor", BoundaryValue::Int(i64::from(family.key().minor))),
                                ]),
                            ),
                            ("records", render_records(family.records())),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

#[derive(Clone, Copy)]
pub(crate) enum FrameProjection {
    Scene,
    Ui,
    SceneUi,
}

/// Check the whole snapshot before allocating either view. Native terrain
/// still consumes this same snapshot, including the omitted records.
pub(crate) fn render_projection(
    frame: &PresentationFrame,
    limits: &ClientLimits,
    projection: FrameProjection,
) -> Result<BoundaryValue, ClientError> {
    use crate::feature_negotiation::RUST_PRODUCER_FAMILIES;

    frame.validate(limits)?;
    // Validation already rejects duplicates. Matching all ten descriptors
    // also rules out missing or incompatible unprojected families.
    if frame.families().len() != RUST_PRODUCER_FAMILIES.len() {
        return Err(ClientError::InvalidInput);
    }
    for family in frame.families() {
        let key = family.key();
        if !RUST_PRODUCER_FAMILIES.iter().any(|entry| {
            (entry.logical_name, entry.major, entry.minor)
                == (key.logical_name, key.major, key.minor)
                && family.records().record_count() as u64 <= entry.record_limit
        }) {
            return Err(ClientError::InvalidInput);
        }
    }

    Ok(match projection {
        FrameProjection::Scene => scene_frame(frame),
        FrameProjection::Ui => ui_frame(frame),
        FrameProjection::SceneUi => BoundaryValue::fields([
            ("scene_frame", scene_frame(frame)),
            ("ui_frame", ui_frame(frame)),
        ]),
    })
}

fn ui_frame(frame: &PresentationFrame) -> BoundaryValue {
    typed_frame(frame, |records| {
        matches!(
            records,
            FamilyRecords::Session(_)
                | FamilyRecords::Input(_)
                | FamilyRecords::PlayerView(_)
                | FamilyRecords::InventoryUi(_)
                | FamilyRecords::WorldUi(_)
        )
    })
}

fn scene_frame(frame: &PresentationFrame) -> BoundaryValue {
    use ::client_core::SessionPhase;

    let mut scene = Vec::with_capacity(5);
    let mut admitted = false;
    for family in frame.families() {
        let records = family.records();
        match records {
            FamilyRecords::Session(items) => {
                admitted = matches!(items.as_slice(), [item]
                    if item.phase() == &SessionPhase::Admitted && item.terminal().is_none());
            }
            FamilyRecords::Actors(_) | FamilyRecords::PlayerView(_) | FamilyRecords::WorldUi(_) => {
            }
            _ => continue,
        }
        scene.push((
            family.key().logical_name.to_owned(),
            render_records(records),
        ));
    }
    scene.push(("admitted".to_owned(), BoundaryValue::Bool(admitted)));
    BoundaryValue::fields([
        ("session_epoch", u64_text(frame.session_epoch().get())),
        (
            "confirmed_revision",
            u64_text(frame.confirmed_revision().get()),
        ),
        ("frame_index", u64_text(frame.frame_index())),
        ("scene", BoundaryValue::Fields(scene)),
    ])
}
