//! Verify the named accesses that sit behind callbacks are fed to the worker half.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::{SourceText, squeezed};

type Handoff = (&'static str, &'static str, &'static [&'static str]);

fn contains_in(body: &str, step: &str) -> bool {
    body.match_indices(&squeezed(step)).count() == 1
}

fn verify_handoffs(handoffs: &[Handoff]) {
    for &(path, function, steps) in handoffs {
        let path = format!("src/gui/{path}");
        let file = source(&path).without_test_items(&["ui-harness"]);
        let body = file
            .block_after(function)
            .unwrap_or_else(|| panic!("{path}: missing or ambiguous {function}"));
        let body = squeezed(&body);
        for step in steps {
            assert!(
                contains_in(&body, step),
                "{path}: {function} lost its worker step {step}"
            );
        }
    }
}

#[test]
fn handoff_match_rejects_work_moved_to_a_callback() {
    let calls = [
        (
            r#"run_in_background("read", ui, move || read(&db), move |ui, answer| land(ui, answer));"#,
            true,
        ),
        (
            r#"run_in_background("read", ui, move || (), move |ui, _| land(ui, read(&db)));"#,
            false,
        ),
        (
            r#"let state = read(&db); run_in_background("read", ui, move || state, land);"#,
            false,
        ),
        (
            r#"let label = "run_in_background"; // run_in_background("read", ui, move || read(&db),"#,
            false,
        ),
    ];
    let step = r#"run_in_background("read", ui, move || read(&db),"#;
    for (call, expected) in calls {
        let text = format!("fn click() {{ {call}\n}}");
        let file = SourceText::new("a.rs", &text).expect("a Rust sample");
        let body = squeezed(&file.block_after("fn click(").expect("the sample callback"));
        assert_eq!(contains_in(&body, step), expected, "{call}");
    }
}

