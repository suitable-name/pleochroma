//! Scenarios: what the screenshot run reads to know that a picture is finished. A held RI
//! range trace keeps the hint on the chip, a comparison says when its pictures are of an older
//! view, the wheel over its figures leaves its pictures alone, the open figures card shows its
//! tilt averages, the Cutting Mode picture is waited for after a step, a seen gestures card stays
//! closed, and a lowered crown gives a variant another picture.

mod figure_scroll;

use super::{
    Scenario,
    dialogs::nudge_first_tier,
    editor::{Card, solved_template, template_design},
    existing_install,
    secondary_windows::wait_open,
    stone_preview::optimize_one_candidate,
};
use crate::support::{
    Ctx, HarnessApp, SecondaryWindow,
    app::pump,
    reach, settle_solid_view,
};
use pleochroma_cut::{
    BaselineModel, CompareModel, CuttingModeModel, EditorModel, MainWindow, ManipulateModel,
    ParametersModel, RiRangeModel, SettingsModel, SolidPreviewModel, SolverState, VariantsModel,
    ViewportModel, harness_support,
};
use pleochroma_cut_test_support::shot_rules::{pictures_differ, side_nudges, variant_ready};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The longest a worker of these checks may take.
const WORK: Duration = Duration::from_secs(120);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_held_range_trace_keeps_the_hint_on_the_chip",
            seed: existing_install,
            run: held_range_trace,
        },
        Scenario {
            name: "a_comparison_is_unsettled_until_its_pictures_are_of_the_view",
            seed: existing_install,
            run: unsettled_comparison,
        },
        Scenario {
            name: "scrolling_the_figures_leaves_the_comparison_as_it_is",
            seed: existing_install,
            run: figure_scroll::scrolled_comparison,
        },
        Scenario {
            name: "the_unfolded_card_shows_the_tilt_averages",
            seed: existing_install,
            run: unfolded_card,
        },
        Scenario {
            name: "the_settled_picture_is_the_stone_of_the_step",
            seed: existing_install,
            run: picture_of_the_step,
        },
        Scenario {
            name: "a_seen_gestures_card_stays_closed",
            seed: existing_install,
            run: seen_gestures_card,
        },
        Scenario {
            name: "a_lower_crown_gives_another_picture",
            seed: existing_install,
            run: lower_crown,
        },
        Scenario {
            name: "the_quality_details_light_the_custom_tile",
            seed: existing_install,
            run: custom_quality_tile,
        },
    ]
}

/// Balanced, the tile of a new user, never stands beside another sample count.
fn custom_quality_tile(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let settings = ui.global::<SettingsModel>();
    let fresh = settings.get_quality_preset_index();
    ctx.expect(
        fresh == 1,
        "default-tile",
        format!("a fresh profile lights tile {fresh}"),
    );
    settings.invoke_target_samples_changed(10);
    pump(300);
    let (tile, samples) = (
        settings.get_quality_preset_index(),
        settings.get_target_samples_count(),
    );
    ctx.expect(
        tile == 3 && samples == 1024,
        "custom-tile",
        format!("after 1024 samples the tile is {tile} and the count {samples}"),
    );
}

/// The trace's answer is held: the chip stays on the hint until it is released.
fn held_range_trace(ctx: &mut Ctx<'_>) {
    let hold = harness_support::RANGE_TRACES.hold_next();
    let ui = ctx.app.ui().clone_strong();
    if !template_design(ctx, Card::First) {
        return;
    }
    let model = ui.global::<RiRangeModel>();
    let editor = ui.global::<EditorModel>();
    let observed = || {
        format!(
            "chip state {}, captured trace serial {:?}, parked {}, kept {:?}, solve state {:?}, solving {}",
            model.get_chip_state(),
            hold.request(),
            hold.parked(),
            hold.kept(),
            editor.get_solve_state(),
            editor.get_solve_running(),
        )
    };
    if let Err(why) = reach("the range trace is held", WORK, || {
        model.get_chip_state() == 1 && hold.parked() == 1
    }) {
        ctx.expect(
            false,
            "timeout",
            format!("{why}. Before release, {}", observed()),
        );
        return;
    }
    pump(300);
    ctx.expect(model.get_chip_state() == 1, "held-hint", observed());
    hold.release();
    if let Err(why) = reach("the traced range lands", WORK, || model.get_chip_state() == 2) {
        ctx.expect(
            false,
            "timeout",
            format!("{why}. After release, {}", observed()),
        );
    }
    ctx.expect(hold.kept() == [true], "held-trace-kept", observed());
}

