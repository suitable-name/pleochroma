//! The popover in small windows: its footer and its last row can be reached, and where it lies
//! over the card it takes the clicks.

use super::{
    super::aset_figures::open_live_card,
    MANUAL_LINK, VIEW_FIRE_AND_ROCK, editor_row, feed, full_view, lit_view, show_editor,
};
use crate::support::{
    Ctx,
    app::{DEFAULT_SIZE, pump, settle},
    driving::{self, center, send_pointer},
};
use pleochroma_cut::{
    EditorModel, LibraryModel, MainWindow, ViewportModel, harness_routes::control::Control,
    harness_support::take_clipboard_writes,
};
use slint::{ComponentHandle, platform::WindowEvent};
use std::time::Duration;

const CARD_LABEL: &str = "Copy the Figures";

/// Turns the wheel over the popover's scroll area to its end.
fn scroll_to_end(ctx: &Ctx<'_>) {
    let view = ctx.app.main_view();
    let area = view
        .root
        .query_descendants()
        .match_inherits("FiguresHelp")
        .find_first()
        .and_then(|popover| {
            popover
                .query_descendants()
                .match_inherits("ScrollView")
                .find_first()
        });
    let Some(area) = area else {
        return;
    };
    let (origin, size) = (area.absolute_position(), area.size());
    let at = slint::LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
    let window = ctx.app.ui().window();
    window.dispatch_event(WindowEvent::PointerMoved { position: at });
    window.dispatch_event(WindowEvent::PointerScrolled {
        position: at,
        delta_x: 0.0,
        delta_y: -100_000.0,
    });
    pump(300);
}

/// The popover lies in the window, its footer in the popover, and after scrolling to the end
/// `last_row` ends inside the scroll area (a scroll area in a short view is lower than a row
/// that wraps).
fn expect_reachable(ctx: &mut Ctx<'_>, height: u32, last_row: &str, state: &str) {
    scroll_to_end(ctx);
    let view = ctx.app.main_view();
    let Some(popover) = view
        .root
        .query_descendants()
        .match_inherits("FiguresHelp")
        .find_first()
    else {
        ctx.expect(false, "help-size-popover", format!("{state}: no popover"));
        return;
    };
    let inside = popover.query_descendants().find_all();
    let span = |wanted: &str| {
        inside
            .iter()
            .find(|element| {
                element
                    .accessible_label()
                    .is_some_and(|label| label.as_str() == wanted)
            })
            .map(|element| {
                let top = element.absolute_position().y;
                (top, top + element.size().height)
            })
    };
    let top = popover.absolute_position().y;
    let bottom = top + popover.size().height;
    let window_bottom = f32::from(u16::try_from(height).unwrap_or(u16::MAX));
    ctx.expect(
        top >= -0.5 && bottom <= window_bottom + 0.5,
        "help-size-window",
        format!("{state}: the popover spans {top} to {bottom} in {height}"),
    );
    let link = span(MANUAL_LINK);
    ctx.expect(
        link.is_some_and(|(from, to)| from >= top && to <= bottom + 0.5),
        "help-size-footer",
        format!("{state}: the manual link spans {link:?}, the popover {top} to {bottom}"),
    );
    let area = popover
        .query_descendants()
        .match_inherits("ScrollView")
        .find_first()
        .map(|area| {
            let from = area.absolute_position().y;
            (from, from + area.size().height)
        });
    let row = span(last_row);
    ctx.expect(
        matches!((area, row), (Some((from, to)), Some((above, below)))
            if to - from >= 20.0 && above < to && below > from && below <= to + 0.5),
        "help-size-last-row",
        format!("{state}: the last row spans {row:?}, the scroll area {area:?}"),
    );
}

/// Sizes the window and shows the picture: a narrow Design place shows one pane at a time, and
/// that is the side panel once a design is open.
fn size_on_picture(ctx: &Ctx<'_>, ui: &MainWindow, (width, height): (u32, u32)) {
    ctx.app.set_size(width, height);
    pump(300);
    ui.global::<EditorModel>().invoke_request_pane(0);
    pump(300);
}

