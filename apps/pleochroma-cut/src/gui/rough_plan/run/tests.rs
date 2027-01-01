//! The run orchestration: the planner thread, the Cancel line, gathering cached designs and
//! the id sources.

use super::{CANCELLING_STAGE, Candidates, FilterSnapshot, IdSource, Reporter, gather};
use pleochroma_cut_core::rough_plan::{
    RoughBase, RoughCut, RoughModel, candidates::ALL_EXCLUDED_MESSAGE,
};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{
        entry::FacetingDiagramEntry,
        filter::RangeFilter,
        solid_extents::{SolidExtents, SolidExtentsSource},
        solid_hull::SolidHull,
    },
};
use slint::Weak;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

/// After a cancelled and after a failed run the list stands there as before, and the note about
/// the action is not in its line.
#[test]
fn a_run_without_layouts_brings_the_list_back_as_it_was() {
    use super::{RunAnswer, Screen, ShownPlan, apply_outcome, results, start};
    use crate::{
        RoughPlanModel, RoughPlanResult,
        gui::rough_plan::{
            editor_link::tests::memory_db,
            host::{close_planner_window, host_for_test},
            saved::fixtures::sample_layout,
        },
    };
    use slint::{ComponentHandle as _, Model as _};

    const LINE: &str = "1 layout from 2 designs -- 0.4 s";

    /// An answer of a run and the texts it leaves.
    struct Unfinished {
        outcome: fn() -> RunAnswer,
        status: &'static str,
        error: &'static str,
    }

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ends = [
            Unfinished {
                outcome: || RunAnswer::Cancelled,
                status: "Planning cancelled.",
                error: "",
            },
            Unfinished {
                outcome: || RunAnswer::Failed("The rough is too thin.".to_owned()),
                status: "",
                error: "The rough is too thin.",
            },
        ];
        for Unfinished {
            outcome,
            status,
            error,
        } in ends
        {
            let (_main, host) = host_for_test(&memory_db());
            let model = host.window.global::<RoughPlanModel>();
            {
                let mut session = host.session.borrow_mut();
                session.run.shown = ShownPlan {
                    layouts: vec![sample_layout()],
                    summary: LINE.to_owned(),
                    ..ShownPlan::default()
                };
                session.run.keep = vec![true];
                session.run.results_unsaved = true;
            }
            host.result_rows.set_vec(vec![RoughPlanResult {
                rank: 1,
                ..Default::default()
            }]);
            model.set_selected_result(0);
            model.set_selected_group(1);
            results::push_list_facts(&host);

            let screen = Screen::capture(&model);
            host.session.borrow_mut().begin_result_run(screen);
            start::clear_outputs(&host);
            assert_eq!(model.get_summary(), "");
            assert_eq!(host.result_rows.row_count(), 0);
            assert!(model.get_running());

            apply_outcome(&host, outcome());

            assert_eq!(model.get_summary(), LINE, "{status}{error}");
            assert_eq!(host.result_rows.row_count(), 1);
            assert_eq!(model.get_selected_result(), 0);
            assert_eq!(model.get_selected_group(), 1);
            assert_eq!(model.get_keep_count(), 1);
            assert!(model.get_results_unsaved());
            assert!(!model.get_running());
            assert_eq!(model.get_stage(), "");
            assert_eq!(model.get_status_text(), status);
            assert_eq!(model.get_status_level(), 0);
            assert_eq!(model.get_error_text(), error);
            assert!(!start::restore_previous(&host));
            close_planner_window();
        }
    });
}

