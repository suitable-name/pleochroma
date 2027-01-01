//! Recovery written while an explicit Solve is held.

use super::saved_design;
use crate::{
    scenarios::editor::duplicate_first_tier,
    support::{self, Ctx, app::pump, effects::Credit},
};
use pleochroma_cut::{EditorModel, harness_support};
use pleochroma_cut_core::{
    Design,
    native::{LoadedDesign, design_from_str},
};
use pleochroma_formats::native::design::{DESIGN_EXTENSION, is_uuid};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

/// A running solve does not hold the autosave up.
pub(super) fn an_autosave_is_written_during_a_long_solve(ctx: &mut Ctx<'_>) {
    let Some(saved) = saved_design(ctx, "long_solve.psdd") else {
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let limit = Duration::from_secs(10);
    let saved_path = saved.to_string_lossy();
    if !ctx.wait_for(
        "the original design is saved and its solve has ended",
        limit,
        || {
            editor.get_last_saved_path().as_str() == saved_path
                && !editor.get_is_dirty()
                && !editor.get_solve_running()
        },
    ) {
        return;
    }
    let Some(original) = harness_support::editor_design() else {
        ctx.expect(false, "autosave-original", "the saved design is absent");
        return;
    };
    let Some(catalogue_entry) = harness_support::editor_source_entry_id() else {
        ctx.expect(false, "autosave-source", "the first Save did not bind its library row");
        return;
    };

    // The edit schedules a solve only when the last measured duration is below the budget.
    // Ask for the held solve explicitly so its start does not depend on host load.
    editor.set_auto_solve_budget_ms(0);
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    let (Some(edited), Some(generation)) = (
        harness_support::editor_design(),
        harness_support::editor_generation(),
    ) else {
        ctx.expect(false, "autosave-edit", "the edited design is absent");
        return;
    };
    if !ctx.expect(
        editor.get_is_dirty() && edited.tiers.len() == original.tiers.len() + 1,
        "autosave-edit",
        "the live design does not have one new unsaved tier",
    ) {
        return;
    }

    let hold = harness_support::AUTO_SOLVE_WORKERS.block();
    let solves = harness_support::solve_generation();
    let credit = Credit::callback("EditorModel.solve");
    editor.invoke_solve();
    let worker_is_parked = || {
        hold.waiting() == 1
            && editor.get_solve_running()
            && harness_support::editor_generation() == Some(generation)
            && harness_support::solve_generation() == solves
    };
    let reached_gate = ctx.wait_for(
        "the edited design's explicit solve is parked",
        limit,
        worker_is_parked,
    );
    credit.judge(reached_gate);
    if reached_gate {
        pump(121_000);
        match recovery_during_solve(&saved, catalogue_entry, limit) {
            Ok(files) => {
                check_recovered_edit(ctx, &original, &edited, &files);
                ctx.expect(
                    worker_is_parked() && editor.get_is_dirty(),
                    "autosave-during-solve",
                    "the edit or its parked solve was lost before recovery was published",
                );
            }
            Err(why) => {
                ctx.expect(false, "autosave-recovery", why);
            }
        }
    }

    hold.release();
    ctx.wait_for("the explicit solve lands after release", limit, || {
        !editor.get_solve_running()
            && hold.waiting() == 0
            && harness_support::editor_generation() == Some(generation)
            && harness_support::solve_generation() == solves + 1
    });
}

struct RecoveryFiles {
    on_disk: LoadedDesign,
    recovered: LoadedDesign,
    catalogue_title: String,
    catalogue_id: String,
    name_matches_file: bool,
}

/// Reads both native files and the saved catalogue row off the window thread while Solve is held.
fn recovery_during_solve(
    saved: &Path,
    catalogue_entry: i64,
    limit: Duration,
) -> Result<RecoveryFiles, String> {
    let library = harness_support::database_path();
    let settings = harness_support::settings_path();
    let folder = settings.parent().ok_or("the settings folder is absent")?;
    std::thread::scope(|scope| {
        let (poll, checks) = std::sync::mpsc::sync_channel(0);
        let reader = std::thread::Builder::new()
            .name("read-held-solve-recovery".to_owned())
            .spawn_scoped(scope, move || {
                let on_disk = read_autosave_design(saved, "the saved original")?;
                let (catalogue_title, catalogue_id) =
                    read_saved_catalogue_entry(&library, catalogue_entry, saved)?;
                while checks.recv().is_ok() {
                    if let Some(path) = published_recovery(folder)? {
                        let recovered = read_autosave_design(&path, "the recovery file")?;
                        let name_matches_file =
                            recovery_name_matches(&path, saved, &on_disk.metadata.id);
                        return Ok(RecoveryFiles {
                            on_disk,
                            recovered,
                            catalogue_title,
                            catalogue_id,
                            name_matches_file,
                        });
                    }
                }
                Err("no recovery file was published".to_owned())
            })
            .map_err(|why| format!("could not start the recovery reader: {why}"))?;
        let published = support::reach("the autosave writes a recovery file", limit, || {
            let _ = poll.try_send(());
            reader.is_finished()
        });
        drop(poll);
        let result = reader.join().map_err(|_| "the recovery reader panicked")?;
        published?;
        result
    })
}

fn published_recovery(folder: &Path) -> Result<Option<PathBuf>, String> {
    let entries = fs::read_dir(folder).map_err(|why| format!("could not list recoveries: {why}"))?;
    let suffix = format!(".autosave.{DESIGN_EXTENSION}");
    let mut snapshot = None;
    for entry in entries {
        let entry = entry.map_err(|why| format!("could not read a recovery entry: {why}"))?;
        if entry.file_name().to_string_lossy().ends_with(&suffix)
            && snapshot.replace(entry.path()).is_some()
        {
            return Err("the fresh profile contains multiple recovery files".to_owned());
        }
    }
    Ok(snapshot)
}

fn read_autosave_design(path: &Path, label: &str) -> Result<LoadedDesign, String> {
    let text = fs::read_to_string(path).map_err(|why| format!("could not read {label}: {why}"))?;
    design_from_str(&text).map_err(|why| format!("could not decode {label}: {why}"))
}

/// The catalogue row that was actually bound by the save. Read its own native attachment
/// so a title from an unrelated design cannot satisfy the recovery check.
fn read_saved_catalogue_entry(
    library: &Path,
    entry: i64,
    saved: &Path,
) -> Result<(String, String), String> {
    let path = library.to_str().ok_or("the library path is not valid UTF-8")?;
    let db =
        Database::open_read_only(path).map_err(|_| "could not open the saved catalogue read-only")?;
    let row = db
        .get_diagram_with_design_files(entry)
        .map_err(|_| "could not read the bound catalogue row")?
        .ok_or("the bound catalogue row is missing")?;
    drop(db);
    let name = saved
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or("the saved native file has no UTF-8 name")?;
    let attachment = row
        .attached_files
        .iter()
        .find(|file| file.name == name)
        .ok_or("the bound row has no attachment for the native save")?;
    let text = std::str::from_utf8(&attachment.content)
        .map_err(|_| "the catalogue native attachment is not UTF-8")?;
    let metadata = design_from_str(text)
        .map_err(|_| "could not decode the catalogue native attachment")?
        .metadata;
    Ok((row.title, metadata.id))
}

fn recovery_name_matches(recovery: &Path, saved: &Path, id: &str) -> bool {
    let stem = saved.file_stem().and_then(std::ffi::OsStr::to_str);
    recovery
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .zip(stem)
        .is_some_and(|(name, stem)| name.starts_with(&format!("recovery-{stem}.{id}.")))
}

fn check_recovered_edit(ctx: &mut Ctx<'_>, original: &Design, edited: &Design, files: &RecoveryFiles) {
    let RecoveryFiles {
        on_disk,
        recovered,
        catalogue_title,
        catalogue_id,
        name_matches_file,
    } = files;
    let valid_id = is_uuid(&on_disk.metadata.id);
    let recovered_id_matches = recovered.metadata.id == on_disk.metadata.id;
    let catalogue_id_matches = catalogue_id == &on_disk.metadata.id;
    let created_matches = !on_disk.metadata.created_at.is_empty()
        && recovered.metadata.created_at == on_disk.metadata.created_at;
    ctx.expect(
        valid_id
            && recovered_id_matches
            && catalogue_id_matches
            && *name_matches_file
            && created_matches,
        "autosave-owner",
        format!("valid saved UUID: {valid_id}, recovery UUID agrees: {recovered_id_matches}, \
            attached UUID agrees: {catalogue_id_matches}, recovery name agrees: {name_matches_file}, \
            creation stamp agrees: {created_matches}"),
    );
    // The first save of a new template has no title in its file extras. Its new catalogue
    // row gets a title from the schedule or filename. Recovery reads that row's current title.
    let first_title_blank = on_disk.metadata.title.is_empty();
    let catalogue_title_present = !catalogue_title.trim().is_empty();
    let recovery_title_matches = recovered.metadata.title == catalogue_title.trim();
    ctx.expect(
        first_title_blank && catalogue_title_present && recovery_title_matches,
        "autosave-title",
        format!("first file title blank: {first_title_blank}, catalogue title present: \
            {catalogue_title_present}, recovery uses the catalogue title: {recovery_title_matches}"),
    );
    ctx.expect(
        on_disk.design.tiers == original.tiers,
        "autosave-original",
        "the file saved before the edit no longer holds the original tiers",
    );
    let includes_unsaved_edit = recovered.design.tiers != on_disk.design.tiers;
    ctx.expect(
        includes_unsaved_edit && recovered.design.tiers == edited.tiers,
        "autosave-edit",
        "the recovery file does not contain the new tier and the unchanged original tiers in order",
    );
}