#[test]
fn batch_access_reaches_named_workers() {
    verify_handoffs(&[
        (
            "batch/preview/wiring.rs",
            "fn spawn_preview_batch(",
            &[r#"run_in_background("preview-batch", ui, move || { run_preview_work("#],
        ),
        (
            "batch/preview/wiring.rs",
            "fn run_preview_work(",
            &["run_batch_lanes("],
        ),
        (
            "batch/ri_range/wiring.rs",
            "fn spawn_count(",
            &[
                r#"start_or_tell("ri-count", &ui_weak.clone(), refused, move || {
                let (total, missing) = match collect_designs("#,
            ],
        ),
        (
            "batch/ri_range/wiring.rs",
            "fn spawn_batch(",
            &[r#"run_in_background("ri-batch", ui, move || { run_ri_work("#],
        ),
        (
            "batch/ri_range/wiring.rs",
            "fn run_ri_work(",
            &["collect_designs(", "run_lanes("],
        ),
        (
            "batch/tilt/wiring.rs",
            "fn spawn_tilt_batch(",
            &[r#"run_in_background("tilt-batch", ui, move || { run_tilt_work("#],
        ),
        (
            "batch/tilt/wiring.rs",
            "fn run_tilt_work(",
            &["run_batch_lanes("],
        ),
        (
            "editor/callbacks/solve_actions/batch_tilt.rs",
            "fn begin_batch_tilt_for_open_design(",
            &[r#"run_in_background("editor-tilt-curves", ui, move || run_tilt(&work),"#],
        ),
        (
            "editor/callbacks/solve_actions/batch_tilt.rs",
            "fn run_tilt(",
            &["tilt::compute_saved_design("],
        ),
    ]);
}

#[test]
fn library_access_stays_in_queued_work() {
    verify_handoffs(&[
        (
            "background/job.rs",
            "fn run_in_background<",
            &["run(name, work, Reply::expect(window, done));"],
        ),
        (
            "background/job.rs",
            "fn run<",
            &[
                "start_thread(name, move || { let job = worker_pending.lock()",
                "match guarded(name, work)",
                "if let Some((_, reply)) = job { reply.fail(Lost::NotStarted(error.to_string())); }",
            ],
        ),
        (
            "library/detail/local_load.rs",
            "fn load_diagram_detail(",
            &["loader.submit_local(load)"],
        ),
        (
            "library/detail/loader.rs",
            "fn new() -> Rc<Self>",
            &[
                r#"LatestWorker::new("library-detail", |load: &LocalLoad| load.answer.clone(), local_load::run,"#,
            ],
        ),
        (
            "library/detail/loader.rs",
            "fn submit_local(",
            &["self.local.submit(load)"],
        ),
        (
            "library/diagram_list.rs",
            "fn load_filter_options_and_initial_list(",
            &[r#"start_thread("library-load", move || {
                if let Some(vault) = vault { vault.identify_again(); }
                let data = with_read_db(&db, read_initial_library_data);"#],
        ),
        (
            "library/diagram_list/filtered_set.rs",
            "fn resolve_filtered_set_async(",
            &[
                "let work = move || { with_read_db(&db, |db| resolve_filtered_entry_ids(db, &wanted))",
                r#"run_in_background("library-filtered-set", ui, work, move |ui: &MainWindow, answer|"#,
            ],
        ),
        (
            "library/local/export.rs",
            "fn read_full_record_then<",
            &[
                "let work = move || { let read = crate::gui::library::read_access::with_read_db(",
                r#"run_in_background("library-export-read", ui, work, move |ui: &MainWindow, answer|"#,
            ],
        ),
        (
            "library/local/export_write.rs",
            "fn publish_export(",
            &[r#"run_in_background("library-export-check", ui,
                move || { let checked = binding.check_database(&checked_db)"#],
        ),
        (
            "library/local/export_write.rs",
            "fn ask_destination(",
            &["run_export(ui, db, binding, turn, destination, build);"],
        ),
        (
            "library/local/export_write.rs",
            "fn run_export(",
            &[r#"run_in_background("library-export", ui, move || { publish_bound("#],
        ),
        (
            "library/local/helpers.rs",
            "fn start_local_refresh(",
            &[
                r#"run_in_background("library-refresh", ui, move || fetch_list_and_choices(&reader, &filters, order),"#,
            ],
        ),
    ]);
}

#[test]
fn editor_and_saved_plan_access_reaches_workers() {
    verify_handoffs(&[
        (
            "editor/native_io/save/writing.rs",
            "fn write_on_a_thread(",
            &[r#"start_thread("save-write", move || {
                let outcome = catch_unwind(AssertUnwindSafe(|| job.run()))"#],
        ),
        (
            "editor/native_io/save/writing.rs",
            "fn ask_about_changed_file(",
            &["write_on_a_thread(ui, state_key, job, db, source);"],
        ),
        (
            "editor/native_io/save_worker.rs",
            "fn run(self)",
            &["let catalogue = if recovery_notice.is_none() { epoch.catalogue.write("],
        ),
        (
            "rough_plan/axis/material.rs",
            "fn spawn_lookup(",
            &[
                r#"run_in_background("rough-axis-material", &host.window, move || resolve(&db, &wanted),"#,
            ],
        ),
        (
            "rough_plan/host.rs",
            "fn load_catalogue_materials(",
            &[
                r#"run_in_background("rough-materials", &host.window, move || material_choices(&db),"#,
            ],
        ),
        (
            "rough_plan/run/mod.rs",
            "fn spawn_worker(",
            &[r#"start_thread_sized("rough-plan", WORKER_STACK_BYTES, move || {"#],
        ),
        (
            "rough_plan/axis/stone/jobs.rs",
            "fn spawn_job<",
            &[r#"run_in_background("rough-axis-stone", &host.window, move || work(db.as_ref()),"#],
        ),
        (
            "rough_plan/saved/mod.rs",
            "fn spawn_task<",
            &[r#"run_in_background("rough-saved", &host.window, move || work(&db),"#],
        ),
        (
            "rough_plan/saved/open.rs",
            "fn start_open(",
            &[
                r#"spawn_task(host, "The saved plan could not be opened", move |db| prepare_open(db, plan_id),"#,
            ],
        ),
        (
            "rough_plan/saved/open.rs",
            "fn prepare_open(",
            &["check_staleness(db, &plan)?"],
        ),
        (
            "rough_plan/saved/transfer.rs",
            "fn start_import(",
            &[
                r#"spawn_task(host, "The plan could not be imported", move |db| prepare_import(db, &path),"#,
            ],
        ),
        (
            "rough_plan/saved/transfer.rs",
            "fn prepare_import(",
            &["prepare_import_with(db, path, prepare_open)"],
        ),
        (
            "rough_plan/saved/save/window.rs",
            "fn confirm_save(",
            &["move |db| prepare_save(db, &task_name, &taken), move |host, result| land_prepared("],
        ),
        (
            "rough_plan/saved/save/window.rs",
            "fn start_save(",
            &["move |db| prepared.commit(db), move |host, result| land_written("],
        ),
        (
            "rough_plan/saved/list.rs",
            "fn refresh_list(",
            &[r#"spawn_task(host, "The saved plans could not be listed", store::list_saved,"#],
        ),
        (
            "rough_plan/saved/list.rs",
            "fn rename_saved(",
            &[
                r#"spawn_task(host, "The plan could not be renamed", move |db| Ok(store::rename_saved("#,
            ],
        ),
        (
            "rough_plan/saved/list.rs",
            "fn delete_saved(",
            &[
                r#"spawn_task(host, "The plan could not be deleted", move |db| store::delete_saved(db, id),"#,
            ],
        ),
    ]);
}
