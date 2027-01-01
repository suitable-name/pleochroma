//! Scenario: the four threads of the Variants view, refused. Each action says why, gives back
//! what it locked, and works the next time.

use super::{
    super::variants_late::{idle, names, open_view},
    CAUSE, Row, STEP_BOUND, Scenario, existing_install, run_row, toast_says,
};
use crate::support::{Ctx, app::{pump, wait_until}};
use pleochroma_cut::{MainWindow, TrialsModel, VariantsModel, harness_support};
use pleochroma_vault::{db::sqlite::Database, model::design_variant::NewVariant};
use slint::{ComponentHandle, Model};

/// `VariantsModel.view` of the Variants view.
const VARIANTS_VIEW: i32 = 1;
/// `VariantsModel.view` of the Trials view.
const TRIALS_VIEW: i32 = 2;
/// The name of the variant whose picture the window has not read.
const UNSEEN: &str = "Unseen";
/// What a save that fails to start says.
const SAVE_FAILED: &str = "The variant could not be saved";

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "a_refused_variants_thread_fails_only_its_action",
        seed: existing_install,
        run: a_refused_variants_thread_fails_only_its_action,
    }]
}

fn save_row(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let variants = ui.global::<VariantsModel>();
    let start = || {
        variants.invoke_begin_save(-1);
        pump(50);
        variants.set_form_name("Mine".into());
        variants.invoke_submit_form();
    };
    let told = || {
        let error = variants.get_form_error();
        error.starts_with(SAVE_FAILED) && error.contains(CAUSE)
    };
    let free = || {
        !variants.get_busy() && variants.get_form_mode() == 1 && variants.get_form_name() == "Mine"
    };
    let again = || !variants.get_busy() && names(ui).iter().any(|name| name == "Mine");
    run_row(
        ctx,
        &Row {
            thread: "variant-save",
            start: &start,
            told: &told,
            free: &free,
            again: &again,
        },
    )
}

/// Adds a copy of a saved variant, picture included, to the library behind the view's back.
fn add_unseen_variant() -> bool {
    let path = harness_support::database_path();
    let Ok(library) = rusqlite::Connection::open_with_flags(
        &path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ) else {
        return false;
    };
    let found: Result<(String, String, Vec<u8>, i64), _> = library.query_row(
        "SELECT design_uuid, design_text, thumbnail_png, created_at FROM design_variants \
         WHERE thumbnail_png IS NOT NULL ORDER BY created_at DESC LIMIT 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    );
    let (Ok((uuid, text, png, saved)), Some(path)) = (found, path.to_str()) else {
        return false;
    };
    Database::new(Some(path)).is_ok_and(|db| {
        db.save_variant(
            &uuid,
            &NewVariant {
                name: UNSEEN,
                parent_variant_id: None,
                note: None,
                design_text: &text,
                thumbnail_png: Some(&png),
                created_at: saved + 1,
            },
        )
        .is_ok()
    })
}

/// A lost read of pictures is not told: the tile stays empty, and the picture is asked for
/// again when the card is built again.
fn pictures_row(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let variants = ui.global::<VariantsModel>();
    let listed = variants.get_rows().row_count();
    if !ctx.expect(
        add_unseen_variant(),
        "refused-thread-pictures",
        "no variant with a picture was added",
    ) {
        return false;
    }
    // Leaves and enters the view, which builds the cards again.
    let start = || {
        variants.set_view(TRIALS_VIEW);
        pump(200);
        variants.set_view(VARIANTS_VIEW);
        pump(500);
    };
    // The count asks for no picture, so it does not ask for the refused one again.
    let told = || variants.get_rows().row_count() == listed + 1;
    // The newest card is the added one, and its tile stayed empty.
    let free = || {
        !variants.get_busy()
            && variants
                .get_rows()
                .row_data(0)
                .is_some_and(|row| row.name == UNSEEN && !row.has_picture)
    };
    let again = || {
        variants
            .get_rows()
            .iter()
            .any(|row| row.name == UNSEEN && row.has_picture)
    };
    run_row(
        ctx,
        &Row {
            thread: "variant-pictures",
            start: &start,
            told: &told,
            free: &free,
            again: &again,
        },
    )
}

fn compare_row(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let variants = ui.global::<VariantsModel>();
    let start = || {
        variants.set_compare_first(0);
        variants.set_compare_second(1);
        variants.invoke_compare_text();
    };
    let told = || toast_says(ui, "The designs could not be compared");
    let free = || !variants.get_busy() && !variants.get_diff_open();
    let again = || variants.get_diff_open() && !variants.get_diff_busy();
    let done = run_row(
        ctx,
        &Row {
            thread: "variant-compare",
            start: &start,
            told: &told,
            free: &free,
            again: &again,
        },
    );
    variants.invoke_close_diff();
    done
}

fn trial_row(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let trials = ui.global::<TrialsModel>();
    let variants = ui.global::<VariantsModel>();
    // The Trials list is filled only while its view is on screen.
    variants.set_view(TRIALS_VIEW);
    pump(400);
    trials.invoke_keep_trial();
    let kept = wait_until(STEP_BOUND, || trials.get_rows().row_count() > 0);
    let Some(number) = trials.get_rows().row_data(0).map(|row| row.number) else {
        return ctx.expect(false, "refused-thread-trial", "no trial was kept");
    };
    if !ctx.expect(kept, "refused-thread-trial", "no trial was kept") {
        return false;
    }
    trials.invoke_select(number);
    pump(400);
    let start = || trials.invoke_save_as_variant();
    let told = || toast_says(ui, SAVE_FAILED);
    let free = || !variants.get_busy();
    let again = || idle(ui) && ui.get_toast_message().starts_with("Saved \"");
    run_row(
        ctx,
        &Row {
            thread: "variant-save-trial",
            start: &start,
            told: &told,
            free: &free,
            again: &again,
        },
    )
}

fn a_refused_variants_thread_fails_only_its_action(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !open_view(ctx) {
        return;
    }
    if save_row(ctx, &ui) && pictures_row(ctx, &ui) && compare_row(ctx, &ui) && trial_row(ctx, &ui)
    {
        ctx.check_health("refused variants actions");
    }
}
