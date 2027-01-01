//! Exporting a stored plan to a file and importing a file as a new stored plan.
//!
//! File dialogs are the app's shared pickers (`gui::pickers`). The file and database work runs
//! on a worker thread.

use super::{
    announce,
    atomic::PlanRow,
    format::{checked_payload_with_name, parse_and_validate_plan},
    list::refresh_list,
    naming::{
        EXPORT_EXTENSION, EXPORT_SUFFIX, IMPORT_TOML_EXTENSION, clean_plan_name, export_file_name,
        unique_plan_name,
    },
    open::{OpenedPlan, begin_open, finish_open, prepare_open},
    read_library, sections, show_error, spawn_task,
};
use crate::{
    RoughPlanModel,
    gui::{
        messages::MessageKind,
        pickers::{PickerFilter, PickerKind, PickerRequest, pick},
        rough_plan::{
            host::{Host, answer, on_owner},
            run::guard_unsaved_results,
            settle::settle_or_answer,
        },
    },
    publish::{FinalTarget, write_failed_sentence},
};
use pleochroma_editor::rough_planner::saved_texts::PLAN_RUNNING_MESSAGE;
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Mutex,
};

mod file_read;

/// How often an import reads the names again when its name was taken meanwhile.
const NAME_TRIES: usize = 5;

/// The file filter of the export dialog: `.psrd` only.
fn export_filter() -> PickerFilter {
    PickerFilter {
        label: "Pleochroma rough plan (*.psrd)".to_string(),
        extensions: vec![EXPORT_EXTENSION.to_string()],
    }
}

/// The file filters of the import dialog: `.psrd` first, then `.toml`.
///
/// The `toml` entry covers any `.toml` file; the loader decides whether a file is a rough plan.
fn import_filters() -> Vec<PickerFilter> {
    vec![
        PickerFilter {
            label: "Pleochroma rough plan (*.psrd)".to_string(),
            extensions: vec![EXPORT_EXTENSION.to_string()],
        },
        PickerFilter {
            label: "Rough plan (*.toml)".to_string(),
            extensions: vec![IMPORT_TOML_EXTENSION.to_string()],
        },
    ]
}

/// The name of list entry `id`, as the list shows it.
fn listed_name(host: &Host, id: i64) -> Option<String> {
    host.window
        .global::<RoughPlanModel>()
        .get_saved_plans()
        .iter()
        .find(|row| i64::from(row.id) == id)
        .map(|row| row.name.to_string())
}

/// `path` as an export target: a name ending in `.psrd` is kept, and anything else gets
/// `.psrd` appended.
fn with_export_extension(path: PathBuf) -> PathBuf {
    let is_export = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(EXPORT_EXTENSION));
    if is_export {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(EXPORT_SUFFIX);
    PathBuf::from(name)
}

/// The text an export writes for stored plan `id` (worker thread).
///
/// The stored name goes into the file. A plan with a rough color or stone orientation choices
/// is written again at the version its content needs. Other plans keep their stored text with only
/// the name line changed, so keys this build does not know are exported unchanged.
///
/// # Errors
///
/// Returns a message when the plan is gone, its color or choices cannot be read, or the
/// document would not open again.
pub(super) fn export_text(db: &Mutex<Database>, id: i64) -> Result<String, String> {
    let (stored, found) = read_library(db, |library| {
        let stored = library
            .get_saved_rough_plan(id)
            .map_err(|error| super::reason(&error))?
            .map(PlanRow::from)
            .ok_or_else(|| format!("Saved rough plan #{id} is gone"))?;
        let found = sections::stored_sections(library, id)?;
        Ok((stored, found))
    })?;
    if let Some(found) = found {
        return sections::payload_with_sections(&stored.payload, &stored.name, found);
    }
    checked_payload_with_name(&stored.payload, &stored.name)
}

/// How an export ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Exported {
    /// The plan is in this file.
    Written(PathBuf),
    /// The name with `.psrd` added is a file the dialog did not ask about; nothing was written.
    AskAbout(PathBuf),
}

