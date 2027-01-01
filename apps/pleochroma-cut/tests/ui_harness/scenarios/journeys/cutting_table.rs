//! Journeys of the Cutting Instructions place: the actions on a library row, the source badge,
//! the long index list and the ways from a step into its tier.

mod step_ways;

use super::{
    super::{
        Scenario,
        dialogs::nudge_first_tier,
        editor::{Card, show_edit_tab, template_design},
        existing_install,
        main_window::select_top_tab,
    },
    OPEN_BOUND, staged_row, wait_cutting_rows,
};
use crate::support::{Ctx, HarnessApp, WindowView, app::pump, library_designs, reach};
use pleochroma_cut::{
    AngleItem, CuttingModeModel, EditorModel, LibraryModel, ViewportModel,
    harness_effects::judges::listed_design::{ListedDesign, listed_design_problems},
    harness_support,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use step_ways::{
    a_saved_step_opens_the_listed_design, a_step_is_shown_and_copied_by_its_place_in_the_list,
    activate_step, open_in_design_selects_the_steps_own_tier, the_two_ways_in_the_window,
};
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "cutting_action_on_library_row_loads_it_first",
            seed: existing_install,
            run: action_on_library_row_loads_it_first,
        },
        Scenario {
            name: "cutting_action_cancelled_question_never_runs_later",
            seed: existing_install,
            run: cancelled_question_never_runs_later,
        },
        Scenario {
            name: "cutting_source_badge_shows_at_every_width",
            seed: existing_install,
            run: source_badge_shows_at_every_width,
        },
        Scenario {
            name: "cutting_source_badge_names_the_library_design",
            seed: existing_install,
            run: source_badge_names_the_library_design,
        },
        Scenario {
            name: "cutting_a_long_index_list_is_a_text_in_the_row_and_chips_in_the_panel",
            seed: existing_install,
            run: a_long_index_list_is_a_text_in_the_row_and_chips_in_the_panel,
        },
        Scenario {
            name: "cutting_open_in_design_selects_the_steps_own_tier",
            seed: existing_install,
            run: open_in_design_selects_the_steps_own_tier,
        },
        Scenario {
            name: "cutting_a_saved_step_opens_the_listed_design",
            seed: existing_install,
            run: a_saved_step_opens_the_listed_design,
        },
        Scenario {
            name: "a_step_is_shown_and_copied_by_its_place_in_the_list",
            seed: existing_install,
            run: a_step_is_shown_and_copied_by_its_place_in_the_list,
        },
        Scenario {
            name: "the_two_ways_into_a_tier_from_the_cutting_table",
            seed: existing_install,
            run: the_two_ways_in_the_window,
        },
    ]
}

/// Opens the library row `id` by selecting it, and returns the editor's design once it has
/// solved and differs from `other`; `None` after a missed wait.
fn open_row(ctx: &mut Ctx<'_>, id: i32, other: Option<&str>) -> Option<String> {
    let ui = ctx.app.ui().clone_strong();
    let (library, editor, viewport) = (
        ui.global::<LibraryModel>(),
        ui.global::<EditorModel>(),
        ui.global::<ViewportModel>(),
    );
    library.invoke_select_diagram(id);
    let mut dump = None;
    let opened = ctx.wait_for("the library row is open for editing", OPEN_BOUND, || {
        if viewport.get_view_owner() != 1
            || editor.get_tiers().row_count() == 0
            || editor.get_solve_running()
        {
            return false;
        }
        dump = harness_support::editor_design_dump().filter(|now| Some(now.as_str()) != other);
        dump.is_some()
    });
    dump.filter(|_| opened)
}

