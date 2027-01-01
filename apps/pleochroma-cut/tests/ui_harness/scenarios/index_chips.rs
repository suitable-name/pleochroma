//! Scenarios for whole index chips and filter counts that follow the cutting rows.
//!
//! An index cut off at the column's edge reads as another one (40 as 4), and one beyond the edge
//! is missing without a sign. Where the chips have no room the list is one text that ends in
//! "...".

use super::{
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    journeys::{staged_row, wait_cutting_rows},
    main_window::select_top_tab_model,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{AngleItem, EditorModel, LibraryModel, ViewportModel, harness_support};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::rc::Rc;
use uiprobe::AccessibleRole;

/// The places that list a step's indices: the tab of the page, and the columns by element id.
const PLACES: [(i32, &[&str]); 2] = [
    (
        1,
        &[
            "CuttingTableView::index_room",
            "CtStepPanel::step_room",
        ],
    ),
    (0, &["LibraryTiersView::index_room"]),
];
const WIDTHS: [u32; 3] = [1000, 1400, 1800];
const COUNTS: [i32; 5] = [3, 8, 12, 15, 40];
/// The grid of the step panel: it always shows chips, wrapped.
const STEP_ROOM: &str = "CtStepPanel::step_room";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "index_chips_stand_whole_in_their_column",
            seed: existing_install,
            run: chips_stand_whole,
        },
        Scenario {
            name: "a_two_index_step_marks_both_indices_in_the_window",
            seed: existing_install,
            run: a_two_index_step_marks_both_indices_in_the_window,
        },
        Scenario {
            name: "the_step_counts_follow_a_row_changed_in_place",
            seed: existing_install,
            run: the_step_counts_follow_a_row_changed_in_place,
        },
    ]
}

fn the_step_counts_follow_a_row_changed_in_place(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) || !wait_cutting_rows(ctx) {
        return;
    }
    ctx.app.set_size(1400, 900);
    select_top_tab_model(ctx.app, 1);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let rows = [(0, -1, "P1"), (1, -1, "P2"), (2, -1, "P3"), (3, 1, "C1")]
        .map(|(order_idx, side, code)| pleochroma_cut::AngleItem {
            order_idx,
            side,
            code: code.into(),
            facet: code.into(),
            ..staged_row(3).0
        });
    let updated = pleochroma_cut::AngleItem {
        side: 1,
        code: "C2".into(),
        facet: "C2".into(),
        ..rows[2].clone()
    };
    let rows = Rc::new(VecModel::from(Vec::from(rows)));
    let model = ModelRc::from(Rc::clone(&rows));
    editor.set_has_design(true);
    editor.set_cutting_rows(model.clone());
    pump(250);
    if !ctx.expect(
        editor.get_cutting_rows() == model,
        "staged-cutting-rows",
        "The editor should show the staged cutting row model before the change",
    ) {
        return;
    }
    let view = ctx.app.main_view();
    ctx.expect(
        !view.by_label("Pavilion (3)").is_empty() && !view.by_label("Crown (1)").is_empty(),
        "initial-step-counts",
        "Cutting Instructions should show three pavilion steps and one crown step",
    );

    rows.set_row_data(2, updated);
    pump(250);
    if !ctx.expect(
        editor.get_cutting_rows() == model,
        "kept-cutting-rows",
        "The editor should still show the staged cutting row model after the change",
    ) {
        return;
    }
    let view = ctx.app.main_view();
    ctx.expect(
        !view.by_label("Pavilion (2)").is_empty() && !view.by_label("Crown (2)").is_empty(),
        "step-counts-follow-a-row",
        "Changing a pavilion step to crown in the current model should update both counts",
    );
}

/// Gives the open design and the library design one step of `count` indices; the page shows the
/// library design's list in the Design place, and the step's own panel beside the cutting table.
fn stage(ctx: &Ctx<'_>, count: i32) {
    let ui = ctx.app.ui();
    let rows = || ModelRc::new(VecModel::from(vec![staged_row(count).0]));
    let editor = ui.global::<EditorModel>();
    editor.set_has_design(true);
    editor.set_cutting_rows(rows());
    ui.global::<LibraryModel>().set_current_angles(rows());
    let viewport = ui.global::<ViewportModel>();
    viewport.set_view_owner(2);
    viewport.set_shows_editor_design(false);
    pump(250);
    open_first_step(ctx);
}