/// Writes stored plan `id` to the file `picked` in the dialog, with `.psrd` added when it has
/// none (worker thread); see [`export_text`] for what is written.
///
/// The destination is looked at before the text is built, so a file that another program
/// changes while the plan is read is refused.
fn export_to_file(db: &Mutex<Database>, id: i64, picked: PathBuf) -> Result<Exported, String> {
    // Completing a name only appends to it, so a longer name is a completed one.
    let picked_length = picked.as_os_str().len();
    let target = with_export_extension(picked);
    let completed = target.as_os_str().len() != picked_length;
    let destination = FinalTarget::observe(target.clone(), false)
        .map_err(|error| write_failed_sentence(&target, &error))?;
    if completed && destination.needs_overwrite_confirm() {
        return Ok(Exported::AskAbout(target));
    }
    destination.write(export_text(db, id)?.as_bytes())?;
    Ok(Exported::Written(target))
}

/// The file name ("" when there is none) and the folder the next dialog suggests.
fn suggestion_for(target: &Path) -> (String, Option<PathBuf>) {
    let name = target
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());
    (name, target.parent().map(Path::to_path_buf))
}

/// Tells how the export of plan `id` ended, or opens the dialog again on the file in question.
pub(super) fn land_export(host: &Rc<Host>, id: i64, result: Result<Exported, String>) {
    match result {
        Ok(Exported::Written(target)) => {
            announce(
                host,
                &format!("Exported the plan to {}.", target.display()),
                MessageKind::Success,
            );
            // A tutorial step may wait for a plan to be exported.
            crate::gui::tutorial_events::raise_weak(
                &host.main,
                pleochroma_editor::guide::viewing_events::ROUGH_PLAN_EXPORTED,
            );
        }
        Ok(Exported::AskAbout(target)) => {
            let (name, dir) = suggestion_for(&target);
            ask_export_path(host, id, name, dir);
        }
        Err(message) => show_error(host, &message),
    }
}

/// `RoughPlanModel.export_saved`: asks for a file, then writes the plan to it.
pub(super) fn export_saved(host: &Rc<Host>, id: i64) {
    let name = listed_name(host, id).unwrap_or_default();
    ask_export_path(host, id, export_file_name(&name), None);
}

/// Asks where plan `id` goes, suggesting `default_name` in `start_at`.
///
/// The dialog confirms an overwrite of the file it was given; the export appends the
/// suffix to a name that has none, which can be a different file. When that file exists
/// the dialog opens again on it, so the question is asked about the file that would be
/// replaced. The look at the destination runs on the worker.
fn ask_export_path(host: &Rc<Host>, id: i64, default_name: String, start_at: Option<PathBuf>) {
    let request = PickerRequest {
        kind: PickerKind::SaveFile,
        title: Some("Export Rough Plan".to_string()),
        filters: vec![export_filter()],
        default_file_name: Some(default_name),
        start_at,
    };
    let owner = host.owner.clone();
    pick(&host.window, request, move |_window, chosen| {
        let Some(path) = chosen else {
            return;
        };
        on_owner(&owner, |host| {
            spawn_task(
                host,
                "The plan could not be exported",
                move |db| export_to_file(db, id, path),
                move |host, result| land_export(host, id, result),
            );
        });
    });
}

/// A plan file that is in the library now, and what reading it back for the window gave.
pub(super) struct Imported {
    /// The name the plan was stored under.
    pub(super) name: String,
    /// The stored plan read back, or why that failed.
    pub(super) opened: Result<OpenedPlan, String>,
}

/// Reads, validates and stores the plan file at `path`, then reads it back and checks its
/// designs (worker thread).
fn prepare_import(db: &Mutex<Database>, path: &Path) -> Result<Imported, String> {
    prepare_import_with(db, path, prepare_open)
}

/// [`prepare_import`] with the reading back as `read_back`; its failure goes into
/// [`Imported::opened`], because the plan is stored by then.
fn prepare_import_with(
    db: &Mutex<Database>,
    path: &Path,
    read_back: impl FnOnce(&Mutex<Database>, i64) -> Result<OpenedPlan, String>,
) -> Result<Imported, String> {
    let file = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let text = file_read::read_plan(path, &file)?;
    let (plan_id, name) = store_text(db, &file, &text)?;
    Ok(Imported {
        name,
        opened: read_back(db, plan_id),
    })
}

/// Stores under the first free name `store` accepts; `names` reads the names anew before each
/// try. Returns the plan's id and the name.
fn store_under_free_name(
    wanted: &str,
    mut names: impl FnMut() -> Result<BTreeSet<String>, String>,
    mut store: impl FnMut(&str) -> Result<Option<i64>, String>,
) -> Result<(i64, String), String> {
    for _ in 0..NAME_TRIES {
        let taken = names()?;
        let name = unique_plan_name(wanted, |candidate| taken.contains(candidate));
        if let Some(id) = store(&name)? {
            return Ok((id, name));
        }
    }
    Err("The plan could not be stored: its name was taken each time. Try again.".to_string())
}