/// A zoom makes the pictures of the comparison window those of an older view until the new
/// pair lands.
fn unsettled_comparison(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !template_design(ctx, Card::First) {
        return;
    }
    let editor = ui.global::<EditorModel>();
    editor.invoke_snapshot_design();
    if !ctx.wait_for("a snapshot is held", WORK, || editor.get_has_snapshot()) {
        return;
    }
    if !ctx.expect(
        nudge_first_tier(&ui),
        "edit-design",
        "the design could not be changed",
    ) {
        return;
    }
    ui.global::<CompareModel>().invoke_open_snapshot();
    if !ctx.expect(
        wait_open(SecondaryWindow::Compare, true, 10),
        "compare-window",
        "the comparison window did not open",
    ) {
        return;
    }
    let Some(window) = harness_support::compare_window() else {
        ctx.expect(false, "compare-window", "the comparison window is gone");
        return;
    };
    if !ctx.wait_for("the comparison settles", WORK, || {
        harness_support::comparison_unsettled().is_none()
    }) {
        return;
    }
    let model = window.global::<CompareModel>();
    model.invoke_zoom(120.0);
    let at_once = harness_support::comparison_unsettled();
    ctx.expect(
        at_once.as_deref() == Some("the pictures are of an older view"),
        "older-view",
        format!("after the zoom: {at_once:?}"),
    );
    ctx.wait_for("the new pair lands", WORK, || {
        harness_support::comparison_unsettled().is_none()
    });
    model.invoke_close();
    pump(400);
    let closed = harness_support::comparison_unsettled();
    ctx.expect(
        closed.as_deref() == Some("no comparison is open"),
        "closed-comparison",
        format!("after closing: {closed:?}"),
    );
}

/// The longest a tilt average or an optimize run of these checks may take.
const LONG_WORK: Duration = Duration::from_mins(20);

/// Where the labels that start with the tilt caption lie: left, top, width and height.
fn tilt_labels(app: &HarnessApp) -> Vec<[f32; 4]> {
    app.main_view()
        .elements()
        .iter()
        .filter(|element| {
            element
                .accessible_label()
                .is_some_and(|label| label.starts_with("Tilt average"))
        })
        .map(|element| {
            let (at, size) = (element.absolute_position(), element.size());
            [at.x, at.y, size.width, size.height]
        })
        .collect()
}

/// The place of the component `name`: left, top, width and height.
fn place_of(app: &HarnessApp, name: &str) -> Option<[f32; 4]> {
    let element = app
        .main_view()
        .root
        .query_descendants()
        .match_inherits(name)
        .find_first()?;
    let (at, size) = (element.absolute_position(), element.size());
    Some([at.x, at.y, size.width, size.height])
}

/// Whether `inner` lies inside `outer`, with 1 px of slack.
fn lies_in(inner: [f32; 4], outer: [f32; 4]) -> bool {
    inner[0] >= outer[0] - 1.0
        && inner[1] >= outer[1] - 1.0
        && inner[0] + inner[2] <= outer[0] + outer[2] + 1.0
        && inner[1] + inner[3] <= outer[1] + outer[3] + 1.0
}

