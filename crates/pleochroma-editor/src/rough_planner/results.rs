//! Result presentation for the Rough Planner.
//!
//! The result cards' texts and numbers, the design legend names, the group palette and the
//! preview pixel decoding, shared by the desktop window and the browser screen.
//!
//! Everything here builds plain strings, numbers and pixels (`Send`, unlike a UI toolkit's
//! models), so a worker thread can format a whole result list and the window only wraps it.

use pleochroma_cut_core::{
    rough_plan::{Axis, PlacedStone, RoughLayout, saved::staleness::DesignStatus},
    yield_metrics::carat_weight,
};
use std::collections::{BTreeMap, BTreeSet};

use super::view::scene::StoneDraw;

/// Eight soft-contrast palette colors for distinguishing design groups in 3D and in result cards.
pub const PALETTE: [[u8; 3]; 8] = [
    [96, 165, 250],  // Blue
    [74, 222, 128],  // Green
    [251, 191, 36],  // Amber
    [244, 114, 182], // Pink
    [167, 139, 250], // Purple
    [45, 212, 191],  // Teal
    [251, 146, 60],  // Orange
    [148, 163, 184], // Slate
];

/// The palette color for design group `i`: the palette repeats after its last color.
#[must_use]
pub const fn palette_color(i: usize) -> [u8; 3] {
    PALETTE[i % PALETTE.len()]
}

/// Decoded preview image: RGBA8 pixels, four bytes per pixel, row by row from the top-left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewPixels {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The RGBA8 pixels, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

/// Decodes raw PNG image bytes into plain RGBA pixels. Unlike a UI toolkit's image the
/// result can cross to another thread, so worker threads decode and the window wraps it.
#[must_use]
pub fn decode_preview_pixels(bytes: &[u8]) -> Option<PreviewPixels> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    Some(PreviewPixels {
        width,
        height,
        rgba: rgba.into_raw(),
    })
}

/// Formats total weight in carats ("3.71 ct").
#[must_use]
pub fn format_total_carat(carat: f64) -> String {
    format!("{carat:.2} ct")
}

/// Formats yield of weighed rough ("38.9 % of 9.54 ct weighed"), or empty when no weight
/// was given.
#[must_use]
pub fn format_weighed_yield(total_carat: f64, weighed_ct: Option<f64>) -> String {
    match weighed_ct {
        Some(w) if w > 0.0 => {
            let pct = (total_carat / w) * 100.0;
            format!("{pct:.1} % of {w:.2} ct weighed")
        }
        _ => String::new(),
    }
}

/// Formats the cut order ("slabs across Y, bars across X, pieces across Z").
#[must_use]
pub fn format_cut_order(layout: &RoughLayout) -> String {
    let [a, b, c] = layout.cut_order.axes().map(Axis::from_index);
    format!("slabs across {a}, bars across {b}, pieces across {c}")
}

/// Estimates saw work passes and maximum kerf loss ("5 cuts · kerf loss ≤ 0.21 ct").
///
/// Every pass is costed with the cross-section of the part it saws, taken from the
/// rough's bounding box, so a shaped rough is overstated (hence "≤"). An exact fit has no
/// saw plan, so its text is empty (the result card hides the row).
#[must_use]
pub fn format_saw_work(
    layout: &RoughLayout,
    rough_extents: [f64; 3],
    kerf_mm: f64,
    specific_gravity: f64,
) -> String {
    if layout.exact_fit {
        return String::new();
    }
    let axes = layout.cut_order.axes();
    let slabs = &layout.cut_plan.slabs;
    let slab_cuts = slabs.len().saturating_sub(1);

    let slab_cut_area = rough_extents[axes[1]] * rough_extents[axes[2]];
    let mut total_cut_area = (slab_cuts as f64) * slab_cut_area;
    let mut total_cuts = slab_cuts;

    for slab in slabs {
        let bar_cuts = slab.bars.len().saturating_sub(1);
        total_cuts += bar_cuts;
        total_cut_area =
            (bar_cuts as f64).mul_add(slab.thickness_mm * rough_extents[axes[2]], total_cut_area);

        for bar in &slab.bars {
            let piece_cuts = bar.pieces_mm.len().saturating_sub(1);
            total_cuts += piece_cuts;
            total_cut_area =
                (piece_cuts as f64).mul_add(slab.thickness_mm * bar.width_mm, total_cut_area);
        }
    }

    let kerf_volume_mm3 = total_cut_area * kerf_mm;
    // The text promises an upper bound ("≤"), so the figure rounds up to the next hundredth. The
    // 1e-6 only absorbs float noise of an exact hundredth.
    let kerf_ct = ((carat_weight(kerf_volume_mm3, specific_gravity).mul_add(100.0, -1e-6)).ceil()
        / 100.0)
        .max(0.0);

    format!(
        "{total_cuts} cut{} · kerf loss ≤ {kerf_ct:.2} ct",
        if total_cuts == 1 { "" } else { "s" }
    )
}