/// Validates the text of the plan file `file` and stores it as a new plan; returns its id and
/// the name it was stored under (worker thread).
///
/// A color and stone orientations in the file go to the new plan's side tables and are not
/// part of the stored payload, which is the file's text itself unless it had them (then the
/// document without them, written again, with the version its other content needs).
///
/// # Errors
///
/// Returns a message naming `file` when it is not a usable rough plan, including a color that
/// cannot be used and an orientation that names no stone of the plan; nothing is stored then.
/// The plan, its color and its orientations are stored in one step: when one of them cannot be
/// stored, the library is unchanged.
fn store_text(db: &Mutex<Database>, file: &str, text: &str) -> Result<(i64, String), String> {
    let plan = parse_and_validate_plan(text)
        .map_err(|e| format!("{file} is not a usable rough plan: {e}"))?;
    let name = match clean_plan_name(&plan.name).as_str() {
        "" => "Imported rough plan".to_string(),
        cleaned => cleaned.to_string(),
    };
    let payload = sections::stored_payload(text, &plan)
        .map_err(|e| format!("{file} could not be imported: {e}"))?;
    let version = super::format::payload_version_of(&payload)
        .ok_or("The stored plan format version could not be read")?;
    let choices = plan
        .overrides
        .stones
        .iter()
        .map(|(&(layout, stone), choice)| super::stone_choices::row_of(layout, stone, choice))
        .collect::<Result<Vec<_>, _>>()?;
    let summary = plan.summary();
    let failed = |error: anyhow::Error| format!("{file} could not be imported: {error:#}");
    let names = || {
        let database = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let read = crate::gui::vault_write::VaultWriter::bind(&database)
            .and_then(|writer| writer.read(&database, super::atomic::plan_names));
        drop(database);
        read.map_err(failed)
    };
    let store = |name: &str| -> Result<Option<i64>, String> {
        // The table and the payload always carry the same name.
        let renamed;
        let stored_text: &str = if name == plan.name {
            &payload
        } else {
            renamed = checked_payload_with_name(&payload, name)?;
            &renamed
        };
        let database = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let stored = super::atomic::import(
            &database,
            name,
            &super::atomic::Publication {
                payload: stored_text,
                version,
                summary: &summary,
                choices: &choices,
                carry: None,
            },
            plan.colour.as_ref(),
            // The wizard's orientations are a slot of their own.
            &plan.wizard_pose_choices,
            plan.wizard_best_color,
        );
        drop(database);
        stored.map_err(failed)
    };
    store_under_free_name(&name, names, store)
}

/// Stores the text of the plan file `file` and reads the new plan back.
#[cfg(test)]
pub(super) fn import_text(
    db: &Mutex<Database>,
    file: &str,
    text: &str,
) -> Result<OpenedPlan, String> {
    let (plan_id, _) = store_text(db, file, text)?;
    prepare_open(db, plan_id)
}

/// Why an imported plan is not put on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NotShown {
    /// A plan is running.
    PlanRuns,
    /// Something was edited, opened or started meanwhile.
    Edited,
}

impl NotShown {
    /// A running plan comes first: starting it retired the open too.
    const fn of(running: bool, still_wanted: bool) -> Option<Self> {
        if running {
            Some(Self::PlanRuns)
        } else if still_wanted {
            None
        } else {
            Some(Self::Edited)
        }
    }
}

/// The message of a successful import.
fn imported_message(name: &str, not_shown: Option<NotShown>) -> String {
    match not_shown {
        None => format!("Imported the plan as \"{name}\"."),
        Some(NotShown::PlanRuns) => format!(
            "Imported the plan as \"{name}\". Open it from Saved Plans when the running plan has finished."
        ),
        Some(NotShown::Edited) => format!(
            "Imported the plan as \"{name}\". It was not opened, because the rough or a layout was changed meanwhile. Open it from Saved Plans."
        ),
    }
}

/// The UI-thread end of an import: every import ends with one success message or one error,
/// and the plan is shown only while the open numbered `seq` is still wanted.
pub(super) fn finish_import(host: &Rc<Host>, seq: u64, result: Result<Imported, String>) {
    refresh_list(host);
    let imported = match result {
        Ok(imported) => imported,
        Err(message) => {
            show_error(host, &message);
            return;
        }
    };
    let running = host.window.global::<RoughPlanModel>().get_running();
    let still_wanted = host.session.borrow().saved.open_seq == seq;
    let not_shown = NotShown::of(running, still_wanted);
    answer(
        host,
        &imported_message(&imported.name, not_shown),
        MessageKind::Success,
    );
    if not_shown.is_none() {
        finish_open(host, seq, imported.opened);
    }
}

