//! Finding a tier row in the table, clicking it and committing the Tier form.

use crate::{
    debug_log::debug_check,
    director::Film,
    pacing,
    settle_rules::{LastTouch, TABLE_ROW_HEIGHT, wheel_to_row},
    support::{ElementHandle, app::pump},
    targets::{self, Spot},
};
use pleochroma_cut::{EditorModel, GuideModel};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// Finds the text of a tier row that shows the tier's name. The row has no NAME column: the name
/// stands in the detail line under the index positions ("Pavilion Main, scale 0.7" with a middle
/// dot), whose accessible label starts with `label_start` ("Tier N detail:"). It is the first
/// such text to the right of the ANGLE cell (`after_x`, its right edge).
pub(super) fn name_cell(row: &ElementHandle, label_start: &str, after_x: f32) -> Option<Spot> {
    row.query_descendants()
        .match_accessible_role(uiprobe::AccessibleRole::Text)
        .find_all()
        .into_iter()
        .filter(|element| {
            element
                .accessible_label()
                .is_some_and(|text| text.starts_with(label_start))
        })
        .map(|element| Spot::of(&element))
        .filter(|spot| spot.x >= after_x - 1.0)
        .min_by(|left, right| left.x.total_cmp(&right.x))
}

/// Finds the tier row's ANGLE button (its accessible text starts with `Angle `).
pub(super) fn angle_cell(row: &ElementHandle) -> Option<Spot> {
    row.query_descendants()
        .match_accessible_role(uiprobe::AccessibleRole::Button)
        .find_all()
        .into_iter()
        .find(|element| {
            element
                .accessible_label()
                .is_some_and(|text| text.starts_with("Angle "))
        })
        .map(|element| Spot::of(&element))
}

/// Returns a center hit point only when enough of the NAME cell remains visibly clickable. The
/// name stands in a one-line 10 px text about 12 px high, so 6 px of it (inside a 2 px inset)
/// are enough.
pub(super) fn visible_name_point(cell: &Spot, safe: &Spot) -> Option<(f32, f32)> {
    let left = cell.x.max(safe.x) + 2.0;
    let right = (cell.x + cell.w).min(safe.x + safe.w) - 2.0;
    let top = cell.y.max(safe.y) + 2.0;
    let bottom = (cell.y + cell.h).min(safe.y + safe.h) - 2.0;
    if right - left < 24.0 || bottom - top < 6.0 {
        return None;
    }
    // The centre of the visible band: a user clicks what can be seen.
    Some((f32::midpoint(left, right), f32::midpoint(top, bottom)))
}

/// A tier row's visible name and angle cell centers, clear of the table's horizontal bar.
pub(super) fn visible_row_centers(
    name: &Spot,
    angle: &Spot,
    safe: &Spot,
) -> Option<((f32, f32), (f32, f32))> {
    let name_point = visible_name_point(name, safe)?;
    let angle_point = visible_name_point(angle, safe)?;
    Some((name_point, angle_point))
}

/// Clicks the NAME cell of the tier row `name` once and requires the table's selection to follow.
/// The error names the point, the row, the safe viewport, the guide lock and what lies there.
pub(super) fn click_tier_row(film: &mut Film<'_>, name: &str) -> Result<i32, String> {
    let (idx, point) = reveal_tier_row(film, name)?;
    // A name whose angle cell is cut off at the table's end keeps the point the reveal gave.
    film.click_aimed(&format!("the row of tier {name:?}"), |film| {
        row_point_on_view(film, idx).or(Some(point))
    })?;
    let editor = film.ui.global::<EditorModel>();
    let followed = pacing::wait_real(Duration::from_secs(2), || {
        editor.get_selected_tier_index() == idx
    });
    debug_check(
        "selected tier row after the click",
        &idx,
        &editor.get_selected_tier_index(),
    );
    if followed {
        film.rec.hold(pacing::FIELD_PAUSE)?;
        return Ok(idx);
    }
    let guide = film.ui.global::<GuideModel>();
    let clicked = film.cursor;
    Err(format!(
        "tier {name:?}: selection did not change to its row: clicked ({:.0}, {:.0}), selected row \
         stayed {}, row spot {:?}, safe viewport {:?}, locked hint {:?}, tier table allowed {}, \
         at the point: [{}]",
        clicked.0,
        clicked.1,
        editor.get_selected_tier_index(),
        film.tier_row_spot(idx)
            .map(|row| (row.x, row.y, row.w, row.h)),
        film.safe_tier_table_viewport()
            .map(|safe| (safe.x, safe.y, safe.w, safe.h)),
        guide.get_locked_hint(),
        guide.invoke_allows_tier_table(),
        film.describe_at(clicked),
    ))
}

