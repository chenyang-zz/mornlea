use super::super::*;
use super::*;

/// Renders the cue provenance union.
pub(super) fn cue_provenance(provenance: &CueProvenance) -> BoundaryValue {
    match provenance {
        CueProvenance::Confirmed {
            observation,
            authoritative_event_id,
        } => BoundaryValue::tagged(
            "Confirmed",
            BoundaryValue::fields([
                ("observation", observation_key(observation)),
                ("authoritative_event_id", opt_u64(*authoritative_event_id)),
            ]),
        ),
        CueProvenance::Predicted { input_sequence } => BoundaryValue::tagged(
            "Predicted",
            BoundaryValue::fields([("input_sequence", u64_text(*input_sequence))]),
        ),
        CueProvenance::Local {
            local_event_sequence,
        } => BoundaryValue::tagged(
            "Local",
            BoundaryValue::fields([("local_event_sequence", u64_text(*local_event_sequence))]),
        ),
    }
}

/// Renders the intent kind's closed name.
pub(super) fn intent_kind(kind: &ClientIntentKind) -> BoundaryValue {
    BoundaryValue::Text(
        match kind {
            ClientIntentKind::PlayerInput => "PlayerInput",
            ClientIntentKind::PlaceBlock => "PlaceBlock",
            ClientIntentKind::Resync => "Resync",
            ClientIntentKind::SelectHotbar => "SelectHotbar",
            ClientIntentKind::OpenContainer => "OpenContainer",
            ClientIntentKind::TillSoil => "TillSoil",
            ClientIntentKind::BoneMeal => "BoneMeal",
            ClientIntentKind::CollectWater => "CollectWater",
            ClientIntentKind::PlaceWater => "PlaceWater",
            ClientIntentKind::MoveInventory => "MoveInventory",
            ClientIntentKind::MoveCrafting => "MoveCrafting",
            ClientIntentKind::MoveContainer => "MoveContainer",
            ClientIntentKind::CloseContainer => "CloseContainer",
            ClientIntentKind::DropSelectedItem => "DropSelectedItem",
            ClientIntentKind::TakeCraftingOutput => "TakeCraftingOutput",
            ClientIntentKind::EquipArmor => "EquipArmor",
            ClientIntentKind::MovePartial => "MovePartial",
            ClientIntentKind::QuickMove => "QuickMove",
            ClientIntentKind::DropStack => "DropStack",
            ClientIntentKind::Chat => "Chat",
        }
        .to_string(),
    )
}

