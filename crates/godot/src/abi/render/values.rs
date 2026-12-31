use super::super::*;

pub(super) fn render_header(header: &::client::contracts::RecordHeader) -> BoundaryValue {
    BoundaryValue::fields([
        ("epoch", u64_text(header.epoch().get())),
        ("revision", u64_text(header.revision().get())),
        (
            "source_tick",
            header.source_tick().map_or(BoundaryValue::Null, u64_text),
        ),
        (
            "operation",
            BoundaryValue::Text(
                match header.operation() {
                    ::client::contracts::FamilyOperation::Upsert => "Upsert",
                    ::client::contracts::FamilyOperation::Remove => "Remove",
                }
                .to_string(),
            ),
        ),
    ])
}

pub(super) fn opt_u64(value: Option<u64>) -> BoundaryValue {
    value.map_or(BoundaryValue::Null, u64_text)
}

pub(super) fn opt_f64(value: Option<f64>) -> BoundaryValue {
    value.map_or(BoundaryValue::Null, BoundaryValue::Float)
}

pub(super) fn vec3(values: [f64; 3]) -> BoundaryValue {
    BoundaryValue::List(values.into_iter().map(BoundaryValue::Float).collect())
}

pub(super) fn opt_vec3(values: Option<[f64; 3]>) -> BoundaryValue {
    values.map_or(BoundaryValue::Null, vec3)
}

pub(super) fn block_pos(position: domain::BlockPos) -> BoundaryValue {
    BoundaryValue::fields([
        ("x", BoundaryValue::Int(i64::from(position.x()))),
        ("y", BoundaryValue::Int(i64::from(position.y()))),
        ("z", BoundaryValue::Int(i64::from(position.z()))),
    ])
}

pub(super) fn stack(value: &ItemStack) -> BoundaryValue {
    let mut fields = vec![
        (
            "item".to_string(),
            BoundaryValue::Int(i64::from(value.item())),
        ),
        (
            "count".to_string(),
            BoundaryValue::Int(i64::from(value.count())),
        ),
        (
            "durability".to_string(),
            BoundaryValue::Int(i64::from(value.durability())),
        ),
    ];
    if value.components().is_some() {
        fields.push(("has_components".to_string(), BoundaryValue::Bool(true)));
        if let Some(name) = value.custom_name() {
            fields.push((
                "custom_name".to_string(),
                BoundaryValue::Text(name.to_string()),
            ));
        }
    }
    BoundaryValue::Fields(fields)
}

pub(super) fn stacks(values: &[ItemStack]) -> BoundaryValue {
    BoundaryValue::List(values.iter().map(stack).collect())
}

pub(super) fn container_ref(reference: ContainerRef) -> BoundaryValue {
    BoundaryValue::fields([
        (
            "chunk",
            BoundaryValue::fields([
                ("x", BoundaryValue::Int(i64::from(reference.chunk().x()))),
                ("z", BoundaryValue::Int(i64::from(reference.chunk().z()))),
            ]),
        ),
        (
            "kind",
            BoundaryValue::Text(
                match reference.kind() {
                    ContainerKind::Furnace => "Furnace",
                    ContainerKind::Chest => "Chest",
                }
                .to_string(),
            ),
        ),
        ("slot", BoundaryValue::Int(i64::from(reference.slot()))),
        (
            "generation",
            BoundaryValue::Int(i64::from(reference.generation())),
        ),
    ])
}

pub(super) fn terrain_key(key: &::client::preparation::TerrainKey) -> BoundaryValue {
    match key {
        ::client::preparation::TerrainKey::Section(section) => BoundaryValue::tagged(
            "Section",
            BoundaryValue::fields([
                (
                    "chunk",
                    BoundaryValue::fields([
                        ("x", BoundaryValue::Int(i64::from(section.chunk().x()))),
                        ("z", BoundaryValue::Int(i64::from(section.chunk().z()))),
                    ]),
                ),
                ("section", BoundaryValue::Int(i64::from(section.section()))),
            ]),
        ),
        ::client::preparation::TerrainKey::LodTile(tile) => BoundaryValue::tagged(
            "LodTile",
            BoundaryValue::fields([
                ("x", BoundaryValue::Int(i64::from(tile.x()))),
                ("z", BoundaryValue::Int(i64::from(tile.z()))),
            ]),
        ),
    }
}

