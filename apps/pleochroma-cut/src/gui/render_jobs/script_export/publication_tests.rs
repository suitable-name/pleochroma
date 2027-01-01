use super::*;
use crate::{
    MessageModel,
    gui::{background::Lost, messages},
    settings::{SettingsFile, SettingsPersister},
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_net::atomic_write::{is_stage_name, refuse_hard_links_in};
use pleochroma_vault::{
    db::sqlite::RenderJobState,
    model::render_job::{NewRenderJob, RenderJobKind},
};
use std::sync::{Arc, Barrier, Mutex};

/// A bundle of one job file, one copy of the map in `map_folder` and one script.
fn bundle_with_map(map_folder: &Path) -> Bundle {
    let map = map_folder.join("sky.hdr");
    let bytes = b"frozen HDR asset";
    fs::write(&map, bytes).unwrap();
    Bundle {
        files: vec![
            (Path::new(JOBS_DIR).join("01-still.job.json"), b"job".to_vec()),
            (PathBuf::from("run-render-jobs.sh"), b"script".to_vec()),
        ],
        hdr_copies: vec![(
            map,
            Path::new(JOBS_DIR).join(ASSETS_DIR).join("sky.hdr"),
            hash_hex(&content_hash(bytes)),
        )],
    }
}

fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn filled(folder: &Path) -> Result<(), String> {
    fs::write(folder.join("a"), b"x").map_err(|error| error.to_string())
}

#[test]
fn concurrent_script_exports_own_distinct_directories_even_before_reading_the_hdr() {
    let base = tempfile::tempdir().unwrap();
    let base = base.path();
    let name = bundle_folder_name((2026, 12, 15, 2, 0));
    let sibling = base.join(&name);
    fs::create_dir(&sibling).unwrap();
    fs::write(sibling.join("run-render-jobs.sh"), b"preexisting script").unwrap();

    let script = PathBuf::from("run-render-jobs.sh");
    let job = Path::new(JOBS_DIR).join("01-still.job.json");
    let asset = Path::new(JOBS_DIR).join(ASSETS_DIR).join("sky.hdr");
    let map = base.join("sky.hdr");
    let bytes = b"frozen HDR asset";
    fs::write(&map, bytes).unwrap();
    let sha = hash_hex(&content_hash(bytes));
    let successful = Bundle {
        files: vec![
            (job.clone(), b"job".to_vec()),
            (script.clone(), b"script".to_vec()),
        ],
        hdr_copies: vec![(map, asset.clone(), sha.clone())],
    };
    let unsuccessful = Bundle {
        files: vec![(script.clone(), b"should not be written".to_vec())],
        hdr_copies: vec![(base.join("missing.hdr"), asset.clone(), sha)],
    };
    let claimed = Barrier::new(2);
    let folder = std::thread::scope(|scope| {
        let success = scope.spawn(|| {
            write_into_new_folder(base, &name, |folder| {
                claimed.wait();
                write_all(folder, &base.join(&name), &successful)
            })
        });
        let failure = scope.spawn(|| {
            write_into_new_folder(base, &name, |folder| {
                claimed.wait();
                write_all(folder, &base.join(&name), &unsuccessful)
            })
        });
        assert!(
            failure
                .join()
                .unwrap()
                .unwrap_err()
                .contains("could not be read")
        );
        success.join().unwrap().unwrap()
    });
    assert_ne!(folder, sibling);
    assert_eq!(fs::read(folder.join(&script)).unwrap(), b"script");
    assert_eq!(fs::read(folder.join(job)).unwrap(), b"job");
    assert_eq!(fs::read(folder.join(asset)).unwrap(), bytes);
    assert_eq!(
        fs::read(sibling.join(script)).unwrap(),
        b"preexisting script"
    );
    assert_eq!(
        fs::read_dir(base)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().is_dir())
            .count(),
        2
    );
    assert!(!names_in(base).iter().any(|name| is_stage_name(name)));
}