/// Sets up the planner as a run finds it: one saved-over layout "old" on screen, set aside, with
/// the progress display on.
fn run_over_a_list(host: &std::rc::Rc<super::Host>) {
    use super::{Screen, ShownPlan, results, start};
    use crate::{RoughPlanModel, RoughPlanResult, gui::rough_plan::saved::fixtures::sample_layout};
    use slint::ComponentHandle as _;

    let model = host.window.global::<RoughPlanModel>();
    {
        let mut session = host.session.borrow_mut();
        session.run.shown = ShownPlan {
            layouts: vec![sample_layout()],
            summary: "old".to_owned(),
            ..ShownPlan::default()
        };
        session.run.keep = vec![true];
        session.run.results_unsaved = true;
    }
    host.result_rows.set_vec(vec![RoughPlanResult {
        rank: 1,
        ..Default::default()
    }]);
    model.set_selected_result(0);
    model.set_selected_group(1);
    results::push_list_facts(host);
    let screen = Screen::capture(&model);
    host.session.borrow_mut().begin_result_run(screen);
    start::clear_outputs(host);
}

/// A plan whose rows could not be formatted gives the old list back and finishes no lesson step.
#[test]
fn only_layouts_on_screen_finish_a_plan() {
    use super::{RunAnswer, ShownPlan, apply_outcome, results};
    use crate::{
        GuideModel, RoughPlanModel,
        gui::rough_plan::{
            editor_link::tests::memory_db,
            host::{close_planner_window, host_for_test},
            saved::fixtures::sample_layout,
        },
    };
    use pleochroma_cut_ui_units::Calls;
    use pleochroma_editor::guide::viewing_events::ROUGH_PLAN_FINISHED;
    use slint::{ComponentHandle as _, Model as _, SharedString};

    pleochroma_cut_ui_units::on_ui_thread(|| {
        for formatted in [true, false] {
            let (main, host) = host_for_test(&memory_db());
            let guide = main.global::<GuideModel>();
            guide.set_open(true);
            let events = Calls::<SharedString>::default();
            guide.on_event(events.sink());
            run_over_a_list(&host);
            let model = host.window.global::<RoughPlanModel>();

            let plan = Box::new(ShownPlan {
                layouts: vec![sample_layout(); 2],
                summary: "new".to_owned(),
                ..ShownPlan::default()
            });
            let rendered = if formatted {
                results::render_result(&host.db, &plan, None, None)
            } else {
                Err("Could not format the layouts.".to_owned())
            };
            apply_outcome(&host, RunAnswer::Layouts { plan, rendered });

            assert!(!model.get_running(), "{formatted}");
            assert_eq!(model.get_stage(), "", "{formatted}");
            assert_eq!(model.get_best_so_far_text(), "", "{formatted}");
            let (summary, rows, fraction, error) = if formatted {
                ("new", 2, 1.0, "")
            } else {
                ("old", 1, 0.0, "Could not format the layouts.")
            };
            let raised = events.take();
            if formatted {
                assert_eq!(raised, [ROUGH_PLAN_FINISHED]);
                assert!(host.session.borrow().run.shown.data.is_some());
            } else {
                assert!(raised.is_empty(), "{raised:?}");
            }
            assert_eq!(model.get_summary(), summary);
            assert_eq!(host.result_rows.row_count(), rows);
            assert!((model.get_progress_fraction() - fraction).abs() < f32::EPSILON);
            assert_eq!(model.get_error_text(), error);
            close_planner_window();
        }
    });
}

