//! The buttons of the material's Color Pattern section in the Material Editor.

use super::{
    super::{
        coverage::overlay_states::jobs_with_rows,
        design_helpers::wait_until_solved,
        editor::{Card, show_edit_tab, template_design},
    },
    STEP_BOUND,
};
use crate::support::{
    Ctx, SecondaryWindow,
    app::{pump, wait_until},
    driving,
    effects::Credit,
};
use pleochroma_cut::{
    ColorPatternModel, EditorModel, MainWindow, RenderJobsModel, SettingsModel, ViewportModel,
    Zoning, harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The material the section scenarios are about.
const PATTERNED: &str = "Harness Melon";
/// The component the section stands in.
const EDITOR: &str = "MaterialEditorDialog";

/// Restarts the app on a library with the patterned material, stored by `seed`, and opens the
/// material editor on it.
fn open_patterned_material(
    ctx: &mut Ctx<'_>,
    seed: fn(&str) -> Result<(), String>,
) -> Option<MainWindow> {
    if !ctx.relaunch_seeded("a patterned material", |_| seed(PATTERNED)) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let viewport = ui.global::<ViewportModel>();
    if !crate::support::material_editor::open_on(&ui, PATTERNED) {
        ctx.expect(false, "fixtures", "the Material Editor did not open");
        return None;
    }
    pump(100);
    viewport.invoke_material_name_edited(PATTERNED.into());
    pump(200);
    Some(ui)
}

/// Scrolls the Material Editor to the button `label` and presses it; a finding when it is not
/// there.
fn press_in_editor(ctx: &mut Ctx<'_>, label: &str) -> Option<Credit> {
    let control = Control::named(label).inside_component(EDITOR);
    let pressed = driving::scroll_to(ctx.app, EDITOR, control)
        .and_then(|()| driving::press(ctx.app, control));
    match pressed {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(false, "section-button", why);
            None
        }
    }
}

/// Whether the Color Pattern window opened.
fn pattern_window_opened() -> bool {
    wait_until(Duration::from_secs(10), || {
        harness_support::is_window_open(SecondaryWindow::ColorPattern)
    })
}

/// Presses "Remove Pattern" and waits for its question.
fn ask_removal(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let Some(credit) = press_in_editor(ctx, "Remove Pattern") else {
        return false;
    };
    let editor = ui.global::<EditorModel>();
    let asked = ctx.wait_for("the removal is asked about", STEP_BOUND, || {
        editor.get_write_confirm_open()
    });
    credit.judge(asked);
    asked
}

/// "Remove Pattern" asks: Cancel keeps the record; Accept removes the pattern, offers "Add
/// Pattern" and runs no library work on the window thread.
pub(super) fn a_removed_pattern_leaves_the_section(ctx: &mut Ctx<'_>) {
    // With stored zones, so that the removal has the base color to write.
    let seed = harness_support::seed_relative_zoned_material;
    let Some(ui) = open_patterned_material(ctx, seed) else {
        return;
    };
    let zoning = ui.global::<Zoning>();
    let editor = ui.global::<EditorModel>();
    ctx.expect(
        zoning.get_pattern_state() == 1,
        "fixtures",
        "the seeded material shows no pattern",
    );
    let before = harness_support::stored_pattern_record(PATTERNED);
    ctx.expect(before.is_ok(), "fixtures", format!("{before:?}"));

    if !ask_removal(ctx, &ui) {
        return;
    }
    editor.invoke_write_confirm_cancel();
    pump(400);
    ctx.expect(
        harness_support::stored_pattern_record(PATTERNED) == before,
        "remove-cancel-record",
        "a cancelled removal changed the stored material",
    );

    let _ = harness_support::take_window_thread_work();
    let mark = harness_support::message_mark();
    if !ask_removal(ctx, &ui) {
        return;
    }
    editor.invoke_write_confirm_accept();
    if !ctx.wait_for("the section drops the pattern", STEP_BOUND, || {
        zoning.get_pattern_state() == 0
    }) {
        return;
    }
    ctx.expect(
        zoning.get_pattern_can_add(),
        "add-offered",
        "Add Pattern is not offered after the removal",
    );
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        work.is_empty(),
        "window-thread",
        format!("the removal ran on the window thread: {work:?}"),
    );
    let said = ctx.expect_message(
        mark,
        "success",
        "Removed the color pattern of 'Harness Melon'.",
    );
    // The color column of the row is written with the base color of the pattern, and no
    // pattern is left.
    let after = harness_support::stored_pattern_record(PATTERNED);
    let removed = after.as_deref() == Ok(r#"Some("[[600.0,40.0,0.5]]") None"#);
    ctx.expect(removed, "remove-record", format!("the row holds {after:?}"));
    Credit::callback("Zoning.remove_pattern").judge(removed && said);

    add_after_removal(ctx);
    ctx.check_health("a removed material pattern");
}

