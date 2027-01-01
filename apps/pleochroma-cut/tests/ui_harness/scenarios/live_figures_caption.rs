//! The view card's title, caption and "no light" state, from real results of the figures
//! worker on a library design's picture.
//!
//! Every scenario seeds the library, keeps the editor's design unsaved and clicks a library
//! row, so the row is shown view-only and the card rates it. Nothing here writes a property
//! that is checked. The fixtures are the Center measurement (the harness traces no picture,
//! so the overlay that measures it never runs), written once for the stone on screen, and
//! the results written by hand that go through the card's receiver, since
//! no real stone gives a figure that was not measured.
//! The library rows are the designs of `library_designs`.

use super::{
    Scenario,
    copy_figures::copy_or_report,
    dialogs::nudge_first_tier,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    main_window::{select_render_view, select_top_tab_model},
};
use crate::support::{
    Ctx, WindowView,
    app::{pump, wait_until},
    library_designs,
};
use pleochroma::{
    color::metrics::{AsetAreaShares, GemOpticalMetrics},
    observation::{ObservationReason, ObservationStatus},
};
use pleochroma_cut::{
    BaselineModel, CrystalAxisModel, EditorModel, LibraryModel, MainWindow, OpticalModel,
    SettingsModel, SolidPreviewModel, ViewportModel, gui::harness_push_view_metrics,
    harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;
use std::{fs, time::Duration};

mod card_fold;
pub(super) use card_fold::{set_card_folded, unfold};

/// How long one evaluation of the figures may take in a debug build.
const WAIT: Duration = Duration::from_secs(60);
/// The window of the wide card.
const WIDE: (u32, u32) = (2560, 1440);
/// `LightingPreset::ALL` positions of the Light Tent and the Grading tray.
const LIGHT_TENT: i32 = 0;
const GRADING_TRAY: i32 = 1;
/// `ViewportModel.set_view` poses: from the front, from the top.
const FRONT: i32 = 0;
const TOP: i32 = 1;
/// The sentence of a view whose lighting gives white paper no light.
const NO_LIGHT: &str = "No light in this view to measure.";
/// The line under the Center card's title.
const CENTER_LINE: &str = "Table up under the grading tray";
/// The caption of the standard.
const STANDARD: &str = "Under the grading tray, head shadow 16\u{b0}";

fn scenario(name: &'static str, run: fn(&mut Ctx<'_>)) -> Scenario {
    Scenario {
        name,
        seed: existing_install,
        run,
    }
}

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        scenario(
            "live_figures_caption_names_lighting_and_head",
            names_lighting_and_head,
        ),
        scenario("the_title_follows_the_pose", title_follows_the_pose),
        scenario(
            "the_caption_is_one_line_at_every_pose",
            one_line_at_every_pose,
        ),
        scenario("one_design_reads_the_same_on_both_cards", both_cards),
        scenario(
            "a_library_design_in_another_material_says_so",
            another_material,
        ),
        scenario("the_center_block_names_its_own_standard", center_standard),
        scenario("a_view_without_light_says_so", without_light),
        scenario(
            "the_view_card_shows_dashes_for_an_unmeasured_result",
            dashes_for_unmeasured,
        ),
        scenario("zero_is_not_missing", zero_is_not_missing),
        scenario(
            "a_catalogue_stone_keeps_its_preview",
            catalogue_keeps_preview,
        ),
    ]
}

/// Clicks library row `row` and waits until its design is the picture, view-only, with its own
/// caption.
fn show_row(ctx: &mut Ctx<'_>, ui: &MainWindow, row: usize) -> bool {
    let library = ui.global::<LibraryModel>();
    let viewport = ui.global::<ViewportModel>();
    let Some(item) = library.get_diagram_list().row_data(row) else {
        return ctx.expect(
            false,
            "library-row",
            format!("the library has no row {row}"),
        );
    };
    let entry_id = i64::from(item.id);
    library.invoke_select_diagram(item.id);
    // The row's own stone: a late result of the one shown before is another stone too.
    let arrived = wait_until(WAIT, || {
        viewport.get_view_owner() == 2
            && harness_support::held_stone().is_some_and(|(held_row, key)| {
                held_row == Some(entry_id) && viewport.get_figures_stone().as_str() == key
            })
    });
    ctx.expect(
        arrived,
        "library-figures",
        format!(
            "the figures of row {row} (design {entry_id}) did not arrive: {}",
            card_state(ui)
        ),
    )
}