/// `end_run` ends the progress for each of the three ends, and shows the material list that
/// waited.
#[test]
fn every_end_of_a_run_clears_its_progress() {
    use super::{RunEnd, end_run};
    use crate::{
        GuideModel, RoughPlanModel,
        gui::rough_plan::{
            editor_link::tests::memory_db,
            host::{close_planner_window, host_for_test},
        },
    };
    use pleochroma_cut_ui_units::Calls;
    use pleochroma_editor::rough_planner::inputs::{MaterialChoice, built_in_choices};
    use slint::{ComponentHandle as _, Model as _, SharedString};

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let rows: [(RunEnd, f32, &str, &str, usize); 3] = [
            (RunEnd::Finished, 1.0, "", "", 1),
            (RunEnd::Cancelled, 0.0, "Planning cancelled.", "", 0),
            (
                RunEnd::Failed("No thread.".to_owned()),
                0.0,
                "",
                "No thread.",
                0,
            ),
        ];
        for (end, fraction, status, error, events_raised) in rows {
            let (main, host) = host_for_test(&memory_db());
            let guide = main.global::<GuideModel>();
            guide.set_open(true);
            let events = Calls::<SharedString>::default();
            guide.on_event(events.sink());
            host.session.borrow_mut().choices = built_in_choices();
            run_over_a_list(&host);
            let model = host.window.global::<RoughPlanModel>();
            model.set_stage("Refining".into());
            model.set_best_so_far_text("6 layouts so far".into());
            model.set_progress_fraction(0.4);
            let mut longer = built_in_choices();
            longer.push(MaterialChoice {
                name: "Mine".to_owned(),
                specific_gravity: 3.0,
            });
            let shown = host.session.borrow_mut().materials_arrived(true, longer);
            assert_eq!(shown, None);
            let finished = end == RunEnd::Finished;

            end_run(&host, end);

            assert!(!model.get_running(), "{error}{status}");
            assert_eq!(model.get_stage(), "");
            assert_eq!(model.get_best_so_far_text(), "");
            let materials = model.get_materials();
            let last = materials.row_data(materials.row_count().saturating_sub(1));
            assert!(last.is_some_and(|name| name.starts_with("Mine")));
            assert!((model.get_progress_fraction() - fraction).abs() < f32::EPSILON);
            assert_eq!(events.take().len(), events_raised);
            assert_eq!(model.get_status_text(), status);
            assert_eq!(model.get_error_text(), error);
            // A finished run leaves the old list aside: publishing the new one ends it.
            assert_eq!(host.session.borrow().run.replaced.is_some(), finished);
            assert_eq!(host.result_rows.row_count(), usize::from(!finished));
            close_planner_window();
        }

        // Without the main window there is nothing to tell.
        let (main, host) = host_for_test(&memory_db());
        run_over_a_list(&host);
        drop(main);
        end_run(&host, RunEnd::Finished);
        assert!(!host.window.global::<RoughPlanModel>().get_running());
        close_planner_window();
    });
}

#[test]
fn a_refused_planner_run_returns_its_start_error() {
    use super::{CandidateSource, PlanJob, spawn_worker};
    use crate::harness_support::refuse_next_thread;
    use pleochroma_cut_core::rough_plan::{PlanSettings, orientation::PlanSettingsOverrides};

    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    let job = PlanJob {
        source_frame: None,
        ids: IdSource::Library,
        job: pleochroma_cut_core::rough_plan::job::PlanJob {
            ids: Vec::new(),
            model: block_with(Vec::new()),
            settings: PlanSettings {
                max_designs: 1,
                max_stones: 1,
                kerf_mm: 0.0,
                allowance_mm: 0.0,
                skin_mm: 0.0,
                min_width_mm: 5.0,
                specific_gravity: 4.0,
            },
            material_name: "Sapphire".to_owned(),
            overrides: PlanSettingsOverrides::default(),
            locked: Vec::new(),
        },
        weighed_ct: None,
        candidate_source: CandidateSource::from_use_filter(false),
        time_limit_secs: 0,
    };
    let fault = refuse_next_thread("rough-plan");
    let error = spawn_worker(
        Weak::default(),
        Arc::new(Mutex::new(db)),
        job,
        Arc::new(AtomicBool::new(false)),
    )
    .expect_err("the planner was refused");
    assert_eq!(error.to_string(), "refused by the UI harness");
    assert!(fault.reached());
}

fn extents(width: f64, length: f64, height: f64, volume: f64) -> SolidExtents {
    SolidExtents {
        width_caliper: width,
        length_caliper: length,
        width_axis: width,
        length_axis: length,
        height,
        volume,
    }
}

fn reporter(cancel: &Arc<AtomicBool>) -> Reporter {
    Reporter::new(Weak::default(), Arc::clone(cancel))
}

#[test]
fn once_cancel_is_requested_every_progress_push_reads_cancelling() {
    let cancel = Arc::new(AtomicBool::new(false));
    let reporter = reporter(&cancel);
    assert_eq!(reporter.shown_stage("Refining"), "Refining");
    cancel.store(true, Ordering::Relaxed);
    assert_eq!(reporter.shown_stage("Refining"), CANCELLING_STAGE);
    assert_eq!(
        reporter.shown_stage("Fitting single stones: exact search 1 / 48"),
        "Cancelling..."
    );
}