pub(super) fn player_control(control: &PlayerControl) -> BoundaryValue {
    let movement = control.movement();
    let look = control.look();
    let actions = control.actions();
    BoundaryValue::fields([
        (
            "movement",
            BoundaryValue::fields([
                ("move_x", BoundaryValue::Int(i64::from(movement.move_x))),
                ("move_z", BoundaryValue::Int(i64::from(movement.move_z))),
                ("jump", BoundaryValue::Bool(movement.jump)),
            ]),
        ),
        (
            "look",
            BoundaryValue::fields([
                ("yaw", BoundaryValue::Float(f64::from(look.yaw()))),
                ("pitch", BoundaryValue::Float(f64::from(look.pitch()))),
            ]),
        ),
        (
            "actions",
            BoundaryValue::fields([
                ("primary", BoundaryValue::Bool(actions.primary)),
                ("eating", BoundaryValue::Bool(actions.eating)),
                ("sprinting", BoundaryValue::Bool(actions.sprinting)),
                ("sneaking", BoundaryValue::Bool(actions.sneaking)),
            ]),
        ),
    ])
}

pub(super) fn pose(pose: &::client::presentation::Pose) -> BoundaryValue {
    BoundaryValue::fields([
        ("position", vec3(pose.position())),
        ("yaw", BoundaryValue::Float(pose.yaw())),
        ("pitch", BoundaryValue::Float(pose.pitch())),
    ])
}

pub(super) fn inventory_view(view: &InventoryUiView) -> BoundaryValue {
    match view {
        InventoryUiView::Inventory(state) => BoundaryValue::tagged(
            "Inventory",
            BoundaryValue::fields([
                (
                    "selected",
                    BoundaryValue::Int(i64::from(state.selected().get())),
                ),
                ("hotbar", stacks(state.hotbar())),
                ("backpack", stacks(state.backpack())),
                ("armor", stacks(state.armor())),
                ("carried", stack(&state.carried())),
            ]),
        ),
        InventoryUiView::Crafting(state) => BoundaryValue::tagged(
            "Crafting",
            BoundaryValue::fields([
                (
                    "size",
                    BoundaryValue::Text(
                        match state.size() {
                            CraftingSize::Personal => "Personal",
                            CraftingSize::Workbench => "Workbench",
                        }
                        .to_string(),
                    ),
                ),
                ("slots", stacks(state.slots())),
                ("output", stack(&state.output())),
            ]),
        ),
        InventoryUiView::Furnace(state) => BoundaryValue::tagged(
            "Furnace",
            BoundaryValue::fields([
                ("container", container_ref(state.container())),
                ("input", stack(&state.input())),
                ("fuel", stack(&state.fuel())),
                ("output", stack(&state.output())),
                (
                    "progress_ticks",
                    BoundaryValue::Int(i64::from(state.progress_ticks())),
                ),
                (
                    "burn_ticks",
                    BoundaryValue::Int(i64::from(state.burn_ticks())),
                ),
                (
                    "burn_total",
                    BoundaryValue::Int(i64::from(state.burn_total())),
                ),
            ]),
        ),
        InventoryUiView::Chest(state) => BoundaryValue::tagged(
            "Chest",
            BoundaryValue::fields([
                ("container", container_ref(state.container())),
                ("items", stacks(state.items())),
            ]),
        ),
        InventoryUiView::Closed(reference) => {
            BoundaryValue::tagged("Closed", container_ref(*reference))
        }
        InventoryUiView::Rejected(rejection) => BoundaryValue::tagged(
            "Rejected",
            BoundaryValue::fields([
                ("sequence", u64_text(rejection.sequence())),
                (
                    "reason",
                    BoundaryValue::Text(format!("{:?}", rejection.reason())),
                ),
            ]),
        ),
        InventoryUiView::Cooldown(cooldown) => {
            let group = match cooldown.group() {
                domain::CooldownGroup::Item(item) => {
                    BoundaryValue::tagged("Item", BoundaryValue::Int(i64::from(*item)))
                }
                domain::CooldownGroup::Named(id) => {
                    BoundaryValue::tagged("Named", BoundaryValue::Text(id.as_str().to_string()))
                }
            };
            BoundaryValue::tagged(
                "Cooldown",
                BoundaryValue::fields([
                    ("group", group),
                    (
                        "duration_ticks",
                        BoundaryValue::Int(i64::from(cooldown.duration_ticks())),
                    ),
                ]),
            )
        }
    }
}

