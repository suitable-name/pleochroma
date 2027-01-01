//! Scenarios: "Use Color" of a planned stone (`Zoning.adopt_colour`) changes all of it or
//! nothing.
//!
//! The seeded saved plan is opened in the Rough Planner and its first design takes "Use Color".
//! The stone's material, width and preform are ONE proposal, so a refused step must leave
//! nothing of the stone applied.
//!
//! One scenario takes "Use Color" over an adopted material of the same name and declines each
//! unsaved-changes question the editor asks, then approves both and makes the editor refuse:
//! nothing is written before both questions are answered with yes, and the vault, the design,
//! the selected material and the tutorial events are as they were.
//!
//! Another refuses the hand-off at each of its two fallible steps (the color setup and the
//! design's own edit) and holds the bench against a plain load of the same design, then lets the
//! switch through.
//!
//! Three more hold the design library while the color of the stone is written: the window goes
//! on meanwhile, and a design that was edited or is being edited by then takes nothing and
//! leaves the library as it was.
//!
//! The last one, in `lost_material`, opens a colored plan whose material is gone.

mod busy_drag;
mod during_read;
mod lost_material;
mod seeding;

use self::during_read::a_stone_opened_during_the_color_read_keeps_its_color;
use self::lost_material::a_colored_plan_without_its_material;
use self::seeding::seeding_twice_leaves_one_plan;
use super::{
    Scenario, existing_install, secondary_windows::wait_open,
    vault_held_save::event_loop_marker,
};
use crate::support::{
    Ctx, SecondaryWindow, app::pump, library_designs, settle_solid_view, stays,
};
use pleochroma_cut::{
    EditorModel, MainWindow, RoughPlanModel, ViewportModel, Zoning,
    harness_support,
};
use pleochroma_cut_core::{Edit, History};
use pleochroma_editor::guide::viewing_events::ROUGH_STONE_OPENED;
use slint::{ComponentHandle, Model};
use std::{fmt::Write as _, time::Duration};

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "planner_hand_off_writes_nothing_before_both_approvals",
            seed: existing_install,
            run: nothing_is_written_before_both_approvals,
        },
        Scenario {
            name: "planner_hand_off_refusals_change_nothing",
            seed: existing_install,
            run: refusals_change_nothing_and_a_switch_is_one_edit,
        },
        Scenario {
            name: "a_planned_color_waits_for_the_library_without_stopping_the_window",
            seed: existing_install,
            run: a_planned_color_waits_for_the_library,
        },
        Scenario {
            name: "an_edit_before_the_write_ends_keeps_the_stone_out",
            seed: existing_install,
            run: an_edit_before_the_write_ends_keeps_the_stone_out,
        },
        Scenario {
            name: "a_drag_at_the_end_of_the_write_keeps_the_stone_out",
            seed: existing_install,
            run: busy_drag::a_drag_at_the_end_of_the_write_keeps_the_stone_out,
        },
        Scenario {
            name: "a_colored_plan_without_its_material",
            seed: existing_install,
            run: a_colored_plan_without_its_material,
        },
        Scenario {
            name: "a_stone_opened_during_the_color_read_keeps_its_color",
            seed: existing_install,
            run: a_stone_opened_during_the_color_read_keeps_its_color,
        },
        Scenario {
            name: "seeding_the_color_plan_twice_leaves_one_plan",
            seed: existing_install,
            run: seeding_twice_leaves_one_plan,
        },
    ]
}

/// The longest a scenario holds the design library.
const HOLD_LIMIT: Duration = Duration::from_secs(20);

