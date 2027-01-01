//! Scenarios of the three views of the Optimize tab: a run that is started or that lands shows
//! the Search view, whichever view was up.

use super::{
    super::{
        Scenario,
        design_helpers::TALL_INSPECTOR,
        editor::{Card, show_edit_tab, template_design},
        existing_install,
        stone_preview::{
            configure_one_candidate, has_one_current_optimize_candidate, wait_for_optimize,
            wait_for_optimize_report,
        },
    },
    open_staged, pop_out,
};
use crate::support::{Ctx, WindowView, app::pump, driving};
use pleochroma_cut::{
    CommandModel, EditorModel, MainWindow, OptimizeModel, PathsModel, TuneModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_editor::guide::InspectorTab;
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The window that holds the whole Optimize tab.
const TALL: (u32, u32) = (1366, 3200);
/// The longest wait for a search to end or to report.
const SEARCH_WAIT: Duration = Duration::from_mins(20);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "optimize_shows_its_search_view_from_every_view",
            seed: existing_install,
            run: search_view_from_every_view,
        },
        Scenario {
            name: "search_pressed_beside_the_pop_out_window_stays_the_view",
            seed: existing_install,
            run: search_stays_beside_the_window,
        },
    ]
}

/// Whether the inspector shows a control or text labelled `label`.
fn inspector_shows(ctx: &Ctx<'_>, label: &str) -> bool {
    let view = ctx.app.main_view();
    let inspector = view
        .root
        .query_descendants()
        .match_inherits("EditorInspector")
        .find_first();
    inspector.is_some_and(|root| {
        WindowView::subtree("EditorInspector", root, view.size).has(label)
    })
}

/// Unfolds the inspector on the Optimize tab, tall enough for all of it.
fn show_optimize_tab(ctx: &Ctx<'_>, ui: &MainWindow) {
    ctx.app.set_size(TALL.0, TALL.1);
    let editor = ui.global::<EditorModel>();
    editor.set_inspector_tab(InspectorTab::Optimize.index());
    editor.set_inspector_collapsed(false);
    editor.set_inspector_height(TALL_INSPECTOR);
    pump(400);
}

/// Presses the segment `label` of the Optimize tab; `false` after a finding.
fn press_segment(ctx: &mut Ctx<'_>, label: &str) -> bool {
    let segment = Control::named(label).inside_component("EditorInspector");
    match driving::press(ctx.app, segment) {
        Ok(credit) => {
            let ui = ctx.app.ui();
            let paths = ui.global::<PathsModel>().get_active();
            let tune = ui.global::<TuneModel>().get_chosen();
            let up = match label {
                "Paths" => paths,
                "Tune" => tune,
                _ => !paths && !tune,
            };
            credit.judge(up);
            ctx.expect(
                up,
                "optimize-segment",
                format!("the segment {label:?} did not bring its view"),
            )
        }
        Err(why) => ctx.expect(false, "optimize-segment", why),
    }
}

/// Starts Optimize by its command, sees its Cancel on screen, then cancels.
fn run_shows_cancel(ctx: &mut Ctx<'_>, ui: &MainWindow, from: &str) -> bool {
    let editor = ui.global::<EditorModel>();
    // The held report keeps the run going, however fast the search is.
    let hold = harness_support::OPTIMIZE_LANDINGS.hold_next();
    ui.global::<CommandModel>()
        .invoke_run("solve.optimize".into());
    pump(200);
    let running = editor.get_optimize_running();
    let cancel = inspector_shows(ctx, "Cancel");
    let shown = ctx.expect(
        running && cancel,
        "optimize-run-shows",
        format!("started from {from}: running {running}, Cancel in the inspector {cancel}"),
    );
    editor.invoke_optimize_cancel();
    hold.release();
    let phase = format!("the cancelled search from {from} ends");
    if !wait_for_optimize(ctx, ui, &phase, SEARCH_WAIT) {
        return false;
    }
    pump(300);
    shown
}

fn search_view_from_every_view(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    if !ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(60),
        || !editor.get_solve_running(),
    ) {
        return;
    }
    show_optimize_tab(ctx, &ui);
    if !ctx.expect(
        editor.get_optimize_available(),
        "optimize-available",
        "the template design cannot be optimized",
    ) {
        return;
    }
    configure_one_candidate(&ui);
    for from in ["Paths", "Tune"] {
        if !press_segment(ctx, from) || !run_shows_cancel(ctx, &ui, from) {
            return;
        }
    }

    let hold = harness_support::OPTIMIZE_LANDINGS.hold_next();
    ui.global::<CommandModel>()
        .invoke_run("solve.optimize".into());
    if !wait_for_optimize_report(ctx, &ui, &hold, "the report from Search waits", SEARCH_WAIT) {
        return;
    }
    if !press_segment(ctx, "Paths") {
        return;
    }
    hold.release();
    if !wait_for_optimize(ctx, &ui, "the held Search result lands", Duration::from_secs(60)) {
        return;
    }
    pump(500);
    let rows = ui.global::<OptimizeModel>().get_candidate_rows().row_count();
    let apply = inspector_shows(ctx, "Apply This Candidate");
    let paths = ui.global::<PathsModel>().get_active();
    let tune = ui.global::<TuneModel>().get_chosen();
    ctx.expect(
        hold.kept() == [true] && has_one_current_optimize_candidate(&ui) && apply && !paths && !tune,
        "optimize-landing-shows",
        format!(
            "kept {:?}, {rows} candidate(s), status {:?}, Apply shown {apply}, Paths {paths}, Tune {tune}",
            hold.kept(), editor.get_optimize_status(),
        ),
    );
    ctx.check_health("Optimize run from the Paths view");
}

fn search_stays_beside_the_window(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    show_optimize_tab(ctx, &ui);
    if !press_segment(ctx, "Paths") {
        return;
    }
    let Some(window) = pop_out(ctx, &ui) else {
        return;
    };
    if !press_segment(ctx, "Search") {
        return;
    }
    window.global::<PathsModel>().invoke_select(1);
    pump(300);
    let main = ui.global::<PathsModel>();
    ctx.expect(
        !main.get_active() && main.get_selected() == 1,
        "paths-window-pick-after-search",
        format!(
            "after the pick: Paths {}, selected {}",
            main.get_active(),
            main.get_selected()
        ),
    );
    ctx.check_health("Search beside the Paths window");
}
