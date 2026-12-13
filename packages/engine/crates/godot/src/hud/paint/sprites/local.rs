//! Translate the Java Edition sprite names into Mornlea's logical RGBA8 cells.
//! The client session and the draw loop never see paths or compressed data.
use super::super::meters::{HeartKind, heart_tile};
use super::{Source, atlas};
use atlas::Icon;
use std::io::Cursor;

fn decode(data: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_limits(png::Limits { bytes: 1024 * 1024 });
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let info = decoder.read_header_info().ok()?;
    let scale = info.width / width;
    if !(1..=4).contains(&scale) || info.width != width * scale || info.height != height * scale {
        return None;
    }
    let mut reader = decoder.read_info().ok()?;
    if reader.info().animation_control.is_some() {
        return None;
    }
    let mut buf = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut buf).ok()?;
    reader.finish().ok()?;
    let channels = frame.color_type.samples();
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let px = x * scale + scale / 2;
            let py = y * scale + scale / 2;
            let offset = (py * frame.width + px) as usize * channels;
            let color = match buf[offset..offset + channels] {
                [v] => [v, v, v, 255],
                [v, a] => [v, v, v, a],
                [r, g, b] => [r, g, b, 255],
                [r, g, b, a] => [r, g, b, a],
                _ => return None,
            };
            rgba.extend_from_slice(&color);
        }
    }
    rgba.chunks_exact(4).any(|p| p[3] != 0).then_some(rgba)
}

pub(super) fn panel(src: &mut Source, name: &str, width: u32, height: u32) -> Option<Vec<u8>> {
    let data = src.read(&format!("gui/sprites/hud/{name}.png"))?;
    decode(&data, width, height)
}

fn item(src: &mut Source, icon: Icon, tile: &mut [u8]) -> Option<()> {
    let mut read = |name: &str| decode(&src.read(&format!("{name}.png"))?, 16, 16);
    match icon {
        Icon::Flat(_, Some(path)) => tile.copy_from_slice(&read(path)?),
        Icon::Block(_, _, Some((top, side))) => {
            let upper = read(&format!("block/{top}"))?;
            if top == side {
                atlas::block(tile, &upper, &upper);
            } else {
                let lateral = read(&format!("block/{side}"))?;
                atlas::block(tile, &upper, &lateral);
            }
        }
        _ => return None,
    }
    Some(())
}

fn write_meter(sheet: &mut [u8], slot: usize, icon: &[u8]) {
    let tile = &mut sheet[slot * atlas::TILE_BYTES..];
    for (row, line) in icon.chunks_exact(9 * 4).enumerate() {
        let start = row * 16 * 4;
        tile[start..start + line.len()].copy_from_slice(line);
    }
}

fn over(pixel: &mut [u8], ink: [u8; 4]) {
    if ink[3] == 255 || pixel[3] == 0 {
        pixel.copy_from_slice(&ink);
        return;
    }
    let alpha = u32::from(ink[3]);
    let top = alpha * 255;
    let bottom = u32::from(pixel[3]) * (255 - alpha);
    let total = top + bottom;
    for i in 0..3 {
        let sum = u32::from(ink[i]) * top + u32::from(pixel[i]) * bottom;
        pixel[i] = ((sum + total / 2) / total) as u8;
    }
    pixel[3] = ((total + 127) / 255) as u8;
}

// Vanilla draws heart and food fills over an empty container. Bake the pair
// together once so a half icon and its blinking variant still cost one draw.
fn meter(
    src: &mut Source,
    sheet: &mut [u8],
    base: usize,
    empty: Option<&[u8]>,
    fills: [&str; 2],
    layered: bool,
) -> usize {
    let mut count = 0;
    if let Some(icon) = empty {
        write_meter(sheet, base, icon);
        count += 1;
    }
    for (n, name) in fills.into_iter().enumerate() {
        let Some(mut icon) = panel(src, name, 9, 9) else {
            continue;
        };
        if layered && let Some(back) = empty {
            for (dst, bg) in icon.chunks_exact_mut(4).zip(back.chunks_exact(4)) {
                let ink = [dst[0], dst[1], dst[2], dst[3]];
                dst.copy_from_slice(bg);
                over(dst, ink);
            }
        }
        write_meter(sheet, base + n + 1, &icon);
        count += 1;
    }
    count
}

pub(super) fn tiles(src: &mut Source, sheet: &mut [u8]) -> usize {
    let mut count = 0;
    for (tile, (_, icon)) in sheet
        .chunks_exact_mut(atlas::TILE_BYTES)
        .zip(atlas::ITEMS)
        .skip(1)
    {
        if item(src, icon, tile).is_some() {
            count += 1;
        }
    }
    for (base, [container, half, full], layered) in [
        (atlas::FOOD, ["food_empty", "food_half", "food_full"], true),
        (
            atlas::HUNGER_FOOD,
            ["food_empty_hunger", "food_half_hunger", "food_full_hunger"],
            true,
        ),
        (
            atlas::ARMOR,
            ["armor_empty", "armor_half", "armor_full"],
            false,
        ),
        (atlas::AIR, ["air_empty", "air_bursting", "air"], false),
        (
            heart_tile(HeartKind::Mount, false, false),
            [
                "heart/vehicle_container",
                "heart/vehicle_half",
                "heart/vehicle_full",
            ],
            true,
        ),
    ] {
        let empty = panel(src, container, 9, 9);
        count += meter(src, sheet, base, empty.as_deref(), [half, full], layered);
    }

    for (hardcore, flash) in [(false, false), (true, false), (false, true), (true, true)] {
        let prefix = if hardcore { "hardcore_" } else { "" };
        let suffix = if flash { "_blinking" } else { "" };
        let container = if hardcore {
            "container_hardcore"
        } else {
            "container"
        };
        let empty = panel(src, &format!("heart/{container}{suffix}"), 9, 9);
        for (kind, name) in [
            (HeartKind::Normal, ""),
            (HeartKind::Poisoned, "poisoned_"),
            (HeartKind::Withered, "withered_"),
            (HeartKind::Frozen, "frozen_"),
            (HeartKind::Absorption, "absorbing_"),
        ] {
            let base = heart_tile(kind, hardcore, flash);
            let half = format!("heart/{name}{prefix}half{suffix}");
            let full = format!("heart/{name}{prefix}full{suffix}");
            count += meter(src, sheet, base, empty.as_deref(), [&half, &full], true);
        }
    }
    count
}
