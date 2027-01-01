//! Scenarios: what the Paths view of the wired window says about a run before it is started:
//! the designs of each size, the numbers an empty field stands for, the meet mark of a path, and
//! a button that asks only for what a Paths run needs.

use super::{
    design_helpers::{TALL_INSPECTOR, raise_inspector},
    Scenario, existing_install,
    explore_faults::{explore_button, reveal_explore_button},
    explore_window::{explore_quick, open_paths_after_sensing, pictures_settled},
    tooltips,
};
use crate::support::{Ctx, ElementHandle, app::pump};
use pleochroma_cut::{
    CommandModel, EditorModel, GuideAllow, GuideModel, GuideStepData, PathsBadge, PathsModel,
    PreferencesModel, harness_routes::control::Control, harness_support,
};
use pleochroma_editor::explore_view::{size_details, size_hints};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{rc::Rc, time::Duration};
use uiprobe::AccessibleRole;

/// A tall window, so that the whole Paths form is inside the dock.
const TALL_HEIGHT: u32 = 3200;
/// `EditorModel.inspector_height` that lets the inspector grow into that window.
/// The window's width in these scenarios.
const WIDTH: u32 = 1440;
/// The badge the third card is given.
const WARNING_TEXT: &str = "2 tiers without a meet point";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_paths_tiles_show_the_counts_of_the_crate",
            seed: existing_install,
            run: tile_counts,
        },
        Scenario {
            name: "the_run_card_placeholders_follow_the_size",
            seed: existing_install,
            run: placeholders,
        },
        Scenario {
            name: "a_path_line_shows_the_tone_of_its_meet_badge_in_the_app",
            seed: existing_install,
            run: meet_mark_tooltip,
        },
        Scenario {
            name: "explore_paths_does_not_wait_for_a_free_angle",
            seed: existing_install,
            run: no_free_angle,
        },
        Scenario {
            name: "a_lesson_lock_reaches_the_paths_view_in_the_app",
            seed: existing_install,
            run: lesson_lock,
        },
    ]
}

/// The first element of the main window with `label` and the role `role`.
fn element(ctx: &Ctx<'_>, label: &str, role: AccessibleRole) -> Option<ElementHandle> {
    ctx.app
        .main_view()
        .by_label(label)
        .into_iter()
        .find(|element| element.accessible_role() == Some(role))
}

/// The lines of the tiles as `model` holds them.
fn details_of(model: &PathsModel<'_>) -> Vec<String> {
    model
        .get_size_details()
        .iter()
        .map(String::from)
        .collect()
}