/// What the figures and the Center card depend on, for a finding's message.
fn card_state(ui: &MainWindow) -> String {
    let viewport = ui.global::<ViewportModel>();
    format!(
        "figures_stone {:?}, center_stone {:?}, held (row, stone) {:?}, view owner {}, \
         no light {}, center measurement running {}, toast {:?}",
        viewport.get_figures_stone(),
        viewport.get_center_stone(),
        harness_support::held_stone(),
        viewport.get_view_owner(),
        viewport.get_figures_no_light(),
        ui.global::<OpticalModel>().get_pattern_looking(),
        ui.get_toast_visible().then(|| ui.get_toast_message()),
    )
}

/// Expects the Center card of the stone measured by hand.
fn expect_center_back(ctx: &mut Ctx<'_>, ui: &MainWindow, check: &str) {
    let shown = ctx.app.main_view().has("CENTER");
    ctx.expect(
        shown,
        check,
        format!("\"CENTER\" is not shown: {}", card_state(ui)),
    );
}

/// A library design's picture, Path-Traced, over an unsaved editor design.
pub(super) fn library_view(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    if !ctx.relaunch_with_library(&library_designs()) {
        return None;
    }
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for("the new design's first solve ends", WAIT, || {
        !editor.get_solve_running()
    });
    if !ctx.expect(
        nudge_first_tier(&ui),
        "unsaved-design",
        "the design could not be edited",
    ) {
        return None;
    }
    select_top_tab_model(ctx.app, 0);
    select_render_view(ctx.app, 0);
    ui.global::<SolidPreviewModel>().set_view_mode(1);
    pump(300);
    show_row(ctx, &ui, 0).then(|| {
        unfold(ctx);
        ui.clone_strong()
    })
}

pub(super) fn set_head(ui: &MainWindow, degrees: f32) {
    let settings = ui.global::<SettingsModel>();
    settings.set_head_shadow_deg(degrees);
    settings.invoke_head_shadow_changed(degrees);
}

/// Waits until the card states `caption`.
pub(super) fn wait_caption(ctx: &mut Ctx<'_>, ui: &MainWindow, caption: &str) -> bool {
    let viewport = ui.global::<ViewportModel>();
    ctx.wait_for(&format!("the card states {caption:?}"), WAIT, || {
        viewport.get_figures_caption().as_str() == caption
    })
}

/// Expects (or expects not) an element labelled `label`.
pub(super) fn expect_label(ctx: &mut Ctx<'_>, label: &str, wanted: bool, check: &str) {
    let shown = ctx.app.main_view().has(label);
    ctx.expect(
        shown == wanted,
        check,
        format!("{label:?}: shown {shown}, wanted {wanted}"),
    );
}

/// Whether some label of the main window starts with `prefix`.
fn any_row(ctx: &Ctx<'_>, prefix: &str) -> bool {
    ctx.app
        .main_view()
        .labels()
        .iter()
        .any(|label| label.starts_with(prefix))
}

fn names_lighting_and_head(ctx: &mut Ctx<'_>) {
    let Some(ui) = library_view(ctx) else {
        return;
    };
    ui.global::<ViewportModel>()
        .invoke_lighting_changed(LIGHT_TENT);
    set_head(&ui, 16.0);
    let tent = "Under Light Tent, head shadow 16\u{b0}";
    if wait_caption(ctx, &ui, tent) {
        pump(200);
        expect_label(ctx, tent, true, "caption-drawn");
    }
    set_head(&ui, 0.0);
    wait_caption(ctx, &ui, "Under Light Tent, no head shadow");
    ctx.check_health("view card with its caption");
}

