//! Tilt Batch from the editor, with its saved source and held worker results.

use super::{WORKER, open_template, wait_for_verdict};
use crate::{
    scenarios::{
        design_helpers::wait_for_tilt_fixture,
        editor::{Card, expect_template_replacement, show_edit_tab},
        files::save_as,
    },
    support::Ctx,
};
use pleochroma_cut::{BatchModel, EditorModel, MainWindow, harness_support};
use pleochroma_editor::long_jobs::LongJob;
use pleochroma_vault::{
    db::sqlite::Database,
    model::{preview::PreviewAxis, tilt_curves::TiltPerformanceCurves},
};
use slint::ComponentHandle;
use std::time::Duration;

/// How long a full tilt sweep may take.
const SWEEP: Duration = Duration::from_secs(300);

/// Starts a tilt run of the open design.
fn compute_tilt(ui: &MainWindow) {
    ui.global::<EditorModel>()
        .invoke_compute_tilt_curves_for_open_design();
}

/// A saved design that was edited afterwards is refused at the press: no dialog, no sweep.
pub(super) fn tilt_batch_of_an_edited_design_starts_nothing(ctx: &mut Ctx<'_>) {
    const TITLE: &str = "Unsaved Tilt Design";
    const REFUSAL: &str = "Tilt Batch keeps the curves with the saved design, and this one has unsaved \
         changes. Save it first. Tilt Chart shows its curves without saving.";
    let Some(ui) = open_template(ctx) else {
        return;
    };
    if save_as(ctx, "tilt_edited.psdd").is_none() || !wait_for_tilt_fixture(ctx, &ui, WORKER) {
        return;
    }
    let editor = ui.global::<EditorModel>();
    let source = harness_support::editor_source_entry_id();
    if !ctx.expect(
        source.is_some() && !editor.get_is_dirty(),
        "tilt-saved-design",
        format!("library row {source:?}, dirty {}", editor.get_is_dirty()),
    ) {
        return;
    }

    // A title commit dirties the saved document without asking for another set of masts.
    let revision = harness_support::design_revision();
    let refusal = editor.invoke_commit_design_title(TITLE.into());
    let live_title =
        harness_support::editor_design().and_then(|design| design.meta.headers.into_iter().next());
    let after = harness_support::design_revision();
    let same_design_edited =
        revision
            .zip(after)
            .is_some_and(|((epoch, generation), (new_epoch, new_generation))| {
                epoch == new_epoch && new_generation > generation
            });
    if !ctx.expect(
        refusal.is_empty()
            && live_title.as_deref() == Some(TITLE)
            && editor.get_is_dirty()
            && same_design_edited
            && harness_support::editor_source_entry_id() == source,
        "tilt-dirty-design",
        format!("live title {live_title:?}, edit answer {refusal:?}, revisions {revision:?} to {after:?}"),
    ) {
        return;
    }

    let launch = harness_support::TILT_LANDINGS.hold_next();
    let mark = harness_support::message_mark();
    compute_tilt(&ui);
    let batch = ui.global::<BatchModel>();
    let jobs = harness_support::running_jobs();
    ctx.expect(
        !batch.get_tilt_visible() && jobs.is_empty() && launch.request().is_none(),
        "nothing-started",
        format!(
            "after the press, running jobs {jobs:?}, request {:?}",
            launch.request()
        ),
    );
    ctx.expect_message(mark, "info", REFUSAL);
    let notices = harness_support::messages_since(mark);
    ctx.expect(
        notices.len() == 1
            && notices[0].window == "MainWindow"
            && notices[0].kind == "info"
            && notices[0].text == REFUSAL,
        "tilt-dirty-refusal",
        format!("the Tilt press reported {notices:?}"),
    );
    let jobs = harness_support::running_jobs();
    ctx.expect(
        !batch.get_tilt_visible()
            && launch.request().is_none()
            && !jobs.contains(&LongJob::TiltCurves.id()),
        "nothing-started-after-refusal",
        format!(
            "after the reply, running jobs {jobs:?}, request {:?}",
            launch.request()
        ),
    );
}

fn saved_row(ctx: &mut Ctx<'_>, library: &Database, name: &str) -> Option<i64> {
    save_as(ctx, &format!("{name}.psdd"))?;
    let schedule = format!("{name}.asc");
    let ui = ctx.app.ui().clone_strong();
    let mut entry = None;
    ctx.wait_for("the saved row is bound to the open design", WORKER, || {
        entry = library
            .local_entry_id_for_file_name(&schedule)
            .ok()
            .flatten();
        entry.is_some()
            && harness_support::editor_source_entry_id() == entry
            && !ui.global::<EditorModel>().get_is_dirty()
    })
    .then_some(entry)
    .flatten()
}

fn held_tilt(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    label: &str,
    bound: Duration,
) -> Option<harness_support::DeliveryHold> {
    let batch = ui.global::<BatchModel>();
    let hold = harness_support::TILT_LANDINGS.hold_next();
    let mark = harness_support::message_mark();
    compute_tilt(ui);
    if !ctx.expect(
        hold.request().is_some()
            && batch.get_tilt_visible()
            && batch.get_tilt_single()
            && !batch.get_tilt_done(),
        "tilt-dispatch",
        format!(
            "{label} did not open its single-design dialog: {:?}",
            harness_support::messages_since(mark)
        ),
    ) {
        return None;
    }
    ctx.wait_for(label, bound, || hold.parked() == 1)
        .then_some(hold)
}