#[cfg(unix)]
#[test]
fn exported_files_have_the_rights_of_an_ordinary_new_file() {
    use std::os::unix::fs::PermissionsExt as _;

    let base = tempfile::tempdir().unwrap();
    let base = base.path();
    let maps = tempfile::tempdir().unwrap();
    let bundle = bundle_with_map(maps.path());
    let folder = write_into_new_folder(base, "render-jobs", |folder| {
        write_all(folder, &base.join("render-jobs"), &bundle)
    })
    .unwrap();
    fs::write(base.join("plain"), b"x").unwrap();
    fs::create_dir(base.join("plain-dir")).unwrap();

    let mode = |path: PathBuf| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let jobs = folder.join(JOBS_DIR);
    for file in [
        jobs.join("01-still.job.json"),
        jobs.join(ASSETS_DIR).join("sky.hdr"),
        folder.join("run-render-jobs.sh"),
    ] {
        assert_eq!(mode(file), mode(base.join("plain")));
    }
    for directory in [jobs.clone(), jobs.join(ASSETS_DIR)] {
        assert_eq!(mode(directory), mode(base.join("plain-dir")));
    }
}

#[test]
fn a_script_folder_takes_the_first_free_name() {
    assert_eq!(numbered("report", 1), "report");
    assert_eq!(numbered("report", 2), "report (2)");

    let base = tempfile::tempdir().unwrap();
    let base = base.path();
    for name in ["report", "report (2)"] {
        fs::create_dir(base.join(name)).unwrap();
        fs::write(base.join(name).join("keep"), name).unwrap();
    }
    let folder = write_into_new_folder(base, "report", filled).unwrap();
    assert_eq!(folder, base.join("report (3)"));
    for name in ["report", "report (2)"] {
        assert_eq!(names_in(&base.join(name)), ["keep"]);
        assert_eq!(fs::read_to_string(base.join(name).join("keep")).unwrap(), name);
    }

    let missing = base.join("new/deep");
    let folder = write_into_new_folder(&missing, "report", filled).unwrap();
    assert_eq!(folder, missing.join("report"));
    assert_eq!(names_in(&folder), ["a"]);

    let file = base.join("file");
    fs::write(&file, b"x").unwrap();
    let error = write_into_new_folder(&file, "report", filled).unwrap_err();
    assert!(
        error.starts_with(&format!("Could not create {}: ", file.display())),
        "{error}"
    );
}

#[test]
fn a_script_folder_reaches_a_drive_without_hard_links() {
    let base = tempfile::tempdir().unwrap();
    let base = base.path();
    let maps = tempfile::tempdir().unwrap();
    let bundle = bundle_with_map(maps.path());
    let _links = refuse_hard_links_in(base);
    let folder = write_into_new_folder(base, "report", |folder| {
        write_all(folder, &base.join("report"), &bundle)
    })
    .unwrap();
    let jobs = folder.join(JOBS_DIR);
    assert_eq!(fs::read(jobs.join("01-still.job.json")).unwrap(), b"job");
    assert_eq!(
        fs::read(jobs.join(ASSETS_DIR).join("sky.hdr")).unwrap(),
        b"frozen HDR asset"
    );
    assert_eq!(
        fs::read(folder.join("run-render-jobs.sh")).unwrap(),
        b"script"
    );
    assert_eq!(names_in(base), ["report"]);
}

#[test]
fn every_failed_write_names_the_folder_the_cutter_chose() {
    let base = tempfile::tempdir().unwrap();
    let base = base.path();
    let source_dir = tempfile::tempdir().unwrap();
    let export = |bundle: &Bundle| {
        let error = write_into_new_folder(base, "report", |folder| {
            write_all(folder, &base.join("report"), bundle)
        })
        .unwrap_err();
        assert!(!error.contains(".pleochroma-stage-"), "{error}");
        assert_eq!(names_in(base), [] as [String; 0]);
        error
    };

    let mut bundle = bundle_with_map(source_dir.path());
    let map = bundle.hdr_copies[0].0.clone();
    bundle.hdr_copies[0].0 = source_dir.path().join("missing.hdr");
    let error = export(&bundle);
    assert!(
        error.starts_with("The HDR map ") && error.contains(" could not be read: "),
        "{error}"
    );

    let bundle = bundle_with_map(source_dir.path());
    fs::write(&map, b"other bytes").unwrap();
    assert_eq!(
        export(&bundle),
        format!(
            "The HDR map {} changed since the job was added.",
            map.display()
        )
    );

    for (first, second) in [("jobs", "jobs/a.json"), ("jobs/a.json", "jobs")] {
        let bundle = Bundle {
            files: vec![
                (PathBuf::from(first), b"x".to_vec()),
                (PathBuf::from(second), b"x".to_vec()),
            ],
            hdr_copies: Vec::new(),
        };
        let error = export(&bundle);
        let shown = base.join("report").join(second);
        assert!(error.contains(&shown.display().to_string()), "{error}");
    }
}