/// Renders one closed family record vector.
pub(super) fn render_records(records: &FamilyRecords) -> BoundaryValue {
    match records {
            FamilyRecords::Session(records) => BoundaryValue::List(
                records
                    .iter()
                    .map(|record| {
                        BoundaryValue::fields([
                            ("header", render_header(record.header())),
                            (
                                "phase",
                                BoundaryValue::Text(format!("{:?}", record.phase())),
                            ),
                            (
                                "player_id",
                                record.player_id().map_or(BoundaryValue::Null, |id| {
                                    hex_text(&id.bytes())
                                }),
                            ),
                            (
                                "terminal",
                                record
                                    .terminal()
                                    .map_or(BoundaryValue::Null, render_close_reason),
                            ),
                        ])
                    })
                    .collect(),
            ),
            FamilyRecords::Input(records) => BoundaryValue::List(
                records
                    .iter()
                    .map(|record| {
                        BoundaryValue::fields([
                            ("header", render_header(record.header())),
                            ("local_sequence", opt_u64(record.local_sequence())),
                            ("intent_kind", intent_kind(&record.intent_kind())),
                            (
                                "receipt",
                                match record.receipt() {
                                    InputReceiptState::Queued => {
                                        BoundaryValue::tagged("Queued", BoundaryValue::Null)
                                    }
                                    InputReceiptState::Rejected { class } => BoundaryValue::tagged(
                                        "Rejected",
                                        BoundaryValue::Text(
                                            client_error_class(class).to_string(),
                                        ),
                                    ),
                                    InputReceiptState::Confirmed { server_tick } => {
                                        BoundaryValue::tagged(
                                            "Confirmed",
                                            BoundaryValue::fields([(
                                                "server_tick",
                                                opt_u64(*server_tick),
                                            )]),
                                        )
                                    }
                                },
                            ),
                        ])
                    })
                    .collect(),
            ),
            FamilyRecords::Terrain(records) => BoundaryValue::List(
                records
                    .iter()
                    .map(|record| {
                        BoundaryValue::fields([
                            ("header", render_header(record.header())),
                            (
                                "dimension",
                                BoundaryValue::Int(i64::from(record.dimension().get())),
                            ),
                            ("key", terrain_key(record.key())),
                            (
                                "content_revision",
                                u64_text(record.content_revision()),
                            ),
                            ("generation", u64_text(record.generation())),
                            (
                                "material",
                                BoundaryValue::Text(format!("{:?}", record.material())),
                            ),
                            (
                                "visibility",
                                BoundaryValue::Text(format!("{:?}", record.visibility())),
                            ),
                            (
                                "light",
                                BoundaryValue::fields([
                                    (
                                        "sky",
                                        BoundaryValue::Int(i64::from(record.light().sky())),
                                    ),
                                    (
                                        "block",
                                        BoundaryValue::Int(i64::from(record.light().block())),
                                    ),
                                ]),
                            ),
                            (
                                "resource",
                                record.resource().map_or(BoundaryValue::Null, |key| {
                                    BoundaryValue::fields([
                                        ("epoch", u64_text(key.epoch().get())),
                                        (
                                            "dimension",
                                            BoundaryValue::Int(i64::from(key.dimension().get())),
                                        ),
                                        ("key", terrain_key(key.key())),
                                        ("generation", u64_text(key.generation())),
                                        (
                                            "content_revision",
                                            u64_text(key.content_revision()),
                                        ),
                                        ("job_id", u64_text(key.job_id().get())),
                                    ])
                                }),
                            ),
                        ])
                    })
                    .collect(),
            ),
            FamilyRecords::Actors(records) => BoundaryValue::List(
                records
                    .iter()
                    .map(|record| {
                        BoundaryValue::fields([
                            ("header", render_header(record.header())),
                            (
                                "kind",
                                BoundaryValue::Text(format!("{:?}", record.kind())),
                            ),
                            ("id", actor_id(record.id())),
                            ("dimension", actor_dimension(record.dimension())),
                            ("position", opt_vec3(record.position())),
                            ("yaw", opt_f64(record.yaw())),
                            ("pitch", opt_f64(record.pitch())),
                            ("velocity", opt_vec3(record.velocity())),
                            (
                                "detail",
                                record
                                    .detail()
                                    .map_or(BoundaryValue::Null, actor_detail),
                            ),
                        ])
                    })
                    .collect(),
            ),
            FamilyRecords::PlayerView(records) => BoundaryValue::List(
                records
                    .iter()
                    .map(|record| {
                        BoundaryValue::fields([
                            ("header", render_header(record.header())),
                            ("confirmed_pose", pose(record.confirmed_pose())),
                            (
                                "predicted_pose",
                                record.predicted_pose().map_or(BoundaryValue::Null, pose),
                            ),
                            (
                                "look_ray",
                                record.look_ray().map_or(BoundaryValue::Null, |ray| {
                                    BoundaryValue::fields([
                                        ("origin", vec3(ray.origin())),
                                        (
                                            "look",
                                            BoundaryValue::fields([
                                                (
                                                    "yaw",
                                                    BoundaryValue::Float(f64::from(
                                                        ray.look().yaw(),
                                                    )),
                                                ),
                                                (
                                                    "pitch",
                                                    BoundaryValue::Float(f64::from(
                                                        ray.look().pitch(),
                                                    )),
                                                ),
                                            ]),
                                        ),
                                        (
                                            "reach",
                                            BoundaryValue::Float(f64::from(ray.reach())),
                                        ),
                                    ])
                                }),
                            ),
                            (
                                "movement",
                                BoundaryValue::fields([
                                    (
                                        "control",
                                        record
                                            .movement()
                                            .control()
                                            .map_or(BoundaryValue::Null, player_control),
                                    ),
                                    (
                                        "on_ground",
                                        BoundaryValue::Bool(record.movement().on_ground()),
                                    ),
                                ]),
                            ),
                            (
                                "correction",
                                record.correction().map_or(BoundaryValue::Null, |value| {
                                    BoundaryValue::fields([
                                        (
                                            "last_input_sequence",
                                            u64_text(value.last_input_sequence()),
                                        ),
                                        (
                                            "reason",
                                            BoundaryValue::Text(format!(
                                                "{:?}",
                                                value.reason()
                                            )),
                                        ),
                                    ])
                                }),
                            ),
                            ("mining", mining(record.mining())),
                            ("mining_feedback", mining_feedback(record.mining_feedback())),
                        ])
                    })
                    .collect(),
            ),
            FamilyRecords::InventoryUi(records) => BoundaryValue::List(
                records
                    .iter()
                    .map(|record| {
                        BoundaryValue::fields([
                            ("header", render_header(record.header())),
                            ("view", inventory_view(record.view())),
                            (
                                "token",
                                record.token().map_or(BoundaryValue::Null, |token| {
                                    BoundaryValue::fields([
                                        ("epoch", u64_text(token.epoch().get())),
                                        (
                                            "reference",
                                            container_ref(token.reference()),
                                        ),
                                        (
                                            "confirmed_revision",
                                            u64_text(token.confirmed_revision().get()),
                                        ),
                                    ])
                                }),
                            ),
                            (
                                "outcome",
                                record.outcome().map_or(BoundaryValue::Null, |outcome| {
                                    match outcome {
                                        ::client_core::presentation::UiOutcome::Rejected {
                                            sequence,
                                            reason,
                                        } => BoundaryValue::tagged(
                                            "Rejected",
                                            BoundaryValue::fields([
                                                ("sequence", u64_text(*sequence)),
                                                (
                                                    "reason",
                                                    BoundaryValue::Text(format!("{reason:?}")),
                                                ),
                                            ]),
                                        ),
                                        ::client_core::presentation::UiOutcome::PlacementAccepted {
                                            sequence,
                                        } => BoundaryValue::tagged(
                                            "PlacementAccepted",
                                            BoundaryValue::fields([(
                                                "sequence",
                                                u64_text(*sequence),
                                            )]),
                                        ),
                                    }
                                }),
                            ),
                        ])
                    })
                    .collect(),
            ),
            FamilyRecords::WorldUi(records) => BoundaryValue::List(
                records
                    .iter()
                    .map(|record| {
                        BoundaryValue::fields([
                            ("header", render_header(record.header())),
                            ("view", world_view(record.view())),
                        ])
                    })
                    .collect(),
            ),
            FamilyRecords::AudioCues(records) => BoundaryValue::List(
                records
                    .iter()
                    .map(|record| {
                        BoundaryValue::fields([
                            ("header", render_header(record.header())),
                            (
                                "cue_id",
                                BoundaryValue::Int(i64::from(record.cue_id().get())),
                            ),
                            ("provenance", cue_provenance(record.provenance())),
                            (
                                "category",
                                BoundaryValue::Text(format!("{:?}", record.category())),
                            ),
                            ("position", opt_vec3(record.position())),
                            (
                                "gain",
                                BoundaryValue::Float(f64::from(record.gain().get())),
                            ),
                            (
                                "pitch",
                                BoundaryValue::Float(f64::from(record.pitch().get())),
                            ),
                        ])
                    })
                    .collect(),
            ),
            FamilyRecords::Lifecycle(records) => BoundaryValue::List(
                records
                    .iter()
                    .map(|record| {
                        BoundaryValue::fields([
                            ("header", render_header(record.header())),
                            (
                                "transition",
                                BoundaryValue::Text(format!("{:?}", record.transition())),
                            ),
                            ("generation", u64_text(record.generation())),
                            (
                                "resource_order",
                                BoundaryValue::List(
                                    record
                                        .resource_order()
                                        .iter()
                                        .map(|key| match key {
                                            ::client_core::presentation::ResourceKey::InputJournal => BoundaryValue::tagged("InputJournal", BoundaryValue::Null),
                                            ::client_core::presentation::ResourceKey::PreparationQueue => BoundaryValue::tagged("PreparationQueue", BoundaryValue::Null),
                                            ::client_core::presentation::ResourceKey::PresentationFrames => BoundaryValue::tagged("PresentationFrames", BoundaryValue::Null),
                                            ::client_core::presentation::ResourceKey::BridgeHandles => BoundaryValue::tagged("BridgeHandles", BoundaryValue::Null),
                                            ::client_core::presentation::ResourceKey::Feature(id) => BoundaryValue::tagged("Feature", u64_text(*id)),
                                        })
                                        .collect(),
                                ),
                            ),
                        ])
                    })
                    .collect(),
            ),
            FamilyRecords::Diagnostics(records) => BoundaryValue::List(
                records
                    .iter()
                    .map(|record| {
                        BoundaryValue::fields([
                            ("header", render_header(record.header())),
                            (
                                "producer",
                                BoundaryValue::fields([
                                    (
                                        "source_sha",
                                        hex_text(&record.producer().source_sha()),
                                    ),
                                    (
                                        "contract_sha",
                                        hex_text(&record.producer().contract_sha()),
                                    ),
                                ]),
                            ),
                            ("frame_index", u64_text(record.frame_index())),
                            ("queue_high_water", BoundaryValue::fields([
                                ("input", u64_text(record.queue_high_water().input())),
                                ("inbound_records", u64_text(record.queue_high_water().inbound_records())),
                                ("inbound_bytes", u64_text(record.queue_high_water().inbound_bytes())),
                                ("outbound_records", u64_text(record.queue_high_water().outbound_records())),
                                ("outbound_bytes", u64_text(record.queue_high_water().outbound_bytes())),
                                ("journal", u64_text(record.queue_high_water().journal())),
                                ("preparation", u64_text(record.queue_high_water().preparation())),
                            ])),
                            ("rejected", BoundaryValue::fields([
                                ("invalid", u64_text(record.rejected().invalid())),
                                ("capacity", u64_text(record.rejected().capacity())),
                                ("stale", u64_text(record.rejected().stale())),
                                ("disconnected", u64_text(record.rejected().disconnected())),
                                ("io", u64_text(record.rejected().io())),
                                ("internal", u64_text(record.rejected().internal())),
                            ])),
                        ])
                    })
                    .collect(),
            ),
        }
}