/// A design with unsaved changes over an adopted material, and a second "Use Color" that waits
/// for the answer to the unsaved-changes question: the planner's own reads are over then.
///
/// `prepare` changes the library between the two: what changes after the second one has read it
/// is refused as another window's change.
fn color_asked_for(
    ctx: &mut Ctx<'_>,
    prepare: fn(&mut Ctx<'_>) -> bool,
) -> Option<(MainWindow, pleochroma_cut::RoughPlannerWindow)> {
    let planner = open_seeded_plan(ctx)?;
    color_asked_for_in(ctx, planner, prepare)
}

fn color_asked_for_in(
    ctx: &mut Ctx<'_>,
    planner: pleochroma_cut::RoughPlannerWindow,
    prepare: fn(&mut Ctx<'_>) -> bool,
) -> Option<(MainWindow, pleochroma_cut::RoughPlannerWindow)> {
    let ui = ctx.app.ui().clone_strong();
    let mark = harness_support::message_mark();
    planner.global::<Zoning>().invoke_adopt_colour(0, 0);
    let adopted = ctx.expect_message(mark, "success", "Opened '");
    let solved = adopted
        && ctx.wait_for(
            "first-adoption-solved",
            Duration::from_secs(60),
            harness_support::solved_masts_match_design,
        );
    if !solved {
        return None;
    }
    if !picture_is_settled(ctx, &ui) || !prepare(ctx) {
        return None;
    }
    ask_for_color(ctx, &ui, &planner, "question-before-the-hold").then_some((ui, planner))
}

/// Holds the library, answers the question with "Discard" and waits for the design to land: the
/// job that writes the color then waits for the library.
fn land_over_a_held_library(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
) -> Option<harness_support::DesignLibraryHold> {
    let epoch = harness_support::design_revision().map(|(epoch, _)| epoch);
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return None;
    };
    ui.global::<EditorModel>().invoke_unsaved_dialog_discard();
    let landed = ctx.wait_for("design-lands-held", Duration::from_secs(15), || {
        harness_support::design_revision().map(|(epoch, _)| epoch) != epoch
    });
    landed.then_some(hold)
}

fn a_planned_color_waits_for_the_library(ctx: &mut Ctx<'_>) {
    let Some((ui, _planner)) = color_asked_for(ctx, |_| true) else {
        return;
    };
    let _ = harness_support::take_window_thread_work();
    let mark = harness_support::message_mark();
    let Some(hold) = land_over_a_held_library(ctx, &ui) else {
        return;
    };
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker
            && hold.still_held()
            && harness_support::message_after(mark, "success", "Opened '").is_none(),
        "color-waits-off-the-window-thread",
        "the window waited for the library, or the stone was applied before it answered",
    );
    drop(hold);
    if !ctx.expect_message(mark, "success", "Opened '") {
        return;
    }
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        work.is_empty(),
        "no-window-thread-work",
        format!("the window thread did blocking work: {work:?}"),
    );
    ui.global::<EditorModel>().invoke_undo();
    pump(500);
    ctx.expect(
        !ui.global::<EditorModel>().get_can_undo(),
        "stone-is-one-undo-step",
        "one Undo did not take the whole stone back",
    );
}

/// The write ends after `disturb` has run: the stone is refused with `said`, the design keeps
/// only what `disturb` did and the library is what it was.
fn refused_after_the_write(ctx: &mut Ctx<'_>, disturb: fn(&mut Ctx<'_>, &MainWindow), said: &str) {
    let Some((ui, _planner)) = color_asked_for(ctx, adopted_material_is_marked) else {
        return;
    };
    let vault = vault_materials().ok();
    let Some(hold) = land_over_a_held_library(ctx, &ui) else {
        return;
    };
    let mark = harness_support::message_mark();
    disturb(ctx, &ui);
    let design = harness_support::editor_design_dump();
    drop(hold);
    let refused = ctx.wait_for("stone-refused", Duration::from_secs(60), || {
        ui.get_toast_message().as_str() == said
    });
    if !refused {
        return;
    }
    ctx.wait_for("library-taken-back", Duration::from_secs(60), || {
        vault_materials().ok() == vault
    });
    ctx.expect(
        harness_support::editor_design_dump() == design,
        "refused-stone-changes-nothing",
        "the design changed although the stone was refused",
    );
    read_refusal(ctx, mark, said);
}

/// Reads the refusal `said` that came after `mark`, so that it does not stand at the end.
fn read_refusal(ctx: &mut Ctx<'_>, mark: usize, said: &str) {
    let logged = harness_support::messages_since(mark)
        .into_iter()
        .find(|message| message.text == said);
    if let Some(logged) = logged {
        ctx.expect_message(mark, &logged.kind, said);
    }
}

fn an_edit_before_the_write_ends_keeps_the_stone_out(ctx: &mut Ctx<'_>) {
    refused_after_the_write(
        ctx,
        |ctx, ui| {
            let editor = ui.global::<EditorModel>();
            editor.invoke_nudge_angle(0, 0.5);
            ctx.wait_for("nudge-applied", Duration::from_secs(10), || {
                editor.get_can_undo()
            });
        },
        "The design changed before the planned stone was applied, so nothing was applied. Open \
         the stone again.",
    );
}