/// `n` as the `i32` a UI model's `int` holds (saturating).
#[must_use]
pub fn to_i32(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// A design's display name.
#[must_use]
pub fn design_name(titles: &BTreeMap<i64, String>, entry_id: i64) -> String {
    titles
        .get(&entry_id)
        .cloned()
        .unwrap_or_else(|| format!("Design #{entry_id}"))
}

/// The first `words` words of `title`, joined by single blanks.
fn first_words(title: &str, words: usize) -> String {
    title
        .split_whitespace()
        .take(words)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The legend names of designs titled `titles`: each title's first word ("Oval Brilliant
/// 02.1" reads "Oval").
///
/// Designs whose first words would read alike get their first two words, and any that still
/// read alike their whole title, so no two names of one list are the same. A title without a
/// word of its own ("Design #4") stays whole.
#[must_use]
pub fn short_names(titles: &[&str]) -> Vec<String> {
    let shortened = |count: usize| -> Vec<String> {
        titles
            .iter()
            .map(|title| {
                let short = first_words(title, count);
                if short.is_empty() || title.starts_with("Design #") {
                    title.trim().to_string()
                } else {
                    short
                }
            })
            .collect()
    };
    let (one, two, whole) = (shortened(1), shortened(2), shortened(usize::MAX));
    (0..titles.len())
        .map(|index| {
            let clashes = |names: &[String]| {
                names
                    .iter()
                    .enumerate()
                    .any(|(other, name)| other != index && *name == names[index])
            };
            if !clashes(&one) {
                one[index].clone()
            } else if !clashes(&two) {
                two[index].clone()
            } else {
                whole[index].clone()
            }
        })
        .collect()
}

/// A layout's badge text: its label without the "(Unrefined)" note and in sentence case.
///
/// "Best Orientation (Unrefined)" reads "Best orientation"; empty for a layout that is one
/// of the plan's own. The full label belongs in the badge's tooltip.
#[must_use]
pub fn badge_of(label: &str) -> String {
    let base = label.split('(').next().unwrap_or_default().trim();
    let mut chars = base.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase()
    })
}

/// Each layout's weight as a share of the heaviest one (`0..=1`), for the yield bars. All zero
/// when no layout has a weight.
#[must_use]
pub fn relative_yields(layouts: &[RoughLayout]) -> Vec<f32> {
    let best = layouts
        .iter()
        .map(|layout| layout.total_carat)
        .fold(0.0_f64, f64::max);
    layouts
        .iter()
        .map(|layout| share_of(layout.total_carat, best))
        .collect()
}

/// `carat` as a share of `best` (`0..=1`); `0` when `best` is not positive.
fn share_of(carat: f64, best: f64) -> f32 {
    if best > 0.0 {
        pleochroma::cast::f64_to_f32((carat / best).clamp(0.0, 1.0))
    } else {
        0.0
    }
}