fn tilt_summary(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    label: &str,
    hold: &harness_support::DeliveryHold,
) -> Option<String> {
    hold.release();
    if !ctx.wait_for(
        "the captured tilt delivery lands",
        Duration::from_secs(10),
        || hold.kept().len() == 1,
    ) {
        return None;
    }
    let batch = ui.global::<BatchModel>();
    ctx.expect(
        hold.kept() == [true]
            && batch.get_tilt_done()
            && batch.get_tilt_single()
            && batch.get_tilt_visible(),
        "tilt-report",
        format!(
            "{label}: kept {:?}, visible {}, single {}, done {}, summary {:?}",
            hold.kept(),
            batch.get_tilt_visible(),
            batch.get_tilt_single(),
            batch.get_tilt_done(),
            batch.get_tilt_summary()
        ),
    )
    .then(|| batch.get_tilt_summary().to_string())
}

fn change_width_under_tilt(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let width = || harness_support::editor_design().and_then(|design| design.girdle_diameter_mm);
    let before = harness_support::design_revision();
    let wanted = if width() == Some(9.0) { 8.0 } else { 9.0 };
    let refusal = ui
        .global::<EditorModel>()
        .invoke_commit_stone_width(wanted.to_string().into());
    ctx.expect(refusal.is_empty(), "tilt-live-width", refusal)
        && ctx.wait_for(
            "the edited width still belongs to the same design",
            WORKER,
            || {
                width() == Some(wanted)
                    && before.zip(harness_support::design_revision()).is_some_and(
                        |((epoch, generation), (new_epoch, new_generation))| {
                            epoch == new_epoch && new_generation > generation
                        },
                    )
            },
        )
}

/// A second press cannot restart the run. The earned curves describe the saved design, and a
/// row changed by another writer is refused against the revision this window saved.
pub(super) fn tilt_runs_report_once(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_template(ctx) else {
        return;
    };
    let path = harness_support::database_path();
    let library = path
        .to_str()
        .and_then(|path| Database::new(Some(path)).ok());
    let Some(library) = library else {
        ctx.expect(false, "saved-row", "the library does not open");
        return;
    };
    let Some(entry) = saved_row(ctx, &library, "tilt_race") else {
        return;
    };
    if !ctx.expect(
        matches!(library.get_tilt_curves(entry), Ok(None)),
        "initial-tilt-curves",
        "the first row already has curves",
    ) {
        return;
    }
    let Some(first) = held_tilt(ctx, &ui, "the first sweep is held", SWEEP) else {
        return;
    };
    let mark = harness_support::message_mark();
    compute_tilt(&ui);
    if !ctx.expect_message(mark, "info", &LongJob::TiltCurves.refusal())
        || !change_width_under_tilt(ctx, &ui)
    {
        return;
    }
    let Some(current) = tilt_summary(ctx, &ui, "the first sweep", &first) else {
        return;
    };
    let stored = library.get_tilt_curves(entry).ok().flatten();
    if !ctx.expect(
        current.starts_with("Saved the tilt curves of this design")
            && current.ends_with("these are the curves of the saved design.")
            && stored
                .as_ref()
                .is_some_and(TiltPerformanceCurves::is_finite),
        "one-terminal-result",
        format!("the first run reported {current:?}"),
    ) {
        return;
    }
    ui.global::<BatchModel>().invoke_tilt_close();
    outdated_tilt(ctx, &ui, &library, entry);
    let kept = library.get_tilt_curves(entry).ok().flatten();
    ctx.expect(
        kept == stored,
        "original-tilt-curves-kept",
        "the first row's curves changed",
    );
}

fn outdated_tilt(ctx: &mut Ctx<'_>, ui: &MainWindow, library: &Database, first: i64) {
    let old = harness_support::design_revision();
    show_edit_tab(ctx.app);
    if !expect_template_replacement(ctx, Card::Last, "tilt-second-design")
        || !ctx.expect(
            old.zip(harness_support::design_revision())
                .is_some_and(|((old, _), (new, _))| old != new)
                && harness_support::editor_source_entry_id().is_none(),
            "tilt-second-design",
            "the second template must be a new document with no bound library row",
        )
        || !wait_for_verdict(ctx, ui)
    {
        return;
    }
    let Some(entry) = saved_row(ctx, library, "tilt_race_other") else {
        return;
    };
    if !ctx.expect(
        entry != first,
        "tilt-second-row",
        format!("both saves updated library row {first}"),
    ) {
        return;
    }
    let axis = PreviewAxis {
        tilt_deg: 30.0,
        azimuth_deg: 120.0,
        second_deg: None,
    };
    let before = library.preview_axis(entry);
    if !ctx.expect(
        before.is_ok_and(|prior| prior != Some(axis))
            && library.set_preview_axis(entry, Some(axis)).is_ok()
            && library
                .preview_axis(entry)
                .is_ok_and(|saved| saved == Some(axis))
            && matches!(library.get_tilt_curves(entry), Ok(None)),
        "other-editor",
        "the second row did not acquire its distinct axis before the tilt press",
    ) {
        return;
    }
    let Some(second) = held_tilt(ctx, ui, "the changed-row refusal is held", WORKER) else {
        return;
    };
    let Some(outdated) = tilt_summary(ctx, ui, "the changed-row refusal", &second) else {
        return;
    };
    ctx.expect(
        outdated.starts_with("The tilt curves were not saved: the design was changed or removed")
            && matches!(library.get_tilt_curves(entry), Ok(None))
            && library
                .preview_axis(entry)
                .is_ok_and(|saved| saved == Some(axis)),
        "outdated-row-kept",
        format!("after another editor wrote the axis the run reported {outdated:?}"),
    );
    ui.global::<BatchModel>().invoke_tilt_close();
}