/// The button that adds the tier of the blank form.
const ADD_BUTTON: &str = "Add This Tier";

/// Where the Add button of the Tier form is now.
fn add_button_spot(film: &Film<'_>) -> Option<Spot> {
    targets::role_label(
        &film.view(),
        ADD_BUTTON,
        uiprobe::AccessibleRole::Button,
        Some("EditorInspector"),
    )
}

/// Commits the Tier form. `label` only names the step in messages ("Add Tier" or "Edit Tier").
///
/// An edited tier's typed field is applied with Return: it has no button of its own, and `last`
/// says whether the route typed into a field (a Meets choice applied itself at the click, and
/// Return would then go to the row of the tier table). A new tier is added by one press of the
/// form's button.
pub(super) fn commit_tier_form(
    film: &mut Film<'_>,
    label: &str,
    adding: bool,
    tiers_before: usize,
    last: LastTouch,
) -> Result<(), String> {
    let editor = film.ui.global::<EditorModel>();
    if !adding {
        if last == LastTouch::Field {
            film.rec
                .press_keys(film.ui.window(), "Return")
                .map_err(|e| format!("{label}: Return in the Tier form: {e:?}"))?;
        }
        pump(80);
        return Ok(());
    }
    if film
        .inspector_form_control(ADD_BUTTON, uiprobe::AccessibleRole::Button)?
        .is_none()
    {
        return Err(format!(
            "tier form commit {ADD_BUTTON:?} ({label}) is not visible and enabled; form error \
             {:?}; locked hint {:?}; inspector: [{}]",
            editor.get_tier_form_error(),
            film.ui.global::<GuideModel>().get_locked_hint(),
            film.inspector_dump()
        ));
    }
    film.click_aimed("the Add This Tier button", |film| {
        add_button_spot(film).map(|button| button.center())
    })?;
    let added = || editor.get_tiers().row_count() == tiers_before + 1;
    pacing::wait_real(Duration::from_secs(5), || {
        added() || !editor.get_tier_form_error().is_empty()
    });
    if added() {
        return Ok(());
    }
    let button_at =
        add_button_spot(film).map(|button| (button.x, button.y, button.w, button.h));
    Err(format!(
        "{label}: unexpected tier count after the real form commit: before={tiers_before}, \
         after={}, selected row {}, form_error={:?}, commit button {button_at:?}, guide_waiting={:?}",
        editor.get_tiers().row_count(),
        editor.get_selected_tier_index(),
        editor.get_tier_form_error(),
        film.ui.global::<GuideModel>().get_current().waiting
    ))
}

/// The longest single wheel turn while scrolling to a row by its number.
const MAX_WHEEL_STEP: f32 = 400.0;

/// The source model index of the tier named `wanted`; a collapsed tier table is opened first.
fn tier_row_index(film: &mut Film<'_>, wanted: &str) -> Result<i32, String> {
    let editor = film.ui.global::<EditorModel>();
    if editor.get_tier_table_collapsed() {
        let header = targets::run_label_start(&film.view(), "TIERS (")
            .ok_or("collapsed tier-table header is not visible")?;
        film.click_and_invoke(&header)?;
        pump(50);
    }
    let tiers = editor.get_tiers();
    let mut found_idx = None;
    for i in 0..tiers.row_count() {
        if let Some(row) = tiers.row_data(i) {
            let matches = row.name.trim().eq_ignore_ascii_case(wanted)
                || row
                    .name
                    .split('/')
                    .any(|part| part.trim().eq_ignore_ascii_case(wanted))
                || row.code.trim().eq_ignore_ascii_case(wanted);
            if matches {
                found_idx = i32::try_from(i).ok();
                break;
            }
        }
    }
    found_idx.ok_or_else(|| format!("tier {wanted:?} not found in tier table"))
}

