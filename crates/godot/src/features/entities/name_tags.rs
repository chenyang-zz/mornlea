use godot::classes::base_material_3d::BillboardMode;
use godot::classes::label_3d::DrawFlags;
use godot::classes::{Font, Label3D, Node3D, ResourceLoader};
use godot::global::HorizontalAlignment;
use godot::prelude::*;

use super::interpolate::{SlotPool, add_pivot};

pub(crate) const MAX_NAME_TAGS: usize = 16;
pub(crate) const NAME_TAG_HEIGHT_OFFSET: f32 = 2.15;
pub(crate) const NAME_TAG_MAX_DISTANCE: f32 = 64.0;
pub(crate) const NAME_TAG_MAX_DISTANCE_SQ: f32 = NAME_TAG_MAX_DISTANCE * NAME_TAG_MAX_DISTANCE;
pub(crate) const NAME_TAG_FONT_PATH: &str =
    "res://assets/generated/fonts/NotoSansCJKsc-Regular.otf";

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) enum NameTagKey {
    RemotePlayer(String),
    Companion(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NameTagEntry {
    pub text: String,
    pub dimension: i64,
    pub anchor_pos: [f32; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NameTagRenderState {
    pub text: String,
    pub world_pos: [f32; 3],
    pub visible: bool,
}

/// Evaluates visibility for a 3D name tag using Horizon's 64-block squared distance cutoff
/// and strict dimension matching when the viewer's dimension is known.
pub(crate) fn is_name_tag_visible(
    anchor_pos: [f32; 3],
    tag_dimension: i64,
    viewer_pos: [f32; 3],
    viewer_dimension: Option<i64>,
    text: &str,
) -> bool {
    if text.is_empty() {
        return false;
    }
    if !anchor_pos.iter().all(|v| v.is_finite()) || !viewer_pos.iter().all(|v| v.is_finite()) {
        return false;
    }
    if let Some(dim) = viewer_dimension
        && dim != tag_dimension
    {
        return false;
    }
    let dx = anchor_pos[0] - viewer_pos[0];
    let dy = anchor_pos[1] - viewer_pos[1];
    let dz = anchor_pos[2] - viewer_pos[2];
    let dist_sq = dx * dx + dy * dy + dz * dz;
    dist_sq.is_finite() && dist_sq < NAME_TAG_MAX_DISTANCE_SQ
}

pub(crate) struct NameTagPoolState {
    pool: SlotPool<NameTagKey, NameTagEntry>,
}

impl Default for NameTagPoolState {
    fn default() -> Self {
        Self {
            pool: SlotPool::new(MAX_NAME_TAGS),
        }
    }
}

impl NameTagPoolState {
    #[cfg(test)]
    pub(crate) fn active_count(&self) -> usize {
        self.pool.active_count()
    }

    #[cfg(test)]
    pub(crate) fn get(&self, key: &NameTagKey) -> Option<(usize, &NameTagEntry)> {
        self.pool.get(key)
    }

    pub(crate) fn clear(&mut self) {
        self.pool.clear();
    }

    pub(crate) fn upsert(
        &mut self,
        key: NameTagKey,
        text: Option<String>,
        dimension: i64,
        anchor_pos: [f32; 3],
    ) {
        if let Some((_, existing)) = self.pool.get_mut(&key) {
            if let Some(name) = text.filter(|s| !s.is_empty()) {
                existing.text = name;
            }
            existing.dimension = dimension;
            existing.anchor_pos = anchor_pos;
            return;
        }
        let Some(name) = text.filter(|s| !s.is_empty()) else {
            return;
        };
        let mut pending = Some(name);
        self.pool.upsert(
            key,
            || NameTagEntry {
                text: pending.take().unwrap_or_default(),
                dimension,
                anchor_pos,
            },
            |_| {},
        );
    }

    pub(crate) fn update_position(
        &mut self,
        key: &NameTagKey,
        dimension: i64,
        anchor_pos: [f32; 3],
    ) {
        if let Some((_, entry)) = self.pool.get_mut(key) {
            entry.dimension = dimension;
            entry.anchor_pos = anchor_pos;
        }
    }

    pub(crate) fn remove(&mut self, key: &NameTagKey) {
        self.pool.remove(key);
    }

    pub(crate) fn render_state(
        &self,
        slot: usize,
        viewer_pos: [f32; 3],
        viewer_dimension: Option<i64>,
    ) -> Option<NameTagRenderState> {
        let entry = self.pool.get_slot(slot)?;
        let visible = is_name_tag_visible(
            entry.anchor_pos,
            entry.dimension,
            viewer_pos,
            viewer_dimension,
            &entry.text,
        );
        Some(NameTagRenderState {
            text: entry.text.clone(),
            world_pos: [
                entry.anchor_pos[0],
                entry.anchor_pos[1] + NAME_TAG_HEIGHT_OFFSET,
                entry.anchor_pos[2],
            ],
            visible,
        })
    }
}

struct NameTagSlotNode {
    label: Gd<Label3D>,
    last_text: String,
}

pub(crate) struct NameTagVisuals {
    root: Gd<Node3D>,
    font: Option<Gd<Font>>,
    slots: Vec<Option<NameTagSlotNode>>,
}

impl NameTagVisuals {
    pub(crate) fn new(parent: &mut Node3D) -> Self {
        let root = add_pivot(parent, "NameTags", Vector3::ZERO);
        let font = ResourceLoader::singleton()
            .load(NAME_TAG_FONT_PATH)
            .and_then(|res| res.try_cast::<Font>().ok());
        let mut slots = Vec::with_capacity(MAX_NAME_TAGS);
        slots.resize_with(MAX_NAME_TAGS, || None);
        Self { root, font, slots }
    }

    pub(crate) fn hide_all(&mut self) {
        for slot in self.slots.iter_mut().flatten() {
            slot.label.set_visible(false);
        }
    }

    pub(crate) fn sync(
        &mut self,
        state: &NameTagPoolState,
        viewer_pos: [f32; 3],
        viewer_dimension: Option<i64>,
    ) {
        for slot_idx in 0..MAX_NAME_TAGS {
            match state.render_state(slot_idx, viewer_pos, viewer_dimension) {
                Some(render) if render.visible => {
                    let font = self.font.clone();
                    let node = self.slots[slot_idx].get_or_insert_with(|| {
                        let mut label = Label3D::new_alloc();
                        let name = format!("NameTag{slot_idx}");
                        label.set_name(&name);
                        label.set_billboard_mode(BillboardMode::ENABLED);
                        label.set_pixel_size(0.008);
                        label.set_font_size(28);
                        label.set_outline_size(8);
                        label.set_modulate(Color::from_rgba(1.0, 1.0, 1.0, 0.92));
                        label.set_outline_modulate(Color::from_rgba(0.05, 0.05, 0.08, 0.72));
                        label.set_horizontal_alignment(HorizontalAlignment::CENTER);
                        label.set_draw_flag(DrawFlags::SHADED, false);
                        label.set_draw_flag(DrawFlags::DOUBLE_SIDED, true);
                        if let Some(ref f) = font {
                            label.set_font(f);
                        }
                        self.root.add_child(&label);
                        NameTagSlotNode {
                            label,
                            last_text: String::new(),
                        }
                    });
                    if node.last_text != render.text {
                        node.label.set_text(render.text.as_str());
                        node.last_text = render.text;
                    }
                    node.label.set_position(Vector3::new(
                        render.world_pos[0],
                        render.world_pos[1],
                        render.world_pos[2],
                    ));
                    node.label.set_visible(true);
                }
                _ => {
                    if let Some(node) = self.slots[slot_idx].as_mut() {
                        node.label.set_visible(false);
                    }
                }
            }
        }
    }
}
