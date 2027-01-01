//! Scenarios: the metadata editor opens and saves while another thread holds the design library,
//! and a draft of a design that is no longer selected never opens.

use std::time::Duration;

use pleochroma_cut::{LibraryModel, MainWindow, MetadataDraft, harness_support};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

use super::{
    super::{Scenario, existing_install},
    HOLD_LIMIT, event_loop_marker, expect_no_window_thread_work,
};
use crate::support::{Ctx, app::pump, library_designs};

const NEW_TITLE: &str = "Harness Metadata While Held";

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "edit_metadata_opens_and_saves_while_the_library_is_held",
            seed: existing_install,
            run: edit_metadata_opens_and_saves_while_the_library_is_held,
        },
        Scenario {
            name: "a_draft_of_another_row_never_opens",
            seed: existing_install,
            run: a_draft_of_another_row_never_opens,
        },
    ]
}

/// The seeded library with its first design selected and committed; the window and the ids of
/// the first two rows of the list.
fn selected_design(ctx: &mut Ctx<'_>) -> Option<(MainWindow, i32, i32)> {
    if !ctx.relaunch_with_library(&library_designs()) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    if !ctx.wait_for(
        "the seeded library lists two designs",
        Duration::from_secs(20),
        || library.get_diagram_list().row_count() > 1,
    ) {
        return None;
    }
    let first = library.get_diagram_list().row_data(0)?;
    let second = library.get_diagram_list().row_data(1)?;
    ctx.app.set_size(1600, 800);
    library.invoke_select_diagram(first.id);
    if !ctx.wait_for(
        "the first design is the committed selection",
        Duration::from_secs(30),
        || {
            library.get_selected_entry_id() == first.id
                && library.get_current_detail().id == first.id
        },
    ) {
        return None;
    }
    Some((ui.clone_strong(), first.id, second.id))
}

fn menu_entry_enabled(ctx: &mut Ctx<'_>) -> Option<bool> {
    let more = ctx
        .app
        .main_view()
        .by_label("More Actions")
        .into_iter()
        .next()?;
    more.mock_single_click(slint::platform::PointerEventButton::Left);
    pump(300);
    let enabled = ctx
        .app
        .main_view()
        .by_label("Edit Metadata")
        .into_iter()
        .next()
        .and_then(|element| element.accessible_enabled());
    ctx.press("Escape");
    pump(300);
    enabled
}

/// Whether the dialog's X, Cancel and save button are off and say that the save runs.
fn buttons_name_the_save(ctx: &Ctx<'_>) -> bool {
    const HELD: &str = "The details are being saved. The dialog closes when that is done.";
    let controls = ctx.app.main_view().controls();
    ["Close without saving", "Cancel", "Saving..."]
        .into_iter()
        .all(|label| {
            controls
                .iter()
                .rev()
                .find(|control| control.role == AccessibleRole::Button && control.label == label)
                .is_some_and(|control| {
                    !control.enabled
                        && control
                            .handle
                            .accessible_description()
                            .is_some_and(|said| said.as_str() == HELD)
                })
        })
}

fn edit_metadata_opens_and_saves_while_the_library_is_held(ctx: &mut Ctx<'_>) {
    let Some((ui, id, _)) = selected_design(ctx) else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    let mut detail = library.get_current_detail();
    detail.is_local = true;
    library.set_current_detail(detail);
    let title = library.get_current_detail().title;
    pump(300);
    let _ = harness_support::take_window_thread_work();

    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(
            false,
            "library-hold",
            "the design library could not be held",
        );
        return;
    };
    library.invoke_open_metadata_editor();
    let marker = event_loop_marker(ctx);
    let entry = menu_entry_enabled(ctx);
    ctx.expect(
        marker
            && hold.still_held()
            && library.get_metadata_editor_opening()
            && !library.get_metadata_editor_open(),
        "metadata-open-window-thread",
        "opening the metadata editor waited for the design library",
    );
    ctx.expect(
        entry == Some(false),
        "metadata-entry-while-opening",
        format!("Edit Metadata is enabled: {entry:?}"),
    );
    drop(hold);
    if !ctx.wait_for(
        "the released read opens the dialog",
        Duration::from_secs(15),
        || library.get_metadata_editor_open(),
    ) {
        return;
    }
    let seed = library.get_metadata_editor_seed();
    ctx.expect(
        seed.title == title,
        "metadata-seed",
        format!("the dialog holds {:?}", seed.title),
    );

    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(
            false,
            "library-hold",
            "the design library could not be held",
        );
        return;
    };
    library.invoke_save_metadata(MetadataDraft {
        title: NEW_TITLE.into(),
        designer: seed.designer,
        shape: seed.shape,
        facets: seed.facets,
        lw_ratio: seed.lw_ratio,
        hw_ratio: seed.hw_ratio,
        cw_ratio: seed.cw_ratio,
        pw_ratio: seed.pw_ratio,
        volume: seed.volume,
    });
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker && hold.still_held() && library.get_metadata_editor_busy(),
        "metadata-save-window-thread",
        "saving the metadata waited for the design library",
    );
    ctx.expect(
        buttons_name_the_save(ctx),
        "metadata-save-held-buttons",
        "a button of the saving dialog is live, or does not say why",
    );
    drop(hold);
    if !ctx.wait_for(
        "the released save closes the dialog",
        Duration::from_secs(15),
        || {
            !library.get_metadata_editor_open()
                && library.get_current_detail().title.as_str() == NEW_TITLE
        },
    ) {
        return;
    }
    let stored = Database::new(harness_support::database_path().to_str())
        .and_then(|db| db.get_diagram_full(i64::from(id)));
    ctx.expect(
        stored
            .as_ref()
            .is_ok_and(|row| row.as_ref().is_some_and(|row| row.title == NEW_TITLE)),
        "metadata-stored",
        "the new title is not stored",
    );
    expect_no_window_thread_work(ctx);
    ctx.check_health("metadata edit with the library held");
}

fn a_draft_of_another_row_never_opens(ctx: &mut Ctx<'_>) {
    let Some((ui, _, second)) = selected_design(ctx) else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(
            false,
            "library-hold",
            "the design library could not be held",
        );
        return;
    };
    library.invoke_open_metadata_editor();
    drop(hold);
    // Ahead of the answer, which cannot land before the event loop turns again.
    library.invoke_select_diagram(second);
    if !ctx.wait_for(
        "the read of the first design lands",
        Duration::from_secs(15),
        || !library.get_metadata_editor_opening(),
    ) {
        return;
    }
    ctx.expect(
        !library.get_metadata_editor_open(),
        "metadata-late-draft",
        "the dialog of a design that is no longer selected opened",
    );
    ctx.check_health("a late metadata draft");
}