/// Start Cut Mode on a library row loads that row into the editor, over the design that is open
/// there, and then opens.
fn action_on_library_row_loads_it_first(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let (library, editor, cutting) = (
        ui.global::<LibraryModel>(),
        ui.global::<EditorModel>(),
        ui.global::<CuttingModeModel>(),
    );
    let (Some(first), Some(second)) = (
        library.get_diagram_list().row_data(0),
        library.get_diagram_list().row_data(1),
    ) else {
        ctx.expect(
            false,
            "library-rows",
            "the library lists fewer than two designs",
        );
        return;
    };
    let Some(listed) = open_row(ctx, second.id, None) else {
        return;
    };
    let Some(open) = open_row(ctx, first.id, Some(&listed)) else {
        return;
    };
    library.invoke_select_diagram(second.id);
    if !ctx.wait_for("the second row is selected", OPEN_BOUND, || {
        library.get_selected_entry_id() == second.id
    }) {
        return;
    }
    // No pump here: the selected row would open by itself after its rest and prove nothing.
    let before = harness_support::editor_design_dump();
    editor.invoke_act_on_selected_design(2);
    ctx.wait_for("Cut Mode opens", OPEN_BOUND, || cutting.get_open());
    // A missed wait is named by the comparison below.
    let landed = reach("the listed design is solved", OPEN_BOUND, || {
        !editor.get_solve_running()
            && harness_support::editor_design_dump().as_deref() == Some(listed.as_str())
    });
    let after = harness_support::editor_design_dump();
    if let Err(why) = landed
        && after.as_deref() == Some(listed.as_str())
    {
        ctx.expect(false, "listed-design-solved", why);
    }
    let seen = ListedDesign {
        open: &open,
        listed: &listed,
        before: before.as_deref(),
        after: after.as_deref(),
        dirty: editor.get_is_dirty(),
    };
    for (check, text) in listed_design_problems(&seen) {
        ctx.expect(false, check, text);
    }
    ctx.check_health("print/cut on a library row");
}

/// Cancel on the unsaved-changes question clears the pending action at once; a later landing
/// of the same selection by another route (a plain Load Selected, then Discard) never runs it.
fn cancelled_question_never_runs_later(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let (library, editor, cutting, viewport) = (
        ui.global::<LibraryModel>(),
        ui.global::<EditorModel>(),
        ui.global::<CuttingModeModel>(),
        ui.global::<ViewportModel>(),
    );
    let (Some(first), Some(second)) = (
        library.get_diagram_list().row_data(0),
        library.get_diagram_list().row_data(1),
    ) else {
        ctx.expect(
            false,
            "library-rows",
            "the library lists fewer than two designs",
        );
        return;
    };
    library.invoke_select_diagram(first.id);
    if !ctx.wait_for("the first row opens", OPEN_BOUND, || {
        viewport.get_view_owner() == 1 && editor.get_tiers().row_count() > 0
    }) {
        return;
    }
    if !ctx.expect(
        nudge_first_tier(&ui),
        "edit-design",
        "nudging tier 0 changed nothing",
    ) {
        return;
    }
    library.invoke_select_diagram(second.id);
    if !ctx.wait_for("the second row is selected", OPEN_BOUND, || {
        library.get_selected_entry_id() == second.id
    }) {
        return;
    }
    editor.invoke_act_on_selected_design(2);
    pump(300);
    ctx.expect(
        editor.get_unsaved_dialog_open() && !cutting.get_open(),
        "question-asked-before-the-action",
        "the unsaved-changes question is not up, or Cut Mode opened over the unsaved design",
    );
    editor.invoke_unsaved_dialog_cancel();
    pump(200);
    ctx.expect(
        !editor.get_unsaved_dialog_open(),
        "cancel-closes-question",
        "the question is still up",
    );
    // The same selection lands by another route: a plain Load Selected answered with Discard.
    editor.invoke_load_selected();
    pump(300);
    editor.invoke_unsaved_dialog_discard();
    ctx.wait_for("the row's design landed", OPEN_BOUND, || {
        !editor.get_is_dirty() && !editor.get_unsaved_dialog_open()
    });
    pump(600);
    ctx.expect(
        !cutting.get_open(),
        "cancelled-action-never-runs",
        "Cut Mode opened after a landing that no action had asked for",
    );
    ctx.check_health("cancelled cutting action");
}

/// The badge that says which design the Cutting Instructions list shows is on screen at every
/// window width.
fn source_badge_shows_at_every_width(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    select_top_tab(ctx, 1);
    if !wait_cutting_rows(ctx) {
        return;
    }
    let dirty = ctx.app.ui().global::<EditorModel>().get_is_dirty();
    for width in [1600_u32, 1366, 1100, 900, 780, 720] {
        ctx.app.set_size(width, 900);
        pump(250);
        // The short text replaces the long one where the table is under 520 px wide.
        let table = table_width(ctx.app);
        let expected = match (table < 520.0, dirty) {
            (false, false) => "As edited in Design",
            (false, true) => "As edited in Design, not saved",
            (true, false) => "Edited",
            (true, true) => "Edited, unsaved",
        };
        let shown = badges(ctx.app);
        ctx.expect(
            shown == [expected],
            "source-badge-text",
            format!("at {width} px (table {table} px) the badges read {shown:?}, expected [{expected:?}]"),
        );
    }
    ctx.check_health("source badge widths");
}

