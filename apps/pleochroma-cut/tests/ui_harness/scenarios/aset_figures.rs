//! Scenarios: the face-up Contrast figure and the Zones (ASET-style) block.
//!
//! `aset_figures_live_card` brings up the face-up figures card (the card of a picture that is not
//! the editor's design) in Path-Traced view, feeds it the figures
//! the render thread would push and checks what the card shows: the Contrast row and the zones block
//! with its split line in the Advanced interface, the `?` button that opens the "How the
//! Figures Are Measured" popover and the popover's closing, the absence of both when the figures
//! are not measured, and the Simple interface (Contrast only, no zones block). It also pins the
//! wording: no label reads "ASET Zones", and the popover carries the attribution sentence.
//!
//! `aset_figures_edit_and_compare` (in `baseline`) checks the Baseline card's Contrast cell and the
//! Compare window's Contrast row, its Zones (ASET-style) row and the lighting footnote, and that
//! the zones row is gone when the sides have no zones.
//!
//! `the_flag_limits_reach_the_card` checks that the limits above which the card flags Windowing and
//! Extinction arrive in the running window, and that the open and the folded card say which of the
//! two is outside the usual range.

mod baseline;
mod caption;
mod extinction;

use super::{
    Scenario,
    editor::solved_template,
    existing_install,
    live_figures_caption::set_card_folded,
    main_window::{select_render_view, select_top_tab_model},
};
use crate::support::{
    Ctx, WindowView,
    app::{DEFAULT_SIZE, pump, settle, wait_until},
    driving::{self, stroke},
};
pub(super) use baseline::{
    BRILLIANCE_CELL, CONTRAST_CELL, baseline_cells, show_baseline_cells, wait_for_live_baseline,
};
use pleochroma_cut::{
    MainWindow, PreferencesModel, SolidPreviewModel, ViewportModel,
    harness_effects::judges::cards::open_card_problem,
    harness_routes::control::Control,
};
use pleochroma_editor::figure_limits::{EXTINCTION_FLAG_PCT, WINDOWING_FLAG_PCT};
use slint::{ComponentHandle, Model, ModelRc, VecModel, platform::Key};
use std::time::Duration;

/// The card's accessible label (the whole card is the copy button).
const CARD_LABEL: &str = "Copy the Figures";
/// The `?` button's accessible label.
const HELP_LABEL: &str = "How these figures are measured";
/// The block title as the card prints it.
const ZONES_TITLE: &str = "ZONES (ASET-STYLE)";
/// The popover's title.
const POPOVER_TITLE: &str = "How the Figures Are Measured";
/// The part of the popover's attribution line that is checked.
const ATTRIBUTION: &str = "registered trademark of GIA";
/// The zones as shares of the face: red, green, blue, dark (they sum to 100).
const SHARES: [f32; 4] = [44.0, 19.0, 16.0, 21.0];
/// The split line the card prints under the legend.
const SPLIT: &str = "Dark = Leak 9 % + Lost 12 %";
/// The legend cells' accessible labels: the cells print bare numbers, the labels keep the full
/// reading.
const LEGEND: [&str; 4] = ["Red 44 %", "Green 19 %", "Blue 16 %", "Dark 21 %"];
/// The block's note beside its title ("any lighting" stands in the popover).
const ZONES_NOTE: &str = "% of the face";
/// The popover's footer link.
const MANUAL_LINK: &str = "Open in the Manual";
/// The fold button of a folded figures card.
const UNFOLD_LABEL: &str = "Show Figures";
/// The fold button of an open figures card.
const FOLD_LABEL: &str = "Fold Figures";
/// The words a flagged figure carries as its description.
const FLAG_WORDS: &str = "outside the usual range";
/// A window height at which the popover shows all of its text without scrolling.
const TALL_HEIGHT: u32 = 2800;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "aset_figures_live_card",
            seed: existing_install,
            run: live_card,
        },
        Scenario {
            name: "aset_figures_edit_and_compare",
            seed: existing_install,
            run: baseline::edit_and_compare,
        },
        Scenario {
            name: "the_flag_limits_reach_the_card",
            seed: existing_install,
            run: flag_limits,
        },
        Scenario {
            name: "edit_figures_caption_states_the_standard",
            seed: existing_install,
            run: caption::states_the_standard,
        },
        extinction::scenario(),
        Scenario {
            name: "the_card_shows_changes_only_in_a_comparison",
            seed: existing_install,
            run: baseline::changes_only_in_a_comparison,
        },
    ]
}

