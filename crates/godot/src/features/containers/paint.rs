use domain::items::{FURNACE_SMELT_TICKS, ItemStack, durability_max};
use godot::classes::{Control, Font, Texture2D};
use godot::prelude::*;

use crate::hud::atlas::item_name;

use super::ContainersState;
use super::drag::DragPreview;
use super::layout::{ContainerLayout, GuiRect, SLOT_INNER, SLOT_PITCH, ScreenKind, SlotRole};

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect2 {
    Rect2::new(Vector2::new(x, y), Vector2::new(w, h))
}

fn tint(rgba: u32) -> Color {
    let [r, g, b, a] = rgba.to_be_bytes();
    Color::from_rgba8(r, g, b, a)
}

pub(crate) fn furnace_ratios(progress_ticks: u8, burn_ticks: u16, burn_total: u16) -> (f32, f32) {
    let smelt = (f32::from(progress_ticks) / f32::from(FURNACE_SMELT_TICKS)).clamp(0.0, 1.0);
    let burn = if burn_total > 0 {
        (f32::from(burn_ticks) / f32::from(burn_total)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (smelt, burn)
}

pub(crate) fn draw_container_screen(
    canvas: &mut Gd<Control>,
    sheet: &Gd<Texture2D>,
    font: Option<&Gd<Font>>,
    layout: &ContainerLayout,
    state: &ContainersState,
    drag_preview: Option<&DragPreview>,
    hovered_slot: Option<u8>,
    cursor: Vector2,
    viewport: Vector2,
) {
    canvas.draw_rect(rect(0.0, 0.0, viewport.x, viewport.y), tint(0x0b0d14a6));

    canvas
        .draw_set_transform_ex(Vector2::new(layout.origin_x, layout.origin_y))
        .scale(Vector2::splat(layout.scale))
        .done();

    draw_panel_chrome(canvas, layout.panel_w, layout.panel_h);

    if let Some(frame) = layout.inventory_preview_rect() {
        draw_inset_box(canvas, frame);
    }

    if let Some(arrow) = layout.craft_arrow_rect() {
        let ratio = if layout.kind == ScreenKind::Furnace {
            state
                .furnace()
                .map(|f| furnace_ratios(f.progress_ticks(), f.burn_ticks(), f.burn_total()).0)
                .unwrap_or(0.0)
        } else {
            0.0
        };
        draw_arrow_gauge(canvas, arrow, ratio);
    }

    if let Some(flame) = layout.furnace_flame_rect() {
        let burn_ratio = state
            .furnace()
            .map(|f| furnace_ratios(f.progress_ticks(), f.burn_ticks(), f.burn_total()).1)
            .unwrap_or(0.0);
        draw_flame_gauge(canvas, flame, burn_ratio);
    }

    for entry in &layout.slots {
        draw_slot_box(canvas, entry.x, entry.y, entry.role);
        let stack = match drag_preview
            .and_then(|preview| preview.slot(entry.slot).map(|_| preview.carried.clone()))
        {
            Some(preview_stack) => {
                canvas.draw_rect(
                    rect(entry.x + 1.0, entry.y + 1.0, SLOT_INNER, SLOT_INNER),
                    tint(0xffffff80),
                );
                preview_stack
            }
            None => state.stack_for(layout.kind, entry.role),
        };
        draw_item_icon(canvas, sheet, &stack, entry.x + 1.0, entry.y + 1.0);
        if hovered_slot == Some(entry.slot) {
            canvas.draw_rect(
                rect(entry.x + 1.0, entry.y + 1.0, SLOT_INNER, SLOT_INNER),
                tint(0xffffff52),
            );
        }
    }

    canvas.draw_set_transform(Vector2::ZERO);

    if let Some(font) = font {
        draw_headers(canvas, font, layout);
        draw_slot_counts(canvas, font, layout, state, drag_preview);
    }

    let carried = state.carried();
    let carried_count = drag_preview.map_or(carried.count(), |preview| preview.remaining);
    if carried != ItemStack::EMPTY && carried_count > 0 {
        let icon_px = SLOT_INNER * layout.scale;
        let left = (cursor.x - icon_px * 0.5).round();
        let top = (cursor.y - icon_px * 0.5).round();
        canvas
            .draw_set_transform_ex(Vector2::new(left, top))
            .scale(Vector2::splat(layout.scale))
            .done();
        draw_item_icon(canvas, sheet, &carried, 0.0, 0.0);
        canvas.draw_set_transform(Vector2::ZERO);
        if let Some(font) = font
            && carried_count > 1
        {
            draw_count_label(
                canvas,
                font,
                carried_count,
                Color::WHITE,
                left + icon_px,
                top + icon_px,
                layout.scale,
            );
        }
    } else if carried == ItemStack::EMPTY
        && let Some(slot) = hovered_slot
        && let Some(font) = font
        && let Some(entry) = layout.slots.iter().find(|e| e.slot == slot)
    {
        let stack = state.stack_for(layout.kind, entry.role);
        if stack != ItemStack::EMPTY {
            let name = stack
                .custom_name()
                .unwrap_or_else(|| item_name(stack.item()));
            if !name.is_empty() {
                draw_tooltip(canvas, font, name, cursor, viewport, layout.scale);
            }
        }
    }
}

fn draw_panel_chrome(canvas: &mut Gd<Control>, w: f32, h: f32) {
    canvas.draw_rect(rect(0.0, 0.0, w, h), tint(0x161820ff));
    canvas.draw_rect(rect(1.0, 1.0, w - 2.0, h - 2.0), tint(0xc6c6c6ff));
    canvas.draw_rect(rect(1.0, 1.0, w - 3.0, 2.0), tint(0xf4f4f6ff));
    canvas.draw_rect(rect(1.0, 1.0, 2.0, h - 3.0), tint(0xf4f4f6ff));
    canvas.draw_rect(rect(2.0, h - 3.0, w - 3.0, 2.0), tint(0x6c6e78ff));
    canvas.draw_rect(rect(w - 3.0, 2.0, 2.0, h - 3.0), tint(0x6c6e78ff));
}

fn draw_inset_box(canvas: &mut Gd<Control>, area: GuiRect) {
    canvas.draw_rect(rect(area.x, area.y, area.w, area.h), tint(0x222530ff));
    canvas.draw_rect(
        rect(area.x + 1.0, area.y + 1.0, area.w - 2.0, area.h - 2.0),
        tint(0x141722ff),
    );
}

fn draw_slot_box(canvas: &mut Gd<Control>, x: f32, y: f32, role: SlotRole) {
    let fill = match role {
        SlotRole::CraftResult | SlotRole::FurnaceOutput => 0x8d8f98ff,
        _ => 0x8b8b8bff,
    };
    canvas.draw_rect(rect(x, y, SLOT_PITCH, SLOT_PITCH), tint(0xffffffff));
    canvas.draw_rect(
        rect(x, y, SLOT_PITCH - 1.0, SLOT_PITCH - 1.0),
        tint(0x373737ff),
    );
    canvas.draw_rect(rect(x + 1.0, y + 1.0, SLOT_INNER, SLOT_INNER), tint(fill));
    if let SlotRole::Armor(_) = role {
        canvas.draw_rect(rect(x + 5.0, y + 5.0, 8.0, 8.0), tint(0x747680ff));
    }
}

fn draw_arrow_gauge(canvas: &mut Gd<Control>, area: GuiRect, ratio: f32) {
    let shaft_y = area.y + area.h * 0.34;
    let shaft_h = (area.h * 0.32).max(4.0);
    let head_w = 6.0_f32.min(area.w * 0.4);
    let shaft_w = (area.w - head_w).max(4.0);
    canvas.draw_rect(rect(area.x, shaft_y, shaft_w, shaft_h), tint(0x6b6d76ff));
    let head_x = area.x + shaft_w;
    for step in 0..head_w as i32 {
        let inset = step as f32;
        let h = (area.h - inset * 2.0).max(2.0);
        canvas.draw_rect(
            rect(head_x + inset, area.y + inset, 1.0, h),
            tint(0x6b6d76ff),
        );
    }
    if ratio <= 0.0 {
        return;
    }
    let fill_w = (area.w * ratio).round();
    let shaft_fill = fill_w.min(shaft_w);
    if shaft_fill > 0.0 {
        canvas.draw_rect(rect(area.x, shaft_y, shaft_fill, shaft_h), tint(0xf7f2d0ff));
    }
    if fill_w > shaft_w {
        let head_fill = (fill_w - shaft_w).min(head_w) as i32;
        for step in 0..head_fill {
            let inset = step as f32;
            let h = (area.h - inset * 2.0).max(2.0);
            canvas.draw_rect(
                rect(head_x + inset, area.y + inset, 1.0, h),
                tint(0xf7f2d0ff),
            );
        }
    }
}

fn draw_flame_gauge(canvas: &mut Gd<Control>, area: GuiRect, ratio: f32) {
    canvas.draw_rect(rect(area.x, area.y, area.w, area.h), tint(0x52545eff));
    canvas.draw_rect(
        rect(area.x + 1.0, area.y + 1.0, area.w - 2.0, area.h - 2.0),
        tint(0x3a3c44ff),
    );
    if ratio <= 0.0 {
        return;
    }
    let inner_h = (area.h - 2.0).max(1.0);
    let lit_h = (inner_h * ratio).ceil().clamp(1.0, inner_h);
    let top = area.y + area.h - 1.0 - lit_h;
    canvas.draw_rect(
        rect(area.x + 1.0, top, area.w - 2.0, lit_h),
        tint(0xf08c24ff),
    );
    let core_w = (area.w - 6.0).max(2.0);
    let core_h = (lit_h * 0.65).max(1.0);
    canvas.draw_rect(
        rect(
            area.x + (area.w - core_w) * 0.5,
            area.y + area.h - 1.0 - core_h,
            core_w,
            core_h,
        ),
        tint(0xffe168ff),
    );
}

fn draw_item_icon(
    canvas: &mut Gd<Control>,
    sheet: &Gd<Texture2D>,
    stack: &ItemStack,
    x: f32,
    y: f32,
) {
    if *stack == ItemStack::EMPTY {
        return;
    }
    let tile = usize::from(stack.item());
    canvas
        .draw_texture_rect_region_ex(
            sheet,
            rect(x, y, SLOT_INNER, SLOT_INNER),
            rect(0.0, tile as f32 * 16.0, 16.0, 16.0),
        )
        .done();
    if let Some(max) = durability_max(stack.item())
        && stack.durability() < max
    {
        let ratio = f32::from(stack.durability()) / f32::from(max);
        canvas.draw_rect(rect(x + 1.0, y + 13.0, 13.0, 2.0), tint(0x000000ff));
        let bar_color = Color::from_rgba(
            (2.0 - 2.0 * ratio).min(1.0),
            (2.0 * ratio).min(1.0),
            0.0,
            1.0,
        );
        canvas.draw_rect(
            rect(x + 1.0, y + 13.0, (13.0 * ratio).round(), 1.0),
            bar_color,
        );
    }
}

fn draw_headers(canvas: &mut Gd<Control>, font: &Gd<Font>, layout: &ContainerLayout) {
    let font_size = (8.0 * layout.scale).round().clamp(11.0, 22.0) as i32;
    let ascent = font.get_ascent_ex().font_size(font_size).done();
    let title_pos = match layout.kind {
        ScreenKind::Inventory => layout.panel_to_screen(92.0, 6.0),
        _ => layout.panel_to_screen(8.0, 6.0),
    };
    let title = match layout.kind {
        ScreenKind::Inventory => "Crafting",
        _ => layout.kind.title(),
    };
    canvas
        .draw_string_ex(font, Vector2::new(title_pos.0, title_pos.1 + ascent), title)
        .font_size(font_size)
        .modulate(tint(0x2f313aff))
        .done();

    if layout.kind != ScreenKind::Inventory {
        let pack_label = layout.panel_to_screen(8.0, layout.kind.pack_top() - 10.0);
        canvas
            .draw_string_ex(
                font,
                Vector2::new(pack_label.0, pack_label.1 + ascent),
                "Inventory",
            )
            .font_size(font_size)
            .modulate(tint(0x2f313aff))
            .done();
    }
}

fn draw_slot_counts(
    canvas: &mut Gd<Control>,
    font: &Gd<Font>,
    layout: &ContainerLayout,
    state: &ContainersState,
    drag_preview: Option<&DragPreview>,
) {
    for entry in &layout.slots {
        let (count, show, color) = match drag_preview.and_then(|preview| preview.slot(entry.slot)) {
            Some(preview) => (
                preview.count,
                preview.count > 1 || preview.capped,
                if preview.capped {
                    tint(0xffff55ff)
                } else {
                    Color::WHITE
                },
            ),
            None => {
                let count = state.stack_for(layout.kind, entry.role).count();
                (count, count > 1, Color::WHITE)
            }
        };
        if show {
            let (sx, sy) =
                layout.panel_to_screen(entry.x + SLOT_PITCH - 1.0, entry.y + SLOT_PITCH - 1.0);
            draw_count_label(canvas, font, count, color, sx, sy, layout.scale);
        }
    }
}

fn draw_count_label(
    canvas: &mut Gd<Control>,
    font: &Gd<Font>,
    count: u8,
    color: Color,
    right: f32,
    bottom: f32,
    scale: f32,
) {
    let text = count.to_string();
    let font_size = (7.0 * scale).round().clamp(10.0, 20.0) as i32;
    let size = font.get_string_size_ex(&text).font_size(font_size).done();
    let x = (right - size.x - 1.0).round();
    let baseline = (bottom - 2.0).round();
    canvas
        .draw_string_ex(font, Vector2::new(x + 1.0, baseline + 1.0), &text)
        .font_size(font_size)
        .modulate(tint(0x101218ee))
        .done();
    canvas
        .draw_string_ex(font, Vector2::new(x, baseline), &text)
        .font_size(font_size)
        .modulate(color)
        .done();
}

fn draw_tooltip(
    canvas: &mut Gd<Control>,
    font: &Gd<Font>,
    name: &str,
    cursor: Vector2,
    viewport: Vector2,
    scale: f32,
) {
    let font_size = (8.0 * scale).round().clamp(12.0, 22.0) as i32;
    let size = font.get_string_size_ex(name).font_size(font_size).done();
    let ascent = font.get_ascent_ex().font_size(font_size).done();
    let pad_x = 8.0;
    let pad_y = 5.0;
    let box_w = size.x + pad_x * 2.0;
    let box_h = size.y + pad_y * 2.0;
    let mut x = cursor.x + 12.0;
    let mut y = cursor.y - box_h - 6.0;
    if x + box_w > viewport.x - 6.0 {
        x = (cursor.x - box_w - 12.0).max(6.0);
    }
    if y < 6.0 {
        y = (cursor.y + 18.0).min(viewport.y - box_h - 6.0);
    }
    canvas.draw_rect(rect(x, y, box_w, box_h), tint(0x120a1de8));
    canvas
        .draw_rect_ex(
            rect(x + 1.0, y + 1.0, box_w - 2.0, box_h - 2.0),
            tint(0x503496d8),
        )
        .filled(false)
        .width(1.0)
        .done();
    canvas
        .draw_string_ex(
            font,
            Vector2::new(x + pad_x + 1.0, y + pad_y + ascent + 1.0),
            name,
        )
        .font_size(font_size)
        .modulate(tint(0x0c0a12ee))
        .done();
    canvas
        .draw_string_ex(font, Vector2::new(x + pad_x, y + pad_y + ascent), name)
        .font_size(font_size)
        .modulate(Color::WHITE)
        .done();
}
