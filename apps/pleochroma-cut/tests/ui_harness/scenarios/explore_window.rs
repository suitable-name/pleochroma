//! Scenarios: the window-level behaviour of Design Paths that a pure helper test cannot reach
//! (the Paths views).
//!
//! - `paths_split_window_commits_the_tiers_it_names` : the Split window
//!   is opened by its own callback on a template design, builds a stone, and "Add" commits exactly
//!   the number of tiers its note names. The design is the template the scenario creates, so it
//!   does not rely on a stone the startup state would have.
//! - `paths_detail_widens_after_a_narrow_page` : a real Quick run; the
//!   detail page is opened at the run's own tilt range, then the "Tilt Average Range" is widened
//!   and the page opened again: it must ask for the wide parts and finish measuring, and no
//!   picture may stay in its tracing state (a failed trace ends in the failure tag).
//! - `paths_replaced_document_keeps_nothing_of_the_old_run` : a run is
//!   started, the document is replaced while it works, and when it ends no result, card or
//!   trial of it exists for the new document.
//! - `paths_dismiss_and_show_dismissed_keep_the_selected_path` : Dismiss
//!   of an earlier card and "Show dismissed" leave the same path (by id) selected.
//! - `paths_and_optimize_option_rows_tab_and_space_flip_one_row_each` :
//!   at the declared minimum width and at the laptop width, Tab moves from
//!   one option row to the next in the order the rows are drawn, and Space flips exactly the
//!   focused row, on the options of "What may change" in Paths and on those of Optimize's Search.
//!   The window offers no query for "has focus", so the focus is proved by what Space flips.
//! - `paths_center_line_belongs_to_the_measured_material`: "Look at This Design" under a
//!   previewed material measures the design's own stone, so the Center line waits for it.
//! - `paths_popped_out_gallery_has_its_fixed_texts`: after "Pop Out" the main window and the
//!   Paths window hold the shared crate's fixed sentences, the gallery's footer among them.
//! - `escape_closes_every_builder_window`: the windows of Add Culet Facets, Add Break Facets,
//!   Split Tier and Merge with close on Escape and leave the design as it was.

use super::{
    Scenario,
    design_helpers::TALL_INSPECTOR,
    editor::{Card, expect_template_replacement, show_edit_tab, template_design, tier_count},
    existing_install,
};
use crate::support::{
    Ctx,
    app::{MINIMUM_SIZE, pump, wait_until},
    driving::{self, stroke},
    effects::Credit,
    reach,
};
use pleochroma_cut::{
    CommandModel, EditorModel, MainWindow, OptimizeModel, PathBuilderModel, PathsModel,
    PreferencesModel, TrialsModel,
    gui::harness_detail_asks,
    harness_effects::judges::paths::{
        detail_problem, dismissed_problem, restored_problem, split_adds,
    },
    harness_routes::control::Control,
    harness_support,
};
use slint::{ComponentHandle, Model, platform::Key};
use std::time::Duration;

mod center_line;
use center_line::center_of_the_measured_material;
mod fixed_texts;
use fixed_texts::popped_out_gallery_has_its_fixed_texts;

/// `PathBuilderModel.builder_kind` of the Split command.
const SPLIT_KIND: i32 = 3;
/// `PathBuilderModel.builder_status` while the window reads the stone.
const STATUS_OPENING: i32 = 1;
/// `PathBuilderModel.builder_status` of a stone that can be cut.
const STATUS_READY: i32 = 2;
/// `EditorModel.inspector_tab` of the Optimize tab.
const OPTIMIZE_TAB: i32 = 2;
/// The text of a picture whose trace failed (`explore::pictures`).
const PICTURE_FAILED_TAG: &str = "Picture unavailable";
/// A tall window, so the whole Paths form is inside the dock.
const TALL_HEIGHT: u32 = 3200;
/// `EditorModel.inspector_height` that lets the inspector grow into that window.
/// The laptop width of the second keyboard pass.
const LAPTOP_WIDTH: u32 = 1366;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "paths_split_window_commits_the_tiers_it_names",
            seed: existing_install,
            run: split_window_commits,
        },
        Scenario {
            name: "escape_closes_every_builder_window",
            seed: existing_install,
            run: escape_closes_every_builder_window,
        },
        Scenario {
            name: "paths_detail_widens_after_a_narrow_page",
            seed: existing_install,
            run: detail_widens,
        },
        Scenario {
            name: "paths_replaced_document_keeps_nothing_of_the_old_run",
            seed: existing_install,
            run: replaced_document,
        },
        Scenario {
            name: "paths_dismiss_and_show_dismissed_keep_the_selected_path",
            seed: existing_install,
            run: dismiss_keeps_selection,
        },
        Scenario {
            name: "paths_and_optimize_option_rows_tab_and_space_flip_one_row_each",
            seed: existing_install,
            run: option_rows_keyboard_order,
        },
        Scenario {
            name: "paths_center_line_belongs_to_the_measured_material",
            seed: existing_install,
            run: center_of_the_measured_material,
        },
        Scenario {
            name: "paths_popped_out_gallery_has_its_fixed_texts",
            seed: existing_install,
            run: popped_out_gallery_has_its_fixed_texts,
        },
    ]
}