pub(super) fn world_view(view: &WorldUiView) -> BoundaryValue {
    match view {
        WorldUiView::Environment(environment) => {
            let state = environment.world();
            let facts = environment.facts();
            BoundaryValue::tagged(
                "Environment",
                BoundaryValue::fields([
                    (
                        "day_phase_offset",
                        BoundaryValue::Int(i64::from(state.day_phase_offset())),
                    ),
                    ("world_time_ticks", u64_text(state.world_time_ticks())),
                    (
                        "weather",
                        BoundaryValue::Text(format!("{:?}", state.weather())),
                    ),
                    (
                        "season",
                        BoundaryValue::Text(format!("{:?}", state.season())),
                    ),
                    (
                        "season_progress",
                        BoundaryValue::Int(i64::from(state.season_progress())),
                    ),
                    (
                        "temperature",
                        BoundaryValue::Int(i64::from(state.temperature())),
                    ),
                    (
                        "dimension",
                        BoundaryValue::Int(i64::from(environment.dimension().get())),
                    ),
                    (
                        "skybox",
                        BoundaryValue::Text(format!("{:?}", facts.skybox())),
                    ),
                    (
                        "fog_type",
                        BoundaryValue::Text(format!("{:?}", facts.fog_type())),
                    ),
                    (
                        "allows_precipitation",
                        BoundaryValue::Bool(facts.allows_precipitation()),
                    ),
                    (
                        "sky_light_level",
                        BoundaryValue::Int(i64::from(facts.skylight().light_level())),
                    ),
                ]),
            )
        }
        WorldUiView::Survival(state) => BoundaryValue::tagged(
            "Survival",
            BoundaryValue::fields([
                ("health", BoundaryValue::Int(i64::from(state.health()))),
                ("oxygen", BoundaryValue::Int(i64::from(state.oxygen()))),
                ("hunger", BoundaryValue::Int(i64::from(state.hunger()))),
                (
                    "saturation_zero",
                    BoundaryValue::Bool(state.saturation_zero()),
                ),
                (
                    "armor_points",
                    BoundaryValue::Int(i64::from(state.armor_points())),
                ),
            ]),
        ),
        WorldUiView::Chat(event) => BoundaryValue::tagged(
            "Chat",
            BoundaryValue::fields([
                ("event_id", u64_text(event.event_id())),
                ("player_id", hex_text(&event.player_id().bytes())),
                (
                    "player_name",
                    BoundaryValue::Text(event.player_name().as_str().to_string()),
                ),
                ("body", chat_body(event.body())),
            ]),
        ),
        WorldUiView::Task(task) => BoundaryValue::tagged(
            "Task",
            BoundaryValue::fields([
                ("observation", observation_key(task.observation())),
                ("companion", companion_speaker(task.companion())),
                (
                    "command",
                    BoundaryValue::Text(task.command().as_str().to_string()),
                ),
                ("state", task_state(task.state())),
            ]),
        ),
        WorldUiView::Prompt(prompt) => BoundaryValue::tagged(
            "Prompt",
            prompt.as_ref().map_or(BoundaryValue::Null, |view| {
                BoundaryValue::fields([
                    ("target", block_pos(view.target())),
                    (
                        "label",
                        BoundaryValue::Text(view.label().as_str().to_string()),
                    ),
                ])
            }),
        ),
    }
}

pub(super) fn companion_speaker(companion: &domain::CompanionSpeaker) -> BoundaryValue {
    BoundaryValue::fields([
        ("id", hex_text(&companion.id().bytes())),
        (
            "name",
            BoundaryValue::Text(companion.name().as_str().to_string()),
        ),
    ])
}