#[test]
fn a_failed_export_leaves_the_chosen_folder_as_it_was() {
    let base = tempfile::tempdir().unwrap();
    let base = base.path();
    fs::create_dir(base.join("report")).unwrap();
    fs::write(base.join("report").join("keep.txt"), b"keep").unwrap();
    let result = write_into_new_folder(base, "report", |folder| {
        fs::create_dir(folder.join("jobs")).unwrap();
        fs::write(folder.join("jobs/a.hdr"), b"x").unwrap();
        assert!(!base.join("report (2)").exists());
        Err("injected failure".into())
    });
    assert_eq!(result, Err("injected failure".to_string()));
    assert_eq!(names_in(base), ["report"]);
    assert_eq!(
        fs::read(base.join("report").join("keep.txt")).unwrap(),
        b"keep"
    );
}

#[test]
fn a_panic_while_writing_leaves_no_folder() {
    let base = tempfile::tempdir().unwrap();
    let base = base.path();
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        write_into_new_folder(base, "report", |folder| -> Result<(), String> {
            fs::write(folder.join("a"), b"x").unwrap();
            panic!("boom")
        })
    }));
    assert!(ended.is_err());
    assert_eq!(names_in(base), [] as [String; 0]);
}

/// The design library's lock: the queue is read and decoded through a connection of
/// its own, so the answer arrives while another holder keeps the shared lock. It fails (no
/// answer while the lock is held) when the queue is read through the handle.
#[test]
fn the_queue_is_read_without_the_library_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite");
    let path = path.to_str().unwrap();
    let library = Database::new(Some(path)).expect("opens");
    // A snapshot that does not decode: the answer shows that the row was read and decoded.
    add_unreadable_row(&library);
    let db = Arc::new(Mutex::new(library));
    let vault = Vault::for_test(Arc::clone(&db), Some(path.into()));

    let found = crate::gui::answer_while_locked(&db, || collect_unfinished(&vault));
    let found = found.expect("an answer while the lock is held");
    assert!(
        found
            .as_ref()
            .is_err_and(|message| message.starts_with("The job \"Held\" could not be read")),
        "{found:?}"
    );

    let other = rusqlite::Connection::open(path).expect("a second connection");
    other
        .execute_batch("ALTER TABLE render_jobs RENAME COLUMN label TO title")
        .expect("the column is renamed");
    let error = collect_unfinished(&vault).expect_err("the list cannot be read");
    assert!(
        error.starts_with("The render job list could not be read: "),
        "{error}"
    );
}

/// A row whose stored text is no job.
fn add_unreadable_row(library: &Database) {
    library
        .add_render_job(
            &NewRenderJob {
                kind: RenderJobKind::Still,
                label: "Held",
                summary: "test",
                frames_total: 1,
                output_path: "held.png",
                snapshot_version: 1,
                snapshot: "not a job",
            },
            0,
        )
        .expect("the row is added");
}

/// A small still job named `label`, writing `<label>.png`.
fn still_job(label: &str) -> RenderJobFile {
    use crate::{
        bridge::export_thread::{ExportParams, RemoteSelection, SceneSnapshot},
        gui::render_jobs::convert::{self, StillJobInputs},
    };

    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("scene");
    let output = PathBuf::from(format!("{label}.png"));
    convert::build_still_job(
        &StillJobInputs {
            scene: &scene,
            params: ExportParams {
                engine: pleochroma::renderer::engine::EngineSpec::default(),
                width: 16,
                height: 16,
                samples_per_pixel: 1,
                max_bounces: 4,
            },
            color_space: pleochroma::color::ColorSpace::Srgb,
            remote: &RemoteSelection::local_only(),
            output: &output,
            label: label.to_string(),
            design: pleochroma_render_jobs::job::DesignInfo::default(),
            preset_label: String::new(),
            adaptive: None,
            path_cache: None,
        },
        0,
    )
    .expect("job")
}

