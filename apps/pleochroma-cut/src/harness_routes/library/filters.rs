//! The search box, the Shape, Gear and Sort drop-downs and the Advanced Filters panel.

use super::{
    super::{
        control::Control,
        operator::{Operator, Pause},
        scroll::{self, Area},
        slider::drag_to,
        table::Step,
    },
    query::shortening_query,
};
use crate::{
    LibraryModel,
    harness_effects::route_rules::{range_applied, search_shown},
    harness_support,
};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// The accessible label of the slider whose handle sets the lowest Refractive Index to keep.
const RI_LOWEST: &str = "Refractive Index, lowest value to keep";
/// The accessible label of the slider whose handle sets the highest Refractive Index to keep.
const RI_HIGHEST: &str = "Refractive Index, highest value to keep";

/// The search box of the header.
const fn search_box() -> Control<'static> {
    Control::named("Search the Library").role(AccessibleRole::TextInput)
}

/// Types the shortest start of the first listed title that leaves a shorter list.
pub(super) fn search(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let ui = op.ui();
    let library = ui.global::<LibraryModel>();
    let rows: Vec<(String, String)> = library
        .get_diagram_list()
        .iter()
        .map(|row| (row.title.to_string(), row.designer.to_string()))
        .collect();
    let (title, _) = rows.first().ok_or("library search has no listed design")?;
    let query = shortening_query(title, &rows).ok_or_else(|| {
        format!(
            "no start of {title:?} leaves a shorter list than the {} listed designs",
            rows.len()
        )
    })?;
    let before = library.get_matched_count();
    op.type_into(search_box(), &query)?;
    if library.get_search_text().as_str() != query {
        return Err("library search text did not read back as typed".into());
    }
    let limit = op.timeout();
    if !op.wait(limit, &mut || {
        let matched = library.get_matched_count();
        matched > 0 && matched < before
    }) {
        return Err(format!(
            "searching {query:?} did not shorten the list: {} match, {before} before",
            library.get_matched_count()
        ));
    }
    op.credit("LibraryModel.search_changed");
    op.pause(Pause::Result)
}

/// The cross of the search box.
pub(super) fn clear_search(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let ui = op.ui();
    let library = ui.global::<LibraryModel>();
    let before = library.get_matched_count();
    op.press(Control::named("Clear the Search"))?;
    if !library.get_search_text().is_empty() {
        return Err("Clear the Search did not empty the search box".into());
    }
    let limit = op.timeout();
    if !op.wait(limit, &mut || {
        let matched = library.get_matched_count();
        matched > before || matched == library.get_total_count()
    }) {
        return Err(format!(
            "Clear the Search did not bring the list back: {} of {} designs match",
            library.get_matched_count(),
            library.get_total_count()
        ));
    }
    op.credit("LibraryModel.search_changed");
    op.pause(Pause::Result)
}

/// Opens the drop-down `label`, which shows entry `current`, and picks entry `wanted` with the
/// arrow keys: the same keys whether the list opens on the current choice or on its first one.
fn choose(op: &mut dyn Operator, label: &str, current: i32, wanted: i32) -> Result<(), String> {
    op.press(Control::named(label).role(AccessibleRole::Combobox))?;
    op.pause(Pause::Menu)?;
    for _ in 0..current {
        op.keys("Up")?;
    }
    for _ in 0..wanted {
        op.keys("Down")?;
    }
    op.keys("Return")
}

/// A shape is useful only after its own search has shown a page with the right rows.
fn select_shape(
    op: &mut dyn Operator,
    library: &LibraryModel<'_>,
    source: i32,
    position: usize,
    name: &str,
) -> Result<bool, String> {
    let wanted = i32::try_from(position).map_err(|e| format!("shape position: {e}"))?;
    let before = library.get_local_search_request();
    choose(
        op,
        "Shape Filter",
        library.get_selected_shape_index(),
        wanted,
    )?;
    if library.get_selected_shape_index() != wanted {
        return Err(format!(
            "Shape Filter did not select {name:?}; it reads position {}",
            library.get_selected_shape_index()
        ));
    }
    wait_for_filter_search(op, library, source, before, "Shape Filter")?;

    let rows = library.get_diagram_list();
    let matched = library.get_matched_count();
    if library.get_selected_shape_index() != wanted
        || library.get_shape_options().row_data(position).as_deref() != Some(name)
        || rows.iter().any(|row| row.shape.as_str() != name)
        || (rows.row_count() > 0) != (matched > 0)
    {
        return Err(format!(
            "the landed list did not narrow to the shape {name:?}: {} rows, {matched} matches",
            rows.row_count()
        ));
    }
    op.credit("LibraryModel.filter_shape_changed");
    Ok(matched > 0)
}