/// Whether the popover covers the middle of the figures card.
fn covers_the_card(ctx: &Ctx<'_>) -> bool {
    let view = ctx.app.main_view();
    let popover = view
        .root
        .query_descendants()
        .match_inherits("FiguresHelp")
        .find_first();
    let cards = view.by_label(CARD_LABEL);
    let (Some(popover), Some(card)) = (popover, cards.first()) else {
        return false;
    };
    let (from, size) = (popover.absolute_position(), popover.size());
    let (card_from, card_size) = (card.absolute_position(), card.size());
    let x = card_from.x + card_size.width / 2.0;
    let y = card_from.y + card_size.height / 2.0;
    (from.x..from.x + size.width).contains(&x) && (from.y..from.y + size.height).contains(&y)
}

/// Opens the popover in a small window with the library list open, whose picture has no room
/// for it beside the card. Returns whether it lies over the card at one of the sizes.
fn open_over_the_card(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let viewport = ui.global::<ViewportModel>();
    [(720, 480), (900, 640), (1050, 640)]
        .into_iter()
        .any(|size| {
            viewport.set_figures_help_open(false);
            size_on_picture(ctx, ui, size);
            if ui.global::<LibraryModel>().get_panel_collapsed() {
                let button = Control::named("Show the Library List");
                let pressed = driving::press(ctx.app, button);
                pump(300);
                let shown = !ui.global::<LibraryModel>().get_panel_collapsed();
                let said = pressed.map(|credit| credit.judge(shown));
                ctx.expect(
                    shown && said.is_ok(),
                    "help-click-premise",
                    format!("{size:?}: the library list did not open: {said:?}"),
                );
            }
            feed(ui, &lit_view());
            viewport.set_figures_help_open(true);
            pump(300);
            covers_the_card(ctx)
        })
}

/// Clicks in the middle of the figures card, over whatever lies there.
///
/// No press of the card is recorded: the popover takes this click.
fn click_where_the_card_lies(ctx: &Ctx<'_>) {
    let view = ctx.app.main_view();
    let window = ctx.app.ui().window();
    let Some(at) = view
        .by_label(CARD_LABEL)
        .into_iter()
        .find_map(|card| center(window, &card, view.size))
    else {
        return;
    };
    send_pointer(window, at, None);
    send_pointer(window, at, Some(true));
    send_pointer(window, at, Some(false));
    pump(80);
}

/// In a small window the popover lies over the card, whose whole face copies the figures: a
/// click on the popover copies nothing, and the same click on the card alone does.
pub(super) fn click_stays(ctx: &mut Ctx<'_>) {
    if !open_live_card(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let over = open_over_the_card(ctx, &ui);
    if !ctx.expect(
        over,
        "help-click-premise",
        "the popover lies over the card in no small window with the library list open",
    ) {
        return;
    }
    let _ = take_clipboard_writes();
    click_where_the_card_lies(ctx);
    settle(300);
    let copied = take_clipboard_writes();
    ctx.expect(
        copied.is_empty(),
        "help-click-copies",
        format!("a click on the popover copied {copied:?}"),
    );
    ui.global::<ViewportModel>().set_figures_help_open(false);
    pump(200);
    let pressed = driving::pointer_press(ctx.app, Control::named(CARD_LABEL));
    let copied = ctx.wait_for(
        "the card copies its figures",
        Duration::from_secs(10),
        || !take_clipboard_writes().is_empty(),
    );
    match pressed {
        Ok(credit) => credit.judge(copied),
        Err(why) => {
            ctx.expect(false, "help-click-copies", why);
        }
    }
}

/// Both openers, in a narrow and in the default window, the view card also in the smallest.
pub(super) fn reachable(ctx: &mut Ctx<'_>) {
    if !open_live_card(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    for (width, height) in [(720, 480), (900, 640), DEFAULT_SIZE] {
        size_on_picture(ctx, &ui, (width, height));
        feed(&ui, &full_view());
        ui.global::<ViewportModel>().set_figures_help_open(true);
        pump(300);
        feed(&ui, &full_view());
        let [.., last] = VIEW_FIRE_AND_ROCK;
        expect_reachable(ctx, height, last, &format!("view card {width}x{height}"));
        ui.global::<ViewportModel>().set_figures_help_open(false);
        pump(200);
    }
    for (width, height) in [(900, 640), DEFAULT_SIZE] {
        size_on_picture(ctx, &ui, (width, height));
        if !show_editor(ctx, &ui) {
            return;
        }
        ui.global::<ViewportModel>().set_figures_help_open(true);
        pump(300);
        let own = editor_row(&ui, 3);
        expect_reachable(ctx, height, &own, &format!("editor card {width}x{height}"));
        ui.global::<ViewportModel>().set_figures_help_open(false);
        pump(200);
    }
    ctx.check_health("figures popover at the sizes");
}