/// Stores a valid still job named `label` and returns its number.
fn add_still(library: &Database, label: &str) -> i64 {
    let job = still_job(label);
    let text = codec::to_text(&job).expect("the job is written");
    let output = format!("{label}.png");
    library
        .add_render_job(
            &NewRenderJob {
                kind: RenderJobKind::Still,
                label,
                summary: "test",
                frames_total: 1,
                output_path: &output,
                snapshot_version: job.format,
                snapshot: &text,
            },
            0,
        )
        .expect("the row is added")
}

/// A shell script for this computer.
fn shell_options() -> BundleOptions {
    BundleOptions {
        flavors: vec![ScriptFlavor::Sh],
        engines: LocalEngines::Cpu,
        remote: None,
        outputs_beside: false,
        header_note: String::new(),
    }
}

fn written(answer: Result<Exported, String>) -> (PathBuf, usize) {
    match answer {
        Ok(Exported::Written { folder, jobs, .. }) => (folder, jobs),
        other => panic!("not written: {other:?}"),
    }
}

#[test]
fn an_export_holds_the_queue_of_the_moment_it_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite");
    let path = path.to_str().unwrap();
    let library = Database::new(Some(path)).expect("opens");
    let first = add_still(&library, "a");
    let second = add_still(&library, "b");
    let db = Arc::new(Mutex::new(library));
    let vault = Vault::for_test(Arc::clone(&db), Some(path.into()));
    let base = dir.path().join("out");
    fs::create_dir(&base).unwrap();
    let options = shell_options();
    let now = WallClock::with_offset(1_791_295_380, 0);
    let set = |id: i64, state: RenderJobState| {
        db.lock()
            .unwrap()
            .set_render_job_state(id, state, None, 1)
            .expect("the state is set");
    };

    set(first, RenderJobState::Done);
    let (folder, jobs) = written(export_into(&vault, &base, &options, now));
    assert_eq!(jobs, 1);
    assert_eq!(names_in(&folder.join(JOBS_DIR)), ["01-b.job.json"]);

    set(second, RenderJobState::Running);
    let (_, jobs) = written(export_into(&vault, &base, &options, now));
    assert_eq!(jobs, 1);

    set(second, RenderJobState::Cancelled);
    let before = names_in(&base);
    assert_eq!(
        export_into(&vault, &base, &options, now),
        Ok(Exported::NothingToExport)
    );
    assert_eq!(names_in(&base), before);
}

#[test]
fn a_job_that_cannot_be_read_stops_the_export() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("out");
    fs::create_dir(&base).unwrap();
    let now = WallClock::with_offset(1_791_295_380, 0);
    let vault_of = |library: Database| Vault::for_test(Arc::new(Mutex::new(library)), None);

    let library = Database::new(Some(":memory:")).expect("opens");
    add_unreadable_row(&library);
    let error = export_into(&vault_of(library), &base, &shell_options(), now)
        .expect_err("the job cannot be read");
    assert!(
        error.starts_with("The job \"Held\" could not be read"),
        "{error}"
    );
    assert_eq!(names_in(&base), [] as [String; 0]);

    let library = Database::new(Some(":memory:")).expect("opens");
    add_still(&library, "a");
    let file = dir.path().join("file");
    fs::write(&file, b"x").unwrap();
    let error = export_into(&vault_of(library), &file, &shell_options(), now)
        .expect_err("the base is a file");
    assert!(error.contains(&file.display().to_string()), "{error}");
}