/// Scrolls the tier table until the row's NAME and ANGLE text centers are fully visible.
/// Returns the source model index and a safe name-cell click point without selecting it.
pub(super) fn reveal_tier_row(
    film: &mut Film<'_>,
    name: &str,
) -> Result<(i32, (f32, f32)), String> {
    let wanted = name.trim();
    let idx = tier_row_index(film, wanted)?;
    if let Some(point) = row_point_on_view(film, idx) {
        return Ok((idx, point));
    }
    let prefix = format!("Tier {},", idx + 1);
    // The row's detail line, which shows the tier's name (see `name_cell`).
    let detail_prefix = format!("Tier {} detail:", idx + 1);
    scroll_near_row(film, idx)?;
    find_row_cells(film, wanted, idx, [&prefix, &detail_prefix])
}

/// Where the name of tier row `idx` can be clicked now, without turning the wheel; `None` when its
/// name and angle are not both on view.
fn row_point_on_view(film: &Film<'_>, idx: i32) -> Option<(f32, f32)> {
    let viewport = film.safe_tier_table_viewport().ok()?;
    let row = targets::run_label_start(&film.view(), &format!("Tier {},", idx + 1))?;
    let row = row.handle.as_ref()?;
    let angle = angle_cell(row)?;
    let detail_prefix = format!("Tier {} detail:", idx + 1);
    let name = name_cell(row, &detail_prefix, angle.x + angle.w)?;
    visible_row_centers(&name, &angle, &viewport).map(|(name_point, _)| name_point)
}

/// Turns the wheel over `viewport` by `distance` in turns of at most `MAX_WHEEL_STEP`, and says
/// whether it turned at all.
fn turn_by(film: &mut Film<'_>, viewport: &Spot, distance: f32) -> Result<bool, String> {
    let mut remaining = distance.abs();
    let mut turned = false;
    // The counter only bounds the loop: the longest table needs far fewer turns than `u16::MAX`.
    for _ in 0..u16::MAX {
        if remaining <= 0.5 {
            break;
        }
        let step = remaining.min(MAX_WHEEL_STEP);
        film.wheel_over(viewport, step.copysign(distance))?;
        remaining -= step;
        turned = true;
    }
    Ok(turned)
}

/// Turns the wheel the shortest way that brings row `idx` near the middle of the table.
///
/// The table is a virtualized list: a row off screen is not an element, so its label cannot be
/// looked up yet. The rows on view and the wanted row have places in the table, which give the
/// distance; the loop of `find_row_cells` only refines.
fn scroll_near_row(film: &mut Film<'_>, idx: i32) -> Result<(), String> {
    let tiers = film.ui.global::<EditorModel>().get_tiers();
    let viewport = film.safe_tier_table_viewport()?;
    let place_of = |row: i32| {
        usize::try_from(row)
            .ok()
            .and_then(|at| tiers.row_data(at))
            .map(|data| data.table_row)
    };
    let on_view: Vec<i32> = film
        .tier_rows_on_view()
        .into_iter()
        .filter_map(place_of)
        .collect();
    let wanted = place_of(idx).unwrap_or(0);
    let distance = if let Some(distance) = wheel_to_row(&on_view, wanted) {
        distance
    } else {
        // No row is on view to count from: to the top first, then down by the row's number.
        film.wheel_over(&viewport, 3000.0)?;
        film.rec.hold(Duration::from_millis(200))?;
        pump(60);
        let place = i16::try_from(wanted).unwrap_or(0);
        -f32::mul_add(f32::from(place), TABLE_ROW_HEIGHT, -(viewport.h / 2.0)).max(0.0)
    };
    if turn_by(film, &viewport, distance)? {
        film.rec.hold(Duration::from_millis(200))?;
        pump(60);
    }
    Ok(())
}

