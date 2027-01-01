//! Scenarios: the snapshot compare window (opens, solves both sides, sweeps, closes, and is
//! released with the host's state), and what each refused opening leaves on screen.

use super::{
    Scenario, dialogs,
    editor::{Card, template_design},
    existing_install,
    secondary_windows::wait_open,
    design_helpers::{ANGLE_FIELD, open_tier_form, set_angle_text},
    variants_late,
};
use crate::support::{
    Ctx, HarnessApp, SecondaryWindow,
    app::pump,
    driving,
    effects::Credit,
};
use pleochroma_cut::{
    CompareModel, EditorModel, ParametersModel, RetargetModel, SettingsModel, VariantsModel,
    harness_support,
};
use slint::{ComponentHandle, platform::PointerEventButton};
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle};

mod follow;
mod settlement;
mod sides;
mod texts;
mod waits;

use waits::pane_shown;
pub(super) use waits::{comparison_shown, open_snapshot_compare, wait_for_comparison};

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut list = vec![
        Scenario {
            name: "compare_window",
            seed: existing_install,
            run: compare_window,
        },
        Scenario {
            name: "both_comparisons_stay_open",
            seed: existing_install,
            run: both_comparisons_stay_open,
        },
        Scenario {
            name: "compare_refused_solve_thread_says_so_and_retries",
            seed: existing_install,
            run: refused_solve_thread,
        },
        Scenario {
            name: "the_retarget_pane_is_open_while_it_shows_a_comparison",
            seed: existing_install,
            run: the_retarget_pane_is_open_while_it_shows_a_comparison,
        },
        Scenario {
            name: "compare_window_is_released_without_a_cycle",
            seed: existing_install,
            run: compare_window_is_released,
        },
        Scenario {
            name: "compare_draws_again_on_a_new_backdrop",
            seed: existing_install,
            run: compare_draws_again_on_a_new_backdrop,
        },
        Scenario {
            name: "a_refused_reference_leaves_the_picker_on_the_shown_one",
            seed: existing_install,
            run: a_refused_reference_leaves_the_picker_on_the_shown_one,
        },
        Scenario {
            name: "a_landed_comparison_leaves_a_typed_text_alone",
            seed: existing_install,
            run: a_landed_comparison_leaves_a_typed_text_alone,
        },
        Scenario {
            name: "a_refused_optimize_comparison_says_why",
            seed: existing_install,
            run: a_refused_optimize_comparison_says_why,
        },
        Scenario {
            name: "a_refused_retarget_refresh_says_why_in_its_pane",
            seed: existing_install,
            run: a_refused_retarget_refresh_says_why_in_its_pane,
        },
        Scenario {
            name: "a_compare_window_that_cannot_open_says_so_and_costs_nothing",
            seed: existing_install,
            run: a_compare_window_that_cannot_open_says_so_and_costs_nothing,
        },
    ];
    list.extend(follow::scenarios());
    list.extend(sides::scenarios());
    list.extend(texts::scenarios());
    list
}

/// The Angle field of the Tier form.
fn angle_field(app: &HarnessApp) -> Option<ElementHandle> {
    app.main_view()
        .by_label("Angle in Degrees")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
}

/// Gives the Angle field the keyboard. Returns whether it was found.
fn focus_angle_field(app: &HarnessApp) -> bool {
    angle_field(app).is_some_and(|field| {
        field.mock_single_click(PointerEventButton::Left);
        pump(150);
        true
    })
}

fn design_angle() -> Option<f64> {
    harness_support::editor_design().and_then(|design| design.tiers.first().map(|t| t.angle_deg))
}

const REFUSED_ANGLE: &str = "Angle 95.00\u{b0} exceeds 90\u{b0} -- angles are measured from the \
                             girdle plane, so no crown or pavilion facet can be steeper than that.";