/// A stone's bounding box in the rough's axes: "5.10 x 5.10 x 3.40".
fn dims_text(stone: &PlacedStone) -> String {
    let [x, y, z] = stone.stone_size_mm;
    format!("{x:.2} x {y:.2} x {z:.2}")
}

/// The size line of one design's group: shared by all its stones when they are alike,
/// otherwise the carat range and the largest stone.
#[must_use]
pub fn group_detail(stones: &[&PlacedStone]) -> String {
    let Some(&first) = stones.first() else {
        return String::new();
    };
    let each = if stones.len() > 1 { " each" } else { "" };
    let alike = stones.iter().all(|s| {
        dims_text(s) == dims_text(first)
            && format!("{:.2}", s.carat) == format!("{:.2}", first.carat)
    });
    if alike {
        return format!("{} mm, {:.2} ct{each}", dims_text(first), first.carat);
    }
    let largest = stones
        .iter()
        .copied()
        .max_by(|a, b| a.carat.total_cmp(&b.carat))
        .unwrap_or(first);
    let smallest = stones
        .iter()
        .copied()
        .min_by(|a, b| a.carat.total_cmp(&b.carat))
        .unwrap_or(first);
    format!(
        "{:.2} to {:.2} ct{each}, largest {} mm",
        smallest.carat,
        largest.carat,
        dims_text(largest)
    )
}

/// The designs of a layout as `(entry_id, stone count)`, most stones first, then by id.
///
/// This is the group order of a result card, so a group's index picks the same palette color
/// in the card and in the 3D view.
#[must_use]
pub fn group_order(layout: &RoughLayout) -> Vec<(i64, usize)> {
    let mut composition = layout.composition();
    composition.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    composition
}

/// What a click on design row `group` of result `result` selects, given the row `selected` now
/// (`(result, group)`, `-1` for none).
///
/// `None` when `layouts` has no such result or the result no such row (a stale or absent
/// index): nothing changes then. `Some(-1)` clears the outline (a second click on the same
/// row); `Some(group)` is a new selection.
#[must_use]
pub fn design_click(
    layouts: &[RoughLayout],
    selected: (i32, i32),
    result: i32,
    group: i32,
) -> Option<i32> {
    let layout = layouts.get(usize::try_from(result).ok()?)?;
    let rows = group_order(layout).len();
    usize::try_from(group).ok().filter(|&row| row < rows)?;
    Some(if selected == (result, group) {
        -1
    } else {
        group
    })
}

/// Whether picking result `index` of `count` results moves the selection to it from
/// `selected` (`-1` for none).
#[must_use]
pub fn newly_selected_result(count: usize, selected: i32, index: i32) -> bool {
    selected != index && usize::try_from(index).is_ok_and(|index| index < count)
}

/// The library entries the designs of `layouts` are found under, sorted and without
/// duplicates. Designs that are gone are left out; a design found again under its title counts
/// as the entry it resolved to.
#[must_use]
pub fn local_design_ids<'a>(
    layouts: impl IntoIterator<Item = &'a RoughLayout>,
    statuses: &BTreeMap<i64, DesignStatus>,
) -> Vec<i64> {
    let ids: BTreeSet<i64> = layouts
        .into_iter()
        .flat_map(|layout| layout.stones.iter())
        .filter_map(|stone| effective_id(statuses, stone.entry_id))
        .collect();
    ids.into_iter().collect()
}

/// How each stone of `layout` is drawn, by the stone's entry id.
///
/// Its own design as planned, a changed design or the design it was matched to by title (both
/// scaled to the recorded width), or a grey box for a deleted design.
#[must_use]
pub fn stone_draws(
    layout: &RoughLayout,
    statuses: &BTreeMap<i64, DesignStatus>,
) -> BTreeMap<i64, StoneDraw> {
    layout
        .stones
        .iter()
        .map(|stone| {
            let id = stone.entry_id;
            let draw = match statuses.get(&id) {
                Some(DesignStatus::Deleted) => StoneDraw::Deleted,
                Some(DesignStatus::Changed) => StoneDraw::Changed(id),
                Some(DesignStatus::MatchedByTitle { resolved_entry_id }) => {
                    StoneDraw::Matched(*resolved_entry_id)
                }
                Some(DesignStatus::Unchanged) | None => StoneDraw::Design(id),
            };
            (id, draw)
        })
        .collect()
}