/// The width of the Cutting Instructions table (the widest element carrying its label).
fn table_width(app: &HarnessApp) -> f32 {
    app.main_view()
        .by_label("Cutting Instructions")
        .into_iter()
        .map(|e| e.size().width)
        .fold(0.0, f32::max)
}

/// The texts of the source badges on screen, whatever they say.
fn badges(app: &HarnessApp) -> Vec<String> {
    let view = app.main_view();
    let Some(table) = view
        .root
        .query_descendants()
        .match_inherits("CuttingTableView")
        .find_first()
    else {
        return Vec::new();
    };
    table
        .query_descendants()
        .match_inherits("SourceBadge")
        .find_all()
        .into_iter()
        .filter(|badge| badge.size().width > 0.0)
        .map(|badge| {
            WindowView::subtree("SourceBadge", badge, view.size)
                .labels()
                .join(" ")
        })
        .collect()
}

/// The badge says "Saved library design" while the list shows the selected library design.
///
/// The editor is held empty after the library row's detail has landed, and the forced state is put
/// back before every read (the app's own pushes can win a forced property).
fn source_badge_names_the_library_design(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let (library, editor) = (ui.global::<LibraryModel>(), ui.global::<EditorModel>());
    let Some(row) = library.get_diagram_list().row_data(0) else {
        ctx.expect(false, "library-row", "the library lists no design");
        return;
    };
    library.invoke_select_diagram(row.id);
    if !ctx.wait_for("the row is the committed selection", OPEN_BOUND, || {
        library.get_selected_entry_id() == row.id
    }) {
        return;
    }
    select_top_tab(ctx, 1);
    let hold = || {
        editor.set_has_design(false);
        editor.set_cutting_rows(ModelRc::new(VecModel::from(Vec::<AngleItem>::new())));
        pump(250);
    };
    hold();
    let expected = if table_width(ctx.app) < 520.0 {
        "Library"
    } else {
        "Saved library design"
    };
    hold();
    let shown = badges(ctx.app);
    ctx.expect(
        shown == [expected],
        "library-badge-text",
        format!("the badges read {shown:?}, expected [{expected:?}]"),
    );
}

/// Whether a text element of the window is labelled exactly `label`.
fn has_text(app: &HarnessApp, label: &str) -> bool {
    app.main_view().elements().into_iter().any(|e| {
        e.accessible_role() == Some(AccessibleRole::Text)
            && e.accessible_label().as_deref() == Some(label)
    })
}

/// A step with 16 or more indices shows them as text in the row and as wrapped chips in the
/// detail panel; a short list shows chips in both.
///
/// The elision of the row ("...") happens at drawing and cannot be read through accessibility: the
/// check is which form is built (an accessible text holding the whole list, and the chips of
/// every index).
fn a_long_index_list_is_a_text_in_the_row_and_chips_in_the_panel(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    if !wait_cutting_rows(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    // The step panel sits beside the list only once the table is 1000 px wide; beside the
    // library list that takes a window 1800 px wide.
    ctx.app.set_size(1800, 900);
    select_top_tab(ctx, 1);
    // With the solve landed nothing overwrites the forced rows. Changing the rows resets the
    // cursor, so each count is staged once and the row is activated afterwards.
    let stage = |count: i32| {
        editor.set_has_design(true);
        editor.set_cutting_rows(ModelRc::new(VecModel::from(vec![staged_row(count).0])));
        pump(250);
    };
    for (count, long) in [(17, true), (3, false)] {
        let text = staged_row(count).1;
        stage(count);
        activate_step(ctx, 1);
        let in_row = has_text(ctx.app, &format!("Index List: {text}"));
        let in_detail = has_text(ctx.app, &format!("Selected Step Index List: {text}"));
        let chips = (901..901 + count).all(|n| has_text(ctx.app, &format!("Index Chip {n}")));
        ctx.expect(
            in_row == long && !in_detail && chips,
            "index-list-form",
            format!(
                "{count} indices: text in row {in_row}, text in detail {in_detail}, chips {chips}"
            ),
        );
    }
}


