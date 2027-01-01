//! `CommandModel` in the wired window: menus, keys and buttons follow the command table.

use super::{
    Scenario,
    dialogs::edit_design,
    editor::{Card, show_edit_tab, solved_template, template_design},
    existing_install,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{
    CommandModel, CommandPaletteModel, EditorModel, HelpModel, JobEditModel, RenderJobsModel,
    harness_support,
};
use slint::ComponentHandle;
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The journeys of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_menu_item_follows_its_facts",
            seed: existing_install,
            run: a_menu_item_follows_its_facts,
        },
        Scenario {
            name: "no_command_opens_a_dialog_underneath_another",
            seed: existing_install,
            run: no_command_opens_a_dialog_underneath_another,
        },
        Scenario {
            name: "a_menu_command_waits_for_the_question",
            seed: existing_install,
            run: a_menu_command_waits_for_the_question,
        },
        Scenario {
            name: "the_palette_opens_the_glossary_and_copies_the_instructions",
            seed: existing_install,
            run: the_palette_opens_the_glossary_and_copies_the_instructions,
        },
    ]
}

fn the_palette_opens_the_glossary_and_copies_the_instructions(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let palette = ui.global::<CommandPaletteModel>();
    palette.invoke_open_palette();
    pump(300);
    palette.set_query("glossary".into());
    palette.invoke_query_changed();
    pump(200);
    ctx.press("Return");
    let help = ui.global::<HelpModel>();
    let opened = ctx.wait_for("the glossary opens", Duration::from_secs(10), || {
        help.get_glossary_open()
    });
    if !opened {
        return;
    }
    help.set_glossary_open(false);
    pump(200);

    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let ready = ctx.wait_for(
        "the cutting instructions are there",
        Duration::from_secs(30),
        || editor.get_instructions_ready(),
    );
    if !ready {
        return;
    }
    let _ = harness_support::take_clipboard_writes();
    ui.global::<CommandModel>()
        .invoke_run("file.copy_instructions".into());
    let mut copied = Vec::new();
    ctx.wait_for(
        "the instructions reach the clipboard",
        Duration::from_secs(10),
        || {
            copied.extend(harness_support::take_clipboard_writes());
            !copied.is_empty()
        },
    );
    ctx.expect(
        copied.len() == 1 && copied[0].starts_with("#\tFacet\tAngle\tIndex\tNotes"),
        "palette-copy",
        format!("the clipboard got {copied:?}"),
    );
}

fn a_menu_item_follows_its_facts(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let commands = ui.global::<CommandModel>();
    ctx.expect(
        !commands.invoke_can("edit.undo".into()),
        "command-gate",
        "Undo is offered without a design",
    );
    let mark = harness_support::message_mark();
    commands.invoke_run("edit.undo".into());
    pump(200);
    ctx.expect_message(
        mark,
        "info",
        "Undo is not available right now. Nothing to undo.",
    );

    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) || !edit_design(ctx) {
        return;
    }
    pump(300);
    ctx.expect(
        commands.invoke_can("edit.undo".into()),
        "command-gate",
        "Undo is refused after an edit",
    );
    let button = ctx
        .app
        .main_view()
        .by_label("Undo")
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::Button));
    ctx.expect(
        button.is_some_and(|button| button.accessible_enabled() != Some(false)),
        "command-gate",
        "the Undo button is not enabled",
    );
}

fn a_menu_command_waits_for_the_question(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let commands = ui.global::<CommandModel>();
    let editor = ui.global::<EditorModel>();
    let job = ui.global::<JobEditModel>();
    let questions: [(&str, &dyn Fn(bool)); 3] = [
        ("the unsaved question", &|on| editor.set_unsaved_dialog_open(on)),
        ("the write question", &|on| editor.set_write_confirm_open(on)),
        ("the render question", &|on| {
            job.set_requeue_question_open(on);
        }),
    ];
    for (name, open) in questions {
        open(true);
        pump(300);
        let mark = harness_support::message_mark();
        commands.invoke_run("file.new".into());
        pump(200);
        ctx.expect_message(
            mark,
            "info",
            "New Design... is not available right now. Answer the open question first.",
        );
        ctx.expect(
            !editor.get_new_dialog_open(),
            "command-gate",
            format!("the New Design form opened under {name}"),
        );
        open(false);
        pump(200);
        ctx.expect(
            commands.invoke_can("file.new".into()),
            "command-gate",
            format!("New Design is refused after {name}"),
        );
    }
}

fn no_command_opens_a_dialog_underneath_another(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<RenderJobsModel>().set_panel_open(true);
    pump(300);
    let mark = harness_support::message_mark();
    ui.global::<CommandModel>().invoke_run("file.new".into());
    pump(200);
    ctx.expect_message(
        mark,
        "info",
        "New Design... is not available right now. Close \"Render Jobs\" first.",
    );
    ctx.expect(
        !ui.global::<EditorModel>().get_new_dialog_open(),
        "command-gate",
        "the New Design form opened under Render Jobs",
    );
}