/// The adopted materials and their zones as the library holds them.
fn vault_materials() -> Result<String, rusqlite::Error> {
    vault_rows([
        "SELECT name, refractive_index, dispersion, birefringence, color_recipe_json, \
         absorption_bands_json, dispersion_model_json FROM custom_gem_materials ORDER BY name",
        "SELECT material_name, relative_to_stone, version, zoned_json, adopted \
         FROM material_zoning ORDER BY material_name",
    ])
}

fn vault_rows(queries: [&str; 2]) -> Result<String, rusqlite::Error> {
    let mut library = rusqlite::Connection::open_with_flags(
        harness_support::database_path(), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let snapshot = library.transaction()?;
    let mut dump = String::new();
    for query in queries {
        let mut statement = snapshot.prepare(query)?;
        let columns = statement.column_count();
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            for column in 0..columns {
                let value: rusqlite::types::Value = row.get(column)?;
                let _ = write!(dump, "{value:?}|");
            }
            dump.push('\n');
        }
    }
    Ok(dump)
}

/// Gives the adopted material values no adoption writes, so a premature write shows.
fn mark_adopted_material() -> Result<usize, rusqlite::Error> {
    let library = rusqlite::Connection::open(harness_support::database_path())?;
    let marked = library.execute(
        "UPDATE custom_gem_materials SET dispersion = 0.25 WHERE name LIKE '% color'",
        [],
    )?;
    library.execute(
        "UPDATE material_zoning SET zoned_json = zoned_json || ' ' \
         WHERE material_name LIKE '% color'",
        [],
    )?;
    Ok(marked)
}

/// [`mark_adopted_material`] with a finding when it did not mark the one adopted material.
fn adopted_material_is_marked(ctx: &mut Ctx<'_>) -> bool {
    let marked = mark_adopted_material();
    ctx.expect(
        matches!(marked, Ok(1)),
        "adopted-material-seeded",
        format!("one adopted material was expected to mark: {marked:?}"),
    )
}

/// What a declined or refused "Use Color" must leave as it was.
#[derive(Debug, PartialEq)]
struct Kept {
    vault: String,
    stone: Option<(Option<f64>, Option<String>)>,
    selected_material: i32,
    tutorial_events: Vec<String>,
}

fn kept(ui: &MainWindow) -> Kept {
    Kept {
        vault: vault_materials().unwrap_or_else(|error| format!("unreadable: {error}")),
        stone: harness_support::editor_stone_state(),
        selected_material: ui.global::<ViewportModel>().get_selected_material_index(),
        // Only the stone's arrival is this flow's event; editing reports events of its own.
        tutorial_events: harness_support::tutorial_events()
            .into_iter()
            .filter(|name| name == ROUGH_STONE_OPENED)
            .collect(),
    }
}

/// Takes "Use Color" and waits for the unsaved-changes question the design on the bench raises.
fn ask_for_color(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    planner: &pleochroma_cut::RoughPlannerWindow,
    check: &'static str,
) -> bool {
    planner.global::<Zoning>().invoke_adopt_colour(0, 0);
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(check, Duration::from_secs(60), || {
        editor.get_unsaved_dialog_open()
    })
}

/// Approves the first question and edits the design before the load lands, so the editor asks a
/// second time.
fn approve_first_and_edit(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    editor.invoke_unsaved_dialog_discard();
    // Nothing has pumped the event loop since: the load cannot have landed yet.
    editor.invoke_nudge_angle(0, 0.5);
    ctx.wait_for("second-question", Duration::from_secs(60), || {
        editor.get_unsaved_dialog_open()
            && editor
                .get_unsaved_dialog_message()
                .as_str()
                .contains("while the library design was loading")
    })
}