/// Stores the file as a new plan and opens it.
fn start_import(host: &Rc<Host>, path: PathBuf) {
    let Some(seq) = begin_open(host, None) else {
        return;
    };
    show_error(host, "");
    spawn_task(
        host,
        "The plan could not be imported",
        move |db| prepare_import(db, &path),
        move |host, result| finish_import(host, seq, result),
    );
}

/// Imports the file at `path`, after asking whether to replace results that were not saved.
fn import_from(host: &Rc<Host>, path: PathBuf) {
    guard_unsaved_results(host, move |host| start_import(host, path));
}

/// `RoughPlanModel.import_saved`: asks for a file, stores it as a new plan and opens it.
pub(super) fn import_saved(host: &Rc<Host>) {
    if !settle_or_answer(host) {
        return;
    }
    if host.window.global::<RoughPlanModel>().get_running() {
        show_error(host, PLAN_RUNNING_MESSAGE);
        return;
    }
    let request = PickerRequest {
        kind: PickerKind::OpenFile,
        title: Some("Import Rough Plan".to_string()),
        filters: import_filters(),
        default_file_name: None,
        start_at: None,
    };
    let owner = host.owner.clone();
    pick(&host.window, request, move |_window, chosen| {
        if let Some(path) = chosen {
            on_owner(&owner, |host| import_from(host, path));
        }
    });
}

