//! The popover's rows Rock difference, Fire not judged and Mean color spread.

use super::{
    COMPARISON, VIEW_FIRE_AND_ROCK, editor_row, expect_text, feed, full_view, open_popover,
    opened_view, set_interface, show_editor,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{MainWindow, ViewportModel};
use slint::{ComponentHandle, Model};

/// How the last three comparison rows of any card begin.
const NAMES: [&str; 3] = ["Rock difference ", "Fire not judged ", "Mean color spread "];

/// The rows of Rock difference, Fire not judged and Mean color spread stand in the
/// popover in Advanced and never in Simple, for either card, each card with its own values.
///
/// The view card is fed values no stone has; the editor card holds what the app rates for a
/// real design. Fails when a row is missing in Advanced, shows in Simple, or one card's
/// popover keeps the other's row.
pub(super) fn advanced_only(ctx: &mut Ctx<'_>) {
    let Some(ui) = opened_view(ctx) else {
        return;
    };
    feed(&ui, &full_view());
    for row in VIEW_FIRE_AND_ROCK {
        expect_text(ctx, row, true, "fire-view-advanced");
    }

    set_interface(ctx, true);
    feed(&ui, &full_view());
    open_popover(ctx, &ui);
    feed(&ui, &full_view());
    expect_text(ctx, COMPARISON, false, "fire-view-simple-heading");
    for row in VIEW_FIRE_AND_ROCK {
        expect_text(ctx, row, false, "fire-view-simple");
    }

    set_interface(ctx, false);
    if !show_editor(ctx, &ui) {
        return;
    }
    open_popover(ctx, &ui);
    let own = [1, 2, 3].map(|at| editor_row(&ui, at));
    for (row, name) in own.iter().zip(NAMES) {
        ctx.expect(
            row.starts_with(name) && !VIEW_FIRE_AND_ROCK.contains(&row.as_str()),
            "fire-editor-row",
            format!("the editor card's row is {row:?}, wanted one of {name:?}"),
        );
        expect_text(ctx, row, true, "fire-editor-advanced");
    }
    for row in VIEW_FIRE_AND_ROCK {
        expect_text(ctx, row, false, "fire-editor-stale");
    }

    set_interface(ctx, true);
    pump(300);
    open_popover(ctx, &ui);
    for row in &own {
        expect_text(ctx, row, false, "fire-editor-simple");
    }
}

/// The view's own result brings the three rows with it, after "Other skies".
pub(super) fn expect_view_rows(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let viewport = ui.global::<ViewportModel>();
    for (at, name) in (1..).zip(NAMES) {
        let row = viewport
            .get_figures_comparison()
            .row_data(at)
            .map_or_else(String::new, |row| row.text.to_string());
        ctx.expect(
            row.starts_with(name),
            "real-tray-fire",
            format!("row {at} of the view is {row:?}, wanted {name:?}"),
        );
        expect_text(ctx, &row, true, "real-tray-fire-shown");
    }
}