// ---------------------------------------------------------------------------------------------
// Split
// ---------------------------------------------------------------------------------------------

/// Opens the Split window on the first tier that gives a stone, `None` when no tier does; the
/// status and refusal of every tier say why no tier did.
fn open_split_on_a_tier(ui: &MainWindow) -> (Option<usize>, String) {
    let builder = ui.global::<PathBuilderModel>();
    let mut tried = Vec::new();
    for tier in 0..tier_count(ui) {
        builder.invoke_builder_open(SPLIT_KIND, i32::try_from(tier).unwrap_or(0));
        pump(100);
        let left = wait_until(Duration::from_secs(60), || {
            builder.get_builder_status() != STATUS_OPENING
        });
        let status = builder.get_builder_status();
        if left && status == STATUS_READY {
            return (Some(tier), String::new());
        }
        tried.push(if left {
            format!(
                "tier {tier}: status {status} {:?}",
                builder.get_builder_refusal().to_string()
            )
        } else {
            format!("tier {tier}: did not leave the opening state")
        });
        builder.invoke_builder_cancel();
        pump(150);
    }
    (None, tried.join("; "))
}

/// The Split window of a template design commits the tiers its note
/// names: "becomes two tiers" adds one tier to the schedule, "stays one tier" leaves the count.
fn split_window_commits(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    show_edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let builder = ui.global::<PathBuilderModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    let before = tier_count(&ui);
    let (tier, tried) = open_split_on_a_tier(&ui);
    let Some(tier) = tier else {
        let design = pleochroma_cut::harness_support::editor_tiers().map_or_else(
            || "none".to_owned(),
            |(gear, tiers)| format!("gear {gear}, {tiers:?}"),
        );
        let material = pleochroma_cut::harness_support::editor_stone_state()
            .map_or_default(|(_, name)| name.unwrap_or_default());
        ctx.expect(
            false,
            "paths-split-window",
            format!(
                "no tier of the {before}-tier template design opened a Split window with a stone \
                 ({tried}); material {material:?}, design {design}"
            ),
        );
        return;
    };
    let note = builder.get_builder_note().to_string();
    let adds = match split_adds(&note) {
        Ok(adds) => adds,
        Err(why) => {
            ctx.expect(false, "paths-split-note", format!("tier {tier}: {why}"));
            builder.invoke_builder_cancel();
            return;
        }
    };
    builder.invoke_builder_apply();
    ctx.wait_for(
        "the Split window closes after Add",
        Duration::from_secs(60),
        || builder.get_builder_kind() == 0,
    );
    pump(300);
    let expected = before + adds;
    ctx.expect(
        tier_count(&ui) == expected,
        "paths-split-commit",
        format!(
            "Add on the Split window of tier {tier} (note {note:?}) left {} tier(s); {expected} expected from {before}",
            tier_count(&ui)
        ),
    );
    ctx.check_health("Split window committed");
}

// ---------------------------------------------------------------------------------------------
// Escape
// ---------------------------------------------------------------------------------------------

/// The names of the four builder commands, in the order of their kinds 1 to 4.
const BUILDER_NAMES: [&str; 4] = [
    "Add Culet Facets",
    "Add Break Facets",
    "Split Tier",
    "Merge with",
];