/// The local record a layout's source design can actually use: the design itself, the entry
/// it resolved to when it was matched by title, or `None` when it is deleted.
#[must_use]
pub fn effective_id(statuses: &BTreeMap<i64, DesignStatus>, entry_id: i64) -> Option<i64> {
    match statuses.get(&entry_id) {
        Some(DesignStatus::Deleted) => None,
        Some(DesignStatus::MatchedByTitle { resolved_entry_id }) => Some(*resolved_entry_id),
        _ => Some(entry_id),
    }
}

/// The stones of `layout` grouped by design, in one pass over the stones.
#[must_use]
pub fn stones_by_design(layout: &RoughLayout) -> BTreeMap<i64, Vec<&PlacedStone>> {
    let mut groups: BTreeMap<i64, Vec<&PlacedStone>> = BTreeMap::new();
    for stone in &layout.stones {
        groups.entry(stone.entry_id).or_default().push(stone);
    }
    groups
}

/// `text` with its first letter upper-cased.
fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + chars.as_str()
    })
}

/// One saw stage in words: "cut X into 3 slabs: 8.10 / 8.10 / 7.80 mm", or the
/// no-cut form when the stage leaves a single part.
fn stage_phrase(axis: Axis, noun: &str, sizes: &[f64]) -> String {
    if let [only] = sizes {
        format!("no cut along {axis} (one {noun}, {only:.2} mm)")
    } else {
        let list: Vec<String> = sizes.iter().map(|size| format!("{size:.2}")).collect();
        format!(
            "cut {axis} into {} {noun}s: {} mm",
            sizes.len(),
            list.join(" / ")
        )
    }
}

/// The 1-based `(slab, bar, piece within its bar)` of every stone, in the layout's order.
///
/// The order is the layout's traversal order (slab by slab, bar by bar, piece by piece). These
/// are the numbers the cut plan text prints for each piece ("Slab", "Bar", "Piece") and the 3D
/// view names on hover.
///
/// Empty when the layout has no saw plan (an exact fit) or when its stones do not match
/// the cut plan's pieces one to one, so a caller never names a position that does not
/// exist.
#[must_use]
pub fn piece_positions(layout: &RoughLayout) -> Vec<(usize, usize, usize)> {
    if layout.exact_fit {
        return Vec::new();
    }
    let positions: Vec<(usize, usize, usize)> = layout
        .cut_plan
        .slabs
        .iter()
        .enumerate()
        .flat_map(|(slab_index, slab)| {
            slab.bars
                .iter()
                .enumerate()
                .flat_map(move |(bar_index, bar)| {
                    (0..bar.pieces_mm.len())
                        .map(move |piece_index| (slab_index + 1, bar_index + 1, piece_index + 1))
                })
        })
        .collect();
    if positions.len() == layout.stones.len() {
        positions
    } else {
        Vec::new()
    }
}

/// The rough's six faces with their outward normals, in the tie-break order of the
/// "Orientation" metric.
const FACE_NORMALS: [(&str, [f64; 3]); 6] = [
    ("Top", [0.0, 1.0, 0.0]),
    ("Bottom", [0.0, -1.0, 0.0]),
    ("Right", [1.0, 0.0, 0.0]),
    ("Left", [-1.0, 0.0, 0.0]),
    ("Front", [0.0, 0.0, 1.0]),
    ("Back", [0.0, 0.0, -1.0]),
];