/// A text the angle field cannot apply stops "Compare Against", and the picker goes back.
fn a_refused_reference_leaves_the_picker_on_the_shown_one(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    ctx.wait_for("the template is solved", Duration::from_secs(60), || {
        !editor.get_solve_running()
    });
    editor.invoke_optimize(
        editor.get_optimize_weight_windowing(),
        editor.get_optimize_weight_extinction(),
        editor.get_optimize_weight_tilt_brilliance(),
        editor.get_optimize_weight_yield(),
        editor.get_optimize_weight_tone(),
    );
    ctx.wait_for("Optimize ends", Duration::from_mins(20), || {
        !editor.get_optimize_running()
    });
    let main = ui.global::<CompareModel>();
    main.invoke_open_optimize();
    pump(300);
    if !ctx.expect(
        main.get_optimizer_inline_open(),
        "optimize-compare-opens",
        "the Optimize comparison did not open",
    ) {
        return;
    }
    let labels = (main.get_before_label(), main.get_after_label());
    let mark = harness_support::message_mark();
    let typed = focus_angle_field(ctx.app) && set_angle_text(ctx.app, "95");
    pump(150);
    main.set_reference_index(1);
    main.invoke_reference_changed(1);
    pump(300);
    // The refused settle names the field its error stands under.
    let marked = editor.get_tier_form_error_field().as_str() == "angle";
    ctx.expect(
        typed
            && main.get_reference_index() == 0
            && (main.get_before_label(), main.get_after_label()) == labels
            && marked,
        "reference-refused",
        format!(
            "index {}, the field reads {:?}",
            main.get_reference_index(),
            driving::field_text(ctx.app, ANGLE_FIELD)
        ),
    );
    expect_main_error(ctx, mark, REFUSED_ANGLE);
    ctx.check_health("a refused reference");
}

/// The designs of a variants comparison arrive while the cutter types: nothing is applied.
fn a_landed_comparison_leaves_a_typed_text_alone(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let variants = ui.global::<VariantsModel>();
    editor.set_inspector_tab(4);
    variants.set_view(1);
    variants.invoke_refresh();
    pump(300);
    let saved = variants_late::save(&ui, "One")
        && dialogs::nudge_first_tier(&ui)
        && variants_late::save(&ui, "Two");
    if !ctx.expect(saved, "variants-saved", "the variants were not saved") {
        return;
    }
    editor.set_inspector_tab(0);
    pump(300);
    for (first, second, text) in [(0, 1, "4"), (1, 2, "x")] {
        let angle = design_angle();
        let focused = focus_angle_field(ctx.app);
        variants.set_compare_first(first);
        variants.set_compare_second(second);
        variants.invoke_compare_pictures();
        let typed = focused && set_angle_text(ctx.app, text);
        let opened = wait_open(SecondaryWindow::Compare, true, 30);
        ctx.expect(
            typed
                && opened
                && design_angle() == angle
                && driving::field_text(ctx.app, ANGLE_FIELD).as_deref() == Some(text),
            "landing-leaves-typed-text",
            format!(
                "typed {typed}, opened {opened}, the field reads {:?}",
                driving::field_text(ctx.app, ANGLE_FIELD)
            ),
        );
        close_compare();
    }
    ctx.check_health("a comparison that lands over typed text");
}

/// Closes the compare window if it is open.
fn close_compare() {
    if let Some(window) = harness_support::compare_window() {
        window.global::<CompareModel>().invoke_close();
    }
    pump(400);
}

/// "Compare..." without a result says why in a warning, and no pane stays.
fn a_refused_optimize_comparison_says_why(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let main = ui.global::<CompareModel>();
    let mark = harness_support::message_mark();
    main.invoke_open_optimize();
    pump(300);
    ctx.expect_message(mark, "warning", "No Optimize result to compare yet.");
    ctx.expect(
        !main.get_optimizer_inline_open() && main.get_status().is_empty(),
        "optimize-refused-pane",
        format!("status {:?}", main.get_status()),
    );
    ctx.check_health("a refused Optimize comparison");
}

/// A Retarget refresh that cannot be built empties the pane and says why in its status line.
fn a_refused_retarget_refresh_says_why_in_its_pane(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let retarget = ui.global::<RetargetModel>();
    retarget.invoke_open();
    let main = ui.global::<CompareModel>();
    ctx.wait_for(
        "the pane has its pictures",
        Duration::from_secs(60),
        || retarget.get_validity_state() != 1 && pane_shown(&main),
    );
    retarget.set_mode_index(1);
    retarget.set_selected_candidate(0);
    let mark = harness_support::message_mark();
    main.invoke_open_retarget_embedded();
    pump(300);
    ctx.expect(
        !main.get_is_open()
            && main.get_before_image().size().width == 0
            && main.get_status().as_str() == "There is no change to compare yet."
            && harness_support::messages_since(mark).is_empty(),
        "retarget-refused-pane",
        format!("status {:?}", main.get_status()),
    );
    retarget.invoke_close();
    pump(400);
    ctx.check_health("a refused Retarget refresh");
}