/// "Add Pattern" on the material that just lost its pattern opens the Color Pattern window.
fn add_after_removal(ctx: &mut Ctx<'_>) {
    let Some(credit) = press_in_editor(ctx, "Add Pattern...") else {
        return;
    };
    let credit = credit.drives("Zoning.add_pattern");
    let opened = pattern_window_opened();
    ctx.expect(opened, "add-opens", "Add Pattern did not open the window");
    credit.judge(opened);
    let Some(window) = harness_support::color_pattern_window().filter(|_| opened) else {
        return;
    };
    pump(300);
    window.global::<ColorPatternModel>().invoke_cancel();
    pump(300);
}

pub(super) fn add_pattern_refuses_a_stored_pattern(ctx: &mut Ctx<'_>) {
    let seed = harness_support::seed_patterned_material;
    let Some(ui) = open_patterned_material(ctx, seed) else {
        return;
    };
    let before = harness_support::stored_pattern_record(PATTERNED);
    ctx.expect(before.is_ok(), "fixtures", format!("{before:?}"));

    let mark = harness_support::message_mark();
    ui.global::<Zoning>().invoke_add_pattern();
    pump(800);
    ctx.expect(
        !harness_support::is_window_open(SecondaryWindow::ColorPattern),
        "add-refused-window",
        "Add Pattern opened a window over a stored pattern",
    );
    ctx.expect_message(mark, "warning", "This material already has a pattern.");
    ctx.expect(
        harness_support::stored_pattern_record(PATTERNED) == before,
        "add-refused-record",
        "the refused Add changed the stored material",
    );

    // The control: the setup reaches the callbacks, for Edit is offered.
    let Some(credit) = press_in_editor(ctx, "Edit Pattern...") else {
        return;
    };
    let credit = credit.drives("Zoning.edit_pattern");
    let opened = pattern_window_opened();
    ctx.expect(opened, "edit-opens", "Edit Pattern did not open the window");
    credit.judge(opened);
    ctx.check_health("the material's pattern buttons");
}

/// Gives the open design the girdle width `text` and waits for its solve.
fn size_design(ctx: &mut Ctx<'_>, ui: &MainWindow, text: &str) -> bool {
    let answer = ui
        .global::<EditorModel>()
        .invoke_commit_stone_width(text.into());
    ctx.expect(
        answer.is_empty(),
        "fixtures",
        format!("the width {text} was refused: {answer}"),
    ) && wait_until_solved(ctx)
}