/// Whether the builder command `kind` can be opened on `tier`: Split is taken on a pavilion tier.
fn builder_takes(kind: i32, tier: usize) -> bool {
    kind != SPLIT_KIND
        || harness_support::editor_design().is_some_and(|design| {
            design
                .tiers
                .get(tier)
                .is_some_and(|found| found.angle_deg < 0.0)
        })
}

/// Opens the window of `kind` on the first tier that shows it; Merge with needs a partner.
fn open_builder(ui: &MainWindow, kind: i32) -> bool {
    let builder = ui.global::<PathBuilderModel>();
    for tier in 0..tier_count(ui) {
        if !builder_takes(kind, tier) {
            continue;
        }
        builder.invoke_builder_open(kind, i32::try_from(tier).unwrap_or(0));
        pump(100);
        let left = wait_until(Duration::from_secs(60), || {
            builder.get_builder_status() != STATUS_OPENING
        });
        let has_partner = kind != 4 || builder.get_builder_partners().row_count() > 0;
        if left && builder.get_builder_kind() == kind && has_partner {
            return true;
        }
        builder.invoke_builder_cancel();
        pump(150);
    }
    false
}

/// Escape closes the window of each of the four builder commands and changes nothing.
fn escape_closes_every_builder_window(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    show_edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let builder = ui.global::<PathBuilderModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(60),
        || !editor.get_solve_running(),
    );
    for (kind, name) in (1..).zip(BUILDER_NAMES) {
        let before = harness_support::editor_design_dump();
        if !ctx.expect(
            open_builder(&ui, kind),
            "builder-escape",
            format!("no tier of the template opened {name}"),
        ) {
            continue;
        }
        ctx.press("Escape");
        pump(200);
        ctx.expect(
            builder.get_builder_kind() == 0,
            "builder-escape",
            format!("Escape did not close {name}"),
        );
        ctx.expect(
            harness_support::editor_design_dump() == before,
            "builder-escape",
            format!("{name} closed by Escape changed the design"),
        );
        ctx.expect(
            harness_support::stone_preview_is_off(&ui),
            "builder-escape",
            format!("{name} closed by Escape left its preview on the stone"),
        );
        builder.invoke_builder_cancel();
        pump(150);
    }
    ctx.check_health("builder windows closed by Escape");
}

// ---------------------------------------------------------------------------------------------
// The detail page
// ---------------------------------------------------------------------------------------------

/// Whether every picture of the result is out of its tracing state: no tag, or the failure tag.
pub(super) fn pictures_settled(model: &PathsModel<'_>) -> bool {
    let done = |tag: &str| tag.is_empty() || tag == PICTURE_FAILED_TAG;
    let cards = model.get_cards().row_count();
    cards > 0
        && model.get_card_pictures().row_count() == cards
        && done(model.get_base_pictures().tag.as_str())
        && model
            .get_card_pictures()
            .iter()
            .all(|pictures| done(pictures.tag.as_str()))
}

/// The note of a tilt average that was not measured (`explore::detail`).
pub(super) const WIDE_LOST_NOTE: &str = "Not measured. Close this page and open it again to retry.";

/// Whether the detail page is measured: it has figures, none of them open or lost, and no line
/// about a loss.
pub(super) fn detail_measured(model: &PathsModel<'_>) -> bool {
    let groups = model.get_detail_groups();
    let measuring = groups.iter().filter(|group| group.measuring).count();
    let lost = groups
        .iter()
        .filter(|group| group.note.as_str() == WIDE_LOST_NOTE)
        .count();
    let note = model.get_detail_note();
    detail_problem(groups.row_count(), measuring, lost, note.as_str()).is_none()
}

/// A design in the editor on the Optimize tab with the Paths view open, and "Look at This Design"
/// answered. `false` after a finding.
pub(super) fn open_paths_after_sensing(ctx: &mut Ctx<'_>) -> bool {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return false;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(60),
        || !editor.get_solve_running(),
    );
    editor.set_inspector_tab(OPTIMIZE_TAB);
    editor.set_inspector_collapsed(false);
    let model = ui.global::<PathsModel>();
    pleochroma_cut::gui::harness_show_paths_view(&ui);
    pump(500);
    let credit = Credit::callback("PathsModel.look_at_design");
    model.invoke_look_at_design();
    pump(300);
    let landed = ctx.wait_for(
        "\"Look at This Design\" lands",
        Duration::from_secs(120),
        || model.get_has_sensing() && !model.get_looking(),
    );
    credit.judge(landed);
    landed
}