const COMPARE_REFUSED: &str =
    "The Compare window could not be opened: refused by the UI harness.";

/// Claims one intentional refusal from the main window after it actually arrives.
fn expect_main_error(ctx: &mut Ctx<'_>, mark: usize, sentence: &str) -> bool {
    let found = ctx.wait_for(sentence, Duration::from_secs(5), || {
        harness_support::message_after(mark, "error", sentence)
            .is_some_and(|message| message.window == "MainWindow" && message.text == sentence)
    });
    found && ctx.expect_message(mark, "error", sentence)
}

/// "Compare Visually..." with a window the system refuses: said once, nothing lost, the next
/// press opens it. Taken for the first opening and with a window that shows a comparison.
fn a_compare_window_that_cannot_open_says_so_and_costs_nothing(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.invoke_snapshot_design();
    ctx.wait_for("a Baseline is held", Duration::from_secs(15), || {
        editor.get_has_snapshot()
    });
    let main = ui.global::<CompareModel>();

    let fault = harness_support::refuse_next_window("CompareWindow");
    let mark = harness_support::message_mark();
    main.invoke_open_snapshot();
    let told = expect_main_error(ctx, mark, COMPARE_REFUSED);
    ctx.expect(
        fault.reached()
            && told
            && !harness_support::is_window_open(SecondaryWindow::Compare),
        "first-opening-refused",
        "a refused first opening was not told, or left a window",
    );
    main.invoke_open_snapshot();
    if !ctx.expect(
        wait_open(SecondaryWindow::Compare, true, 10),
        "compare-opens",
        "the next press did not open the compare window",
    ) {
        return;
    }
    let Some(window) = harness_support::compare_window() else {
        ctx.expect(false, "compare-window", "no compare window to read");
        return;
    };
    let model = window.global::<CompareModel>();
    ctx.wait_for(
        "the window has its pictures",
        Duration::from_secs(60),
        || model.get_after_image().size().width > 0,
    );
    let shown = (model.get_status(), model.get_after_image().size());

    let fault = harness_support::refuse_next_window("CompareWindow");
    let mark = harness_support::message_mark();
    main.invoke_open_snapshot();
    let told = expect_main_error(ctx, mark, COMPARE_REFUSED);
    ctx.expect(
        fault.reached()
            && told
            && (model.get_status(), model.get_after_image().size()) == shown,
        "later-opening-refused",
        format!("status {:?}", model.get_status()),
    );
    close_compare();
    ctx.check_health("a refused compare window");
}

/// `is_open` of the main window's `CompareModel` is true while the Retarget dialog's pane
/// shows a comparison and false once the dialog is closed, also while the Baseline comparison
/// is open in its own window.
fn the_retarget_pane_is_open_while_it_shows_a_comparison(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ui.global::<EditorModel>().invoke_snapshot_design();
    ctx.wait_for("a Baseline is held", Duration::from_secs(15), || {
        ui.global::<EditorModel>().get_has_snapshot()
    });
    let retarget = ui.global::<RetargetModel>();
    retarget.invoke_open();
    let main = ui.global::<CompareModel>();
    ctx.wait_for(
        "the pane has its pictures",
        Duration::from_secs(60),
        || retarget.get_validity_state() != 1 && pane_shown(&main),
    );
    if !ctx.expect(
        main.get_is_open(),
        "retarget-pane-open",
        "the Retarget pane shows no comparison",
    ) {
        return;
    }
    main.invoke_open_snapshot();
    if !ctx.expect(
        wait_open(SecondaryWindow::Compare, true, 10),
        "compare-opens",
        "the snapshot compare window did not open",
    ) {
        return;
    }
    retarget.invoke_close();
    pump(400);
    ctx.expect(
        !main.get_is_open(),
        "retarget-pane-closed",
        "the main window still says its pane shows a comparison",
    );
    ctx.expect(
        harness_support::compare_window()
            .is_some_and(|window| window.global::<CompareModel>().get_is_open()),
        "compare-window-open",
        "the compare window does not say it shows a comparison",
    );
}