fn title_follows_the_pose(ctx: &mut Ctx<'_>) {
    let Some(ui) = library_view(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    for (pose, table_up, title, other) in [
        (TOP, true, "FACE-UP", "THIS VIEW"),
        (FRONT, false, "THIS VIEW", "FACE-UP"),
        (TOP, true, "FACE-UP", "THIS VIEW"),
    ] {
        viewport.invoke_set_view(pose);
        ctx.wait_for(&format!("the figures of a {title} view"), WAIT, || {
            viewport.get_figures_table_up() == table_up
        });
        pump(200);
        expect_label(ctx, title, true, "card-title");
        expect_label(ctx, other, false, "card-title-other");
    }
}

fn one_line_at_every_pose(ctx: &mut Ctx<'_>) {
    let Some(ui) = library_view(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_lighting_changed(GRADING_TRAY);
    set_head(&ui, 16.0);
    viewport.invoke_set_view(FRONT);
    ctx.wait_for("the tilted figures", WAIT, || {
        !viewport.get_figures_table_up()
    });
    wait_caption(ctx, &ui, STANDARD);
    viewport.invoke_lighting_changed(LIGHT_TENT);
    wait_caption(ctx, &ui, "Under Light Tent, head shadow 16\u{b0}");
}

fn both_cards(ctx: &mut Ctx<'_>) {
    let Some(ui) = library_view(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_lighting_changed(GRADING_TRAY);
    set_head(&ui, 16.0);
    viewport.invoke_set_view(TOP);
    ctx.wait_for("the table-up figures", WAIT, || {
        viewport.get_figures_table_up()
    });
    wait_caption(ctx, &ui, STANDARD);
    expect_label(ctx, "FACE-UP", true, "card-title");
    // The same design, now the editor's: its card states the same line.
    let editor = ui.global::<EditorModel>();
    editor.invoke_load_selected();
    pump(300);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
    }
    ctx.wait_for("the row is the editor's design", WAIT, || {
        viewport.get_shows_editor_design() && !editor.get_solve_running()
    });
    let baseline = ui.global::<BaselineModel>();
    ctx.wait_for("the editor card states the standard", WAIT, || {
        baseline.get_card_subtitle().as_str() == STANDARD
    });
}

/// The name the Stone tab's list shows for the traced material.
fn picked(ui: &MainWindow) -> String {
    ui.global::<ViewportModel>()
        .get_traced_material_name()
        .to_string()
}

fn another_material(ctx: &mut Ctx<'_>) {
    let Some(ui) = library_view(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    let own = picked(&ui);
    let other = if own == "Ruby" { "Spinel" } else { "Ruby" };
    let ending = format!(", shown as {other}");
    let ends = || viewport.get_figures_caption().ends_with(ending.as_str());
    let plain = || {
        let caption = viewport.get_figures_caption();
        !caption.is_empty() && !caption.contains("shown as")
    };
    ctx.wait_for("the row in its own material has no ending", WAIT, plain);
    viewport.invoke_library_material_chosen(other.into());
    ctx.wait_for("the caption names the picked material", WAIT, ends);
    viewport.invoke_library_material_chosen(own.as_str().into());
    ctx.wait_for("back at the own material the ending is gone", WAIT, plain);
    viewport.invoke_library_material_chosen(other.into());
    ctx.wait_for("the ending is back", WAIT, ends);
    if show_row(ctx, &ui, 1) {
        ctx.wait_for("another design starts without an ending", WAIT, plain);
    }
}

/// An edit of the unsaved design's material while a library row owns the viewport leaves
/// the link as it is and says nothing about the view.
fn catalogue_keeps_preview(ctx: &mut Ctx<'_>) {
    let Some(ui) = library_view(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    // The link is off, as after an earlier "Preview as..." of the design.
    viewport.invoke_preview_material_chosen("Spinel".into());
    pump(300);
    if !ctx.expect(
        !viewport.get_viewport_material_linked(),
        "preview-link-off",
        "Preview as did not unlink the view",
    ) {
        return;
    }
    let mark = harness_support::message_mark();
    let editor = ui.global::<EditorModel>();
    let before = harness_support::editor_design().map(|design| design.material);
    let _ = editor.invoke_commit_ri_override("1.70".into());
    pump(400);
    let after = harness_support::editor_design().map(|design| design.material);
    ctx.expect(
        before != after,
        "design-edited",
        "the typed index changed nothing",
    );
    let said = harness_support::messages_since(mark);
    let followed = "The view follows the design's material again.";
    ctx.expect(
        !viewport.get_viewport_material_linked()
            && !said.iter().any(|message| message.text == followed)
            && viewport.get_view_owner() == 2,
        "library-preview-kept",
        format!("an edit ended the library view's preview ({said:?})"),
    );
}

/// Writes a Center measurement for the stone the card's figures are of, once.
fn measure_center(ui: &MainWindow) {
    let viewport = ui.global::<ViewportModel>();
    viewport.set_center_stone(viewport.get_figures_stone());
    viewport.set_center_reflection_pct(31.0);
    viewport.set_center_static_pct(22.0);
    viewport.set_center_light_mix(58.0);
    pump(200);
}

fn center_standard(ctx: &mut Ctx<'_>) {
    let Some(ui) = library_view(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_set_view(FRONT);
    ctx.wait_for("the tilted figures", WAIT, || {
        !viewport.get_figures_table_up()
    });
    expect_label(ctx, "CENTER", false, "center-unmeasured");
    measure_center(&ui);
    expect_label(ctx, "CENTER", true, "center-card");
    expect_label(ctx, CENTER_LINE, true, "center-line");
    if show_row(ctx, &ui, 1) {
        pump(200);
        expect_label(ctx, "CENTER", false, "center-of-another-stone");
    }
    if show_row(ctx, &ui, 0) {
        viewport.invoke_set_view(FRONT);
        pump(200);
        expect_center_back(ctx, &ui, "center-back");
    }
}

/// A 1x1 Radiance picture without any light.
pub(super) fn dark_map(ctx: &mut Ctx<'_>) -> Option<String> {
    let bytes = crate::support::one_pixel_hdr([0; 4]);
    let path = ctx.scratch_file("hdr_dark.hdr");
    let written = fs::write(&path, bytes);
    ctx.expect(written.is_ok(), "dark-map", format!("{written:?}"))
        .then(|| path.to_string_lossy().into_owned())
}

/// Looks for the notice on the figures card, where it must track the current result.
pub(super) fn expect_no_light(ctx: &mut Ctx<'_>, wanted: bool, check: &str) {
    let notice = Control::named(NO_LIGHT).role(AccessibleRole::Text).inside_component("LiveFigures");
    let shown = !notice.find_all(&ctx.app.main_view()).is_empty();
    ctx.expect(shown == wanted, check, format!("the card's no-light notice: {shown}, wanted {wanted}"));
}

/// What the card shows without light, in the state it is in (open or folded).
pub(super) fn expect_dark_card(ctx: &mut Ctx<'_>, state: &str) {
    expect_no_light(ctx, true, "no-light-line");
    let rows = any_row(ctx, "Brilliance ") || any_row(ctx, "Bril ");
    ctx.expect(
        !rows,
        "no-light-rows",
        format!("{state}: a figure is shown without light"),
    );
    expect_label(ctx, "CENTER", false, "no-light-center");
    expect_label(ctx, "ZONES (ASET-STYLE)", false, "no-light-zones");
}

fn without_light(ctx: &mut Ctx<'_>) {
    let Some(ui) = library_view(ctx) else {
        return;
    };
    let Some(map) = dark_map(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    for (width, height) in [crate::support::app::DEFAULT_SIZE, WIDE] {
        ctx.app.set_size(width, height);
        pump(300);
        unfold(ctx);
        measure_center(&ui);
        expect_label(ctx, "CENTER", true, "center-before");
        crate::support::choose_hdr_map(&ui, &map);
        if !ctx.wait_for("the view has no light", WAIT, || {
            viewport.get_figures_no_light()
        }) {
            return;
        }
        pump(200);
        ctx.expect(
            viewport.get_figures_caption().is_empty(),
            "no-light-caption",
            "a caption names a lighting under which nothing was scored",
        );
        expect_dark_card(ctx, "open");
        expect_no_light_copy(ctx, &ui);
        if set_card_folded(ctx, true) {
            expect_dark_card(ctx, "folded");
            unfold(ctx);
        }
        // Another stone under the same dark map keeps the sentence.
        if show_row(ctx, &ui, 1) {
            pump(200);
            expect_dark_card(ctx, "another stone");
        }
        viewport.invoke_env_map_clear();
        ctx.wait_for("the light is back", WAIT, || {
            !viewport.get_figures_no_light() && !viewport.get_figures_caption().is_empty()
        });
        pump(200);
        expect_no_light(ctx, false, "recovered-line");
        expect_label(ctx, "CENTER", false, "center-of-another-stone");
        if show_row(ctx, &ui, 0) {
            ctx.wait_for("the center is measured", WAIT, || {
                WindowView::of("MainWindow", &ui).has("CENTER")
            });
            expect_center_back(ctx, &ui, "center-recovered");
            ctx.expect(
                any_row(ctx, "Brilliance ") || any_row(ctx, "Bril "),
                "recovered-rows",
                "the figures did not come back",
            );
        }
    }
    ctx.check_health("view card after a view without light");
}

/// The open rows of [`hand_result`], as a screen reader hears them.
const MEASURED_ROWS: [&str; 6] = [
    "Brilliance 0 %",
    "Fire 0.0 %",
    "Scintillation 40 %",
    "Windowing 5 %",
    "Extinction 29 %",
    "Contrast 27",
];
/// The open rows of a result without figures.
const UNMEASURED_ROWS: [&str; 5] = [
    "Brilliance, not measured",
    "Fire, not measured",
    "Scintillation, not measured",
    "Windowing, not measured",
    "Extinction, not measured",
];
/// The sign the card draws for a figure that was not measured.
const DASH: &str = "\u{2014}";

/// A measured result written by hand: a measured zero for Brilliance and Fire, Windowing
/// below and Extinction above its flag limit, and zones with a Contrast of 27.
pub(super) const fn hand_result() -> GemOpticalMetrics {
    GemOpticalMetrics {
        brilliance_pct: 0.0,
        fire_index: 0.0,
        scintillation_pct: 40.0,
        windowing_pct: 5.0,
        extinction_pct: 29.0,
        doubling_arcmin: 0.0,
        aset: Some(AsetAreaShares {
            red_pct: 44.0,
            green_pct: 19.0,
            blue_pct: 16.0,
            leak_pct: 9.0,
            lost_pct: 12.0,
            contrast: 27.0,
        }),
        status: Some(ObservationStatus::Measured),
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
        measured: true,
        fire_and_scintillation_measured: true,
        fire_measured: true,
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
    }
}

/// A result without figures for `reason`: the placeholder zeros.
const fn no_figures(reason: ObservationReason) -> GemOpticalMetrics {
    GemOpticalMetrics {
        scintillation_pct: 0.0,
        windowing_pct: 0.0,
        extinction_pct: 0.0,
        aset: None,
        status: Some(ObservationStatus::Unavailable(reason)),
        measured: false,
        fire_and_scintillation_measured: false,
        fire_measured: false,
        ..hand_result()
    }
}

fn push_result(ui: &MainWindow, metrics: &GemOpticalMetrics) {
    harness_push_view_metrics(ui, metrics);
    pump(200);
}

/// The bars the figure rows draw.
pub(super) fn bars(ctx: &Ctx<'_>) -> usize {
    ctx.app
        .main_view()
        .root
        .query_descendants()
        .match_id("FigureRow::bar_fill")
        .find_all()
        .len()
}

/// The spoken description of the element labelled `label`; `None` without one.
pub(super) fn description(ctx: &Ctx<'_>, label: &str) -> Option<String> {
    ctx.app.main_view().by_label(label).first().map(|element| {
        element
            .accessible_description()
            .map_or_default(|words| words.to_string())
    })
}

/// The open card of [`hand_result`]; `axis_bars` rows beside its six have a bar.
fn expect_measured_card(ctx: &mut Ctx<'_>, axis_bars: usize) {
    for row in MEASURED_ROWS {
        expect_label(ctx, row, true, "measured-row");
    }
    for row in UNMEASURED_ROWS {
        expect_label(ctx, row, false, "measured-row-dash");
    }
    // A doubling stone has one more row.
    let drawn = bars(ctx);
    ctx.expect(
        drawn >= 6 + axis_bars,
        "measured-bars",
        format!("{drawn} bars"),
    );
    let flagged = description(ctx, "Extinction 29 %");
    ctx.expect(
        flagged.as_deref() == Some("outside the usual range"),
        "measured-flag",
        format!("{flagged:?}"),
    );
}

/// The open card of a result without figures: dashes, and nothing of the result before.
pub(super) fn expect_unmeasured_card(ctx: &mut Ctx<'_>, ui: &MainWindow, axis_bars: usize) {
    for row in UNMEASURED_ROWS {
        expect_label(ctx, row, true, "unmeasured-row");
    }
    for row in MEASURED_ROWS {
        expect_label(ctx, row, false, "unmeasured-row-number");
    }
    expect_label(ctx, DASH, true, "unmeasured-sign");
    expect_label(ctx, "0 %", false, "unmeasured-zero");
    expect_label(ctx, "Contrast", false, "unmeasured-contrast");
    expect_label(ctx, "ZONES (ASET-STYLE)", false, "unmeasured-zones");
    let drawn = bars(ctx);
    ctx.expect(
        drawn == axis_bars,
        "unmeasured-bars",
        format!("{drawn} bars, wanted {axis_bars}"),
    );
    let flagged = description(ctx, "Extinction, not measured");
    ctx.expect(
        flagged.as_deref() == Some(""),
        "unmeasured-flag",
        format!("{flagged:?}"),
    );
    let viewport = ui.global::<ViewportModel>();
    let caption = viewport.get_figures_caption();
    let extinction = viewport.get_figures_extinction_note();
    ctx.expect(
        caption.is_empty() && extinction.is_empty(),
        "unmeasured-words",
        format!("caption {caption:?}, extinction {extinction:?}"),
    );
}

/// The folded line says `rows`.
pub(super) fn expect_folded(ctx: &mut Ctx<'_>, rows: [&str; 3]) {
    if !set_card_folded(ctx, true) {
        return;
    }
    for row in rows {
        expect_label(ctx, row, true, "folded-row");
    }
    unfold(ctx);
}

/// How many rows of the open card that are no figures of the result have a bar.
pub(super) fn axis_bars(ui: &MainWindow) -> usize {
    usize::from(
        !ui.global::<CrystalAxisModel>()
            .get_axis_angle_text()
            .is_empty(),
    )
}

/// Fails when a figure of a result without figures reads as a number or draws a bar,
/// a flag, the Contrast row, the zones or the caption stay, or the next result does not
/// bring the numbers back; open, folded, narrow and wide.
fn dashes_for_unmeasured(ctx: &mut Ctx<'_>) {
    let Some(ui) = library_view(ctx) else {
        return;
    };
    let axis = axis_bars(&ui);
    for (width, height) in [crate::support::app::DEFAULT_SIZE, WIDE] {
        ctx.app.set_size(width, height);
        pump(300);
        unfold(ctx);
        push_result(&ui, &hand_result());
        expect_measured_card(ctx, axis);
        expect_folded(ctx, ["Bril 0", "Wind 5", "Ext 29"]);
        push_result(&ui, &no_figures(ObservationReason::NoGeometry));
        expect_unmeasured_card(ctx, &ui, axis);
        expect_folded(
            ctx,
            [
                "Bril, not measured",
                "Wind, not measured",
                "Ext, not measured",
            ],
        );
        push_result(&ui, &hand_result());
        expect_measured_card(ctx, axis);
    }
    ctx.check_health("view card after a result without figures");
}

/// Checks the dark card's copy refusal and dismisses its exact toast after checking it once.
pub(super) fn expect_no_light_copy(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let mark = harness_support::message_mark();
    expect_copy(ctx, ui, "no-light-copy", "");
    let said = harness_support::messages_since(mark);
    if ctx.expect(
        matches!(said.as_slice(), [message] if message.window == "MainWindow"
            && message.kind == "info" && message.text == NO_LIGHT),
        "no-light-copy-refusal",
        format!("copying the dark result said {said:?}"),
    ) {
        ctx.expect_message(mark, "info", NO_LIGHT);
    }
}

/// Expects the card's copy callback to put `wanted` on the clipboard, or no write for "".
pub(super) fn expect_copy(ctx: &mut Ctx<'_>, ui: &MainWindow, check: &str, wanted: &str) {
    let viewport = ui.global::<ViewportModel>();
    if wanted.is_empty() {
        let _ = harness_support::take_clipboard_writes();
        viewport.invoke_copy_metrics();
        pump(300);
        let writes = harness_support::take_clipboard_writes().len();
        ctx.expect(writes == 0, check, format!("the refused copy made {writes} clipboard writes"));
        return;
    }
    let Some(copied) = copy_or_report(ctx, &viewport) else {
        return;
    };
    ctx.expect(
        copied == wanted,
        check,
        format!("copied {copied:?}, wanted {wanted:?}"),
    );
}

/// The text of [`hand_result`].
const HAND_COPY: &str = "Optical Metrics:\n\
    \u{2022} Scored under the grading tray, head shadow 16\u{b0}\n\
    \u{2022} Brilliance: 0.0%\n\
    \u{2022} Fire: 0.0%\n\
    \u{2022} Scintillation: 40.0%\n\
    \u{2022} Windowing: 5.0%\n\
    \u{2022} Extinction: 29.0%\n\
    \u{2022} Contrast: 27.0\n\
    \u{2022} Zones (ASET-style): Red 44.0% \u{b7} Green 19.0% \u{b7} Blue 16.0% \u{b7} \
    Dark 21.0% (Leak 9.0%, Lost 12.0%)";

/// Fails when a measured zero is drawn or copied as missing, a missing figure as zero,
/// a failure or a view without light keeps a number or lets one be copied, or the next
/// result does not restore the card.
fn zero_is_not_missing(ctx: &mut Ctx<'_>) {
    let Some(ui) = library_view(ctx) else {
        return;
    };
    let axis = axis_bars(&ui);
    push_result(&ui, &hand_result());
    expect_measured_card(ctx, axis);
    expect_copy(ctx, &ui, "zero-copy", HAND_COPY);

    let without_scintillation = GemOpticalMetrics {
        scintillation_pct: 0.0,
        fire_and_scintillation_measured: false,
        ..hand_result()
    };
    push_result(&ui, &without_scintillation);
    expect_label(ctx, "Fire 0.0 %", true, "zero-fire");
    expect_label(ctx, "Scintillation, not measured", true, "no-scintillation");
    let shorter = HAND_COPY.replace("\u{2022} Scintillation: 40.0%\n", "");
    expect_copy(ctx, &ui, "partial-copy", &shorter);
    push_result(
        &ui,
        &GemOpticalMetrics {
            fire_measured: false,
            ..without_scintillation
        },
    );
    expect_label(ctx, "Fire, not measured", true, "no-fire");
    expect_label(ctx, "Brilliance 0 %", true, "zero-brilliance");
    let shortest = shorter.replace("\u{2022} Fire: 0.0%\n", "");
    expect_copy(ctx, &ui, "no-fire-copy", &shortest);

    push_result(&ui, &no_figures(ObservationReason::NoGeometry));
    expect_unmeasured_card(ctx, &ui, axis);
    expect_copy(ctx, &ui, "failure-copy", "");

    push_result(&ui, &no_figures(ObservationReason::MissingReference));
    expect_dark_card(ctx, "after a failure");
    expect_label(ctx, "Brilliance, not measured", false, "no-light-dash");
    expect_no_light_copy(ctx, &ui);

    push_result(&ui, &hand_result());
    expect_no_light(ctx, false, "recovered-line");
    expect_measured_card(ctx, axis);
    wait_caption(ctx, &ui, STANDARD);
    expect_copy(ctx, &ui, "recovered-copy", HAND_COPY);
    ctx.check_health("view card after partial and missing results");
}