/// Picks a shape at least one design has. The shapes the listed designs show are tried first.
pub(super) fn shape(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let ui = op.ui();
    let library = ui.global::<LibraryModel>();
    let source = library.get_source_epoch();
    op.wait_for("the library was not ready before choosing a shape", &mut || {
        library.get_source_epoch() == source
            && !library.get_searching()
            && library.get_local_search_request() == harness_support::search_landed()
    })?;
    let options: Vec<String> = library
        .get_shape_options()
        .iter()
        .map(String::from)
        .collect();
    if options.len() < 2 {
        return Err("Shape Filter has no non-default option".into());
    }
    let listed: Vec<String> = library
        .get_diagram_list()
        .iter()
        .map(|row| row.shape.to_string())
        .filter(|shape| !shape.is_empty())
        .collect();
    let mut order: Vec<usize> = (1..options.len()).collect();
    order.sort_by_key(|&position| !listed.contains(&options[position]));
    for position in order {
        if select_shape(op, &library, source, position, &options[position])? {
            return op.pause(Pause::Result);
        }
    }
    Err(format!(
        "no shape of the Shape Filter ({}) matches any of the {} designs of the open library",
        options[1..].join(", "),
        library.get_total_count()
    ))
}

/// The handle of the Refractive Index slider the route drags, and where to.
struct RiDrag {
    /// The accessible label of the handle's slider.
    label: &'static str,
    /// Whether it is the handle of the highest value to keep.
    upper: bool,
    /// The handle's value before the drag.
    old: f32,
    /// The value the drag aims at.
    target: f32,
}

impl RiDrag {
    /// The handle's value as the library holds it now.
    fn value(&self, library: &LibraryModel<'_>) -> f32 {
        if self.upper {
            library.get_ri_filter_max()
        } else {
            library.get_ri_filter_min()
        }
    }
}

/// The Refractive Index of each listed design that has one.
fn listed_indices(library: &LibraryModel<'_>) -> Vec<f32> {
    library
        .get_diagram_list()
        .iter()
        .filter_map(|row| row.ri.trim().parse::<f32>().ok())
        .filter(|index| index.is_finite())
        .collect()
}

/// Chooses the handle to drag so that the listed designs stay listed: the lowest-value handle
/// goes up into the room below the lowest index in the list, or the highest-value handle comes
/// down into the room above the highest one, whichever room is larger. The drag covers a fifth
/// of the slider at most and half the room at most. Without an index in the list, or without
/// room on either side, the lowest-value handle goes up by a fifth and the route eases it back.
fn ri_drag(library: &LibraryModel<'_>) -> Result<RiDrag, String> {
    let (lower, upper) = (library.get_ri_bounds_min(), library.get_ri_bounds_max());
    let span = upper - lower;
    if !span.is_finite() || span <= f32::EPSILON {
        return Err(format!(
            "Refractive Index slider has degenerate bounds {lower}..{upper}"
        ));
    }
    let (old_min, old_max) = (library.get_ri_filter_min(), library.get_ri_filter_max());
    let listed = listed_indices(library);
    let step = span * 0.2;
    // A drag shorter than this is not seen on the slider.
    let visible = span * 0.02;
    let below = listed
        .iter()
        .copied()
        .reduce(f32::min)
        .map_or(0.0, |lowest| ((lowest - old_min) / 2.0).clamp(0.0, step));
    let above = listed
        .iter()
        .copied()
        .reduce(f32::max)
        .map_or(0.0, |highest| ((old_max - highest) / 2.0).clamp(0.0, step));
    let drag = if above > below && above >= visible {
        RiDrag {
            label: RI_HIGHEST,
            upper: true,
            old: old_max,
            target: old_max - above,
        }
    } else {
        let up = if below >= visible {
            below
        } else {
            step.min((old_max - old_min).max(0.0))
        };
        RiDrag {
            label: RI_LOWEST,
            upper: false,
            old: old_min,
            target: old_min + up,
        }
    };
    if (drag.target - drag.old).abs() <= f32::EPSILON {
        return Err(format!(
            "no handle of the Refractive Index slider can move: it keeps {old_min}..{old_max} of {lower}..{upper}"
        ));
    }
    Ok(drag)
}