/// The Baseline comparison in its window and the Retarget comparison in the main window are
/// independent: opening, checking and closing the second leaves the first as it is.
fn both_comparisons_stay_open(ctx: &mut Ctx<'_>) {
    use harness_support::{CompareSurface, is_window_open, settled_compare_view};
    use pleochroma_editor::compare_view::session::CompareOrigin;
    use settlement::{Pair, wait_for_pair};

    if let Err(why) = open_snapshot_compare(ctx.app) {
        ctx.expect(false, "compare-opens", why);
        return;
    }
    let Some(window) = harness_support::compare_window() else {
        ctx.expect(false, "compare-window", "no compare window to read");
        return;
    };
    let model = window.global::<CompareModel>();
    let Some(shown) = wait_for_pair(
        ctx,
        "compare-window-first-pair",
        Duration::from_secs(60),
        CompareSurface::Window,
        &model,
        |pair| pair.view.origin == CompareOrigin::Snapshot && is_window_open(SecondaryWindow::Compare),
    ) else {
        return;
    };
    let unchanged = || {
        let now = Pair::read(CompareSurface::Window, &model);
        (
            is_window_open(SecondaryWindow::Compare) && now.as_ref().is_ok_and(|pair| *pair == shown),
            now.map_or_else(|why| why, |pair| pair.description()),
        )
    };
    let ui = ctx.app.ui().clone_strong();
    let retarget = ui.global::<RetargetModel>();
    retarget.invoke_open();
    let main = ui.global::<CompareModel>();
    let pane = wait_for_pair(
        ctx,
        "compare-pane-first-pair",
        Duration::from_secs(60),
        CompareSurface::Pane,
        &main,
        |pair| retarget.get_validity_state() != 1 && pair.view.origin == CompareOrigin::Retarget,
    );
    let (still_shown, beside) = unchanged();
    ctx.expect(
        pane.is_some_and(|pair| pair.view.session != shown.view.session) && still_shown,
        "compare-window-beside-retarget",
        format!("the window had {}, beside Retarget it has {beside}", shown.description()),
    );

    retarget.invoke_close();
    pump(400);
    let (still_shown, after) = unchanged();
    let pane_closed = !main.get_is_open()
        && matches!(settled_compare_view(CompareSurface::Pane), Err(reason) if reason == "no comparison is open");
    ctx.expect(
        pane_closed && still_shown,
        "compare-window-after-retarget",
        format!(
            "Retarget pane closed {pane_closed}, window had {}, after closing it has {after}",
            shown.description()
        ),
    );
    model.invoke_close();
    pump(300);
    ctx.check_health("two comparisons");
}

/// The compare window is owned by the host alone. The snapshot compare
/// opens and is closed with its own Close callback; when the host lets go of its state (what a
/// new main window does first) the window is gone: a weak handle taken while it was open no
/// longer upgrades. A callback or worker that held the window strongly (a cycle) would keep it.
///
/// This is the last step of the scenario: the release leaves the app without window state.
fn compare_window_is_released(ctx: &mut Ctx<'_>) {
    if let Err(why) = open_snapshot_compare(ctx.app) {
        ctx.expect(false, "compare-opens", why);
        return;
    }
    let Some(weak) = harness_support::compare_window().map(|window| window.as_weak()) else {
        ctx.expect(false, "compare-window", "no compare window to watch");
        return;
    };
    if let Some(window) = harness_support::compare_window() {
        window.global::<CompareModel>().invoke_close();
    }
    pump(400);
    harness_support::release_window_state();
    pump(400);
    ctx.expect(
        weak.upgrade().is_none(),
        "compare-window-released",
        "the compare window is still alive after the host let go of it (a strong handle is held)",
    );
}

/// The bytes of the two pictures of the open compare window.
fn compare_pictures() -> Option<[Vec<u8>; 2]> {
    let window = harness_support::compare_window()?;
    let model = window.global::<CompareModel>();
    let bytes = |image: slint::Image| image.to_rgba8().map(|pixels| pixels.as_bytes().to_vec());
    Some([
        bytes(model.get_before_image())?,
        bytes(model.get_after_image())?,
    ])
}