#[test]
fn gathering_fully_cached_designs_reads_them_back_and_scans_nothing() {
    let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
    let hull = SolidHull {
        vertices: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ],
    };
    let (bounded, unbounded) = {
        let guard = db.lock().expect("lock");
        let add = |label: &str| {
            guard
                .save_diagram_entry(
                    &FacetingDiagramEntry {
                        title: format!("Gather {label}"),
                        url: format!("local://gather-{label}.asc"),
                        design_id: String::new(),
                    },
                    "local-import",
                )
                .expect("entry saved")
        };
        let (bounded, unbounded) = (add("bounded"), add("unbounded"));
        guard
            .save_solid_extents_and_hull(
                bounded,
                Some(extents(1.0, 2.0, 0.5, 0.8)),
                SolidExtentsSource::DesignFile,
                Some(&hull),
                1,
            )
            .expect("bounded saved");
        guard
            .save_solid_extents_and_hull(unbounded, None, SolidExtentsSource::Unbounded, None, 1)
            .expect("unbounded saved");
        drop(guard);
        (bounded, unbounded)
    };

    let cancel = Arc::new(AtomicBool::new(false));
    let Ok(gathered) = gather(&db, &reporter(&cancel), &[bounded, unbounded]) else {
        panic!("nothing to measure cannot stop the gathering");
    };
    assert!(!gathered.scanned, "everything was cached");
    assert_eq!(gathered.save_failures, 0);
    assert_eq!(gathered.unresolved, 0);
    assert_eq!(
        gathered.stored.keys().copied().collect::<Vec<_>>(),
        vec![bounded, unbounded]
    );
    assert_eq!(
        gathered.stored[&bounded].extents,
        Some(extents(1.0, 2.0, 0.5, 0.8))
    );
    assert_eq!(gathered.stored[&unbounded].extents, None);
    assert_eq!(gathered.hulls.len(), 1);
    assert_eq!(gathered.hulls[&bounded].vertices, hull.vertices);
}

#[test]
fn the_library_source_lists_every_entry_sorted_and_says_when_there_is_none() {
    let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
    let message = IdSource::Library
        .resolve(&db)
        .expect_err("an empty library has nothing to plan");
    assert_eq!(message, "The library has no designs yet.");

    let added: Vec<i64> = {
        let guard = db.lock().expect("lock");
        ["a", "b", "c"]
            .iter()
            .map(|label| {
                guard
                    .save_diagram_entry(
                        &FacetingDiagramEntry {
                            title: format!("Source {label}"),
                            url: format!("local://source-{label}.asc"),
                            design_id: String::new(),
                        },
                        "local-import",
                    )
                    .expect("entry saved")
            })
            .collect()
    };
    let mut expected = added;
    expected.sort_unstable();
    assert_eq!(
        IdSource::Library.resolve(&db),
        Ok(Candidates {
            ids: expected,
            excluded: 0
        })
    );
}

/// The design library's lock: the candidates are read through a connection of their
/// own, so they arrive while another holder keeps the shared lock. It fails (no answer while
/// the lock is held) when resolving takes that lock.
#[test]
fn the_candidates_are_read_without_the_library_lock() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = dir.path().join("library.sqlite");
    let path = path.to_str().expect("a UTF-8 path");
    let (db, ids) = designs_in(Database::new(Some(path)).expect("opens"), &["a", "b", "c"]);
    exclude(&db, &ids[1..2]);
    let expected = || {
        Ok(Candidates {
            ids: vec![ids[0], ids[2]],
            excluded: 1,
        })
    };
    for filtered in [false, true] {
        let source = || {
            if filtered {
                IdSource::Filter(Box::new(unfiltered()))
            } else {
                IdSource::Library
            }
        };
        let found =
            crate::gui::answer_while_locked(&db, || source().resolve_through(Some(path), &db));
        assert_eq!(found, Some(expected()));
        // Control: the same answer through the shared handle.
        assert_eq!(source().resolve_through(None, &db), expected());
    }
}