/// The card flags Windowing above 10 percent and Extinction above 9 percent on the real window.
fn flag_limits(ctx: &mut Ctx<'_>) {
    model_limits(ctx.app.ui());
    rendered_flags(ctx);
}

/// Each limit just below, on and just above. Fails when a limit is not pushed to the card (then
/// 0 is the limit), when the two are exchanged, or when a flag turns inclusive.
fn model_limits(ui: &MainWindow) {
    let viewport = ui.global::<ViewportModel>();
    let shown = viewport.get_windowing_flag_pct();
    assert_eq!(shown.to_bits(), WINDOWING_FLAG_PCT.to_bits());
    let shown = viewport.get_extinction_flag_pct();
    assert_eq!(shown.to_bits(), EXTINCTION_FLAG_PCT.to_bits());
    for (value, flagged) in [
        (10.0_f32.next_down(), false),
        (10.0, false),
        (10.0_f32.next_up(), true),
    ] {
        viewport.set_windowing_pct(value);
        let shown = viewport.get_windowing_flagged();
        assert_eq!(shown, flagged, "windowing {value}");
    }
    for (value, flagged) in [
        (9.0_f32.next_down(), false),
        (9.0, false),
        (9.0_f32.next_up(), true),
    ] {
        viewport.set_extinction_pct(value);
        let shown = viewport.get_extinction_flagged();
        assert_eq!(shown, flagged, "extinction {value}");
    }
}

/// Says that the card holds a measurement, as the push of a measured result does; without
/// it the card shows the written numbers as not measured.
pub(super) fn mark_measured(viewport: &ViewportModel<'_>) {
    viewport.set_figures_measured(true);
    viewport.set_figures_fire_measured(true);
    viewport.set_figures_scintillation_measured(true);
}

/// Writes the two figures on the card until they stay (see [`feed`]).
fn feed_flags(ui: &MainWindow, windowing: f32, extinction: f32) {
    let viewport = ui.global::<ViewportModel>();
    for _ in 0..10 {
        show_library_picture(ui);
        mark_measured(&viewport);
        viewport.set_windowing_pct(windowing);
        viewport.set_extinction_pct(extinction);
        pump(250);
        settle(300);
        if viewport.get_windowing_pct().to_bits() == windowing.to_bits()
            && viewport.get_extinction_pct().to_bits() == extinction.to_bits()
        {
            return;
        }
    }
}

