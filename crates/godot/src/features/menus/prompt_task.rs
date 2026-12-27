use ::client::presentation::{PromptView, TaskView};
use domain::{TaskFailure, TaskState};
use godot::classes::{Control, Font};
use godot::prelude::*;

pub(crate) const TERMINAL_TASK_LINGER_SECS: f32 = 5.0;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ActiveTaskDisplay {
    pub companion: String,
    pub command: String,
    pub state: TaskState,
    pub terminal_age_secs: f32,
}

impl ActiveTaskDisplay {
    pub(crate) fn is_terminal(&self) -> bool {
        !matches!(self.state, TaskState::Started | TaskState::Progress)
    }

    pub(crate) fn summary(&self) -> String {
        format!(
            "{}: {} · {}",
            self.companion,
            self.command,
            state_label(self.state)
        )
    }

    pub(crate) fn accent_rgba(&self) -> u32 {
        match self.state {
            TaskState::Started | TaskState::Progress => 0x5ca8f8ff,
            TaskState::Completed => 0x56d47cff,
            TaskState::TimedOut | TaskState::Stopped => 0xebb042ff,
            TaskState::Failed(_) => 0xe86464ff,
        }
    }
}

fn state_label(state: TaskState) -> &'static str {
    match state {
        TaskState::Started => "Started",
        TaskState::Progress => "In progress",
        TaskState::Completed => "Completed",
        TaskState::TimedOut => "Timed out",
        TaskState::Stopped => "Stopped",
        TaskState::Failed(TaskFailure::PlannerUnavailable) => "Planner unavailable",
        TaskState::Failed(TaskFailure::InvalidPlan) => "Invalid plan",
        TaskState::Failed(TaskFailure::PathUnreachable) => "Path unreachable",
        TaskState::Failed(TaskFailure::WorldChanged) => "World changed",
        TaskState::Failed(TaskFailure::InventoryFull) => "Inventory full",
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PromptTaskState {
    prompt: Option<String>,
    task: Option<ActiveTaskDisplay>,
}

impl PromptTaskState {
    pub(crate) fn clear(&mut self) {
        self.prompt = None;
        self.task = None;
    }

    pub(crate) fn prompt(&self) -> Option<&str> {
        self.prompt.as_deref()
    }

    pub(crate) fn task(&self) -> Option<&ActiveTaskDisplay> {
        self.task.as_ref()
    }

    pub(crate) fn set_prompt(&mut self, prompt: Option<&PromptView>) -> bool {
        let next = prompt.map(|p| p.label().as_str().to_string());
        if next != self.prompt {
            self.prompt = next;
            true
        } else {
            false
        }
    }

    pub(crate) fn on_task(&mut self, view: &TaskView) -> bool {
        let next = ActiveTaskDisplay {
            companion: view.companion().name().as_str().to_string(),
            command: view.command().as_str().to_string(),
            state: *view.state(),
            terminal_age_secs: 0.0,
        };
        if self.task.as_ref() != Some(&next) {
            self.task = Some(next);
            true
        } else {
            false
        }
    }

    pub(crate) fn tick(&mut self, delta_secs: f32) -> bool {
        if !delta_secs.is_finite() || delta_secs <= 0.0 {
            return false;
        }
        let Some(task) = self.task.as_mut() else {
            return false;
        };
        if !task.is_terminal() {
            return false;
        }
        task.terminal_age_secs += delta_secs;
        if task.terminal_age_secs >= TERMINAL_TASK_LINGER_SECS {
            self.task = None;
            return true;
        }
        false
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect2 {
    Rect2::new(Vector2::new(x, y), Vector2::new(w, h))
}

fn tint(rgba: u32) -> Color {
    let [r, g, b, a] = rgba.to_be_bytes();
    Color::from_rgba8(r, g, b, a)
}

pub(crate) fn draw_prompt_and_task(
    canvas: &mut Gd<Control>,
    font: &Gd<Font>,
    viewport: Vector2,
    state: &PromptTaskState,
    debug_open: bool,
) {
    if let Some(prompt_text) = state.prompt() {
        let scale = (viewport.x / 320.0)
            .min(viewport.y / 240.0)
            .floor()
            .max(1.0);
        let font_size = 15;
        let size = font
            .get_string_size_ex(prompt_text)
            .font_size(font_size)
            .done();
        let ascent = font.get_ascent_ex().font_size(font_size).done();
        let pad_x = 12.0;
        let pad_y = 5.0;
        let w = size.x + pad_x * 2.0;
        let h = size.y + pad_y * 2.0;
        let x = ((viewport.x - w) * 0.5).round();
        let y = (viewport.y - 70.0 * scale - h)
            .clamp(16.0, viewport.y - h - 16.0)
            .round();
        canvas.draw_rect(rect(x, y, w, h), tint(0x0c0f18cc));
        canvas
            .draw_rect_ex(rect(x, y, w, h), tint(0x8894b099))
            .filled(false)
            .width(1.0)
            .done();
        canvas
            .draw_string_ex(
                font,
                Vector2::new(x + pad_x, y + pad_y + ascent),
                prompt_text,
            )
            .font_size(font_size)
            .modulate(Color::WHITE)
            .done();
    }

    if let Some(task) = state.task() {
        let summary = task.summary();
        let font_size = 14;
        let size = font
            .get_string_size_ex(&summary)
            .font_size(font_size)
            .done();
        let ascent = font.get_ascent_ex().font_size(font_size).done();
        let pad_x = 10.0;
        let pad_y = 6.0;
        let w = (size.x + pad_x * 2.0 + 4.0).min(viewport.x * 0.42);
        let h = size.y + pad_y * 2.0;
        let x = (viewport.x - w - 14.0).floor();
        let y = if debug_open {
            (viewport.y - h - 16.0).floor()
        } else {
            14.0
        };
        canvas.draw_rect(rect(x, y, w, h), tint(0x0d101ad6));
        canvas.draw_rect(rect(x, y, 3.0, h), tint(task.accent_rgba()));
        canvas
            .draw_rect_ex(rect(x, y, w, h), tint(0x646e8888))
            .filled(false)
            .width(1.0)
            .done();
        canvas
            .draw_string_ex(
                font,
                Vector2::new(x + pad_x + 2.0, y + pad_y + ascent),
                &summary,
            )
            .width(w - pad_x * 2.0)
            .font_size(font_size)
            .modulate(Color::WHITE)
            .done();
    }
}
