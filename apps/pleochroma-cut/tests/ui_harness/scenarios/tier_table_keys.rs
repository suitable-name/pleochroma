//! Scenario: the keyboard walks a long, virtualized tier table.
//!
//! The tier table is a `ListView`, so only the rows in view exist. `long_tier_table_keys_scroll_a_far_row_into_view_and_keep_focus`
//! grows the table past any window, focuses it with a click on its first row and proves:
//! - only a part of the rows exists as elements;
//! - End scrolls the last tier into view (it did not exist before) and selects it;
//! - the table keeps the keyboard focus (Up moves on from the last tier);
//! - Home scrolls back to the first tier.

use super::{
    Scenario,
    dialogs::click_center,
    editor::{Card, show_edit_tab, template_design, tier_count},
    existing_install,
    design_helpers::tier_row,
};
use crate::support::{Ctx, HarnessApp, app::pump, driving};
use pleochroma_cut::EditorModel;
use slint::{ComponentHandle, platform::Key};
use uiprobe::AccessibleRole;

/// The rows the table is grown to: more than any window shows.
const ROWS: usize = 60;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "long_tier_table_keys_scroll_a_far_row_into_view_and_keep_focus",
        seed: existing_install,
        run: long_table_keys,
    }]
}

/// How many tier rows exist as elements.
fn existing_rows(app: &HarnessApp) -> usize {
    app.main_view()
        .elements()
        .into_iter()
        .filter(|element| {
            element.accessible_role() == Some(AccessibleRole::ListItem)
                && element
                    .accessible_label()
                    .is_some_and(|label| label.starts_with("Tier ") && label.contains(", angle"))
        })
        .count()
}

/// Whether row `number` exists and lies whole inside the table's own list element.
fn row_in_view(app: &HarnessApp, number: usize) -> bool {
    let list = app
        .main_view()
        .by_label("Tiers")
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::List));
    let (Some(list), Some(row)) = (list, tier_row(app, number)) else {
        return false;
    };
    let (list_at, list_size) = (list.absolute_position(), list.size());
    let (row_at, row_size) = (row.absolute_position(), row.size());
    row_at.y >= list_at.y - 0.5 && row_at.y + row_size.height <= list_at.y + list_size.height + 0.5
}

/// End and Home scroll a far row of a long tier table into view, and the table keeps the
/// keyboard focus. Not every row exists:
/// on a virtualized list a cursor that moves to a row that does not exist must scroll to it by its
/// row number, or the row never appears.
fn long_table_keys(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.set_tier_table_collapsed(false);
    let mut guard = 0;
    while tier_count(&ui) < ROWS && guard < ROWS * 2 {
        let last = i32::try_from(tier_count(&ui)).unwrap_or(1) - 1;
        editor.invoke_duplicate_tier(last);
        pump(40);
        guard += 1;
    }
    pump(300);
    let total = tier_count(&ui);
    if !ctx.expect(
        total >= ROWS,
        "long-table",
        format!("the table has {total} tier(s), expected at least {ROWS}"),
    ) {
        return;
    }
    ctx.expect(
        existing_rows(ctx.app) < total,
        "rows-are-virtualized",
        format!(
            "{} of {total} tier rows exist as elements; a virtualized list builds only the rows in view",
            existing_rows(ctx.app)
        ),
    );
    ctx.expect(
        tier_row(ctx.app, total).is_none(),
        "far-row-starts-absent",
        format!("tier {total} exists before anything scrolled to it"),
    );

    // A click on the first row focuses the table. The last Duplicate left the end tier
    // selected and scrolled into view, so select the first tier again as a viewport click does
    // to bring the top of the table back.
    editor.set_selected_tier_index(0);
    pump(200);
    let Some(first) = tier_row(ctx.app, 1) else {
        ctx.expect(false, "first-row", "the first tier row is not shown");
        return;
    };
    click_center(&ui, &first);
    pump(200);

    driving::stroke(ui.window(), Key::End);
    pump(200);
    ctx.expect(
        usize::try_from(editor.get_selected_tier_index()).ok() == Some(total - 1),
        "end-selects-last-tier",
        format!(
            "End selected tier index {}",
            editor.get_selected_tier_index()
        ),
    );
    ctx.expect(
        row_in_view(ctx.app, total),
        "end-scrolls-far-row-into-view",
        format!("tier {total} is not whole inside the table after End"),
    );

    // The focus stayed on the table: Up goes on from the last tier.
    driving::stroke(ui.window(), Key::UpArrow);
    pump(200);
    ctx.expect(
        usize::try_from(editor.get_selected_tier_index()).ok() == Some(total - 2),
        "table-keeps-focus-after-scroll",
        format!(
            "Up after End selected tier index {}, expected {}",
            editor.get_selected_tier_index(),
            total - 2
        ),
    );

    driving::stroke(ui.window(), Key::Home);
    pump(200);
    ctx.expect(
        editor.get_selected_tier_index() == 0 && row_in_view(ctx.app, 1),
        "home-scrolls-back-to-first-tier",
        format!(
            "Home selected tier index {}, first row in view: {}",
            editor.get_selected_tier_index(),
            row_in_view(ctx.app, 1)
        ),
    );
    ctx.check_health("long tier table keys");
}