#[cfg(test)]
mod import_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_plan::saved::{
        fixtures::{plain_block, sample_layout, write},
        tests_db::{TestVault, library},
    };

    #[test]
    fn an_psrd_path_is_kept_and_anything_else_gets_the_export_suffix() {
        let kept = with_export_extension(PathBuf::from("plans").join("a.psrd"));
        assert_eq!(kept, PathBuf::from("plans").join("a.psrd"));
        let upper = with_export_extension(PathBuf::from("b.PSRD"));
        assert_eq!(upper, PathBuf::from("b.PSRD"));
        let bare = with_export_extension(PathBuf::from("plans").join("c"));
        assert_eq!(bare, PathBuf::from("plans").join("c.psrd"));
        let other = with_export_extension(PathBuf::from("d.txt"));
        assert_eq!(other, PathBuf::from("d.txt.psrd"));
        let toml = with_export_extension(PathBuf::from("e.toml"));
        assert_eq!(toml, PathBuf::from("e.toml.psrd"));
    }

    #[test]
    fn an_import_starts_again_when_its_name_was_taken_meanwhile() {
        const FULL: &str = "The plan could not be stored: its name was taken each time. Try again.";
        type Names = Result<&'static [&'static str], &'static str>;
        type Stored = Result<Option<i64>, &'static str>;
        type Row = (
            Vec<Names>,
            Vec<Stored>,
            Result<(i64, &'static str), &'static str>,
            Vec<&'static str>,
        );
        let rows: [Row; 5] = [
            (
                vec![Ok(&[])],
                vec![Ok(Some(7))],
                Ok((7, "Aqua")),
                vec!["Aqua"],
            ),
            (
                vec![Ok(&[]), Ok(&["Aqua"])],
                vec![Ok(None), Ok(Some(8))],
                Ok((8, "Aqua (2)")),
                vec!["Aqua", "Aqua (2)"],
            ),
            (
                vec![Ok(&[]); 5],
                vec![Ok(None); 5],
                Err(FULL),
                vec!["Aqua"; 5],
            ),
            (vec![Err("n")], Vec::new(), Err("n"), Vec::new()),
            (vec![Ok(&[])], vec![Err("s")], Err("s"), vec!["Aqua"]),
        ];
        for (row, (names, stored, expected, asked)) in rows.into_iter().enumerate() {
            let mut names = names.into_iter();
            let mut stored = stored.into_iter();
            let mut got = Vec::new();
            let result = store_under_free_name(
                "Aqua",
                || {
                    let listed = names.next().expect("a name list");
                    listed
                        .map(|list| list.iter().map(|&name| name.to_owned()).collect())
                        .map_err(str::to_owned)
                },
                |name| {
                    got.push(name.to_owned());
                    stored.next().expect("an answer").map_err(str::to_owned)
                },
            );
            let expected = expected
                .map(|(id, name)| (id, name.to_owned()))
                .map_err(str::to_owned);
            assert_eq!(result, expected, "row {row}");
            assert_eq!(got, asked, "row {row}");
        }
    }

    #[test]
    fn the_dialog_filters_offer_psrd_first_then_toml() {
        let export = export_filter();
        assert_eq!(export.label, "Pleochroma rough plan (*.psrd)");
        assert_eq!(export.extensions, vec!["psrd".to_string()]);
        let import = import_filters();
        assert_eq!(import.len(), 2);
        assert_eq!(import[0].extensions, vec!["psrd".to_string()]);
        assert_eq!(import[1].extensions, vec!["toml".to_string()]);
    }

    #[test]
    fn a_plain_toml_plan_file_imports() {
        let dir = tempfile::tempdir().expect("import directory");
        let path = dir.path().join("plan.toml");
        std::fs::write(&path, write(&plain_block(), &[sample_layout()])).expect("written");
        let db = library();
        let imported = prepare_import(&db, &path).expect("a plain toml plan file imports");
        let opened = imported.opened.expect("the stored plan reads back");
        assert!(opened.plan_id > 0);
    }

    /// A library with one stored plan, and that plan's id.
    fn library_with_a_plan() -> (TestVault, i64) {
        let db = library();
        let text = write(&plain_block(), &[sample_layout()]);
        let id = import_text(&db, "plan.toml", &text)
            .expect("a stored plan")
            .plan_id;
        (db, id)
    }

    /// The text of the file at `path`.
    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).expect("a readable file")
    }

    #[cfg(unix)]
    #[test]
    fn an_exported_plan_has_the_rights_of_an_ordinary_file() {
        use std::os::unix::fs::PermissionsExt as _;
        let (db, id) = library_with_a_plan();
        let dir = tempfile::tempdir().expect("export directory");
        let mode = |path: &Path| {
            std::fs::metadata(path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777
        };
        let target = dir.path().join("a.psrd");
        export_to_file(&db, id, target.clone()).expect("a new file");
        let plain = dir.path().join("b");
        std::fs::File::create(&plain).expect("a plain file");
        assert_eq!(mode(&target), mode(&plain));
        for rights in [0o644, 0o640] {
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(rights))
                .expect("rights set");
            export_to_file(&db, id, target.clone()).expect("a replaced file");
            assert_eq!(mode(&target), rights, "{rights:o}");
        }
    }

    #[test]
    fn an_export_works_where_hard_links_are_refused() {
        let (db, id) = library_with_a_plan();
        let dir = tempfile::tempdir().expect("export directory");
        let links = pleochroma_net::atomic_write::refuse_hard_links_in(dir.path());
        let text = export_text(&db, id).expect("export text");
        let old = dir.path().join("plan.psrd");
        std::fs::write(&old, "x".repeat(text.len() + 100)).expect("a longer file");
        assert_eq!(
            export_to_file(&db, id, old.clone()),
            Ok(Exported::Written(old.clone()))
        );
        let after_replace = links.refused();
        let new = dir.path().join("new.psrd");
        assert_eq!(
            export_to_file(&db, id, new.clone()),
            Ok(Exported::Written(new.clone()))
        );
        assert_eq!(after_replace, 0);
        assert!(links.refused() > 0);
        assert_eq!(read(&old), text);
        assert_eq!(read(&new), text);
        assert_eq!(std::fs::read_dir(dir.path()).expect("entries").count(), 2);
    }

    #[test]
    fn an_export_that_cannot_be_written_names_its_file() {
        let (db, id) = library_with_a_plan();
        let dir = tempfile::tempdir().expect("export directory");

        let blocker = dir.path().join("x");
        std::fs::write(&blocker, "a file").expect("a file in the way");
        let message =
            export_to_file(&db, id, blocker.join("plan.psrd")).expect_err("the parent is a file");
        // Windows reports a path through a file as missing, so the folder step refuses it.
        assert!(
            message.contains("plan.psrd")
                || cfg!(windows) && message.starts_with("Could not create"),
            "{message}"
        );
        assert_eq!(read(&blocker), "a file");

        let folder = dir.path().join("plan.psrd");
        std::fs::create_dir(&folder).expect("a folder in the way");
        let message = export_to_file(&db, id, folder.clone()).expect_err("the target is a folder");
        assert!(message.contains("plan.psrd"), "{message}");
        assert!(folder.is_dir());

        let kept = dir.path().join("kept.psrd");
        std::fs::write(&kept, "old").expect("an old file");
        assert_eq!(
            export_to_file(&db, 99, kept.clone()),
            Err("Saved rough plan #99 is gone".to_owned())
        );
        assert_eq!(read(&kept), "old");

        let deep = dir.path().join("sub").join("plan.psrd");
        assert_eq!(
            export_to_file(&db, id, deep.clone()),
            Ok(Exported::Written(deep.clone()))
        );
        assert!(deep.is_file());
    }

    #[test]
    fn a_file_changed_while_the_plan_is_read_is_not_replaced() {
        let (db, id) = library_with_a_plan();
        let dir = tempfile::tempdir().expect("export directory");
        let target = dir.path().join("plan.psrd");
        std::fs::write(&target, "approved").expect("initial file");
        let destination = FinalTarget::observe(target.clone(), false).expect("observed");
        std::fs::write(&target, "intervening").expect("write from elsewhere");
        let text = export_text(&db, id).expect("export text");
        destination
            .write(text.as_bytes())
            .expect_err("the file changed");
        assert_eq!(read(&target), "intervening");
    }

    #[test]
    fn a_completed_name_that_exists_is_asked_about_and_not_replaced() {
        let (db, id) = library_with_a_plan();
        let dir = tempfile::tempdir().expect("export directory");
        let existing = dir.path().join("plan.psrd");
        std::fs::write(&existing, "old").expect("an old file");
        assert_eq!(
            export_to_file(&db, id, dir.path().join("plan")),
            Ok(Exported::AskAbout(existing.clone()))
        );
        assert_eq!(read(&existing), "old");
        assert_eq!(
            export_to_file(&db, id, existing.clone()),
            Ok(Exported::Written(existing.clone()))
        );
        assert_eq!(read(&existing), export_text(&db, id).expect("export text"));
        for (picked, written) in [("new", "new.psrd"), ("PLAN2.PSRD", "PLAN2.PSRD")] {
            assert_eq!(
                export_to_file(&db, id, dir.path().join(picked)),
                Ok(Exported::Written(dir.path().join(written))),
                "{picked}"
            );
        }

        let other = tempfile::tempdir().expect("second directory");
        std::fs::create_dir(other.path().join("plan.psrd")).expect("a folder in the way");
        let message = export_to_file(&db, id, other.path().join("plan"))
            .expect_err("the completed name is a folder");
        assert!(message.contains("plan.psrd"), "{message}");
    }

    #[test]
    fn the_second_dialog_suggests_the_file_in_question() {
        let inside = Path::new("plans").join("a.psrd");
        assert_eq!(
            suggestion_for(&inside),
            ("a.psrd".to_owned(), Some(PathBuf::from("plans")))
        );
        assert_eq!(
            suggestion_for(Path::new("a.psrd")),
            ("a.psrd".to_owned(), Some(PathBuf::new()))
        );
        assert_eq!(suggestion_for(Path::new("/")), (String::new(), None));
        assert_eq!(with_export_extension(inside.clone()), inside);
    }

    #[test]
    fn concurrent_exports_leave_a_complete_file_and_preserve_unrelated_siblings() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let target = directory.path().join("plan.psrd");
        let sibling = directory.path().join(".plan.psrd.tmp");
        std::fs::write(&sibling, "unrelated").expect("write unrelated sibling");
        let first = "a".repeat(256 * 1024);
        let second = "b".repeat(256 * 1024);
        let barrier = std::sync::Barrier::new(2);
        let destination = FinalTarget::observe(target.clone(), false).expect("observed");
        std::thread::scope(|scope| {
            let one = scope.spawn(|| {
                barrier.wait();
                destination.write(first.as_bytes())
            });
            let two = scope.spawn(|| {
                barrier.wait();
                destination.write(second.as_bytes())
            });
            let a = one.join().expect("writer thread");
            let b = two.join().expect("writer thread");
            assert_ne!(a.is_ok(), b.is_ok(), "{a:?} {b:?}");
        });
        let written = std::fs::read_to_string(&target).expect("read export");
        assert!(written == first || written == second);
        assert_eq!(
            std::fs::read_to_string(&sibling).expect("sibling"),
            "unrelated"
        );
        assert_eq!(
            std::fs::read_dir(directory.path())
                .expect("entries")
                .count(),
            2
        );
    }
}