/// Runs a Quick exploration; `false` after a finding. The template design is always the same, so
/// a run without a path is one.
pub(super) fn explore_quick(ctx: &mut Ctx<'_>, model: &PathsModel<'_>) -> bool {
    model.set_size(0);
    model.invoke_size_picked();
    pump(300);
    let ui = ctx.app.ui().clone_strong();
    let commands = ui.global::<CommandModel>();
    if !ctx.expect(
        commands.invoke_can("solve.explore_paths".into()),
        "paths-explore-offered",
        format!(
            "Explore Paths is not offered: {:?}",
            commands.invoke_why_not("solve.explore_paths".into())
        ),
    ) {
        return false;
    }
    let credit = Credit::callback("PathsModel.explore");
    model.invoke_explore();
    pump(300);
    if !ctx.wait_for("the Quick run ends", Duration::from_secs(600), || {
        !model.get_running() && model.get_has_result()
    }) {
        credit.failed();
        return false;
    }
    if model.get_cards().row_count() == 0 {
        ctx.expect(
            false,
            "paths-found",
            "the Quick run on the template found no path",
        );
        credit.failed();
        return false;
    }
    credit.verified();
    true
}

/// A detail page opened at the run's own range, then at a wider display
/// range, asks for the wide parts again and finishes measuring; no picture stays in its tracing
/// state.
fn detail_widens(ctx: &mut Ctx<'_>) {
    if !open_paths_after_sensing(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<PathsModel>();
    let preferences = ui.global::<PreferencesModel>();
    let narrow = harness_support::tilt_range_index(30);
    preferences.set_tilt_range_index(narrow);
    preferences.invoke_tilt_range_changed(narrow);
    pump(200);
    if !explore_quick(ctx, &model) {
        return;
    }
    ctx.wait_for(
        "every picture leaves its tracing state (traced or failed)",
        Duration::from_secs(600),
        || pictures_settled(&model),
    );
    model.invoke_select(0);
    model.invoke_open_detail(0);
    ctx.wait_for(
        "the narrow detail page finishes measuring",
        Duration::from_secs(120),
        || detail_measured(&model),
    );
    let narrow = harness_detail_asks();
    ctx.expect(
        narrow
            .iter()
            .any(|asked| asked.contains(&"path") && asked.contains(&"base_maps"))
            && !narrow
                .iter()
                .any(|asked| asked.contains(&"path_wide") || asked.contains(&"base_wide")),
        "paths-detail-narrow-asks",
        format!("the page at the run's own range asked for {narrow:?}"),
    );
    // Widen the display range and open the page again: the wide parts must be asked for.
    model.invoke_close_detail();
    pump(200);
    let wide = harness_support::tilt_range_index(90);
    preferences.set_tilt_range_index(wide);
    preferences.invoke_tilt_range_changed(wide);
    pump(300);
    model.invoke_open_detail(0);
    pump(300);
    ctx.wait_for(
        "the widened detail page finishes measuring its wide parts",
        Duration::from_secs(600),
        || detail_measured(&model),
    );
    // The old page-level flag asked for no wide part once the narrow page had been asked.
    let widened = harness_detail_asks();
    ctx.expect(
        widened.iter().any(|asked| asked.contains(&"path_wide"))
            && widened.iter().any(|asked| asked.contains(&"base_wide")),
        "paths-detail-wide-asks",
        format!("the widened page did not ask for the wide parts: {widened:?}"),
    );
    ctx.check_health("Paths detail page widened");
}

// ---------------------------------------------------------------------------------------------
// Provenance: a replaced document, dismissing
// ---------------------------------------------------------------------------------------------

/// Starts a Quick run and returns while it works; `false` after a finding.
fn start_quick(ctx: &mut Ctx<'_>, model: &PathsModel<'_>) -> bool {
    model.set_size(0);
    model.invoke_size_picked();
    pump(300);
    let ui = ctx.app.ui().clone_strong();
    let commands = ui.global::<CommandModel>();
    if !ctx.expect(
        commands.invoke_can("solve.explore_paths".into()),
        "paths-explore-offered",
        format!(
            "Explore Paths is not offered: {:?}",
            commands.invoke_why_not("solve.explore_paths".into())
        ),
    ) {
        return false;
    }
    model.invoke_explore();
    pump(200);
    ctx.expect(
        model.get_running(),
        "paths-run-started",
        "the Quick run did not start",
    )
}

/// A run started on one document, the document replaced while it works:
/// when the run has ended no result, card or trial of it exists for the new document (a
/// finished run is never filed under whatever document is open).
fn replaced_document(ctx: &mut Ctx<'_>) {
    if !open_paths_after_sensing(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<PathsModel>();
    if !start_quick(ctx, &model) {
        return;
    }
    let mark = harness_support::message_mark();
    if !expect_template_replacement(ctx, Card::Last, "template-design") {
        return;
    }
    ctx.wait_for(
        "the run of the replaced document ends",
        Duration::from_secs(600),
        || !model.get_running(),
    );
    pump(800);
    ctx.expect(
        !model.get_has_result() && model.get_cards().row_count() == 0,
        "paths-replaced-result",
        format!(
            "the new document shows the old run's result: {} card(s)",
            model.get_cards().row_count()
        ),
    );
    ctx.expect(
        ui.global::<TrialsModel>().get_rows().row_count() == 0,
        "paths-replaced-trials",
        "a trial of the old run was filed under the new document",
    );
    // The warning that tells the cutter the run was dropped is expected here.
    ctx.expect_message(
        mark,
        "warning",
        "The design was replaced while the run was working",
    );
    ctx.check_health("Paths run on a replaced document");
}

/// The path id of card `at`, -1 when there is none.
fn card_id(model: &PathsModel<'_>, at: i32) -> i32 {
    usize::try_from(at)
        .ok()
        .and_then(|row| model.get_cards().row_data(row))
        .map_or(-1, |card| card.id)
}

/// The path ids of the cards, in the order they are shown.
fn card_ids(model: &PathsModel<'_>) -> Vec<i32> {
    model.get_cards().iter().map(|card| card.id).collect()
}

/// The longest the gallery may take to show the effect of Dismiss or of "Show dismissed".
const CARDS_SHOWN: Duration = Duration::from_secs(5);

/// Dismiss of an earlier card and "Show dismissed" change the cards and
/// the count, and keep the same path selected, by id.
fn dismiss_keeps_selection(ctx: &mut Ctx<'_>) {
    if !open_paths_after_sensing(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<PathsModel>();
    if !explore_quick(ctx, &model) {
        return;
    }
    // The template's Quick run may keep one path only; the selection needs three.
    let filled = harness_support::repeat_paths(&ui, 3);
    pump(300);
    let cards = model.get_cards().row_count();
    if !ctx.expect(
        filled && cards >= 3,
        "paths-dismiss-selection",
        format!("the result was not filled to three paths: {cards} card(s)"),
    ) {
        return;
    }
    model.invoke_select(1);
    pump(200);
    let wanted = card_id(&model, 1);
    let all = card_ids(&model);
    model.invoke_dismiss(0);
    let gone = reach("the dismissed card is gone", CARDS_SHOWN, || {
        dismissed_problem(&all, &card_ids(&model), model.get_dismissed_count()).is_none()
    });
    if gone.is_err() {
        let why = dismissed_problem(&all, &card_ids(&model), model.get_dismissed_count());
        ctx.expect(false, "paths-dismissed", why.unwrap_or_default());
    }
    ctx.expect(
        card_id(&model, model.get_selected()) == wanted,
        "paths-dismiss-selection",
        format!(
            "after Dismiss the selection names path {}, not {wanted}",
            card_id(&model, model.get_selected())
        ),
    );
    model.invoke_show_dismissed();
    let back = reach("the dismissed card is back", CARDS_SHOWN, || {
        restored_problem(&all, &card_ids(&model), model.get_dismissed_count()).is_none()
    });
    if back.is_err() {
        let why = restored_problem(&all, &card_ids(&model), model.get_dismissed_count());
        ctx.expect(false, "paths-dismissed-back", why.unwrap_or_default());
    }
    ctx.expect(
        card_id(&model, model.get_selected()) == wanted,
        "paths-show-dismissed-selection",
        format!(
            "after Show dismissed the selection names path {}, not {wanted}",
            card_id(&model, model.get_selected())
        ),
    );
    ctx.check_health("Paths dismiss keeps the selection");
}

// ---------------------------------------------------------------------------------------------
// The option rows by keyboard
// ---------------------------------------------------------------------------------------------

/// The options of "What may change" in the order the rows are drawn, then the two rows of the
/// block choice, as the model holds them.
fn option_values(ui: &MainWindow) -> Vec<bool> {
    let model = ui.global::<PathsModel>();
    vec![
        model.get_add_facets(),
        model.get_remove_or_merge(),
        model.get_change_table_and_crown(),
        model.get_keep_outline(),
        model.get_keep_meet_points(),
        model.get_block() == 1,
    ]
}

/// The names of the rows in that order, for a finding.
const OPTION_NAMES: [&str; 6] = [
    "Add Facets",
    "Remove or Merge Tiers",
    "Change the Table and Crown",
    "Keep the Outline",
    "Keep Meet Points",
    "Only the Pavilion",
];

/// The option rows of Optimize's Search mode in the order they are drawn.
const OPTIMIZE_NAMES: [&str; 4] = [
    "Keep the Design's Look (Angles Only)",
    "Vary Anchored Tiers (Keeps Each Facet's Girdle Edge)",
    "Keep the Girdle (at Least Half Its Thickness)",
    "Only Selected Tiers",
];

/// What the Optimize rows hold, in the order of [`OPTIMIZE_NAMES`].
fn optimize_values(ui: &MainWindow) -> Vec<bool> {
    let model = ui.global::<OptimizeModel>();
    vec![
        model.get_keep_look(),
        model.get_vary_anchored(),
        model.get_keep_girdle(),
        ui.global::<EditorModel>().get_optimize_only_selected(),
    ]
}

/// Tab and Space down the option rows at the window's width `width`: the first row is focused by
/// a click, and each row after it is flipped by Space, one row per Tab, in the order they are
/// drawn. `names` are the rows' labels, `read` what they hold.
fn walk_option_rows(
    ctx: &mut Ctx<'_>,
    width: u32,
    names: &[&str],
    read: &dyn Fn(&MainWindow) -> Vec<bool>,
) {
    let ui = ctx.app.ui().clone_strong();
    ctx.app.set_size(width, TALL_HEIGHT);
    ui.global::<EditorModel>()
        .set_inspector_height(TALL_INSPECTOR);
    pump(400);
    // The click focuses the row and flips it; the walk starts from there.
    let initial = read(&ui);
    match driving::press(ctx.app, Control::named(names[0])) {
        Ok(credit) => {
            pump(200);
            credit.judge(read(&ui)[0] != initial[0]);
        }
        Err(why) => {
            ctx.expect(
                false,
                "paths-option-keyboard-reach",
                format!(
                    "at {width} px wide no control labeled {:?} was found: {why}",
                    names[0]
                ),
            );
            return;
        }
    }
    for next in 1..names.len() {
        let before = read(&ui);
        stroke(ui.window(), Key::Tab);
        stroke(ui.window(), " ");
        let after = read(&ui);
        let flipped: Vec<&str> = (0..names.len())
            .filter(|&at| before[at] != after[at])
            .map(|at| names[at])
            .collect();
        ctx.expect(
            flipped == [names[next]],
            "paths-option-keyboard-order",
            format!(
                "at {width} px wide Tab and Space number {next} flipped {flipped:?}; {:?} expected",
                names[next]
            ),
        );
    }
    ctx.check_health("Paths option rows by keyboard");
}

/// The option rows take Tab in drawing order at the minimum and at the
/// laptop width.
fn option_rows_keyboard_order(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    editor.set_inspector_tab(OPTIMIZE_TAB);
    editor.set_inspector_collapsed(false);
    pleochroma_cut::gui::harness_show_paths_view(&ui);
    pump(400);
    for width in [MINIMUM_SIZE.0, LAPTOP_WIDTH] {
        walk_option_rows(ctx, width, &OPTION_NAMES, &option_values);
    }
    // The Optimize tab's own rows (the same shared widget): Search mode.
    ui.global::<pleochroma_cut::OptimizeModel>()
        .invoke_show_view(0);
    pump(400);
    for width in [MINIMUM_SIZE.0, LAPTOP_WIDTH] {
        walk_option_rows(ctx, width, &OPTIMIZE_NAMES, &optimize_values);
    }
}