#[test]
fn the_pills_say_what_the_script_is_built_with() {
    let worker = || {
        Some(WorkerSettings {
            address: "box:7878".into(),
            cert_dir: "certs".into(),
            ..WorkerSettings::default()
        })
    };
    let remote = |remote_only| {
        Some(RemoteArgs {
            address: "box:7878".into(),
            cert_dir: "certs".into(),
            remote_only,
        })
    };
    let both = || vec![ScriptFlavor::PowerShell, ScriptFlavor::Sh];
    assert_eq!(script_choices(0, 0, None), Ok((both(), None)));
    assert_eq!(
        script_choices(1, 0, worker()),
        Ok((vec![ScriptFlavor::PowerShell], None))
    );
    assert_eq!(
        script_choices(2, 1, worker()),
        Ok((vec![ScriptFlavor::Sh], remote(false)))
    );
    assert_eq!(script_choices(0, 2, worker()), Ok((both(), remote(true))));
    assert_eq!(script_choices(9, 9, None), Ok((both(), None)));
    assert_eq!(script_choices(0, 1, None), Err(SET_UP_COORDINATOR));
    assert_eq!(script_choices(0, 2, None), Err(SET_UP_COORDINATOR));
}

/// The text and kind of the newest message of the window.
fn newest_message(ui: &MainWindow) -> (String, String) {
    let model = ui.global::<MessageModel>();
    (model.get_text().into(), model.get_kind().into())
}

#[test]
fn every_end_of_an_export_makes_the_section_free_again() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        messages::install(&ui);
        let model = ui.global::<RenderJobsModel>();
        let end = |result: Result<Exported, String>| {
            model.set_script_phase(ScriptExportPhase::Writing);
            model.set_script_open(true);
            finish(&ui, result);
            assert_eq!(model.get_script_phase(), ScriptExportPhase::Idle);
            (newest_message(&ui), model.get_script_open())
        };

        let ((text, kind), open) = end(Ok(Exported::Written {
            folder: "out".into(),
            jobs: 1,
            scripts: 1,
            switched_off: Vec::new(),
        }));
        assert!(!open);
        assert!(text.starts_with("Exported 1 job"), "{text}");
        assert_eq!(kind, "success");

        let ((text, kind), open) = end(Ok(Exported::NothingToExport));
        assert!(open);
        assert_eq!((text.as_str(), kind.as_str()), (NOTHING_TO_EXPORT, "info"));

        let ((text, kind), open) = end(Err("No room.".into()));
        assert!(open);
        assert_eq!((text.as_str(), kind.as_str()), ("No room.", "error"));

        let what = "The script could not be written";
        let refused = settled(Err(Lost::NotStarted("no room".into())), what);
        let ((text, kind), open) = end(refused);
        assert!(open);
        assert_eq!(
            text,
            "The script could not be written: the worker thread could not be created (no room)."
        );
        assert_eq!(kind, "error");

        let ((text, kind), open) = end(settled(Err(Lost::Panicked), what));
        assert!(open);
        assert_eq!(text, Lost::Panicked.sentence(what));
        assert_eq!(kind, "error");
    });
}

#[test]
fn a_cancelled_folder_dialog_frees_the_section_and_a_folder_keeps_it() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<RenderJobsModel>();
        model.set_script_phase(ScriptExportPhase::Choosing);
        assert_eq!(folder_chosen(&ui, None), None);
        assert_eq!(model.get_script_phase(), ScriptExportPhase::Idle);
        model.set_script_phase(ScriptExportPhase::Choosing);
        assert_eq!(
            folder_chosen(&ui, Some("out".into())),
            Some(PathBuf::from("out"))
        );
        assert_eq!(model.get_script_phase(), ScriptExportPhase::Writing);
    });
}