/// Opens the Material Editor on the patterned material, reads the colors of its zones and
/// closes it.
fn section_colors(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<Vec<slint::Color>> {
    if !crate::support::material_editor::open_on(ui, PATTERNED) {
        ctx.expect(false, "fixtures", "the Material Editor did not open");
        return None;
    }
    pump(100);
    let colors = ui.global::<Zoning>().get_pattern_swatches().iter().collect();
    let viewport = ui.global::<ViewportModel>();
    viewport.set_material_editor_open(false);
    viewport.invoke_material_editor_closed();
    pump(100);
    Some(colors)
}

/// Shows the view of the first queued job, checks its width of 11 mm and goes back.
fn visit_the_wide_job(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let jobs = ui.global::<RenderJobsModel>();
    let Some(id) = jobs.get_rows().row_data(0).map(|row| row.id) else {
        return ctx.expect(false, "jobs-queued", "no still job could be queued");
    };
    jobs.invoke_load_job_view(id);
    if !ctx.wait_for("the job's view shows", STEP_BOUND, || {
        jobs.get_job_view_id() >= 0
    }) {
        return false;
    }
    let note = ui.global::<SettingsModel>().get_job_width_note();
    ctx.expect(
        note == "11 mm, from the job.",
        "job-width",
        format!("the job's size line reads '{note}'"),
    );
    jobs.invoke_back_to_my_view();
    ctx.wait_for("the job view ends", STEP_BOUND, || jobs.get_job_view_id() < 0)
}

/// After the view of a job of another width the patterned material is sized for the design's
/// 7 mm again.
pub(super) fn a_job_view_keeps_the_pattern_at_the_designs_width(ctx: &mut Ctx<'_>) {
    let seed = harness_support::seed_relative_zoned_material;
    if !ctx.relaunch_seeded("a patterned material", |_| seed(PATTERNED)) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) || !size_design(ctx, &ui, "11") {
        return;
    }
    let Some(wide) = section_colors(ctx, &ui) else {
        return;
    };
    if let Err(why) = jobs_with_rows(ctx.app) {
        ctx.expect(false, "jobs-queued", why);
        return;
    }
    if !size_design(ctx, &ui, "7") {
        return;
    }
    let Some(own) = section_colors(ctx, &ui) else {
        return;
    };
    if !ctx.expect(own != wide, "fixtures", "7 mm and 11 mm show the same colors")
        || !visit_the_wide_job(ctx, &ui)
        || !wait_until_solved(ctx)
    {
        return;
    }
    let Some(back) = section_colors(ctx, &ui) else {
        return;
    };
    ctx.expect(
        back == own,
        "pattern-width-after-job-view",
        "the pattern is not sized for the design's 7 mm after the job view",
    );
    ctx.check_health("a pattern after a job view");
}

/// "Save to Material" stores the edited pattern, closes the window and says so.
pub(super) fn color_pattern_is_saved_to_its_material(ctx: &mut Ctx<'_>) {
    if open_patterned_material(ctx, harness_support::seed_patterned_material).is_none() {
        return;
    }
    let before = harness_support::stored_pattern_record(PATTERNED);
    ctx.expect(before.is_ok(), "fixtures", format!("{before:?}"));
    let Some(credit) = press_in_editor(ctx, "Edit Pattern...") else {
        return;
    };
    let credit = credit.drives("Zoning.edit_pattern");
    let opened = pattern_window_opened();
    ctx.expect(opened, "edit-opens", "Edit Pattern did not open the window");
    credit.judge(opened);
    let Some(window) = harness_support::color_pattern_window().filter(|_| opened) else {
        return;
    };
    pump(500);
    let model = window.global::<ColorPatternModel>();
    model.invoke_softness_changed(0.5);
    pump(300);
    if !ctx.wait_for("the pattern can be stored", STEP_BOUND, || {
        !model.get_solving_colors() && model.get_save_refusal().is_empty()
    }) {
        return;
    }
    let mark = harness_support::message_mark();
    let save = Control::named("Save to Material").in_window(SecondaryWindow::ColorPattern);
    let credit = match driving::press(ctx.app, save) {
        Ok(credit) => credit.drives("ColorPatternModel.save"),
        Err(why) => {
            ctx.expect(false, "pattern-save-button", why);
            return;
        }
    };
    let closed = ctx.wait_for("the saved pattern closes its window", STEP_BOUND, || {
        !harness_support::is_window_open(SecondaryWindow::ColorPattern)
    });
    let after = harness_support::stored_pattern_record(PATTERNED);
    let stored = closed && after.is_ok() && after != before;
    ctx.expect(stored, "pattern-save-stored", format!("the row holds {after:?}"));
    credit.judge(stored);
    ctx.expect_message(
        mark,
        "success",
        "Saved the color pattern of 'Harness Melon'.",
    );
    ctx.check_health("a pattern saved to its material");
}
