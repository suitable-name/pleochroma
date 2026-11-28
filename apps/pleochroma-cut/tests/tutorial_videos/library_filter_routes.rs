//! Visible slider and popup routes for the catalogue filter lessons.

use super::library_search_query::shortening_query;
use crate::{director::Film, pacing, targets};
use pleochroma_cut::LibraryModel;
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The accessible label of the slider whose handle sets the lowest Refractive Index to keep.
const RI_LOWEST: &str = "Refractive Index, lowest value to keep";

/// The accessible label of the slider whose handle sets the highest Refractive Index to keep.
const RI_HIGHEST: &str = "Refractive Index, highest value to keep";

/// The handle of the Refractive Index slider a recording drags, and where to.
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

/// Chooses the handle of the Refractive Index slider to drag so that the listed designs stay
/// listed: the lowest-value handle goes up into the room below the lowest index in the list, or
/// the highest-value handle comes down into the room above the highest one, whichever room is
/// larger. The drag covers a fifth of the slider at most and half the room at most. Without an
/// index in the list, or without room on either side, the lowest-value handle goes up by a fifth
/// and the caller eases it back.
fn ri_drag(library: &LibraryModel<'_>) -> Result<RiDrag, String> {
    let (lower, upper) = (library.get_ri_bounds_min(), library.get_ri_bounds_max());
    let span = upper - lower;
    if !span.is_finite() || span <= f32::EPSILON {
        return Err(format!(
            "Refractive Index slider has degenerate bounds {lower}..{upper}"
        ));
    }
    let (old_min, old_max) = (library.get_ri_filter_min(), library.get_ri_filter_max());
    let listed: Vec<f32> = library
        .get_diagram_list()
        .iter()
        .filter_map(|row| row.ri.trim().parse::<f32>().ok())
        .filter(|index| index.is_finite())
        .collect();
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

impl Film<'_> {
    /// Step "Type in the search box": types the shortest start of the first listed title that
    /// leaves a shorter list (not "PC ", which every design of the fixture library starts with),
    /// then waits for the list to settle on it.
    pub(super) fn film_library_search(&mut self) -> Result<(), String> {
        let library = self.ui.global::<LibraryModel>();
        let listed = library.get_diagram_list();
        let first = listed
            .row_data(0)
            .ok_or("Library search has no listed design")?;
        let rows: Vec<(String, String)> = listed
            .iter()
            .map(|row| (row.title.to_string(), row.designer.to_string()))
            .collect();
        let before_matched_count = library.get_matched_count();
        let query = shortening_query(first.title.as_str(), &rows).ok_or_else(|| {
            format!(
                "no start of {:?} leaves a shorter list than the {} listed designs",
                first.title,
                rows.len()
            )
        })?;
        let field = targets::text_input(&self.view(), "Search the Library")
            .ok_or("Library search input is missing")?;
        self.click_and_type(&field, &query)?;
        crate::debug_log::debug_check("search text", &query, &library.get_search_text());
        if library.get_search_text().as_str() != query {
            return Err("Library search text did not read back as typed".into());
        }
        // Settled: the list is the filtered one (shorter, first row matching) and the header's
        // count has dropped with it.
        if !pacing::wait_real(pacing::STEP_TIMEOUT, || {
            let rows = library.get_diagram_list();
            let first_matches = rows.row_data(0).is_some_and(|row| {
                row.title
                    .to_string()
                    .to_lowercase()
                    .contains(&query.to_lowercase())
            });
            first_matches
                && rows.row_count() > 0
                && library.get_matched_count() > 0
                && library.get_matched_count() < before_matched_count
        }) {
            return Err(format!(
                "Library search {query:?} text changed but filtered results did not settle: matched={}, rows={}",
                library.get_matched_count(),
                library.get_diagram_list().row_count()
            ));
        }
        Ok(())
    }

    /// Step "Clear it": the cross of the search box, then the whole catalogue is back.
    pub(super) fn film_library_search_cleared(&mut self) -> Result<(), String> {
        let library = self.ui.global::<LibraryModel>();
        let original_first = library
            .get_diagram_list()
            .row_data(0)
            .ok_or("Library list is empty before Clear Search")?
            .title
            .to_string();
        let total_count = library.get_total_count();
        let clear = targets::run_label(&self.view(), "Clear Search")
            .ok_or("Clear Search button is missing")?;
        self.click_and_invoke(&clear)?;
        if !library.get_search_text().is_empty() {
            return Err("Clear Search did not empty the search box".into());
        }
        if !pacing::wait_real(pacing::STEP_TIMEOUT, || {
            let rows = library.get_diagram_list();
            library.get_matched_count() == total_count
                && rows.row_count() > 0
                && rows
                    .row_data(0)
                    .is_some_and(|row| row.title.as_str() == original_first.as_str())
        }) {
            return Err(format!(
                "Clear Search text emptied but the full catalog did not settle: matched={}, total={}, rows={}",
                library.get_matched_count(),
                total_count,
                library.get_diagram_list().row_count()
            ));
        }
        Ok(())
    }

    /// Step "Pick a shape": opens the Shape Filter and picks a shape that at least one design of
    /// the open library has, so the lists of the next steps are not empty. The shapes the listed
    /// designs show are tried first, then the rest in the order of the list. A shape that leaves
    /// no design is passed over with the combo's own keys; when no shape matches, the error names
    /// every shape tried and the count of designs.
    pub(super) fn film_library_shape_filter(&mut self) -> Result<(), String> {
        let library = self.ui.global::<LibraryModel>();
        let options: Vec<String> = library
            .get_shape_options()
            .iter()
            .map(String::from)
            .collect();
        if options.len() < 2 {
            return Err("Shape Filter has no non-default option".into());
        }
        let designs = library.get_total_count();
        // The count before any shape is picked: the list query runs on a worker after a
        // debounce, and until it lands the count is still this one.
        let mut before = library.get_matched_count();
        // The shapes the listed designs show are tried first, so the recording picks a shape that
        // matches at once instead of walking the list from its top.
        let listed: Vec<String> = library
            .get_diagram_list()
            .iter()
            .map(|row| row.shape.to_string())
            .filter(|shape| !shape.is_empty())
            .collect();
        let mut order: Vec<usize> = (1..options.len()).collect();
        order.sort_by_key(|&position| !listed.contains(&options[position]));
        for wanted in order {
            let combo = targets::role_label(
                &self.view(),
                "Shape Filter",
                uiprobe::AccessibleRole::Combobox,
                None,
            )
            .ok_or("Shape Filter combo is missing")?;
            self.click_and_invoke(&combo)?;
            // Up to the top of the list, then down to the wanted shape: the same keys whether the
            // list opens on the current choice or on its first entry.
            let current = usize::try_from(library.get_selected_shape_index()).unwrap_or(0);
            for _ in 0..current {
                self.rec
                    .press_keys(self.ui.window(), "Up")
                    .map_err(|e| format!("Shape Up: {e:?}"))?;
            }
            for _ in 0..wanted {
                self.rec
                    .press_keys(self.ui.window(), "Down")
                    .map_err(|e| format!("Shape Down: {e:?}"))?;
            }
            self.rec
                .press_keys(self.ui.window(), "Return")
                .map_err(|e| format!("Shape Return: {e:?}"))?;
            let index = usize::try_from(library.get_selected_shape_index()).unwrap_or(0);
            if index != wanted {
                return Err(format!(
                    "Shape Filter did not select {:?} (list position {wanted}); it reads position {index}",
                    options[wanted]
                ));
            }
            // A count that moved is the count of this shape. One that did not move in three
            // seconds is taken as it is (a library in which every design has this shape).
            let _ = pacing::wait_real(Duration::from_secs(3), || {
                library.get_matched_count() != before
            });
            before = library.get_matched_count();
            if before > 0 {
                crate::debug_log::debug_check_with(
                    "shape filter: a shape at least one design has",
                    &"at least 1 matched design",
                    &format!(
                        "{:?}: {} matched",
                        options[wanted],
                        library.get_matched_count()
                    ),
                    true,
                );
                return Ok(());
            }
        }
        Err(format!(
            "no shape of the Shape Filter ({}) matches any of the {designs} designs of the open library",
            options[1..].join(", ")
        ))
    }

    /// Step "Range filters": opens the Advanced Filters panel, drags one handle of the Refractive
    /// Index slider ([`ri_drag`] chooses it so that the listed designs stay listed) and closes the
    /// panel with a click outside it.
    pub(super) fn film_library_ri_filter(&mut self) -> Result<(), String> {
        let filters =
            targets::run_label_start(&self.view(), "Filters").ok_or("Filters button is missing")?;
        self.click_and_invoke(&filters)?;
        self.hold(pacing::MENU_HOLD)?;
        let library = self.ui.global::<LibraryModel>();
        let drag = ri_drag(&library)?;
        let (lower, upper) = (library.get_ri_bounds_min(), library.get_ri_bounds_max());
        crate::debug_log::debug_check_with(
            "Refractive Index handle to drag",
            &"a handle with room beside the listed designs",
            &format!("{:?} from {} to {}", drag.label, drag.old, drag.target),
            true,
        );
        let popup = crate::popup_geometry::PopupGeometry::find(self.ui, "FilterPanel")?;
        let slider = popup.control(self.ui, drag.label, uiprobe::AccessibleRole::Slider)?;
        let handle = slider
            .handle
            .as_ref()
            .ok_or("Refractive Index slider has no accessible element handle")?;
        let view = self.view();
        let thumbs: Vec<_> = handle
            .query_descendants()
            .match_id("Slider::thumb")
            .find_all()
            .iter()
            .map(targets::Spot::of)
            .map(|spot| popup.map_spot(spot))
            .filter(|spot| spot.usable(view.size))
            .collect();
        if thumbs.len() != 1 || slider.w <= thumbs[0].w {
            return Err(format!(
                "Refractive Index slider {:?} has {} usable thumbs or no usable track",
                drag.label,
                thumbs.len()
            ));
        }
        let thumb = thumbs[0].clone();
        let start = thumb.center();
        let along = (drag.target - lower) / (upper - lower);
        let end = (
            (slider.w - thumb.w).mul_add(along, slider.x + thumb.w / 2.0),
            start.1,
        );
        // How many designs matched before the drag, so a later failure says which step emptied
        // the list: the shape of step 1 or this drag.
        let matched_before_drag = library.get_matched_count();
        self.gesture(start, end, None, false, false)?;
        let changed = drag.value(&library);
        if (changed - drag.old).abs() < f32::EPSILON
            || changed < lower
            || changed > upper
            || library.get_ri_filter_min() > library.get_ri_filter_max()
        {
            return Err(format!(
                "Refractive Index drag of {:?} did not commit within bounds: old={}, new={changed}, kept {}..{}, allowed {lower}..{upper}",
                drag.label,
                drag.old,
                library.get_ri_filter_min(),
                library.get_ri_filter_max()
            ));
        }
        // The next step sorts the list that is left, so some designs have to match: when the
        // handle was dragged past every design's index, it is pulled back, half way each time.
        let mut at = end.0;
        for _ in 0..4 {
            if pacing::wait_real(Duration::from_secs(3), || library.get_matched_count() > 0) {
                break;
            }
            let back = f32::midpoint(at, start.0);
            self.gesture((at, start.1), (back, start.1), None, false, false)?;
            at = back;
        }
        if library.get_matched_count() == 0 {
            return Err(format!(
                "the Refractive Index filter matched no design even after being eased back: {matched_before_drag} of {} designs matched before the drag ({:?} from {} to {changed}, allowed {lower}..{upper})",
                library.get_total_count(),
                drag.label,
                drag.old
            ));
        }
        self.hold(Duration::from_secs(1))?;
        self.close_library_filters_outside_popup()
    }

    pub(super) fn close_library_filters_outside_popup(&mut self) -> Result<(), String> {
        let view = self.view();
        let header = view
            .root
            .query_descendants()
            .match_inherits("HeaderToolbar")
            .find_first()
            .map(|element| targets::Spot::of(&element))
            .ok_or("HeaderToolbar is missing while Filters is open")?;
        let popup = crate::popup_geometry::PopupGeometry::find(self.ui, "FilterPanel")?.bounds();
        let candidates = [
            (header.x + 12.0, header.y + header.h / 2.0),
            (header.x + header.w - 12.0, header.y + header.h / 2.0),
        ];
        let (x, y) = candidates
            .into_iter()
            .find(|(x, y)| {
                *x >= header.x
                    && *x <= header.x + header.w
                    && *y >= header.y
                    && *y <= header.y + header.h
                    && !(*x >= popup.x
                        && *x <= popup.x + popup.w
                        && *y >= popup.y
                        && *y <= popup.y + popup.h)
            })
            .ok_or("no HeaderToolbar point is outside the Advanced Filters panel")?;
        self.rec
            .click_at(self.ui.window(), (x, y), (0.0, 0.0))
            .map_err(|error| format!("click outside Advanced Filters: {error:?}"))?;
        self.cursor = (x, y);
        if !pacing::wait_real(pacing::STEP_TIMEOUT, || {
            crate::popup_geometry::PopupGeometry::find(self.ui, "FilterPanel").is_err()
                || targets::run_label_start(&self.view(), "Advanced Filters").is_none()
        }) {
            return Err("outside click did not close Advanced Filters".into());
        }
        Ok(())
    }
}