/// The Baseline card is folded in a narrow view, shows its tilt averages once it is opened, and
/// fits into the view of a window 640 px wide.
fn unfolded_card(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    ctx.app.set_size(1920, 1152);
    ui.global::<SolidPreviewModel>().set_view_mode(0);
    let baseline = ui.global::<BaselineModel>();
    if !ctx.wait_for("the Baseline has figures", WORK, || baseline.get_card_compared()) {
        return;
    }
    baseline.invoke_measure_tilt();
    if !ctx.wait_for("the tilt averages are measured", LONG_WORK, || {
        !baseline.get_measuring_tilt() && baseline.get_card_has_tilt()
    }) {
        return;
    }
    pump(500);
    let folded = tilt_labels(ctx.app);
    ctx.expect(
        folded.is_empty(),
        "card-folded",
        format!("the folded card shows a tilt caption: {folded:?}"),
    );
    let opened = super::live_figures_caption::set_card_folded(ctx, false);
    if !ctx.expect(
        opened,
        "card-opens",
        "the card did not open by its Show Figures button",
    ) {
        return;
    }
    pump(500);
    let shown = tilt_labels(ctx.app);
    let card = place_of(ctx.app, "EditFigures");
    ctx.expect(
        matches!((shown.as_slice(), card), ([caption], Some(card)) if lies_in(*caption, card)),
        "card-shows-tilt",
        format!("captions {shown:?}, card {card:?}"),
    );
    ctx.app.set_size(640, 900);
    ui.global::<ParametersModel>().invoke_collapse();
    pump(500);
    let card = place_of(ctx.app, "EditFigures");
    let view = place_of(ctx.app, "SolidViewportView");
    ctx.expect(
        matches!((card, view), (Some(card), Some(view)) if lies_in(card, view)),
        "card-fits",
        format!("card {card:?}, view {view:?}"),
    );
}

/// The pixels of the picture on the page of Cutting Mode.
fn step_picture(model: &CuttingModeModel<'_>) -> Option<Vec<u8>> {
    model
        .get_stone_image()
        .to_rgba8()
        .map(|pixels| pixels.as_bytes().to_vec())
}

/// Settles the Solid view and records a finding when it does not.
fn settled(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let outcome = settle_solid_view(&ui);
    ctx.expect(
        outcome.is_ok(),
        "solid-settles",
        format!("{outcome:?}"),
    )
}

/// Right after a step the old picture, which has the right size, is refused; the settled one is
/// another stone, and a selected tier of the editor then has its handles.
fn picture_of_the_step(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    if !settled(ctx) {
        return;
    }
    let cutting = ui.global::<CuttingModeModel>();
    cutting.invoke_open_cutting_mode();
    if !ctx.wait_for("the first step is drawn", WORK, || {
        !cutting.get_busy() && cutting.get_step_count() > 1 && cutting.get_stone_drawn()
    }) {
        return;
    }
    if !settled(ctx) {
        return;
    }
    let first = step_picture(&cutting);
    cutting.invoke_next();
    let waiting = harness_support::solid_view_unsettled();
    ctx.expect(
        waiting.is_some(),
        "step-is-unsettled",
        "the Solid view called itself settled right after the step",
    );
    if !settled(ctx) {
        return;
    }
    let second = step_picture(&cutting);
    ctx.expect(
        second.is_some() && second != first,
        "step-stone",
        "the settled picture is still the one of the step before",
    );
    cutting.invoke_close();
    check_handles_on_return(ctx, &ui);
}

fn check_handles_on_return(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let cutting = ui.global::<CuttingModeModel>();
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    let solid = ui.global::<SolidPreviewModel>();
    if !ctx.wait_for("the editor owns the Solid picture again", WORK, || {
        !cutting.get_open()
            && viewport.get_view_owner() == 1
            && !viewport.get_view_only()
            && solid.get_solid_selected()
    }) || !settled(ctx) {
        return;
    }
    let Some(tier) = editor.get_tiers().iter().find(|row| row.name == "Crown Main") else {
        ctx.expect(false, "step-editor-tier", "the template has no Crown Main");
        return;
    };
    let tier = tier.index;
    let index = usize::try_from(tier).expect("a Crown Main row has a design index");
    let Some(identity) = editor.get_tier_form_identities().row_data(index) else {
        ctx.expect(false, "step-editor-tier", "Crown Main has no tier identity");
        return;
    };
    editor.invoke_pick_tier(tier);
    let manipulate = ui.global::<ManipulateModel>();
    let handles = ctx.wait_for("Crown Main has its angle and depth handles", WORK, || {
        editor.get_selected_tier_index() == tier
            && editor.get_tier_form_identities().row_data(index).as_ref() == Some(&identity)
            && harness_support::solved_masts_match_design()
            && manipulate.get_handles_visible()
            && manipulate.get_angle_visible()
            && manipulate.get_depth_visible()
            && manipulate.invoke_handle_hit_test(manipulate.get_angle_tip_x(), manipulate.get_angle_tip_y()) == 0
    });
    if !handles {
        ctx.expect(false, "step-editor-handles", harness_support::handles_hidden_reason(ui));
    }
}