/// Nothing of an adoption is written before both questions are answered with
/// yes, and an editor that then refuses leaves the library as it was.
fn nothing_is_written_before_both_approvals(ctx: &mut Ctx<'_>) {
    let Some(planner) = open_seeded_plan(ctx) else {
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    // The first use writes the material; the design then has unsaved changes.
    let mark = harness_support::message_mark();
    planner.global::<Zoning>().invoke_adopt_colour(0, 0);
    if !ctx.expect_message(mark, "success", "Opened '") {
        return;
    }
    // The adopted stone's solve is a worker: what it pushes late must not count as a change
    // of the next hand-off.
    if !ctx.wait_for(
        "first-adoption-solved",
        Duration::from_secs(60),
        harness_support::solved_masts_match_design,
    ) {
        return;
    }
    if !picture_is_settled(ctx, &ui) {
        return;
    }
    if !adopted_material_is_marked(ctx) {
        return;
    }
    let before = kept(&ui);
    if decline_first_question(ctx, &ui, &planner, &before)
        && decline_second_question(ctx, &ui, &planner, &before)
    {
        refuse_after_both_approvals(ctx, &ui, &planner, &before);
    }
}

/// Waits for the 3D picture of the bench to be final; `false` with a finding when it does not.
fn picture_is_settled(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let settled = settle_solid_view(ui);
    ctx.expect(
        settled.is_ok(),
        "picture-settles",
        settled.err().unwrap_or_default(),
    )
}

/// Checks that `ui` holds what it held `before`.
fn expect_kept(ctx: &mut Ctx<'_>, ui: &MainWindow, before: &Kept, check: &str) {
    let now = kept(ui);
    ctx.expect(now == *before, check, changed(before, &now));
}

/// Names the parts of [`Kept`] that differ, and only those.
fn changed(before: &Kept, now: &Kept) -> String {
    let mut said = String::new();
    if now.vault != before.vault {
        let same = before
            .vault
            .chars()
            .zip(now.vault.chars())
            .take_while(|(a, b)| a == b)
            .count();
        let around = |text: &str| -> String {
            text.chars()
                .skip(same.saturating_sub(40))
                .take(100)
                .collect()
        };
        let _ = write!(
            said,
            "library from character {same}: {:?} became {:?}; ",
            around(&before.vault),
            around(&now.vault)
        );
    }
    if now.stone != before.stone {
        let _ = write!(said, "stone {:?} became {:?}; ", before.stone, now.stone);
    }
    if now.selected_material != before.selected_material {
        let _ = write!(
            said,
            "selected material {} became {}; ",
            before.selected_material, now.selected_material
        );
    }
    if now.tutorial_events != before.tutorial_events {
        let _ = write!(
            said,
            "stone arrivals {} became {}",
            before.tutorial_events.len(),
            now.tutorial_events.len()
        );
    }
    said
}

fn decline_first_question(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    planner: &pleochroma_cut::RoughPlannerWindow,
    before: &Kept,
) -> bool {
    if !ask_for_color(ctx, ui, planner, "first-question") {
        return false;
    }
    expect_kept(ctx, ui, before, "nothing-written-at-first-question");
    ui.global::<EditorModel>().invoke_unsaved_dialog_cancel();
    let held = stays("the declined hand-off wrote nothing", Duration::from_secs(1), || {
        kept(ui) == *before
    });
    ctx.expect(
        held.is_ok(),
        "first-question-declined",
        format!("{held:?}: {}", changed(before, &kept(ui))),
    );
    true
}

fn decline_second_question(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    planner: &pleochroma_cut::RoughPlannerWindow,
    before: &Kept,
) -> bool {
    if !ask_for_color(ctx, ui, planner, "first-question-again") || !approve_first_and_edit(ctx, ui)
    {
        return false;
    }
    expect_kept(ctx, ui, before, "nothing-written-at-second-question");
    ui.global::<EditorModel>().invoke_unsaved_dialog_cancel();
    let held = stays("the declined hand-off wrote nothing", Duration::from_secs(1), || {
        kept(ui) == *before
    });
    ctx.expect(
        held.is_ok(),
        "second-question-declined",
        format!("{held:?}: {}", changed(before, &kept(ui))),
    );
    true
}

/// Both questions are answered with yes and the editor then refuses: the write is taken back.
fn refuse_after_both_approvals(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    planner: &pleochroma_cut::RoughPlannerWindow,
    before: &Kept,
) {
    let failure = harness_support::force_color_setup_failure();
    if !ask_for_color(ctx, ui, planner, "first-question-before-refusal")
        || !approve_first_and_edit(ctx, ui)
    {
        return;
    }
    let mark = harness_support::message_mark();
    ui.global::<EditorModel>().invoke_unsaved_dialog_discard();
    let refused = ctx.wait_for("editor-refuses", Duration::from_secs(60), || {
        ui.get_toast_message().as_str() == harness_support::FORCED_COLOR_FAILURE
    });
    drop(failure);
    if !refused {
        return;
    }
    ctx.wait_for(
        "refusal-rolls-the-library-back",
        Duration::from_secs(10),
        || vault_materials().ok().as_ref() == Some(&before.vault),
    );
    let after = kept(ui);
    ctx.expect(
        after.tutorial_events == before.tutorial_events,
        "refusal-reports-no-stone",
        format!("events {:?}", after.tutorial_events),
    );
    ctx.expect(
        !after
            .stone
            .as_ref()
            .and_then(|(_, material)| material.as_deref())
            .is_some_and(|material| material.ends_with(" color")),
        "refusal-applies-no-material",
        format!("the design has {:?}", after.stone),
    );
    read_refusal(ctx, mark, harness_support::FORCED_COLOR_FAILURE);
}

/// Everything a refused hand-off must leave as a plain load of the design leaves it.
#[derive(Debug, PartialEq)]
struct Bench {
    design: Option<String>,
    can_undo: bool,
    render: Option<String>,
    selected_material: i32,
}

fn bench(ui: &MainWindow) -> Bench {
    Bench {
        design: harness_support::editor_design_dump(),
        can_undo: ui.global::<EditorModel>().get_can_undo(),
        render: harness_support::render_material(),
        selected_material: ui.global::<ViewportModel>().get_selected_material_index(),
    }
}

/// How often the hand-off reported that a stone arrived (what a guide step waits for).
fn stones_arrived() -> usize {
    harness_support::tutorial_events()
        .iter()
        .filter(|name| *name == ROUGH_STONE_OPENED)
        .count()
}

/// Loads the selected library design the plain way, with no hand-off pending; returns the
/// bench it leaves and how many toasts the load raised.
fn plain_load(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<(Bench, usize)> {
    let epoch = harness_support::design_revision().map(|(epoch, _)| epoch);
    let mark = harness_support::message_mark();
    ui.global::<EditorModel>().invoke_load_selected();
    let landed = ctx.wait_for("plain-load-lands", Duration::from_secs(60), || {
        harness_support::design_revision().map(|(epoch, _)| epoch) != epoch
    });
    if !landed {
        return None;
    }
    if let Err(why) = settle_solid_view(ui) {
        ctx.expect(false, "picture-settles", why);
        return None;
    }
    Some((bench(ui), harness_support::messages_since(mark).len()))
}

/// Takes "Use Color" with the fault the caller armed, waits for `said`, and holds the bench
/// against a plain load of the same design: nothing but the one refusal toast is different.
/// Returns that plain bench.
fn refused_hand_off(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    planner: &pleochroma_cut::RoughPlannerWindow,
    said: &str,
    step: &'static str,
) -> Option<Bench> {
    let vault = vault_materials().ok();
    let arrived = stones_arrived();
    let mark = harness_support::message_mark();
    planner.global::<Zoning>().invoke_adopt_colour(0, 0);
    let refused = ctx.wait_for(step, Duration::from_secs(60), || {
        harness_support::messages_since(mark)
            .iter()
            .any(|message| message.text == said)
    });
    if !refused {
        return None;
    }
    // A refused color is taken back by a job of its own.
    ctx.wait_for("library-taken-back", Duration::from_secs(60), || {
        vault_materials().ok() == vault
    });
    if let Err(why) = settle_solid_view(ui) {
        ctx.expect(false, "picture-settles", why);
        return None;
    }
    let logged = harness_support::messages_since(mark);
    let toasts = logged.len();
    let kind = logged.into_iter().find(|message| message.text == said)?.kind;
    let after = bench(ui);
    ctx.expect_message(mark, &kind, said);
    let (plain, plain_toasts) = plain_load(ctx, ui)?;
    ctx.expect(
        after == plain,
        "refused-hand-off-changes-nothing",
        format!("{step}: after the refusal {after:?}, after a plain load {plain:?}"),
    );
    ctx.expect(
        kind == "error" && toasts == plain_toasts + 1,
        "refused-hand-off-says-it-once",
        format!("{step}: a {kind:?} toast, {toasts} raised, a plain load raises {plain_toasts}"),
    );
    ctx.expect(
        vault.is_some() && vault_materials().ok() == vault && stones_arrived() == arrived,
        "refused-hand-off-keeps-library-and-guide",
        format!("{step}: the library or the stone's arrival changed"),
    );
    Some(plain)
}

/// The sentence the design answers the refused edit of
/// `harness_support::refuse_next_material_apply` with, asked of the core on a copy of it.
fn design_refusal() -> Option<String> {
    let mut design = harness_support::editor_design()?;
    History::new()
        .apply(
            &mut design,
            Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(f64::NAN),
            },
        )
        .err()
        .map(|error| error.to_string())
}

/// The control: the hand-off that nothing refuses switches the design in one undoable edit.
fn switch_goes_through(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    planner: &pleochroma_cut::RoughPlannerWindow,
    plain: &Bench,
) {
    let vault = vault_materials().ok();
    let arrived = stones_arrived();
    let mark = harness_support::message_mark();
    planner.global::<Zoning>().invoke_adopt_colour(0, 0);
    if !ctx.expect_message(mark, "success", "Opened '") {
        return;
    }
    if let Err(why) = settle_solid_view(ui) {
        ctx.expect(false, "picture-settles", why);
        return;
    }
    let material = harness_support::editor_stone_state().and_then(|(_, material)| material);
    let after = bench(ui);
    ctx.expect(
        material.as_deref().is_some_and(|name| {
            name.ends_with(" color")
                && after
                    .render
                    .as_deref()
                    .is_some_and(|render| render.contains(name))
        }) && after.render != plain.render,
        "switch-shows-the-material",
        format!("design material {material:?}, render {:?}", after.render),
    );
    ctx.expect(
        after.can_undo && vault_materials().ok() != vault && stones_arrived() == arrived + 1,
        "switch-is-recorded",
        "the switch left no undo step, no library material or no arrival",
    );
    ui.global::<EditorModel>().invoke_undo();
    pump(500);
    ctx.expect(
        harness_support::editor_design_dump() == plain.design
            && !ui.global::<EditorModel>().get_can_undo(),
        "switch-is-one-undo-step",
        "one Undo did not take the whole stone back",
    );
}

/// Fails when a refused hand-off leaves the design, the history, the
/// render, the library or the guide's event changed, when it reports more than its one refusal,
/// or when the switch is not one undo step.
fn refusals_change_nothing_and_a_switch_is_one_edit(ctx: &mut Ctx<'_>) {
    let Some(planner) = open_seeded_plan(ctx) else {
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    let hold = harness_support::force_color_setup_failure();
    let plain = refused_hand_off(
        ctx,
        &ui,
        &planner,
        harness_support::FORCED_COLOR_FAILURE,
        "color-setup-refused",
    );
    drop(hold);
    if plain.is_none() {
        return;
    }
    let Some(said) = design_refusal() else {
        ctx.expect(
            false,
            "refusal-sentence",
            "the core accepted a girdle width that is no number",
        );
        return;
    };
    let fault = harness_support::refuse_next_material_apply();
    let Some(plain) = refused_hand_off(ctx, &ui, &planner, &said, "design-edit-refused") else {
        return;
    };
    drop(fault);
    switch_goes_through(ctx, &ui, &planner, &plain);
}

/// Launches the app with the seeded library, opens the planner and the seeded saved plan;
/// returns the planner once its rough has a color.
fn open_seeded_plan(ctx: &mut Ctx<'_>) -> Option<pleochroma_cut::RoughPlannerWindow> {
    open_seeded_plan_after(ctx, || Ok(()))
}

/// [`open_seeded_plan`], after `prepare` changed the seeded library.
fn open_seeded_plan_after(
    ctx: &mut Ctx<'_>,
    prepare: fn() -> Result<(), rusqlite::Error>,
) -> Option<pleochroma_cut::RoughPlannerWindow> {
    if !ctx.relaunch_with_library_seeded(&library_designs(), true) {
        return None;
    }
    if let Err(error) = prepare() {
        ctx.expect(false, "seeded-library-changed", error.to_string());
        return None;
    }
    open_listed_color_plan(ctx)
}

fn open_listed_color_plan(ctx: &mut Ctx<'_>) -> Option<pleochroma_cut::RoughPlannerWindow> {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<RoughPlanModel>().invoke_open();
    let opened = wait_open(SecondaryWindow::RoughPlanner, true, 10);
    ctx.expect(opened, "planner-opens", "the Rough Planner did not open");
    let planner = harness_support::rough_planner_window().filter(|_| opened)?;
    let model = planner.global::<RoughPlanModel>();
    model.set_results_tab(1);
    let listed = ctx.wait_for("saved-plan-listed", Duration::from_secs(20), || {
        model.get_saved_plans().row_count() > 0
    });
    if !listed {
        return None;
    }
    let row = model.get_saved_plans().row_data(0)?;
    model.invoke_open_saved(row.id);
    let colour = ctx.wait_for("seeded-plan-color", Duration::from_secs(60), || {
        planner.global::<Zoning>().get_colour_available()
            && !model.get_mesh_busy()
            && model.get_locate_possible()
    });
    colour.then_some(planner)
}
