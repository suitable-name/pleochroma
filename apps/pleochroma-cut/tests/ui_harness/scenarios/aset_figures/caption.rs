//! The editor's figures card states the standard under its title.
//!
//! `edit_figures_caption_states_the_standard` reads the line on the card of a real design, in
//! the Advanced and in the Simple interface, while the picture previews another material, in the
//! wide layout, on the empty card and folded, and measures the room the line takes.

use super::{
    super::{
        editor::solved_template,
        live_figures_caption::set_card_folded,
        main_window::{select_render_view, select_top_tab_model},
    },
    CARD_LABEL, FOLD_LABEL, UNFOLD_LABEL, open_folded_card, set_interface, show_baseline_cells,
};
use crate::support::{
    Ctx,
    app::{DEFAULT_SIZE, pump},
};
use pleochroma_cut::{BaselineModel, MainWindow, ViewportModel};
use slint::ComponentHandle;
use std::time::Duration;

/// The line the card carries: the grading tray and its head shadow of 16 degrees.
const CAPTION: &str = "Under the grading tray, head shadow 16\u{b0}";
/// A line far longer than the card, as the file name of a map can make it.
const LONG_CAPTION: &str = "Under photo_studio_loft_hall_with_north_facing_windows_and_white_\
                            ceiling_4k.hdr, head shadow 16\u{b0}";
/// A window wide and tall enough for the card of the wide layout.
const WIDE: (u32, u32) = (2560, 1440);
/// The room one line under the title takes: 14 px of text and 3 px of gap.
const LINE_PX: f32 = 17.0;
/// The widest card the line alone may make: 280 px of text and 10 px of padding on each side.
const LINE_CARD_PX: f32 = 300.0;

/// Opens a design and runs the checks of this file.
pub(super) fn states_the_standard(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    select_top_tab_model(ctx.app, 0);
    select_render_view(ctx.app, 1);
    // The app's own push carries the line, before the scenario writes anything.
    let baseline = ui.global::<BaselineModel>();
    ctx.wait_for(
        "the app pushes the card's line",
        Duration::from_secs(30),
        || baseline.get_card_subtitle().as_str() == CAPTION,
    );

    shown(ctx, "Advanced");
    set_interface(ctx, true);
    shown(ctx, "Simple");
    set_interface(ctx, false);
    under_a_preview(ctx, &ui);

    ctx.app.set_size(WIDE.0, WIDE.1);
    pump(300);
    shown(ctx, "wide layout");
    // No cells: the card with its five blank rows states the standard too.
    show_baseline_cells(&ui, Vec::new());
    shown(ctx, "empty card");
    folded(ctx);
    room(ctx, &ui);
    ctx.check_health("editor card with its line under the title");
    ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
    pump(200);
}

/// Opens the card when it is folded and expects the line on it.
fn shown(ctx: &mut Ctx<'_>, state: &str) {
    open_folded_card(ctx);
    let view = ctx.app.main_view();
    ctx.expect(
        view.has(CAPTION),
        "card-caption",
        format!("{state}: the card does not state {CAPTION:?}"),
    );
}

/// While the picture previews another material the card states the same line.
fn under_a_preview(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let viewport = ui.global::<ViewportModel>();
    let other = if viewport.get_design_material_name().as_str() == "Ruby" {
        "Diamond"
    } else {
        "Ruby"
    };
    viewport.invoke_preview_material_chosen(other.into());
    pump(300);
    ctx.expect(
        viewport.get_traced_material_name().as_str() == other,
        "card-caption-preview",
        format!(
            "the picture does not preview {other}: it shows {:?} of a design in {:?}, linked {}, \
             toast {:?}",
            viewport.get_traced_material_name(),
            viewport.get_design_material_name(),
            viewport.get_viewport_material_linked(),
            ui.get_toast_message()
        ),
    );
    shown(ctx, "preview of another material");
    viewport.invoke_preview_back_to_design();
    pump(300);
}

/// The folded card draws no line; unfolding brings it back.
fn folded(ctx: &mut Ctx<'_>) {
    let done = set_card_folded(ctx, true);
    if !ctx.expect(
        done,
        "card-fold-button",
        format!("the figures card has no {FOLD_LABEL:?} button"),
    ) {
        return;
    }
    let view = ctx.app.main_view();
    ctx.expect(
        view.has(UNFOLD_LABEL) && !view.has(CAPTION),
        "card-caption-folded",
        "the folded card is not on screen or draws the line under the title",
    );
    shown(ctx, "unfolded again");
}

/// The width and height of the open card with `line` under its title.
fn card_size(ctx: &Ctx<'_>, ui: &MainWindow, line: &str) -> Option<(f32, f32)> {
    ui.global::<BaselineModel>().set_card_subtitle(line.into());
    pump(200);
    let view = ctx.app.main_view();
    view.by_label(CARD_LABEL)
        .first()
        .map(|card| (card.size().width, card.size().height))
}

/// No line takes no room, one line takes 17 px, and a long one neither wraps nor widens the
/// card beyond its cap.
fn room(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let (Some(none), Some(one), Some(long)) = (
        card_size(ctx, ui, ""),
        card_size(ctx, ui, CAPTION),
        card_size(ctx, ui, LONG_CAPTION),
    ) else {
        ctx.expect(false, "card-caption-room", "the card is not showing");
        return;
    };
    ctx.expect(
        (one.1 - none.1 - LINE_PX).abs() < 0.5,
        "card-caption-room",
        format!("the line takes {} px, wanted {LINE_PX}", one.1 - none.1),
    );
    ctx.expect(
        (long.1 - one.1).abs() < 0.5,
        "card-caption-long",
        format!(
            "a long line changes the height from {} to {}",
            one.1, long.1
        ),
    );
    ctx.expect(
        long.0 <= none.0.max(LINE_CARD_PX) + 0.5,
        "card-caption-long",
        format!("a long line widens the card to {} px", long.0),
    );
    let view = ctx.app.main_view();
    ctx.expect(
        view.has(FOLD_LABEL),
        "card-caption-long",
        "the fold button is gone under a long line",
    );
    ui.global::<BaselineModel>()
        .set_card_subtitle(CAPTION.into());
}