#[test]
fn a_second_export_is_refused_and_a_missing_coordinator_opens_no_dialog() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        messages::install(&ui);
        let temp = tempfile::tempdir().expect("a temporary settings folder");
        let deps = Deps {
            render_ctx: Arc::new(Mutex::new(RenderContext::default())),
            settings_store: Arc::new(SettingsPersister::spawn(
                temp.path().join("settings.toml"),
                SettingsFile::default(),
            )),
            mesh_bounding_radius: Arc::new(Mutex::new(1.0)),
            adding_video: std::rc::Rc::default(),
        };
        let model = ui.global::<RenderJobsModel>();
        model.set_script_job_count(1);
        // A row that did reach the dialog would take this folder at once.
        let press = || {
            crate::gui::pickers::set_test_pick_answer(Some(PathBuf::from("never")));
            export_script(&ui, &deps);
        };

        for phase in [ScriptExportPhase::Writing, ScriptExportPhase::Choosing] {
            model.set_script_phase(phase);
            press();
            assert_eq!(model.get_script_phase(), phase);
            assert_eq!(newest_message(&ui).0, "");
        }

        model.set_script_phase(ScriptExportPhase::Idle);
        model.set_script_target_index(1);
        press();
        assert_eq!(model.get_script_phase(), ScriptExportPhase::Idle);
        assert_eq!(newest_message(&ui).0, SET_UP_COORDINATOR);

        model.set_script_target_index(0);
        model.set_script_job_count(0);
        press();
        assert_eq!(model.get_script_phase(), ScriptExportPhase::Idle);
        assert_eq!(
            newest_message(&ui),
            (NOTHING_TO_EXPORT.to_owned(), "info".to_owned())
        );
    });
}

#[test]
fn a_running_script_export_is_named_before_the_app_closes() {
    assert_eq!(risk_text(ScriptExportPhase::Idle), None);
    assert_eq!(risk_text(ScriptExportPhase::Choosing), None);
    assert_eq!(
        risk_text(ScriptExportPhase::Writing).as_deref(),
        Some("A script folder is still being written. If you close now, it is not made.")
    );
}

#[test]
fn the_message_counts_the_scripts_it_wrote() {
    let said = |jobs, scripts| exported_text(Path::new("out"), jobs, scripts, &[]);
    assert_eq!(
        said(1, 1),
        "Exported 1 job and the run-render-jobs script to out."
    );
    assert_eq!(
        said(3, 2),
        "Exported 3 jobs and the run-render-jobs scripts to out."
    );
    assert_eq!(
        said(1, 2),
        "Exported 1 job and the run-render-jobs scripts to out."
    );
}

#[test]
fn the_script_lesson_quotes_the_start_of_the_message() {
    let catalog = pleochroma_editor::guide::GuideCatalog::new();
    let step = catalog
        .all()
        .iter()
        .find(|guide| guide.id == "output-render-jobs-queue")
        .and_then(|guide| {
            guide
                .steps
                .iter()
                .find(|step| step.title == "Export a script")
        })
        .expect("the lesson's step");
    let quoted = "Exported 1 job";
    assert!(step.check.contains(quoted), "{}", step.check);
    assert!(!step.check.contains("run-render-jobs"), "{}", step.check);
    for scripts in [1, 2] {
        assert!(exported_text(Path::new("out"), 1, scripts, &[]).starts_with(quoted));
    }
}

/// The job file of an exported script leaves out the tray options a stored Grading tray job
/// holds, and the export says so each time, for the row keeps its text. Fails when the file is
/// written without a word.
#[test]
fn an_export_says_which_tray_options_its_job_files_leave_out() {
    let mut job = still_job("Tray");
    job.scene.lighting_preset = pleochroma::optics::raytracer::LightingPreset::IsoHemisphere;
    job.scene.backdrop = 0.9;
    job.scene.stone_shadow = true;
    job.format = 3;
    // Serialized directly: the writer refuses such a job.
    let text = serde_json::to_string(&job).expect("the job is JSON");
    let library = Database::new(Some(":memory:")).expect("opens");
    library
        .add_render_job(
            &NewRenderJob {
                kind: RenderJobKind::Still,
                label: "Tray",
                summary: "test",
                frames_total: 1,
                output_path: "tray.png",
                snapshot_version: 3,
                snapshot: &text,
            },
            0,
        )
        .expect("the row is added");

    let sentence = "Stone Shadow was switched off in the exported copy of job \"Tray\": the \
                    Grading tray does not take it.";
    for _ in 0..2 {
        let found = unfinished_in(&library).expect("reads");
        assert!(!found.jobs[0].scene.stone_shadow);
        let [(label, _)] = found.switched_off.as_slice() else {
            panic!("one job lost an option: {:?}", found.switched_off);
        };
        assert_eq!(label, "Tray");
        assert_eq!(
            exported_text(Path::new("out"), 1, 1, &found.switched_off),
            format!("Exported 1 job and the run-render-jobs script to out. {sentence}")
        );
    }
}