const PANEL_TITLE: &str = "Advanced Filters";
const PANEL_SCROLL: &str = "FilterPanel::panel_scroll";
const PANEL: Control<'static> = Control::element(PANEL_SCROLL);
const PANEL_BODY: Area<'static> = Area::Element(PANEL_SCROLL);
const CLOSE: Control<'static> = Control::named("Close the Filters")
    .role(AccessibleRole::Button)
    .inside_labelled(PANEL_TITLE);
const RESET: Control<'static> = Control::named("Reset Filters")
    .role(AccessibleRole::Button)
    .inside_labelled(PANEL_TITLE);

/// Opens the Advanced Filters panel unless its scroll view is already showing.
fn open_filters(op: &mut dyn Operator) -> Result<(), String> {
    if !op.shows(PANEL) {
        op.press(Control::starting("Filters").role(AccessibleRole::Button))?;
        op.pause(Pause::Menu)?;
    }
    if !op.shows(PANEL) {
        return Err("Filters did not open the Advanced Filters panel".into());
    }
    Ok(())
}

/// Closes the Advanced Filters panel with its close button.
fn close_filters(op: &mut dyn Operator) -> Result<(), String> {
    scroll::press(op, CLOSE, PANEL_BODY)?;
    if op.shows(PANEL) {
        return Err("Close the Filters did not close the Advanced Filters panel".into());
    }
    Ok(())
}

/// Waits for the list of the kept range: the search asked for after `request` was shown, no newer
/// one is on its way, and every listed index is inside the range.
fn wait_for_range(
    op: &mut dyn Operator,
    library: &LibraryModel<'_>,
    request: i32,
) -> Result<(), String> {
    let limit = op.timeout();
    let mut last = Err("the search of the range did not land");
    op.wait(limit, &mut || {
        last = range_applied(
            request,
            library.get_local_search_request(),
            harness_support::search_landed(),
            &listed_indices(library),
            library.get_ri_filter_min(),
            library.get_ri_filter_max(),
        );
        last.is_ok()
    });
    last.map_err(str::to_owned)
}

/// Drags a handle of the Refractive Index slider ([`ri_drag`]), eases it back while no design
/// matches, and closes the panel.
pub(super) fn range(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let ui = op.ui();
    let library = ui.global::<LibraryModel>();
    open_filters(op)?;
    let drag = ri_drag(&library)?;
    let (lower, upper) = (library.get_ri_bounds_min(), library.get_ri_bounds_max());
    let slider = Control::named(drag.label)
        .role(AccessibleRole::Slider)
        .inside_labelled(PANEL_TITLE);
    scroll::reveal(op, slider, PANEL_BODY)?;
    let fraction = |value: f32| (value - lower) / (upper - lower);
    let old = fraction(drag.old);
    let mut at = fraction(drag.target);
    let mut request = library.get_local_search_request();
    drag_to(op, slider, at)?;
    let changed = drag.value(&library);
    if (changed - drag.old).abs() < f32::EPSILON
        || changed < lower
        || changed > upper
        || library.get_ri_filter_min() > library.get_ri_filter_max()
    {
        return Err(format!(
            "Refractive Index drag of {:?} did not commit within bounds: old={}, new={changed}, allowed {lower}..{upper}",
            drag.label, drag.old
        ));
    }
    // A later step sorts what is left, so a handle dragged past every design is pulled back.
    for eased in 0..=4 {
        wait_for_range(op, &library, request)?;
        if library.get_matched_count() > 0 || eased == 4 {
            break;
        }
        at = f32::midpoint(at, old);
        request = library.get_local_search_request();
        drag_to(op, slider, at)?;
    }
    if library.get_matched_count() == 0 {
        return Err(
            "the Refractive Index filter matched no design even after being eased back".into(),
        );
    }
    op.credit("LibraryModel.filters_changed");
    op.pause(Pause::Result)?;
    close_filters(op)
}

/// Picks Newest in the Sort Order drop-down.
pub(super) fn sort(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let ui = op.ui();
    let library = ui.global::<LibraryModel>();
    let current = library.get_sort_order_index();
    let request = library.get_local_search_request();
    choose(op, "Sort Order", current, 2)?;
    if library.get_sort_order_index() != 2 {
        return Err(format!(
            "Sort Order did not select Newest (position {})",
            library.get_sort_order_index()
        ));
    }
    if current != 2 {
        op.wait_for("Sort Order Newest showed no new list", &mut || {
            search_shown(
                request,
                library.get_local_search_request(),
                harness_support::search_landed(),
            )
        })?;
        op.credit("LibraryModel.filters_changed");
    }
    op.pause(Pause::Result)
}