/// How a table normal sits against the rough, in the words of the "Orientation" metric:
/// "table faces Top" when it points at a face, otherwise "table tilted 37° from Top"
/// against the nearest face.
fn table_orientation(table_normal: [f64; 3]) -> String {
    let mut best = FACE_NORMALS[0].0;
    let mut best_dot = f64::NEG_INFINITY;
    for (name, face) in FACE_NORMALS {
        let dot: f64 = table_normal.iter().zip(face).map(|(a, b)| a * b).sum();
        if dot > best_dot {
            best_dot = dot;
            best = name;
        }
    }
    // acos of a clamped cosine, in degrees, is within 0..=180.
    let angle_deg =
        pleochroma::cast::f64_to_i32(best_dot.clamp(-1.0, 1.0).acos().to_degrees().round());
    if angle_deg == 0 {
        format!("table faces {best}")
    } else {
        format!("table tilted {angle_deg}° from {best}")
    }
}

/// The plan text of an exact fit: there is nothing to saw, only a placement.
fn exact_fit_text(layout: &RoughLayout) -> String {
    let Some(stone) = layout.stones.first() else {
        return "Exact fit, no saw plan.".to_string();
    };
    let [x, y, z] = stone.pose.center_mm;
    format!(
        "Exact fit, no saw plan: place the stone as shown in Orientation ({}), center {x:.2}, {y:.2}, {z:.2} mm",
        table_orientation(stone.pose.axes[1])
    )
}

/// The multi-line cut plan: the saw stages slab by slab, bar by bar, with each stone.
///
/// Each piece names the stone that comes out of it and which rough face its table faces. An
/// exact fit has no stages, so its text only says where the stone goes.
#[must_use]
pub fn cut_plan_text(layout: &RoughLayout, titles: &BTreeMap<i64, String>, kerf_mm: f64) -> String {
    if layout.exact_fit {
        return exact_fit_text(layout);
    }
    let axes = layout.cut_order.axes().map(Axis::from_index);
    let mut lines = vec![
        format!(
            "Cut order: {} (each cut loses {kerf_mm:.2} mm)",
            format_cut_order(layout)
        ),
        "Stone sizes are X x Y x Z, in the rough's own axes.".to_string(),
    ];
    let slabs = &layout.cut_plan.slabs;
    let thicknesses: Vec<f64> = slabs.iter().map(|slab| slab.thickness_mm).collect();
    lines.push(capitalise(&stage_phrase(axes[0], "slab", &thicknesses)));
    let positions = piece_positions(layout);
    let mut stones = layout.stones.iter().enumerate();
    for (slab_index, slab) in slabs.iter().enumerate() {
        let widths: Vec<f64> = slab.bars.iter().map(|bar| bar.width_mm).collect();
        lines.push(format!(
            "Slab {} ({:.2} mm): {}",
            slab_index + 1,
            slab.thickness_mm,
            stage_phrase(axes[1], "bar", &widths)
        ));
        for (bar_index, bar) in slab.bars.iter().enumerate() {
            lines.push(format!(
                "  Bar {} ({:.2} mm): {}",
                bar_index + 1,
                bar.width_mm,
                stage_phrase(axes[2], "piece", &bar.pieces_mm)
            ));
            for piece_index in 0..bar.pieces_mm.len() {
                if let Some((stone_index, stone)) = stones.next() {
                    let piece = positions
                        .get(stone_index)
                        .map_or(piece_index + 1, |&(_, _, piece)| piece);
                    lines.push(format!(
                        "    Piece {piece}: {}, table faces {}, {} mm, {:.2} ct",
                        design_name(titles, stone.entry_id),
                        stone.table_axis,
                        dims_text(stone),
                        stone.carat
                    ));
                }
            }
        }
    }
    lines.join("\n")
}

/// The design the legend shows as picked: the selected design of the selected result, `-1`
/// for none.
#[must_use]
pub const fn legend_group(selected_result: i32, selected_group: i32) -> i32 {
    if selected_result >= 0 && selected_group >= 0 {
        selected_group
    } else {
        -1
    }
}

#[cfg(test)]
mod tests;