/// Activates the first step card of the window.
fn open_first_step(ctx: &Ctx<'_>) {
    let step = ctx.app.main_view().elements().into_iter().find(|element| {
        element.accessible_role() == Some(AccessibleRole::ListItem)
            && element
                .accessible_label()
                .is_some_and(|label| label.starts_with("Step 1"))
    });
    if let Some(step) = step {
        step.invoke_accessible_default_action();
    }
    pump(250);
}

/// A step of two indices prints `24-72`; the row and the panel show one chip for each, and the
/// wheel marks both.
fn a_two_index_step_marks_both_indices_in_the_window(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) || !wait_cutting_rows(ctx) {
        return;
    }
    ctx.app.set_size(1800, 900);
    select_top_tab_model(ctx.app, 1);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let row = AngleItem {
        index_val: "24-72".into(),
        index_list: harness_support::cutting_rows::index_list(&["24", "72"]),
        ..staged_row(3).0
    };
    editor.set_has_design(true);
    editor.set_cutting_rows(ModelRc::new(VecModel::from(vec![row])));
    pump(250);
    open_first_step(ctx);

    let view = ctx.app.main_view();
    let chips = |label: &str| view.by_label(label).len();
    ctx.expect(
        (chips("Index Chip 24"), chips("Index Chip 72")) == (2, 2)
            && (chips("Index Chip 24-72"), chips("Index Chip -")) == (0, 0),
        "one-chip-for-each-index",
        "the row and the panel should show the chips 24 and 72",
    );
    let wheel = view
        .by_label("Index Wheel")
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::Image));
    let seen = wheel.map(|element| (element.accessible_description(), element.size()));
    ctx.expect(
        seen.as_ref().is_some_and(|(description, size)| {
            description.as_deref() == Some("96-tooth index wheel, 2 indices marked")
                && (size.width - 200.0).abs() < 0.5
                && (size.height - 200.0).abs() < 0.5
        }),
        "wheel-marks-both-indices",
        format!("the wheel reads {seen:?}"),
    );
}

/// How many of the `count` staged indices have a chip in the column `room`, and how many of these
/// end inside it. `None` where the page has no such column.
fn chips_in(ctx: &Ctx<'_>, room: &str, count: i32) -> Option<(usize, usize)> {
    let view = ctx.app.main_view();
    let column = view.find_id(room).ok()?;
    let (at, size) = (column.absolute_position(), column.size());
    let (right, bottom) = (at.x + size.width, at.y + size.height);
    let (mut chips, mut whole) = (0, 0);
    for index in 901..901 + count {
        for chip in view.by_label(&format!("Index Chip {index}")) {
            let (from, own) = (chip.absolute_position(), chip.size());
            let middle = own.height.mul_add(0.5, from.y);
            if from.x >= at.x && from.x < right && middle > at.y && middle < bottom {
                chips += 1;
                whole += usize::from(
                    from.x + own.width <= right + 0.5
                        && from.y >= at.y - 0.5
                        && from.y + own.height <= bottom + 0.5,
                );
            }
        }
    }
    Some((chips, whole))
}

/// In windows of three widths a step of 3 to 15 indices shows all of its chips in full or none.
/// Every column is seen in both forms. Fails when a chip is cut off or hidden at the edge.
fn chips_stand_whole(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) || !wait_cutting_rows(ctx) {
        return;
    }
    for (tab, rooms) in PLACES {
        select_top_tab_model(ctx.app, tab);
        let mut forms = vec![(false, false); rooms.len()];
        for width in WIDTHS {
            ctx.app.set_size(width, 900);
            for count in COUNTS {
                stage(ctx, count);
                for (room, form) in rooms.iter().zip(&mut forms) {
                    let Some((chips, whole)) = chips_in(ctx, room, count) else {
                        continue;
                    };
                    let all = usize::try_from(count).unwrap_or_default();
                    let wraps = *room == STEP_ROOM;
                    ctx.expect(
                        (!wraps && chips == 0) || (chips, whole) == (all, all),
                        "index-chip-cut",
                        format!(
                            "{room}, window {width} px: {whole} of {count} indices are chips in \
                             full, {chips} have one"
                        ),
                    );
                    form.0 |= chips > 0;
                    form.1 |= chips == 0;
                }
            }
        }
        for (room, form) in rooms.iter().zip(forms) {
            ctx.expect(
                form == (true, *room != STEP_ROOM),
                "index-list-forms",
                format!("{room} showed chips: {}, text: {}", form.0, form.1),
            );
        }
    }
}
