//! Scenario: the Stone tab's saved color variants are the window's own list.
//!
//! - `the_stone_tab_gets_its_saved_variants_when_the_library_is_free_again`: a saved color is
//!   offered while another thread holds the design library, and a rename in the Color Variants
//!   section reaches the Stone tab without an edit.
//! - `the_variants_section_works_while_the_library_is_held`: Duplicate and Rename wait for the
//!   library off the window thread.
//! - `an_edit_reads_no_saved_variants_again`: edits of a design read the saved colors from
//!   memory.

use super::{
    Scenario,
    color_intent::stone_tab,
    dialogs,
    existing_install,
    vault_held_save::{HELD_COLOR, event_loop_marker, save_sapphire_color},
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{ColorVariantsModel, EditorModel, MainWindow, harness_support};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// How long the library is held at the longest; only reached when something is wrong.
const HOLD_LIMIT: Duration = Duration::from_secs(20);
/// How long a list that lands is waited for.
const SOON: Duration = Duration::from_secs(15);
/// The name the saved color gets in the section.
const RENAMED: &str = "Harness Dusk";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_stone_tab_gets_its_saved_variants_when_the_library_is_free_again",
            seed: existing_install,
            run: the_stone_tab_gets_its_saved_variants,
        },
        Scenario {
            name: "the_variants_section_works_while_the_library_is_held",
            seed: existing_install,
            run: the_variants_section_works_while_the_library_is_held,
        },
        Scenario {
            name: "an_edit_reads_no_saved_variants_again",
            seed: existing_install,
            run: an_edit_reads_no_saved_variants_again,
        },
    ]
}

/// Whether the Body Color list offers a color called `name`.
fn offers(ui: &MainWindow, name: &str) -> bool {
    ui.global::<EditorModel>()
        .get_body_color_options()
        .iter()
        .any(|label| label.contains(name))
}

/// Gives the design the built-in material `name`; `false` records the finding.
fn take_material(ctx: &mut Ctx<'_>, ui: &MainWindow, name: &str) -> bool {
    let answer = ui
        .global::<EditorModel>()
        .invoke_apply_named_material(name.into(), 0.0);
    pump(300);
    ctx.expect(
        answer == 0,
        "design-material",
        format!("the design did not take {name} (answer {answer})"),
    )
}

/// Renames the saved color [`HELD_COLOR`] of sapphire in the Color Variants section.
fn rename_in_the_section(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let colors = ui.global::<ColorVariantsModel>();
    colors.invoke_opened("Sapphire".into());
    if !ctx.wait_for("the section has read the variants", SOON, || {
        !colors.get_reading()
    }) {
        return false;
    }
    let row = colors
        .get_rows()
        .iter()
        .find(|row| !row.edit_token.is_empty() && row.label.as_str() == HELD_COLOR);
    let Some(row) = row else {
        return ctx.expect(
            false,
            "section-lists-the-color",
            "the saved color is not in the section",
        );
    };
    let before = colors.get_edits_done();
    colors.invoke_rename_requested(row.key, row.edit_token, RENAMED.into());
    let renamed = ctx.wait_for("the rename is stored", SOON, || {
        colors.get_edits_done() != before
    });
    ctx.expect(renamed, "color-renamed", "the saved color was not renamed")
}

/// The section's writes wait for a library another thread holds, while the event loop keeps
/// running; each lands once it is free.
fn the_variants_section_works_while_the_library_is_held(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let colors = ui.global::<ColorVariantsModel>();
    colors.invoke_opened("Sapphire".into());
    if !ctx.wait_for("the section has read the variants", SOON, || {
        !colors.get_reading()
    }) {
        return;
    }
    let saved = || {
        colors
            .get_rows()
            .iter()
            .filter(|row| !row.edit_token.is_empty())
            .count()
    };
    let before = saved();
    let first = colors.get_rows().row_data(0).map(|row| row.key);
    let mark = harness_support::message_mark();

    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return;
    };
    let _ = harness_support::take_window_thread_work();
    colors.invoke_duplicate_requested(first.unwrap_or_default());
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker && colors.get_saving() && hold.still_held(),
        "duplicate-waits",
        "Duplicate did not wait off the window thread",
    );
    drop(hold);
    let landed = ctx.wait_for("the copy is listed", SOON, || {
        !colors.get_saving() && saved() == before + 1
    });
    let told = !harness_support::messages_since(mark).is_empty();
    if !ctx.expect(landed && told, "duplicate-landed", "no saved copy and message") {
        return;
    }

    let Some(row) = colors
        .get_rows()
        .iter()
        .find(|row| !row.edit_token.is_empty())
    else {
        return;
    };
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return;
    };
    let edits = colors.get_edits_done();
    colors.invoke_rename_requested(row.key, row.edit_token, RENAMED.into());
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker && colors.get_saving() && hold.still_held() && colors.get_edits_done() == edits,
        "rename-waits",
        "Rename did not wait off the window thread",
    );
    drop(hold);
    ctx.wait_for("the rename is stored", SOON, || {
        colors.get_edits_done() != edits
    });
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        work.is_empty(),
        "window-thread-work",
        format!("the window thread did {work:?}"),
    );
    ctx.check_health("the variants section with the library held");
}

/// Five edits of a tier angle on a sapphire design ask the library at most once more (a list
/// older than five seconds is read again) and do no work on the window thread.
fn an_edit_reads_no_saved_variants_again(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let first = harness_support::saved_variant_reads();
    if !take_material(ctx, &ui, "Sapphire")
        || !ctx.wait_for("the saved colors of sapphire are read", SOON, || {
            harness_support::saved_variant_reads() > first
        })
    {
        return;
    }
    pump(500);
    let _ = harness_support::take_window_thread_work();
    let before = harness_support::saved_variant_reads();
    let edited = (0..5).all(|_| dialogs::nudge_first_tier(&ui));
    pump(500);
    let grown = harness_support::saved_variant_reads() - before;
    ctx.expect(
        edited && grown <= 1,
        "edit-reads-no-variants",
        format!("edited {edited}, {grown} reads for five edits"),
    );
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        work.is_empty(),
        "window-thread-work",
        format!("the window thread did {work:?}"),
    );
    ctx.check_health("edits of a design with saved colors");
}

fn the_stone_tab_gets_its_saved_variants(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    if !save_sapphire_color(ctx, &ui) {
        return;
    }
    if !ctx.wait_for("the Stone tab offers the saved color", SOON, || {
        offers(&ui, HELD_COLOR)
    }) {
        return;
    }

    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(
            false,
            "library-hold",
            "the design library could not be held",
        );
        return;
    };
    let changed = take_material(ctx, &ui, "Spinel") && take_material(ctx, &ui, "Sapphire");
    let marker = event_loop_marker(ctx);
    ctx.expect(
        changed && marker && hold.still_held() && offers(&ui, HELD_COLOR),
        "offered-during-the-hold",
        "the saved color was not offered while the library was held",
    );
    drop(hold);

    // Back to the design that uses the saved color.
    let editor = ui.global::<EditorModel>();
    for _ in 0..2 {
        editor.invoke_undo();
        pump(300);
    }
    ctx.expect(
        !editor.get_body_color_variant_stale(),
        "not-stale-before-the-rename",
        "the design's color reads as changed before anything was renamed",
    );
    if !rename_in_the_section(ctx, &ui) {
        return;
    }
    ctx.wait_for("the Stone tab shows the new name", SOON, || {
        offers(&ui, RENAMED) && editor.get_body_color_variant_stale()
    });
    ctx.check_health("saved color variants with the library held");
}