/// Turns the wheel until the NAME and ANGLE cells of row `idx` are in the safe viewport.
/// `prefixes` are the labels of the row and of its detail line.
fn find_row_cells(
    film: &mut Film<'_>,
    wanted: &str,
    idx: i32,
    prefixes: [&str; 2],
) -> Result<(i32, (f32, f32)), String> {
    let [prefix, detail_prefix] = prefixes;
    let mut last_row_y: Option<f32> = None;
    let mut last_bounds = None;
    // The cell the last look did not find, for the message when the row never comes into view.
    let mut last_missing: Option<&str> = None;
    for _ in 0..24 {
        let view = film.view();
        let viewport = film.safe_tier_table_viewport()?;
        let Some(row) = targets::run_label_start(&view, prefix) else {
            // Rows out of view leave the tree: turn towards where the row was seen last (up
            // when it went out above the table), else down.
            let above = last_bounds.is_some_and(|(_, y, _, _)| y < viewport.y);
            film.wheel_over(&viewport, if above { 100.0 } else { -100.0 })?;
            film.rec.hold(Duration::from_millis(200))?;
            pump(60);
            continue;
        };
        last_bounds = Some((row.x, row.y, row.w, row.h));
        let row_element = row.handle.as_ref().ok_or("tier row handle is missing")?;
        let angle = angle_cell(row_element);
        let name = angle
            .as_ref()
            .and_then(|angle| name_cell(row_element, detail_prefix, angle.x + angle.w));
        let missing = if angle.is_none() { "ANGLE" } else { "NAME" };
        let (Some(angle_cell), Some(name_cell)) = (angle, name) else {
            // A row that only touches the table's edge is in the tree while its cells, which are
            // wholly outside, are not: turn the row towards the middle and look again. A cell
            // that is missing from a row wholly on view, or from a row the wheel no longer
            // moves, is really missing.
            let whole = row.y >= viewport.y - 0.5 && row.y + row.h <= viewport.y + viewport.h + 0.5;
            let stuck = last_row_y.is_some_and(|y| (y - row.y).abs() <= 0.5);
            if whole || stuck {
                return Err(format!(
                    "tier {wanted:?}: {missing} cell is missing (row bounds {:?}, safe viewport \
                     {:?})",
                    (row.x, row.y, row.w, row.h),
                    (viewport.x, viewport.y, viewport.w, viewport.h)
                ));
            }
            last_missing = Some(missing);
            last_row_y = Some(row.y);
            let center_y = viewport.y + viewport.h / 2.0;
            let delta = (row.center().1 - center_y).clamp(-120.0, 120.0);
            let wheel = if delta.abs() >= 1.0 { -delta } else { -80.0 };
            film.wheel_over(&viewport, wheel)?;
            film.rec.hold(Duration::from_millis(200))?;
            pump(60);
            continue;
        };
        last_missing = None;
        crate::debug_log::debug_check_with(
            "tier row NAME / ANGLE cells (safe viewport vs cells)",
            &(viewport.x, viewport.y, viewport.w, viewport.h),
            &(
                (name_cell.x, name_cell.y, name_cell.w, name_cell.h),
                (angle_cell.x, angle_cell.y, angle_cell.w, angle_cell.h),
            ),
            true,
        );
        if let Some((name_point, _angle_point)) =
            visible_row_centers(&name_cell, &angle_cell, &viewport)
        {
            debug_check("tier row visible band", &true, &true);
            return Ok((idx, name_point));
        }
        // The wheel did not move the row: the table cannot scroll further, so take the visible
        // band of the NAME cell when it has one.
        if last_row_y.is_some_and(|y| (y - row.y).abs() <= 0.5) {
            let band = visible_name_point(&name_cell, &viewport);
            debug_check("tier row visible band", &true, &band.is_some());
            if let Some(point) = band {
                return Ok((idx, point));
            }
            return Err(format!(
                "tier {wanted:?}, row {idx}: table cannot scroll further; row bounds {:?}, name \
                 cell {:?}, safe viewport {:?}",
                (row.x, row.y, row.w, row.h),
                (name_cell.x, name_cell.y, name_cell.w, name_cell.h),
                (viewport.x, viewport.y, viewport.w, viewport.h)
            ));
        }
        last_row_y = Some(row.y);
        let target_y = name_cell.center().1;
        let center_y = viewport.y + viewport.h / 2.0;
        let delta = (target_y - center_y).clamp(-120.0, 120.0);
        let wheel = if delta.abs() >= 1.0 {
            -delta
        } else if name_cell.y < viewport.y {
            80.0
        } else {
            -80.0
        };
        film.wheel_over(&viewport, wheel)?;
        film.rec.hold(Duration::from_millis(200))?;
        pump(60);
    }
    Err(format!(
        "tier {wanted:?}, row {idx}: NAME and ANGLE text centers never had a safe visible area \
         (last row bounds {last_bounds:?}, cell not found at the last look: {last_missing:?})"
    ))
}
