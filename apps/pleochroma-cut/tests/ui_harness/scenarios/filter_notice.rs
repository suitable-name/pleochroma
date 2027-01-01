//! Scenario: the notice of the filter panel on designs excluded from a tilt-performance filter.

use super::{Scenario, dialogs::press_last_or_report, existing_install};
use crate::support::{
    Ctx, HarnessApp,
    app::{DEFAULT_SIZE, pump},
    library_designs,
};
use pleochroma_cut::{BatchModel, LibraryModel, PerformanceFilterRow, harness_support};
use pleochroma_vault::{
    db::sqlite::Database,
    model::tilt_curves::{
        AxisTiltCurves, TILT_CURVE_AXIS_COUNT, TILT_CURVE_POINTS_PER_AXIS, TILT_FIGURE_MODEL,
        TiltPerformanceCurves,
    },
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "the_excluded_notice_covers_outdated_curves",
        seed: existing_install,
        run: the_excluded_notice_covers_outdated_curves,
    }]
}

/// Stores flat curves of figure model `model` for every id of `ids` through a second
/// connection to the app's library. `false` when a write was refused.
fn store_curves(ids: &[i64], model: u32) -> bool {
    let Ok(library) = Database::new(harness_support::database_path().to_str()) else {
        return false;
    };
    let flat = [30.0; TILT_CURVE_POINTS_PER_AXIS];
    let curves = TiltPerformanceCurves {
        axes: [AxisTiltCurves {
            brilliance_pct: flat,
            extinction_pct: flat,
            windowing_pct: flat,
        }; TILT_CURVE_AXIS_COUNT],
    };
    ids.iter().all(|&id| {
        library.entry_updated_at(id).is_ok_and(|revision| {
            matches!(
                library.save_tilt_curves(id, &curves, 1, "harness", model, revision),
                Ok(true)
            )
        })
    })
}

/// Tall enough for the whole filter panel: its height follows the window's, and what its body
/// has scrolled out of view is not among the elements.
const PANEL_WINDOW_HEIGHT: u32 = 2000;

/// The accessible labels of the window's text elements.
fn texts(app: &HarnessApp) -> Vec<String> {
    app.main_view()
        .elements()
        .into_iter()
        .filter(|element| element.accessible_role() == Some(AccessibleRole::Text))
        .filter_map(|element| element.accessible_label())
        .map(String::from)
        .collect()
}

/// With a tilt filter set and one design whose curves are of an older figure model (all
/// others current, and all of them passing), the notice counts one design without current
/// curves and the button's hint names curves that are out of date. Fails when the search takes
/// the older row for current, or the texts speak of missing curves only.
fn the_excluded_notice_covers_outdated_curves(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let batch = ui.global::<BatchModel>();
    if batch.get_preview_visible() {
        batch.invoke_preview_dismiss_offer();
        pump(150);
    }
    let library = ui.global::<LibraryModel>();
    let ids: Vec<i64> = library
        .get_diagram_list()
        .iter()
        .map(|row| i64::from(row.id))
        .collect();
    let Some((&older, current)) = ids.split_first() else {
        ctx.expect(false, "library-rows", "the library list is empty");
        return;
    };
    let stored = store_curves(current, TILT_FIGURE_MODEL) && store_curves(&[older], 1);
    if !ctx.expect(stored, "seed-curves", "the tilt curves could not be stored") {
        return;
    }
    // Windowing at most 100 %: every design with current curves passes.
    library.invoke_performance_filter_add(PerformanceFilterRow {
        metric_index: 2,
        bound_index: 0,
        threshold_pct: 100.0,
        tilt_radius_deg: 45.0,
        aggregate_index: 0,
    });
    library.invoke_filters_changed();
    if !ctx.wait_for("one design is excluded", Duration::from_secs(10), || {
        library.get_performance_excluded_count() == 1
    }) {
        return;
    }
    ctx.app.set_size(DEFAULT_SIZE.0, PANEL_WINDOW_HEIGHT);
    pump(150);
    let Some(filters) = press_last_or_report(
        ctx,
        &["Filters (A Filter Is On)", "Filters"],
        "filters-button",
    ) else {
        return;
    };
    pump(300);
    let sentence = "1 design has no current tilt curves, so it can't be tested against these \
                    filters and is excluded.";
    let shown = texts(ctx.app);
    let drawn = ctx.app.main_view().has("Advanced Filters");
    filters.judge(ctx.expect(
        shown.iter().any(|text| text == sentence),
        "excluded-notice",
        format!(
            "the notice does not read {sentence:?}; the panel is drawn: {drawn}; texts about curves: {:?}",
            shown
                .iter()
                .filter(|text| text.contains("tilt curves"))
                .collect::<Vec<_>>()
        ),
    ));
    let hinted = ctx.app.main_view().elements().into_iter().any(|element| {
        element.accessible_label().as_deref() == Some("Compute Missing Tilt Curves")
            && element
                .accessible_description()
                .is_some_and(|hint| hint.contains("curves are out of date"))
    });
    ctx.expect(
        hinted,
        "excluded-notice-button",
        "the button's hint does not name curves that are out of date",
    );
    ctx.check_health("excluded notice");
}