/// The name and the size of the angle of every row of the tier table.
fn tier_angles(editor: &EditorModel<'_>) -> Option<Vec<(String, f32)>> {
    editor
        .get_tiers()
        .iter()
        .map(|tier| {
            let angle = tier.angle_full.trim().parse::<f32>().ok()?;
            Some((tier.name.to_string(), angle.abs()))
        })
        .collect()
}

/// The physical height independently solved from the current authored design.
fn crown_height() -> Option<f64> {
    let design = harness_support::editor_design()?;
    let solved = design.solve().ok()?;
    let scale = design.mm_per_unit_from_solved(&solved)?;
    Some(design.stone_proportions(&solved)?.crown_height? * scale)
}

fn caption_matches_height(editor: &EditorModel<'_>, height: f64) -> bool {
    editor.get_proportions_crown_height() == format!("{height:.3} mm").as_str()
}

/// The pixels of the picture of the variant `name`.
fn variant_pixels(variants: &VariantsModel<'_>, name: &str) -> Option<Vec<u8>> {
    variants
        .get_rows()
        .iter()
        .find(|row| row.name == name)
        .and_then(|row| row.picture.to_rgba8())
        .map(|pixels| pixels.as_bytes().to_vec())
}

/// Saves the design as the variant `name` and waits for its row and picture.
fn save_named(ctx: &mut Ctx<'_>, ui: &MainWindow, name: &str) -> bool {
    let variants = ui.global::<VariantsModel>();
    variants.invoke_begin_save(-1);
    pump(150);
    variants.set_form_name(name.into());
    variants.invoke_submit_form();
    ctx.wait_for("the variant is listed with its picture", WORK, || {
        let rows: Vec<(String, bool)> = variants
            .get_rows()
            .iter()
            .map(|row| (row.name.to_string(), row.has_picture))
            .collect();
        variant_ready(&rows, name)
    })
}

/// Waits for the solve of the change that was just made.
fn change_solved(ctx: &mut Ctx<'_>, editor: &EditorModel<'_>, before: Option<u64>) -> bool {
    ctx.wait_for("the changed design has a fresh solve", WORK, || {
        before.zip(harness_support::editor_generation()).is_some_and(|(before, now)| now > before)
            && !editor.get_solve_running()
            && editor.get_solve_state() == SolverState::Solved
            && harness_support::solved_masts_match_design()
            && harness_support::solid_view_unsettled().is_none()
    })
}

fn lower_table(ctx: &mut Ctx<'_>, editor: &EditorModel<'_>) -> bool {
    const EXACT_SCALE: i32 = 2;
    let Some(table) = editor.get_tiers().iter().find(|row| row.name == "Table") else {
        return ctx.expect(false, "crown-table", "the template has no Table");
    };
    // This template pins the flat Table to an exact mast. Tilting the other crown facets
    // leaves that plane at its original height, so bring the Table down too.
    if !ctx.expect(
        table.constraint_kind == EXACT_SCALE
            && table.constraint_text.parse::<f64>().is_ok_and(|mast| mast > 0.28),
        "crown-table",
        format!("the Table has no exact mast above 0.28: {:?}", table.constraint_text),
    ) {
        return false;
    }
    let generation = harness_support::editor_generation();
    editor.invoke_save_tier(
        table.index, table.angle_full, table.constraint_kind, "0.28".into(),
        table.name, table.indices_full,
    );
    change_solved(ctx, editor, generation)
        && ctx.expect(
            editor.get_tiers().iter().any(|row| row.index == table.index
                && row.constraint_kind == EXACT_SCALE
                && row.constraint_text.parse::<f64>().is_ok_and(|mast| (mast - 0.28).abs() < 1e-9)),
            "crown-table-mast", "the edited Table did not retain the new exact mast",
        )
}