pub(super) fn observation_key(observation: &::client::contracts::ObservationKey) -> BoundaryValue {
    BoundaryValue::fields([
        ("epoch", u64_text(observation.epoch().get())),
        (
            "confirmed_revision",
            u64_text(observation.confirmed_revision().get()),
        ),
        (
            "ordinal",
            BoundaryValue::Int(i64::from(observation.ordinal())),
        ),
    ])
}

pub(super) fn chat_body(body: &ChatBody) -> BoundaryValue {
    fn speaker(
        companion: &domain::CompanionSpeaker,
        command: &CommandText,
    ) -> [(&'static str, BoundaryValue); 2] {
        [
            ("companion", companion_speaker(companion)),
            ("command", BoundaryValue::Text(command.as_str().to_string())),
        ]
    }
    match body {
        ChatBody::Accepted { companion, command } => BoundaryValue::tagged(
            "Accepted",
            BoundaryValue::fields(speaker(companion, command)),
        ),
        ChatBody::InvalidFormat => BoundaryValue::tagged("InvalidFormat", BoundaryValue::Null),
        ChatBody::UnknownCompanion { name } => BoundaryValue::tagged(
            "UnknownCompanion",
            BoundaryValue::fields([("name", BoundaryValue::Text(name.as_str().to_string()))]),
        ),
        ChatBody::QueueFull { companion, command } => BoundaryValue::tagged(
            "QueueFull",
            BoundaryValue::fields(speaker(companion, command)),
        ),
        ChatBody::NotFollowing { companion, command } => BoundaryValue::tagged(
            "NotFollowing",
            BoundaryValue::fields(speaker(companion, command)),
        ),
        ChatBody::Task {
            companion,
            command,
            state,
        } => {
            let mut fields: Vec<(String, BoundaryValue)> = speaker(companion, command)
                .into_iter()
                .map(|(name, value)| (name.to_string(), value))
                .collect();
            fields.push(("state".to_string(), task_state(state)));
            BoundaryValue::tagged("Task", BoundaryValue::Fields(fields))
        }
        ChatBody::Speech { companion, text } => BoundaryValue::tagged(
            "Speech",
            BoundaryValue::fields([
                ("companion", companion_speaker(companion)),
                ("text", BoundaryValue::Text(text.as_str().to_string())),
            ]),
        ),
    }
}

pub(super) fn task_state(state: &TaskState) -> BoundaryValue {
    match state {
        TaskState::Failed(reason) => {
            BoundaryValue::tagged("Failed", BoundaryValue::Text(format!("{reason:?}")))
        }
        TaskState::Started => BoundaryValue::tagged("Started", BoundaryValue::Null),
        TaskState::Progress => BoundaryValue::tagged("Progress", BoundaryValue::Null),
        TaskState::Completed => BoundaryValue::tagged("Completed", BoundaryValue::Null),
        TaskState::TimedOut => BoundaryValue::tagged("TimedOut", BoundaryValue::Null),
        TaskState::Stopped => BoundaryValue::tagged("Stopped", BoundaryValue::Null),
    }
}

pub(super) fn mining(state: &MiningState) -> BoundaryValue {
    match state {
        MiningState::Idle => BoundaryValue::tagged("Idle", BoundaryValue::Null),
        MiningState::Cooldown(remaining) => {
            BoundaryValue::tagged("Cooldown", BoundaryValue::Int(i64::from(*remaining)))
        }
        MiningState::Active(active) => BoundaryValue::tagged(
            "Active",
            BoundaryValue::fields([
                ("target", block_pos(active.target())),
                (
                    "progress",
                    BoundaryValue::Float(f64::from(active.progress())),
                ),
                ("harvestable", BoundaryValue::Bool(active.harvestable())),
            ]),
        ),
    }
}

pub(super) fn mining_feedback(feedback: MiningFeedback) -> BoundaryValue {
    match feedback {
        MiningFeedback::Idle => BoundaryValue::tagged("Idle", BoundaryValue::Null),
        MiningFeedback::Crack { target, stage } => BoundaryValue::tagged(
            "Crack",
            BoundaryValue::fields([
                ("target", block_pos(target)),
                ("stage", BoundaryValue::Int(i64::from(stage))),
            ]),
        ),
        MiningFeedback::Broken { target } => BoundaryValue::tagged("Broken", block_pos(target)),
    }
}