/// Reads what the card's rows named `names` say: the open rows and the folded cells. Fails when
/// a row's flag is bound to the other figure's verdict, or a flag shows by color alone.
fn rendered_flags(ctx: &mut Ctx<'_>) {
    if !open_live_card(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    show_library_picture(&ui);
    open_folded_card(ctx);
    check_flag_rows(ctx, &ui, ["Windowing", "Extinction"], " %");
    let folded = set_card_folded(ctx, true);
    if !ctx.expect(
        folded,
        "flag-fold-button",
        format!("the figures card has no {FOLD_LABEL:?} button"),
    ) {
        return;
    }
    check_flag_rows(ctx, &ui, ["Wind", "Ext"], "");
    ctx.check_health("figures card with flagged figures");
}

/// Opens the card when it is folded; an open card is not pressed.
fn open_folded_card(ctx: &mut Ctx<'_>) {
    if ctx.app.main_view().has(UNFOLD_LABEL) {
        set_card_folded(ctx, false);
    }
}

/// Checks the four independent combinations of the two flags on the card.
fn check_flag_rows(ctx: &mut Ctx<'_>, ui: &MainWindow, names: [&str; 2], unit: &str) {
    for (values, flagged) in [
        ([11.0_f32, 9.0], [true, false]),
        ([10.0, 10.0], [false, true]),
        ([10.0, 9.0], [false, false]),
        ([11.0, 10.0], [true, true]),
    ] {
        feed_flags(ui, values[0], values[1]);
        let view = ctx.app.main_view();
        for ((name, value), wanted) in names.into_iter().zip(values).zip(flagged) {
            let label = format!("{name} {value:.0}{unit}");
            let said = view.by_label(&label).first().map(|element| {
                element
                    .accessible_description()
                    .is_some_and(|words| words == FLAG_WORDS)
            });
            ctx.expect(
                said == Some(wanted),
                "flag-words",
                format!("{label:?} at {values:?}: flagged {said:?}, wanted {wanted}"),
            );
        }
    }
}

/// Writes the figures the render thread pushes: Contrast and the zone shares, or "not measured"
/// (`None`).
fn write_figures(ui: &MainWindow, figures: Option<(f32, &[f32], &str)>) {
    let viewport = ui.global::<ViewportModel>();
    mark_measured(&viewport);
    viewport.set_brilliance_pct(62.0);
    viewport.set_fire_index(0.42);
    viewport.set_scintillation_pct(61.0);
    viewport.set_windowing_pct(9.0);
    viewport.set_extinction_pct(29.0);
    if let Some((contrast, shares, split)) = figures {
        viewport.set_contrast(contrast);
        viewport.set_aset_shares(ModelRc::new(VecModel::from(shares.to_vec())));
        viewport.set_aset_split_text(split.into());
    } else {
        viewport.set_contrast(-1.0);
        viewport.set_aset_shares(ModelRc::default());
        viewport.set_aset_split_text("".into());
    }
}

/// Whether the card still shows what [`write_figures`] wrote for `figures`.
fn figures_hold(ui: &MainWindow, figures: Option<(f32, &[f32], &str)>) -> bool {
    let viewport = ui.global::<ViewportModel>();
    let shares = viewport.get_aset_shares();
    match figures {
        Some((contrast, wanted, split)) => {
            viewport.get_contrast().to_bits() == contrast.to_bits()
                && viewport.get_aset_split_text().as_str() == split
                && shares.row_count() == wanted.len()
                && wanted.iter().enumerate().all(|(index, share)| {
                    shares
                        .row_data(index)
                        .is_some_and(|shown| shown.to_bits() == share.to_bits())
                })
        }
        None => viewport.get_contrast() < 0.0 && shares.row_count() == 0,
    }
}

/// Shows `figures` on the card: writes them and makes sure they stay.
///
/// The app measures the open design on a worker thread and pushes the real figures when it is
/// done, also in a harness run (`harness_support::disable_viewport_rendering` stops the tracing,
/// not the figures). [`pump`] advances mock time only, so such a push can land right after the
/// write and replace it: the card then shows the design's own shares, not the fed ones. The
/// figures are written again until they have stayed for 300 ms of real time.
fn feed(ui: &MainWindow, figures: Option<(f32, &[f32], &str)>) {
    for _ in 0..10 {
        show_library_picture(ui);
        write_figures(ui, figures);
        pump(250);
        settle(300);
        if figures_hold(ui, figures) {
            return;
        }
    }
}

/// Shows `figures` on the card and opens the card when it is folded.
///
/// Beside the side panel the picture is narrow, and a narrow card starts folded to one line (three
/// figures, no Contrast row, no zones block, no `?` button): the card's own fold button opens it.
pub(super) fn feed_open(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    figures: Option<(f32, &[f32], &str)>,
) {
    feed(ui, figures);
    // A narrow card folds on its own state, not on the preference: the button it offers says
    // whether it is folded.
    if ctx.app.main_view().has(UNFOLD_LABEL) && set_card_folded(ctx, false) {
        feed(ui, figures);
    }
}

/// Waits until the app has pushed its own figures for the open design and they have stopped
/// changing for a second of real time, so that no measurement is still on its way when the
/// scenario writes figures of its own (see [`feed`]). `false` when no figure came at all.
fn wait_for_measured_figures(ui: &MainWindow) -> bool {
    let viewport = ui.global::<ViewportModel>();
    let shown = || {
        (
            viewport.get_brilliance_pct().to_bits(),
            viewport.get_contrast().to_bits(),
            viewport.get_aset_split_text().to_string(),
        )
    };
    if !wait_until(Duration::from_secs(15), || {
        viewport.get_brilliance_pct() > 0.0 || viewport.get_contrast() >= 0.0
    }) {
        return false;
    }
    for _ in 0..10 {
        let before = shown();
        settle(1000);
        if shown() == before {
            break;
        }
    }
    true
}

/// The view with the figures card open on it: the card and its fold button show. A finding when not.
pub(super) fn open_card_view(ctx: &mut Ctx<'_>, state: &str) -> Option<WindowView> {
    let view = ctx.app.main_view();
    let problem = open_card_problem(state, view.has(CARD_LABEL), view.has(FOLD_LABEL));
    let open = problem.is_none();
    ctx.expect(open, "aset-card-open", problem.unwrap_or_default());
    open.then_some(view)
}

/// Whether some accessible label of the main window contains `part`.
fn any_label_contains(view: &WindowView, part: &str) -> bool {
    view.labels().iter().any(|label| label.contains(part))
}

/// Switches the interface mode through its header pill, or through the model when the pill cannot
/// be found.
pub(super) fn set_interface(ctx: &mut Ctx<'_>, simple: bool) {
    let label = if simple {
        "Simple Interface"
    } else {
        "Advanced Interface"
    };
    let credit = ctx.press_or_drive(Control::named(label), |app| {
        let prefs = app.ui().global::<PreferencesModel>();
        prefs.set_simple_mode(simple);
        prefs.invoke_simple_mode_changed(simple);
    });
    pump(250);
    if let Some(credit) = credit {
        let prefs = ctx.app.ui().global::<PreferencesModel>();
        credit.judge(prefs.get_simple_mode() == simple);
    }
}

/// Makes the picture a library design's (`ViewportModel.view_owner` 2): the face-up figures card
/// is the card of a picture that is not the editor's design. A solve's end hands the picture back
/// to the editor, so this is written again whenever the figures are.
fn show_library_picture(ui: &MainWindow) {
    let viewport = ui.global::<ViewportModel>();
    viewport.set_view_owner(2);
    viewport.set_shows_editor_design(false);
}

/// A library design's picture on the Design place, Path-Traced, with the figures card open and no
/// solve running.
pub(super) fn open_live_card(ctx: &mut Ctx<'_>) -> bool {
    let Some(ui) = solved_template(ctx) else {
        return false;
    };
    select_top_tab_model(ctx.app, 0);
    select_render_view(ctx.app, 0);
    show_library_picture(&ui);
    ui.global::<SolidPreviewModel>().set_view_mode(1);
    pump(400);
    if !wait_for_measured_figures(&ui) {
        return ctx.expect(
            false,
            "aset-measured",
            "the figures of the template design never came",
        );
    }
    true
}

/// The card, the Contrast row, the zones block, the popover and the Simple interface.
fn live_card(ctx: &mut Ctx<'_>) {
    if !open_live_card(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    card_rows(ctx, &ui);
    popover(ctx, &ui);
    unmeasured_and_simple(ctx, &ui);
}

/// Advanced: the Contrast row and the zones block with its split line.
fn card_rows(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let ui = ui.clone_strong();
    feed_open(ctx, &ui, Some((27.3, &SHARES, SPLIT)));
    let view = ctx.app.main_view();
    ctx.expect(
        view.has(CARD_LABEL),
        "aset-card",
        format!("the face-up figures card ({CARD_LABEL:?}) is not showing"),
    );
    ctx.expect(
        view.has("Contrast"),
        "aset-contrast-row",
        "the card shows no Contrast row once a Contrast figure is measured",
    );
    ctx.expect(
        view.has(ZONES_TITLE),
        "aset-block-advanced",
        format!("the Advanced card shows no {ZONES_TITLE:?} block"),
    );
    ctx.expect(
        view.has(SPLIT),
        "aset-split-line",
        format!("the Advanced card shows no {SPLIT:?} line"),
    );
    ctx.expect(
        view.has(ZONES_NOTE),
        "aset-note",
        format!("the zones block does not say {ZONES_NOTE:?} in its header"),
    );
    ctx.expect(
        !view.has("any lighting"),
        "aset-note-moved",
        "the zones block still carries the \"any lighting\" note (it belongs in the popover)",
    );
    for label in LEGEND {
        ctx.expect(
            view.has(label),
            "aset-legend-cell",
            format!("the zones legend has no cell labeled {label:?}"),
        );
    }
    ctx.expect(
        !any_label_contains(&view, "ASET Zones"),
        "aset-name",
        "a label of the card reads \"ASET Zones\"",
    );
    ctx.check_health("face-up card with Contrast and zones");
    ctx.sweep_main_at_sizes("Design place, face-up figures card with Contrast and zones");
    feed_open(ctx, &ui, Some((27.3, &SHARES, SPLIT)));
}

/// The ? button opens the popover; the title and the attribution line are in it.
fn popover(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let ui = ui.clone_strong();
    let viewport = ui.global::<ViewportModel>();
    let credit = match driving::press(ctx.app, Control::named(HELP_LABEL)) {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(
                false,
                "aset-help-button",
                format!("the card's {HELP_LABEL:?} button was not found: {why}"),
            );
            // GAP: the button is not reachable by label; the write it makes is driven.
            viewport.set_figures_help_open(true);
            None
        }
    };
    pump(300);
    let opened = viewport.get_figures_help_open();
    ctx.expect(
        opened,
        "aset-help-open",
        "the ? button did not open the popover (ViewportModel.figures_help_open is false)",
    );
    if let Some(credit) = credit {
        credit.judge(opened);
    }
    let view = ctx.app.main_view();
    ctx.expect(
        view.has(POPOVER_TITLE) || any_label_contains(&view, POPOVER_TITLE),
        "aset-popover-title",
        format!("the popover shows no {POPOVER_TITLE:?} title"),
    );
    // The attribution line is the last paragraph of the popover's scroll area, and a view lists
    // only what is on screen: it is read in a window tall enough to show the whole popover.
    ctx.app.set_size(DEFAULT_SIZE.0, TALL_HEIGHT);
    pump(200);
    let tall_view = ctx.app.main_view();
    ctx.expect(
        any_label_contains(&tall_view, ATTRIBUTION),
        "aset-popover-attribution",
        format!("the popover carries no attribution line (no label contains {ATTRIBUTION:?})"),
    );
    ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
    pump(200);
    ctx.expect(
        view.has(MANUAL_LINK),
        "aset-popover-manual",
        format!("the popover shows no {MANUAL_LINK:?} link in its footer"),
    );
    ctx.expect(
        !any_label_contains(&view, "ASET Zones"),
        "aset-name-popover",
        "a label of the popover reads \"ASET Zones\"",
    );
    ctx.check_health("figures popover open");
    ctx.sweep_main_at_sizes("Design place, figures popover");
    if !viewport.get_figures_help_open() {
        // The size sweep closed it (a resize or an outside press); open it again to close it.
        viewport.set_figures_help_open(true);
        pump(200);
    }
    stroke(ui.window(), Key::Escape);
    if viewport.get_figures_help_open() {
        // GAP: Escape does not close it here; the property is the popover's own state.
        viewport.set_figures_help_open(false);
        pump(200);
        ctx.expect(
            false,
            "aset-popover-escape",
            "Escape did not close the figures popover",
        );
    }
    ctx.check_health("figures popover closed");
}

/// Not measured: neither the row nor the block; then the Simple interface.
fn unmeasured_and_simple(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let ui = ui.clone_strong();
    feed_open(ctx, &ui, None);
    if let Some(view) = open_card_view(ctx, "unmeasured") {
        ctx.expect(
            !view.has("Contrast") && !view.has(ZONES_TITLE),
            "aset-absent-unmeasured",
            "the card shows Contrast or the zones block although nothing is measured",
        );
    }

    // Simple: Contrast stays, the zones block goes.
    feed_open(ctx, &ui, Some((27.3, &SHARES, SPLIT)));
    set_interface(ctx, true);
    feed_open(ctx, &ui, Some((27.3, &SHARES, SPLIT)));
    let view = ctx.app.main_view();
    ctx.expect(
        view.has("Contrast"),
        "aset-contrast-simple",
        "the Simple interface lost the Contrast row",
    );
    if let Some(view) = open_card_view(ctx, "Simple") {
        ctx.expect(
            !view.has(ZONES_TITLE) && !view.has(SPLIT),
            "aset-block-simple",
            "the Simple interface shows the Zones (ASET-style) block",
        );
    }
    ctx.check_health("face-up card, Simple interface");
    ctx.sweep_main_at_sizes("Design place, face-up figures card, Simple interface");
    set_interface(ctx, false);
    feed_open(ctx, &ui, Some((27.3, &SHARES, SPLIT)));
    let view = ctx.app.main_view();
    ctx.expect(
        view.has(ZONES_TITLE),
        "aset-block-back",
        "the zones block did not return with the Advanced interface",
    );
    ctx.check_health("face-up card, Advanced interface again");
}