/// A Ray-Traced comparison is drawn again when another Preview Backdrop is picked, and again
/// by "Reset This Tab" of Render & Output.
fn compare_draws_again_on_a_new_backdrop(ctx: &mut Ctx<'_>) {
    if let Err(why) = open_snapshot_compare(ctx.app) {
        ctx.expect(false, "compare-opens", why);
        return;
    }
    let Some(window) = harness_support::compare_window() else {
        ctx.expect(false, "compare-window", "no compare window to read");
        return;
    };
    let model = window.global::<CompareModel>();
    model.set_renderer_index(2);
    model.invoke_renderer_changed(2);
    ctx.wait_for(
        "both sides are Ray-Traced",
        Duration::from_secs(60),
        || model.get_status().contains("Ray-Traced (8 taps)"),
    );
    let Some(noted) = compare_pictures() else {
        ctx.expect(false, "compare-pictures", "the compare window has no pictures");
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    ui.global::<SettingsModel>()
        .invoke_thumbnail_backdrop_selected(3);
    ctx.wait_for(
        "both pictures follow the picked backdrop",
        Duration::from_secs(60),
        // The solid pair stands in until the trace is done, so the status is asked as well.
        || {
            model.get_status().contains("Ray-Traced (8 taps)")
                && compare_pictures().is_some_and(|now| now[0] != noted[0] && now[1] != noted[1])
        },
    );
    ui.global::<ParametersModel>().invoke_reset_tab(2);
    ctx.wait_for(
        "both pictures follow the reset backdrop",
        Duration::from_secs(60),
        || compare_pictures().is_some_and(|now| now == noted),
    );
    ctx.expect(
        ui.global::<SettingsModel>().get_thumbnail_backdrop_index() == 1,
        "backdrop-after-reset",
        "the backdrop is not Gray after Reset This Tab",
    );
    model.invoke_close();
    pump(400);
    ctx.check_health("compare after a new backdrop");
}

/// Waits until the main window holds a Baseline; a finding when it does not.
fn baseline_is_held(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for("a Baseline is held", Duration::from_secs(15), || {
        editor.get_has_snapshot()
    })
}

/// The status of a comparison whose solve thread could not start (`compare::host`).
const NOT_STARTED: &str = "The comparison could not be started. Open the comparison again to retry.";

/// The solve thread is refused: the window says so and keeps saying so when
/// the view changes (not "Solving..."), and after opening again a burst of requests ends in one
/// traced picture of the current design.
fn refused_solve_thread(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    {
        let editor = ctx.app.ui().global::<EditorModel>();
        editor.invoke_snapshot_design();
    }
    if !baseline_is_held(ctx) {
        return;
    }
    if !dialogs::edit_design(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let open = ui.global::<CompareModel>();
    let _fault = harness_support::refuse_next_thread("compare-solve");
    let early = (
        comparison_shown(),
        wait_for_comparison(Duration::from_millis(100)),
    );
    ctx.expect(
        early
            == (
                false,
                Err("the comparison did not finish: the Compare window is not there".to_owned()),
            ),
        "compare-wait-without-window",
        format!("before the window opens: {early:?}"),
    );
    open.invoke_open_snapshot();
    if !wait_open(SecondaryWindow::Compare, true, 10) {
        ctx.expect(false, "compare-opens", "the compare window did not open");
        return;
    }
    let Some(window) = harness_support::compare_window() else {
        ctx.expect(false, "compare-window", "no compare window to read");
        return;
    };
    let model = window.global::<CompareModel>();
    pump(300);
    ctx.expect(
        model.get_status().as_str() == NOT_STARTED,
        "compare-refused-status",
        format!("the status reads {:?}", model.get_status()),
    );
    let status = model.get_status();
    let shown = comparison_shown();
    let waited = wait_for_comparison(Duration::from_millis(500));
    ctx.expect(
        !shown
            && waited.as_ref().is_err_and(|why| {
                why.starts_with("the comparison did not finish: no figure rows")
                    && why.contains(status.as_str())
            }),
        "compare-refused-wait",
        format!("shown {shown}, the wait answered {waited:?}"),
    );
    model.set_renderer_index(1);
    model.invoke_renderer_changed(1);
    model.invoke_mode_changed();
    pump(500);
    ctx.expect(
        model.get_status().as_str() == NOT_STARTED,
        "compare-refused-status-after-change",
        format!(
            "after a view change the status reads {:?}",
            model.get_status()
        ),
    );
    for _ in 0..5 {
        open.invoke_open_snapshot();
    }
    ctx.wait_for(
        "the retried comparison traces both sides",
        Duration::from_secs(120),
        || model.get_status().starts_with("Traced ("),
    );
    ctx.expect(
        model.get_after_label().as_str() == "Current Design"
            && model.get_after_image().size().width > 0,
        "compare-retried-picture",
        format!(
            "after label {:?}, after picture {:?}",
            model.get_after_label(),
            model.get_after_image().size()
        ),
    );
    ctx.expect(
        comparison_shown(),
        "compare-retried-result",
        "the retried comparison shows no result",
    );
    model.invoke_close();
    pump(300);
    ctx.check_health("compare after a refused solve thread");
}

/// A design, a snapshot, an edit; the snapshot compare window opens, solves both sides, sweeps
/// clean, survives a click-everything pass, and closes with its own Close callback.
///
/// No strong clone of the main window is held in this function: the smoke pass relaunches the
/// app, and a clone kept across that keeps the old main window, and every database handle its
/// callbacks hold, alive after its shutdown.
fn compare_window(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    {
        let editor = ctx.app.ui().global::<EditorModel>();
        editor.invoke_snapshot_design();
    }
    if !baseline_is_held(ctx) {
        return;
    }
    if !dialogs::edit_design(ctx) {
        return;
    }
    let open_credit = Credit::callback("CompareModel.open_snapshot");
    ctx.app.ui().global::<CompareModel>().invoke_open_snapshot();
    let opened = wait_open(SecondaryWindow::Compare, true, 10);
    ctx.expect(
        opened,
        "compare-opens",
        "CompareModel.open_snapshot did not open the compare window (snapshot taken, design edited)",
    );
    if !opened {
        open_credit.failed();
        return;
    }
    open_credit.verified();
    if let Err(why) = wait_for_comparison(Duration::from_secs(40)) {
        ctx.expect(false, "compare-solved", why);
        return;
    }
    texts::the_divider_names_the_sides_of_a_baseline_comparison(ctx);
    ctx.sweep_secondary(SecondaryWindow::Compare, "snapshot compare");
    if let Some(view) = Ctx::secondary_view(SecondaryWindow::Compare) {
        for label in ["Keep After", "Discard", "Compare Against"] {
            ctx.expect(
                !view.has(label),
                "compare-window-nothing-to-keep",
                format!("the compare window offers {label:?}"),
            );
        }
        let close_says_so = view.by_label("Close").iter().any(|element| {
            element
                .accessible_description()
                .is_some_and(|text| text.as_str() == "Close the comparison.")
        });
        ctx.expect(
            close_says_so,
            "compare-window-close-hint",
            "Close does not say that it closes the comparison",
        );
    } else {
        ctx.expect(false, "compare-window-view", "the compare window has no view");
    }
    ctx.check_health("compare window");
    ctx.smoke_secondary(
        SecondaryWindow::Compare,
        "snapshot compare",
        &mut |app: &mut HarnessApp| open_snapshot_compare(app),
    );
    // A failed relaunch is already reported by the smoke pass.
    if !ctx.app.is_open() {
        return;
    }
    // Bring back the comparison for the close check.
    if !harness_support::is_window_open(SecondaryWindow::Compare)
        && let Err(why) = open_snapshot_compare(ctx.app)
    {
        ctx.expect(false, "compare-reopens", why);
        return;
    }
    let close_credit = Credit::callback("CompareModel.close");
    if let Some(window) = harness_support::compare_window() {
        window.global::<CompareModel>().invoke_close();
    }
    pump(400);
    let closed = !harness_support::is_window_open(SecondaryWindow::Compare);
    ctx.expect(
        closed,
        "compare-closes",
        "the compare window is still open after its Close callback",
    );
    close_credit.judge(closed);
    ctx.check_health("compare window closed");
}