/// A lower crown solves and gives another picture. Undo restores the original design.
fn lower_crown(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    editor.set_inspector_tab(4);
    let variants = ui.global::<VariantsModel>();
    variants.set_view(1);
    variants.invoke_refresh();
    pump(300);
    let Some(start) = tier_angles(&editor) else {
        ctx.expect(false, "tier-angles", "an angle of the tier table cannot be read");
        return;
    };
    if !save_named(ctx, &ui, "A") {
        return;
    }
    let nudges = match side_nudges(&start, 'C', 0.85) {
        Ok(nudges) => nudges,
        Err(why) => {
            ctx.expect(false, "crown-tiers", why);
            return;
        }
    };
    let original = harness_support::editor_design();
    let before = crown_height();
    if !ctx.expect(
        original.is_some() && before.is_some_and(|height| caption_matches_height(&editor, height)),
        "original-crown",
        format!("before the edit: {before:?} mm, shown {:?}", editor.get_proportions_crown_height()),
    ) {
        return;
    }
    for &(position, degrees) in &nudges {
        let generation = harness_support::editor_generation();
        editor.invoke_nudge_angle(position, degrees);
        if !change_solved(ctx, &editor, generation) {
            return;
        }
    }
    if !lower_table(ctx, &editor) || !save_named(ctx, &ui, "B") {
        return;
    }
    let after = crown_height();
    ctx.expect(
        before.zip(after).is_some_and(|(before, after)| before - after > 0.001)
            && after.is_some_and(|height| caption_matches_height(&editor, height)),
        "lower-crown",
        format!("the crown height went from {before:?} to {after:?} mm, now shown {:?}", editor.get_proportions_crown_height()),
    );
    let pictures = pictures_differ(
        variant_pixels(&variants, "A").as_deref(),
        variant_pixels(&variants, "B").as_deref(),
    );
    ctx.expect(
        pictures.is_ok(),
        "variant-pictures",
        format!("{pictures:?}"),
    );
    for _ in 0..=nudges.len() {
        let generation = harness_support::editor_generation();
        editor.invoke_undo();
        if !change_solved(ctx, &editor, generation) {
            return;
        }
    }
    let back = tier_angles(&editor);
    let restored = original.zip(harness_support::editor_design()).is_some_and(|(original, restored)| {
        original == restored && original.tier_ids_eq(&restored)
    });
    ctx.expect(
        back.as_ref() == Some(&start) && restored
            && before.is_some_and(|height| caption_matches_height(&editor, height)),
        "undo-angles",
        format!("Undo left the angles at {back:?}"),
    );
}

/// Whether the gestures card ("IN THE VIEW") is on the main window.
fn card_is_there(ctx: &Ctx<'_>) -> bool {
    !ctx.app.main_view().by_label("IN THE VIEW").is_empty()
}

/// The card opens on a fresh profile; once marked as seen it stays closed, also after another
/// view.
fn seen_gestures_card(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !template_design(ctx, Card::First) {
        return;
    }
    let solid = ui.global::<SolidPreviewModel>();
    solid.set_view_mode(0);
    pump(300);
    if !ctx.expect(
        card_is_there(ctx),
        "card-opens",
        "the gestures card did not open by itself",
    ) {
        return;
    }
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_gestures_seen_set(true);
    viewport.set_gestures_seen(true);
    pump(300);
    ctx.expect(
        !card_is_there(ctx),
        "card-closed",
        "the card stayed open after it was marked as seen",
    );
    solid.set_view_mode(3);
    pump(300);
    solid.set_view_mode(0);
    pump(300);
    ctx.expect(
        !card_is_there(ctx),
        "card-stays-closed",
        "the card came back after another view",
    );
}