/// The limits are the current catalogue edges, including any bounds that moved as it was read.
fn full_panel_ranges(library: &LibraryModel<'_>) -> bool {
    [
        library.get_ri_filter_min(), library.get_ri_filter_max(),
        library.get_lw_filter_min(), library.get_lw_filter_max(),
        library.get_volume_filter_min(), library.get_volume_filter_max(),
        library.get_facets_filter_min(), library.get_facets_filter_max(),
    ].map(f32::to_bits) == [
        library.get_ri_bounds_min(), library.get_ri_bounds_max(),
        library.get_lw_bounds_min(), library.get_lw_bounds_max(),
        library.get_volume_bounds_min(), library.get_volume_bounds_max(),
        library.get_facets_bounds_min(), library.get_facets_bounds_max(),
    ].map(f32::to_bits)
}

/// Requires the same library to publish a new search and finish showing its answer.
fn wait_for_filter_search(
    op: &mut dyn Operator,
    library: &LibraryModel<'_>,
    source: i32,
    before: i32,
    action: &str,
) -> Result<(), String> {
    let limit = op.timeout();
    let shown = op.wait(limit, &mut || {
        library.get_source_epoch() == source
            && !library.get_searching()
            && search_shown(before, library.get_local_search_request(), harness_support::search_landed())
    });
    if shown {
        return Ok(());
    }
    Err(format!(
        "{action}: no fresh search landed (source {source} to {}, request {before} to {}, landed {}, searching {})",
        library.get_source_epoch(), library.get_local_search_request(), harness_support::search_landed(),
        library.get_searching(),
    ))
}

/// Checks the header's accessible button after the panel has closed.
fn require_clear_filter_header(op: &mut dyn Operator) -> Result<(), String> {
    let inactive = op.find(Control::named("Filters").role(AccessibleRole::Button)).len();
    let active = op.find(Control::named("Filters (A Filter Is On)").role(AccessibleRole::Button)).len();
    if inactive == 1 && active == 0 {
        return Ok(());
    }
    Err(format!(
        "the Filters header must show one inactive button and no active button (inactive {inactive}, active {active})",
    ))
}

/// Clears every filter and the search box, as the lesson "Filter and Sort the Library" asks:
/// Reset Filters in the panel, All Shapes, All Gears and an empty search box.
///
/// # Errors
///
/// A control cannot be pressed, a fresh search does not land, or something still narrows the list.
pub fn put_filters_back(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let library = ui.global::<LibraryModel>();
    open_filters(op)?;
    scroll::reveal(op, RESET, PANEL_BODY)?;
    op.wait_for("a search was still pending before Reset Filters", &mut || {
        !library.get_searching()
            && library.get_local_search_request() == harness_support::search_landed()
    })?;
    let source = library.get_source_epoch();
    let before = library.get_local_search_request();
    op.press(RESET)?;
    op.pause(Pause::Menu)?;
    wait_for_filter_search(op, &library, source, before, "Reset Filters")?;
    if !full_panel_ranges(&library) {
        return Err("Reset Filters did not restore the full panel ranges".into());
    }
    close_filters(op)?;
    require_clear_filter_header(op)?;

    if !library.get_search_text().is_empty() {
        let before = library.get_local_search_request();
        op.press(Control::named("Clear the Search"))?;
        wait_for_filter_search(op, &library, source, before, "Clear the Search")?;
    }
    for (label, current) in [
        ("Shape Filter", library.get_selected_shape_index()),
        ("Gear Filter", library.get_selected_gear_index()),
    ] {
        if current > 0 {
            let before = library.get_local_search_request();
            choose(op, label, current, 0)?;
            wait_for_filter_search(op, &library, source, before, label)?;
        }
    }
    if !(library.get_search_text().is_empty()
        && library.get_selected_shape_index() == 0
        && library.get_selected_gear_index() == 0
        && full_panel_ranges(&library)
        && library.get_matched_count() == library.get_total_count()
        && library.get_source_epoch() == source
        && !library.get_searching()
        && library.get_local_search_request() == harness_support::search_landed())
    {
        return Err(format!(
            "the filters did not all clear: {} of {} designs match, shape position {}, gear position {}",
            library.get_matched_count(), library.get_total_count(),
            library.get_selected_shape_index(), library.get_selected_gear_index(),
        ));
    }
    require_clear_filter_header(op)?;
    op.pause(Pause::Result)
}