fn database_with_designs(labels: &[&str]) -> (Mutex<Database>, Vec<i64>) {
    designs_in(
        Database::new(Some(":memory:")).expect("in-memory database opens"),
        labels,
    )
}

/// `library` with one design per label, and their ids.
fn designs_in(library: Database, labels: &[&str]) -> (Mutex<Database>, Vec<i64>) {
    let db = Mutex::new(library);
    let ids = {
        let guard = db.lock().expect("lock");
        labels
            .iter()
            .map(|label| {
                guard
                    .save_diagram_entry(
                        &FacetingDiagramEntry {
                            title: format!("Candidate {label}"),
                            url: format!("local://candidate-{label}.asc"),
                            design_id: String::new(),
                        },
                        "local-import",
                    )
                    .expect("entry saved")
            })
            .collect()
    };
    (db, ids)
}

/// A library filter that matches every design that is not ignored.
fn unfiltered() -> FilterSnapshot {
    FilterSnapshot {
        search: String::new(),
        clean_shape: "All".to_string(),
        clean_gear: "All".to_string(),
        range: RangeFilter::default(),
        local_only: false,
        tag_filter_name: None,
        id_filter: None,
    }
}

fn exclude(db: &Mutex<Database>, ids: &[i64]) {
    let guard = db.lock().expect("lock");
    for &id in ids {
        guard
            .set_planner_excluded(id, true)
            .expect("the design exists");
    }
}

#[test]
fn an_excluded_design_is_dropped_before_anything_is_measured_and_counted() {
    let (db, ids) = database_with_designs(&["a", "b", "c"]);
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]), "ascending");
    exclude(&db, &ids[1..2]);
    let expected = Candidates {
        ids: vec![ids[0], ids[2]],
        excluded: 1,
    };
    assert_eq!(IdSource::Library.resolve(&db), Ok(expected));
    // The filter source subtracts the same designs.
    let filtered = IdSource::Filter(Box::new(unfiltered())).resolve(&db);
    assert_eq!(
        filtered,
        Ok(Candidates {
            ids: vec![ids[0], ids[2]],
            excluded: 1,
        })
    );
    // Restoring the design brings it back.
    db.lock()
        .expect("lock")
        .set_planner_excluded(ids[1], false)
        .expect("restored");
    assert_eq!(
        IdSource::Library.resolve(&db),
        Ok(Candidates { ids, excluded: 0 })
    );
}

#[test]
fn a_source_whose_every_design_is_excluded_says_so_instead_of_naming_an_empty_library() {
    let (db, ids) = database_with_designs(&["a", "b"]);
    exclude(&db, &ids);
    assert_eq!(
        IdSource::Library.resolve(&db),
        Err(ALL_EXCLUDED_MESSAGE.to_string())
    );
    assert_eq!(
        IdSource::Filter(Box::new(unfiltered())).resolve(&db),
        Err(ALL_EXCLUDED_MESSAGE.to_string())
    );
    assert_eq!(
        ALL_EXCLUDED_MESSAGE,
        "Every candidate design is excluded from planning. Restore one under Candidate \
         Designs, or widen the filter."
    );
}

#[test]
fn exclusions_that_match_no_design_of_the_source_change_nothing() {
    let (db, ids) = database_with_designs(&["a", "b"]);
    // An id that is excluded but outside the filtered set is not counted as left out.
    let narrowed = IdSource::Filter(Box::new(FilterSnapshot {
        id_filter: Some(vec![ids[0]]),
        ..unfiltered()
    }));
    exclude(&db, &ids[1..]);
    assert_eq!(
        narrowed.resolve(&db),
        Ok(Candidates {
            ids: vec![ids[0]],
            excluded: 0
        })
    );
}

fn block_with(cuts: Vec<RoughCut>) -> RoughModel {
    RoughModel::new(
        RoughBase::Block {
            x_mm: 10.0,
            y_mm: 8.0,
            z_mm: 6.0,
        },
        cuts,
    )
}