/// The wired window and the popped-out one show the shared crate's counts.
fn tile_counts(ctx: &mut Ctx<'_>) {
    if !open_paths_after_sensing(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<PathsModel>();
    let wanted = size_details().to_vec();
    let main = details_of(&model);
    ctx.expect(
        main == wanted,
        "paths-tile-counts",
        format!("the main window's tiles read {main:?}, not {wanted:?}"),
    );
    raise_inspector(ctx.app);
    let standard = Control::named("Standard")
        .role(AccessibleRole::RadioButton)
        .inside_labelled("Paths Run Size");
    let said = standard
        .find_all(&ctx.app.main_view())
        .into_iter()
        .next()
        .and_then(|tile| tile.accessible_description());
    let expected = format!("{}. {}", wanted[1], size_hints()[1]);
    ctx.expect(
        said.as_deref() == Some(expected.as_str()),
        "paths-tile-counts",
        format!("the Paths tile \"Standard\" reads {said:?}; expected {expected:?}"),
    );
    model.invoke_pop_out();
    pump(500);
    let Some(window) = harness_support::paths_window() else {
        ctx.expect(false, "paths-tile-counts", "\"Pop Out\" opened no window");
        return;
    };
    let popped = details_of(&window.global::<PathsModel>());
    ctx.expect(
        popped == wanted,
        "paths-tile-counts",
        format!("the Paths window's tiles read {popped:?}, not {wanted:?}"),
    );
    model.invoke_dock();
    pump(300);
}

/// The placeholders of the three number fields of the run card.
fn read_placeholders(ctx: &Ctx<'_>) -> Vec<Option<String>> {
    ["Seeds per Move", "Refine Steps", "Steps"]
        .into_iter()
        .map(|label| {
            element(ctx, label, AccessibleRole::TextInput)
                .and_then(|field| field.accessible_placeholder_text())
                .map(String::from)
        })
        .collect()
}

/// Fails unless the three fields show `wanted`.
fn expect_placeholders(ctx: &mut Ctx<'_>, wanted: [&str; 3]) {
    let shown = read_placeholders(ctx);
    let wanted: Vec<Option<String>> = wanted.into_iter().map(|w| Some(w.to_owned())).collect();
    ctx.expect(
        shown == wanted,
        "paths-run-card-placeholders",
        format!("the run card's empty fields show {shown:?}, not {wanted:?}"),
    );
}

/// The empty fields show the size's own numbers, also while another field cannot be read.
fn placeholders(ctx: &mut Ctx<'_>) {
    if !open_paths_after_sensing(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ui.global::<PreferencesModel>().set_simple_mode(false);
    ctx.app.set_size(WIDTH, TALL_HEIGHT);
    ui.global::<EditorModel>()
        .set_inspector_height(TALL_INSPECTOR);
    let model = ui.global::<PathsModel>();
    model.set_run_card_open(true);
    model.set_size(0);
    model.invoke_size_picked();
    pump(400);
    expect_placeholders(ctx, ["8", "0", "1"]);
    model.set_seed_text("x".into());
    model.invoke_form_edited();
    model.set_size(2);
    model.invoke_size_picked();
    pump(400);
    expect_placeholders(ctx, ["40", "150", "5"]);
}

/// The mark of a path has its tooltip, although the whole row is a click area.
fn meet_mark_tooltip(ctx: &mut Ctx<'_>) {
    if !open_paths_after_sensing(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<PathsModel>();
    if !explore_quick(ctx, &model) {
        return;
    }
    let filled = harness_support::repeat_paths(&ui, 3);
    ctx.app.set_size(WIDTH, TALL_HEIGHT);
    ui.global::<EditorModel>()
        .set_inspector_height(TALL_INSPECTOR);
    if !ctx.wait_for(
        "every picture leaves its tracing state",
        Duration::from_secs(600),
        || pictures_settled(&model),
    ) {
        return;
    }
    let cards = model.get_cards();
    let Some(mut third) = cards.row_data(2).filter(|_| filled) else {
        ctx.expect(
            false,
            "paths-meet-mark",
            "the result was not filled to three paths",
        );
        return;
    };
    third.badges = ModelRc::from(Rc::new(VecModel::from(vec![PathsBadge {
        text: WARNING_TEXT.into(),
        tone: 2,
        tooltip: "Lower Girdle, Star".into(),
    }])));
    cards.set_row_data(2, third);
    pump(300);
    let mark = element(ctx, WARNING_TEXT, AccessibleRole::Image);
    let shown = mark.map(|mark| tooltips::opened_over(&ui, &mark));
    ctx.expect(
        shown == Some(1),
        "paths-meet-mark",
        format!("the mark of the third path opens {shown:?} tooltips, not one"),
    );
    tooltips::leave(&ui);
}

/// Opens a lesson step that locks the group of Optimize (`allow.advanced` is off).
fn open_locking_lesson(guide: &GuideModel<'_>) {
    let step = GuideStepData {
        completion: "manual".into(),
        allow: GuideAllow {
            view_tabs: true,
            ..GuideAllow::default()
        },
        ..GuideStepData::default()
    };
    guide.set_steps(ModelRc::new(VecModel::from(vec![step])));
    guide.set_step_index(0);
    guide.set_collapsed(true);
    guide.set_open(true);
    pump(300);
}

/// A lesson that locks the Advanced tools greys out the whole Paths view; Cancel stays free.
fn lesson_lock(ctx: &mut Ctx<'_>) {
    if !open_paths_after_sensing(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<PathsModel>();
    if !explore_quick(ctx, &model) {
        return;
    }
    ui.global::<PreferencesModel>().set_simple_mode(false);
    ctx.app.set_size(WIDTH, TALL_HEIGHT);
    ui.global::<EditorModel>()
        .set_inspector_height(TALL_INSPECTOR);
    model.set_gallery_open(false);
    model.set_run_card_open(true);
    pump(400);
    let Some(first) = model.get_cards().row_data(0) else {
        ctx.expect(false, "paths-lesson-lock", "the run left no path");
        return;
    };
    let guide = ui.global::<GuideModel>();
    open_locking_lesson(&guide);
    let title = first.title.to_string();
    for (label, role) in [
        ("Gallery", AccessibleRole::Button),
        ("WHAT MAY CHANGE", AccessibleRole::Button),
        ("Run", AccessibleRole::Button),
        ("Explore Paths", AccessibleRole::Button),
        ("Quick", AccessibleRole::RadioButton),
        (title.as_str(), AccessibleRole::ListItem),
    ] {
        let enabled = element(ctx, label, role).and_then(|found| found.accessible_enabled());
        ctx.expect(
            enabled == Some(false),
            "paths-lesson-lock",
            format!("under the lock {label:?} reads enabled = {enabled:?}"),
        );
    }
    model.set_running(true);
    model.set_can_stop(true);
    pump(100);
    let cancel = element(ctx, "Cancel", AccessibleRole::Button)
        .and_then(|found| found.accessible_enabled());
    ctx.expect(
        cancel == Some(true),
        "paths-lesson-lock",
        format!("under the lock Cancel reads enabled = {cancel:?}"),
    );
    model.set_running(false);
    model.set_can_stop(false);
    guide.set_open(false);
    pump(200);
}

/// A design whose Optimize has no angle to turn can be explored.
fn no_free_angle(ctx: &mut Ctx<'_>) {
    if !open_paths_after_sensing(ctx) || !reveal_explore_button(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ui.global::<EditorModel>().set_optimize_available(false);
    pump(400);
    let enabled = explore_button(ctx.app).map(|button| button.accessible_enabled());
    let commands = ui.global::<CommandModel>();
    let paths = commands.invoke_can("solve.explore_paths".into());
    let optimize = commands.invoke_can("solve.optimize".into());
    ctx.expect(
        enabled == Some(Some(true)) && paths && !optimize,
        "paths-no-free-angle",
        format!("button {enabled:?}, Explore Paths {paths}, Optimize {optimize}"),
    );
}
