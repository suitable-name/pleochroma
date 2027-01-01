//! Tests of the desktop's mapping of the Tune view onto `TuneModel`'s rows. The tier list and
//! its order, "Next Tier", the Baseline's angles, the mini sweep's reading and the sentences are
//! the editor crate's and tested there (`pleochroma_editor::tune_view`).

use super::{
    ChartKey, ChartOnScreen, HUB, Hub, RETRY_AFTER,
    drive::{SweepShown, replaces},
    may_try_again, metrics, mini_sweep, note_text,
    present::{sync_tiers, tier_row},
    rules::{Chart, Place, SweepStep, sweep_step, tune_visible},
};
use crate::{
    TuneTierRow,
    gui::{
        background::{JobPoll, PolledJob},
        editor::{
            material_lookup::design_stone_material,
            state::{EditorState, flat_tier_identity},
            trials::test_support::{brilliant, material_row},
        },
        model_sync::{RowSync, set_options},
        thread_start::refusal_sentence,
        window_local,
    },
    harness_support::refuse_next_thread,
};
use pleochroma_vault::db::sqlite::Database;
use slint::{Model, ModelRc, SharedString, VecModel};
use std::{
    rc::Rc,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use pleochroma::{
    color::metrics::{FinishedStone, canonical_environment, evaluate_gem_optical_metrics_finished},
    geometry::StoneGeometry,
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{Design, Edit, History, TierFrosting, TierId};
use pleochroma_editor::{
    EditorSession,
    session::InlineAngle,
    solve_policy::design_to_gpu_planes_from_solved,
    sweep::{RowMetrics, SWEEP_STOPPED_UNEXPECTEDLY, SweepOutcome, SweepRow},
    tune_view::{
        Basis, TierMoves, TuneTierRowView, Visibility, jump_target, plan, tier_infos,
    },
};

mod curves;

#[test]
fn the_tune_chart_is_drawn_once_and_cleared_once() {
    let first = ChartKey {
        version: 1,
        figure: 0,
        angle: 41.0_f64.to_bits(),
    };
    let second = ChartKey {
        version: 2,
        ..first
    };
    let mut chart = ChartOnScreen::default();
    assert!(!chart.clear(), "nothing is drawn yet");
    assert!(chart.show(first));
    assert!(!chart.show(first), "the same key");
    assert!(chart.show(second), "another key");
    assert!(chart.clear());
    assert!(!chart.clear(), "already cleared");
    assert!(chart.show(second), "the key was forgotten by clear");
    chart.forget_sweeps();
    assert!(chart.show(second), "the sweeps were dropped");
    chart.forget_sweeps();
    assert!(chart.clear(), "the old chart is still on screen");
    chart.forget_sweeps();
    assert!(!chart.clear());
}

#[test]
fn a_tier_row_keeps_every_field_of_the_editors_view() {
    let view = TuneTierRowView {
        tier: 5,
        id: Some(TierId(7)),
        code: "P1".to_owned(),
        name: "Pavilion Main".to_owned(),
        angle: "41.00\u{b0}".to_owned(),
        change: "40.75 \u{2192} 41.00".to_owned(),
        note: String::new(),
        accepted: true,
        selectable: true,
        selected: false,
        moves: TierMoves {
            up: false,
            down: true,
        },
    };
    let without_id = tier_row(
        TuneTierRowView {
            id: None,
            ..view.clone()
        },
        3,
    );
    assert!(without_id.id.is_empty());
    let row = tier_row(view, 3);
    assert_eq!(row.id.as_str(), "3:flat:7");
    let state = EditorState::fresh_from_session(EditorSession::with_history(
        brilliant(),
        History::new(),
    ));
    let epoch = state
        .design_epoch
        .load(std::sync::atomic::Ordering::Relaxed);
    for tier in 0..state.design.tiers.len() {
        let id = state.design.tier_id_at(tier).expect("an id");
        assert_eq!(
            flat_tier_identity(epoch, id),
            state.tier_form_identity(tier)
        );
    }
    assert_eq!(
        (row.tier, row.code.as_str(), row.name.as_str()),
        (5, "P1", "Pavilion Main")
    );
    assert_eq!(row.angle.as_str(), "41.00\u{b0}");
    assert_eq!(row.change.as_str(), "40.75 \u{2192} 41.00");
    assert!(row.note.is_empty());
    assert!(row.accepted && row.selectable && !row.selected);
    assert!(!row.can_up && row.can_down);
}

/// Brilliance, windowing and extinction of `design` with `tier` at `angle`, rated on the
/// finished stone built here.
fn rated_at(design: &Design, tier: usize, angle: f64) -> [u32; 3] {
    let mut at_angle = design.clone();
    at_angle.tiers[tier].angle_deg = angle;
    let solved = at_angle.solve().expect("the angle solves");
    let planes = design_to_gpu_planes_from_solved(&at_angle, &solved);
    let finishes = at_angle.facet_finishes_from_solved(&solved, &planes);
    let rating = evaluate_gem_optical_metrics_finished(
        FinishedStone::new(StoneGeometry::planes_only(&planes), &finishes),
        &GemMaterial::diamond(),
        0.0,
        std::f32::consts::FRAC_PI_2,
        canonical_environment(),
    );
    [
        rating.brilliance_pct,
        rating.windowing_pct,
        rating.extinction_pct,
    ]
    .map(f32::to_bits)
}

/// Fails when the Tune view's worker shows figures that are not the face-grid rating of
/// the stone at that angle, or Jump to Best takes another row than the best rated one.
#[test]
fn the_mini_sweep_shows_face_grid_ratings_and_jumps_to_the_best_one() {
    let mut design = brilliant();
    design.material.name = Some("Diamond".to_owned());
    let tier = 5;
    design
        .apply_edit(Edit::SetTierFrosting {
            index: tier,
            frosting: Some(TierFrosting::Tier),
        })
        .expect("the pavilion main exists");
    let plan = plan(&design, tier).expect("the tier can be swept");
    let angles = plan.angles.clone();
    let current = design.tiers[tier].angle_deg;
    let mut job = mini_sweep::start(mini_sweep::Job {
        design: design.clone(),
        plan,
        material: design_stone_material(&design, &[]).expect("diamond resolves"),
        workers: 1,
    })
    .expect("the thread starts");
    // Two degrees each side in quarter steps.
    let total = job.total();
    assert_eq!(total, 17);
    let started = Instant::now();
    let mut last_progress = started;
    let mut seen = 0;
    let outcome = loop {
        match job.poll() {
            JobPoll::Running { done } => {
                assert!(done <= total && done >= seen, "{done} after {seen}");
                if done > seen {
                    seen = done;
                    last_progress = Instant::now();
                }
                // A completed angle earns a new interval. Repeated polls of the same count
                // cannot keep a stalled sweep alive, including after the last angle.
                let idle = last_progress.elapsed();
                assert!(
                    idle < Duration::from_secs(120),
                    "the sweep stalled at {seen}/{total} angles for {idle:?} ({:?} total)",
                    started.elapsed()
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            JobPoll::Finished(outcome) => break outcome,
            JobPoll::Died(reason) => panic!("{reason}"),
        }
    };
    assert!(!outcome.cancelled, "the sweep stopped without a cancellation request");
    assert_eq!(outcome.rows.len(), angles.len());
    assert!(
        (angles[0] - current).abs() > 0.1,
        "the first row is not the current one"
    );

    let direct: Vec<[u32; 3]> = angles
        .iter()
        .map(|&angle| rated_at(&design, tier, angle))
        .collect();
    for ((row, &angle), &expected) in outcome.rows.iter().zip(&angles).zip(&direct) {
        assert_eq!(row.angle_deg.to_bits(), angle.to_bits(), "sweep row order");
        let shown = row
            .metrics
            .unwrap_or_else(|| panic!("no measured row at {angle}: {:?}", row.notes));
        assert_eq!(
            [
                shown.brilliance_pct,
                shown.windowing_pct,
                shown.extinction_pct,
            ]
            .map(f32::to_bits),
            expected,
            "face-grid rating at {angle}"
        );
    }
    // Figure 0 is brilliance, higher is better; the first of equals wins.
    let best = (1..direct.len()).fold(0, |best, index| {
        if f32::from_bits(direct[index][0]) > f32::from_bits(direct[best][0]) {
            index
        } else {
            best
        }
    });
    assert_eq!(
        jump_target(&outcome.rows, 0, current),
        ((angles[best] - current).abs() > 1.0e-6).then_some(angles[best])
    );
}

#[test]
fn a_refused_tune_thread_is_an_error_and_the_next_start_works() {
    let design = brilliant();
    let job = || mini_sweep::Job {
        design: design.clone(),
        plan: plan(&design, 5).expect("the tier can be swept"),
        material: design_stone_material(&design, &[]).expect("the material resolves"),
        workers: 1,
    };
    let fault = refuse_next_thread("tune-mini-sweep");
    let Err(error) = mini_sweep::start(job()) else {
        panic!("the refused thread started");
    };
    assert!(fault.reached());
    assert!(
        refusal_sentence("The sweep could not start", &error)
            .starts_with("The sweep could not start: the worker thread could not be created (")
    );
    assert!(mini_sweep::start(job()).is_ok());
}

/// Every refusal of a sweep comes back as its sentence, and the material is asked for only
/// when the tier can be swept.
#[test]
fn a_tier_that_cannot_be_swept_gives_its_sentence() {
    let mut design = brilliant();
    design.material.name = Some("Diamond".to_owned());
    let asked = std::cell::Cell::new(0);
    let prepare = |design: &Design, tier: usize| {
        mini_sweep::prepare_sweep(design, tier, || {
            asked.set(asked.get() + 1);
            design_stone_material(design, &[])
        })
    };
    assert_eq!(
        prepare(&design, 0).err().as_deref(),
        Some("Table is flat (a table or a culet), so it has no angle to sweep.")
    );
    assert_eq!(asked.get(), 0);
    assert_eq!(
        prepare(&design, 4).err().as_deref(),
        Some("Girdle is a girdle tier (vertical), so it has no angle to sweep.")
    );

    let mut flat = design.clone();
    flat.tiers[5].angle_deg = -0.05;
    let job = prepare(&flat, 5).expect("a very flat tier is swept");
    assert_eq!(job.plan.angles.len(), 9);
    assert!((job.plan.angles[0] + 0.05).abs() < 1e-9);

    let mut session = EditorSession::with_history(design.clone(), History::new());
    let applied = session.set_tier_angle_from_text(5, "=[Lower Girdle] + 1");
    assert!(
        matches!(applied, Ok(InlineAngle::Applied(_))),
        "{applied:?}"
    );
    let driven = session.design.clone();
    let refused = plan(&driven, 5)
        .expect_err("a driven tier cannot be swept")
        .to_string();
    assert!(refused.contains("follows a relation"), "{refused}");
    assert_eq!(prepare(&driven, 5).err(), Some(refused));

    let mut unknown = design.clone();
    unknown.material.name = Some("Unobtainium".to_owned());
    assert_eq!(
        prepare(&unknown, 5).err().as_deref(),
        Some(
            "Material Unobtainium is not in the library. Pick a material in the Stone tab, or \
             save the custom material again."
        )
    );

    let job = prepare(&design, 5).expect("the pavilion main is swept");
    assert_eq!(job.plan.angles.len(), 17);
    assert!(job.workers >= 1);
}

/// The line over the chart takes the first reason there is, and a worker that died is kept
/// under its basis until the sweeps are forgotten.
#[test]
fn the_line_over_the_chart_says_the_first_reason_there_is() {
    assert_eq!(note_text(Some("r"), Some("w"), Some("t")), "r");
    assert_eq!(note_text(None, Some("w"), Some("t")), "w");
    assert_eq!(note_text(None, None, Some("t")), "t");
    assert_eq!(note_text(None, None, None), "");

    let basis = Basis::of(&brilliant(), 0, 5);
    let mut hub = Hub::default();
    let job = PolledJob::start("tune-mini-sweep", 17, |_| -> SweepOutcome { panic!("x") })
        .expect("the thread starts");
    hub.run = Some((job, basis.clone(), None));
    let started = Instant::now();
    let mut progress = hub.poll_run();
    while hub.run.is_some() {
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "the worker did not die"
        );
        std::thread::yield_now();
        progress = hub.poll_run();
    }
    assert_eq!(progress.to_bits(), 0.0_f32.to_bits());
    assert_eq!(hub.refused.reason(&basis), Some(SWEEP_STOPPED_UNEXPECTEDLY));
    hub.forget_sweeps();
    assert_eq!(hub.refused.reason(&basis), None);
}

/// A refused thread is said over a chart that still has to be drawn, not over a fresh one.
#[test]
fn a_refused_thread_is_not_said_over_a_fresh_chart() {
    let basis = Basis::of(&brilliant(), 0, 5);
    let mut hub = Hub {
        no_thread: Some("t".to_owned()),
        ..Hub::default()
    };
    assert_eq!(hub.sweep_note(&basis, false), "t");
    assert_eq!(hub.sweep_note(&basis, true), "");
    hub.refused.note(basis.clone(), "r".to_owned());
    assert_eq!(hub.sweep_note(&basis, false), "r");
}

#[test]
fn a_refused_sweep_is_tried_again_after_five_seconds() {
    assert_eq!(RETRY_AFTER, Duration::from_secs(5));
    let now = Instant::now();
    let at = Some(now + RETRY_AFTER);
    assert!(may_try_again(None, now));
    assert!(!may_try_again(at, now));
    assert!(!may_try_again(at, now + Duration::from_millis(4_999)));
    assert!(may_try_again(at, now + Duration::from_millis(5_000)));
}

#[test]
fn a_moved_row_is_kept_by_id_and_a_refused_move_changes_nothing() {
    let design = brilliant();
    let mut hub = Hub {
        infos: tier_infos(&design),
        order: vec![5, 2, 1, 3, 6, 4],
        dirty: false,
        ..Hub::default()
    };
    assert!(!hub.move_in_order(5, true), "already first");
    assert!(!hub.move_in_order(4, false), "already last");
    assert!(!hub.move_in_order(9, true), "not listed");
    assert_eq!(hub.custom_order, [] as [TierId; 0]);
    assert!(!hub.dirty);
    assert!(hub.move_in_order(2, true));
    assert!(hub.dirty);
    let wanted: Vec<TierId> = [2, 5, 1, 3, 6, 4]
        .into_iter()
        .map(|tier| design.tier_id_at(tier).expect("an id"))
        .collect();
    assert_eq!(hub.custom_order, wanted);
}

#[test]
fn the_arrows_and_pair_with_name_a_tier_by_identity() {
    let design = brilliant();
    let id = |tier: usize| design.tier_id_at(tier).expect("an id");
    let hub = Hub {
        infos: tier_infos(&design),
        epoch: 3,
        order: vec![5, 4, 2, 1, 3, 6],
        partners: vec![id(2), id(6)],
        ..Hub::default()
    };
    let row = |tier: usize| flat_tier_identity(3, id(tier));
    assert_eq!(hub.neighbour(&row(5), 1), Some(row(2)), "the girdle is passed");
    assert_eq!(hub.neighbour(&row(2), -1), Some(row(5)));
    assert_eq!(hub.neighbour(&row(6), 1), None);
    assert_eq!(hub.neighbour(&row(5), -1), None);
    assert_eq!(hub.neighbour("3:flat:9999", 1), None);
    assert_eq!(hub.partner(-1), None);
    assert_eq!(hub.partner(0), Some(id(2)));
    assert_eq!(hub.partner(1), Some(id(6)));
    assert_eq!(hub.partner(2), None);
    assert_eq!(hub.identity_at(5), Some(row(5)));
    assert_eq!(hub.identity_at(0), None, "the table is not listed");
}

/// An editor state of the standard round brilliant.
fn brilliant_state() -> EditorState {
    EditorState::fresh_from_session(EditorSession::with_history(brilliant(), History::new()))
}

/// Types `text` as the angle of `tier`.
fn set_angle(state: &mut EditorState, tier: usize, text: &str) {
    let applied = state.set_tier_angle_from_text(tier, text);
    assert!(
        matches!(applied, Ok(InlineAngle::Applied(_))),
        "{text}: {applied:?}"
    );
}

/// A hub that has tier 5 of `state`'s design picked.
fn hub_on_tier_five(state: &EditorState) -> Hub {
    Hub {
        epoch: state.design_epoch.load(Ordering::Relaxed),
        picked: state.design.tier_id_at(5),
        selected: Some(5),
        ..Hub::default()
    }
}

#[test]
fn an_idle_look_at_the_tune_view_copies_no_design() {
    let db = Database::new(Some(":memory:")).expect("an in-memory library");
    let first = db.materials_revision().expect("a revision");
    db.save_custom_material(&material_row("My Quartz", 1.54))
        .expect("the material saves");
    let second = db.materials_revision().expect("a revision");
    assert_ne!(first, second);

    let mut state = brilliant_state();
    let mut hub = hub_on_tier_five(&state);
    let look = |hub: &mut Hub, state: &EditorState, revision| {
        hub.look(state, Some(revision));
        let _ = hub.basis_of_pick();
        (hub.designs_taken, hub.bases_built)
    };
    for _ in 0..100 {
        assert_eq!(look(&mut hub, &state, first), (1, 1));
    }
    set_angle(&mut state, 2, "33.7");
    assert_eq!(look(&mut hub, &state, first), (2, 2));
    assert_eq!(look(&mut hub, &state, second), (3, 3));
    hub.picked = state.design.tier_id_at(2);
    assert_eq!(look(&mut hub, &state, second), (3, 4));
    hub.picked = None;
    for _ in 0..10 {
        assert_eq!(look(&mut hub, &state, second), (3, 4));
    }
    assert_eq!(hub.basis_of_pick(), None);
    hub.picked = state.design.tier_id_at(2);
    state.design_epoch.fetch_add(1, Ordering::Relaxed);
    assert_eq!(look(&mut hub, &state, second), (4, 4));
    assert_eq!(hub.picked, None, "another design has no pick");
}

#[test]
fn a_nudge_of_the_picked_tier_keeps_the_basis() {
    let mut state = brilliant_state();
    let mut hub = hub_on_tier_five(&state);
    let look = |hub: &mut Hub, state: &EditorState| {
        hub.look(state, None);
        hub.basis_of_pick().expect("a tier is picked")
    };
    let first = look(&mut hub, &state);
    set_angle(&mut state, 5, "41.1");
    assert_eq!(look(&mut hub, &state), first);
    set_angle(&mut state, 2, "33.7");
    assert_ne!(look(&mut hub, &state), first);
}

#[test]
fn a_shown_state_is_pushed_only_when_it_differs() {
    let mut held = None;
    let mut shown = SweepShown {
        chart: None,
        state: 1,
        progress: 0.25,
        note: String::new(),
        jump_reason: String::new(),
        stale: false,
        can_jump: false,
    };
    assert!(replaces(&mut held, shown.clone()));
    assert!(!replaces(&mut held, shown.clone()));
    let changes: [fn(&mut SweepShown); 7] = [
        |shown| shown.state = 2,
        |shown| shown.progress = 0.5,
        |shown| shown.note = "Optimize is running.".to_owned(),
        |shown| shown.jump_reason = "r".to_owned(),
        |shown| shown.stale = true,
        |shown| shown.can_jump = true,
        |shown| {
            shown.chart = Some(ChartKey {
                version: 1,
                figure: 0,
                angle: 0,
            });
        },
    ];
    for change in changes {
        change(&mut shown);
        assert!(replaces(&mut held, shown.clone()), "{shown:?}");
    }
}

#[test]
fn a_nudge_writes_one_tune_row() {
    let row = |id: &str| TuneTierRow {
        id: id.into(),
        ..TuneTierRow::default()
    };
    let mut rows = vec![row("3:flat:6"), row("3:flat:3"), row("3:flat:4")];
    let model = Rc::new(VecModel::from(rows.clone()));
    let shown = ModelRc::from(Rc::clone(&model));
    let sync = |rows: &[TuneTierRow]| {
        sync_tiers(&shown, rows.to_vec(), |_| {
            unreachable!("the model is changed in place")
        })
    };
    let counts = |written: usize, inserted: usize, removed: usize, refilled: bool| RowSync {
        written,
        inserted,
        removed,
        refilled,
    };

    rows[0].angle = "41.10".into();
    assert_eq!(sync(&rows), counts(1, 0, 0, false));
    rows.swap(0, 1);
    assert_eq!(sync(&rows), counts(0, 1, 1, false));
    let other = [row("4:flat:6"), row("4:flat:3"), row("4:flat:4")];
    assert_eq!(sync(&other), counts(0, 0, 0, true));
    assert_eq!(sync(&[]), counts(0, 0, 0, true));
    assert_eq!(model.row_count(), 0);

    let names = |entries: &[&str]| -> Vec<SharedString> {
        entries.iter().map(|&entry| SharedString::from(entry)).collect()
    };
    let held = ModelRc::new(VecModel::from(names(&["Pair With", "C1"])));
    let sets = |wanted: &[&str]| {
        let mut calls = 0;
        set_options(&held, &names(wanted), |_| calls += 1);
        calls
    };
    assert_eq!(sets(&["Pair With", "C1"]), 0);
    assert_eq!(sets(&["Pair With", "C2"]), 1);
    assert_eq!(sets(&[]), 1);
}

#[test]
fn the_tune_hub_is_released_with_the_window() {
    let names_hub = |names: &[&str]| names.iter().any(|name| name.ends_with("tune_panel HUB"));
    HUB.with_mut(|hub| hub.dirty = false);
    assert!(names_hub(&window_local::registered()));
    assert!(
        !names_hub(&window_local::held()),
        "no window set the handles"
    );
    window_local::release_all();
    assert!(!names_hub(&window_local::registered()));
    assert!(HUB.peek(|hub| hub.dirty), "a fresh hub");
}

#[test]
fn a_sweep_starts_only_when_nothing_is_in_its_way() {
    use Chart::{Due, Fresh};
    use SweepStep::{DropOld, Nothing, Start};
    let rows = [
        ((Fresh, None, false, true, true), Nothing),
        ((Due, Some(true), false, true, true), Nothing),
        ((Due, Some(false), false, true, true), DropOld),
        ((Due, None, true, true, true), Nothing),
        ((Due, None, false, false, true), Nothing),
        ((Due, None, false, true, false), Nothing),
        ((Due, None, false, true, true), Start),
        ((Fresh, Some(false), false, true, true), Nothing),
    ];
    for (row, expected) in rows {
        let (chart, running, refused, settled, may_try) = row;
        assert_eq!(
            sweep_step(chart, running, refused, settled, may_try),
            expected,
            "{row:?}"
        );
    }
}

#[test]
fn the_hub_works_only_while_the_view_can_be_seen() {
    let seen = Place {
        chosen: true,
        active_tab: 0,
        pane_shown: -1,
        panel_open: true,
        inspector_tab: 2,
        collapsed: false,
        panel_tab: 0,
        view_owner: 0,
    };
    let visible = [
        seen,
        Place { view_owner: 1, ..seen },
        Place { pane_shown: 1, ..seen },
        Place {
            pane_shown: 1,
            panel_open: false,
            ..seen
        },
    ];
    for place in visible {
        assert!(tune_visible(place), "{place:?}");
    }
    let hidden = [
        Place { chosen: false, ..seen },
        Place { active_tab: 1, ..seen },
        Place { pane_shown: 0, ..seen },
        Place {
            panel_open: false,
            ..seen
        },
        Place {
            inspector_tab: 4,
            ..seen
        },
        Place {
            collapsed: true,
            ..seen
        },
        Place { panel_tab: 1, ..seen },
        Place { view_owner: 2, ..seen },
        Place { view_owner: 3, ..seen },
    ];
    for place in hidden {
        assert!(!tune_visible(place), "{place:?}");
    }
}

#[test]
fn a_hub_whose_view_is_gone_keeps_its_cache_and_drops_its_run() {
    let basis = Basis::of(&brilliant(), 0, 5);
    let outcome = SweepOutcome {
        tier: 5,
        tier_name: "Pavilion Main".to_owned(),
        current_deg: -41.0,
        requested: 0,
        cancelled: false,
        tilt_average: false,
        rows: Vec::new(),
    };
    let mut hub = Hub::default();
    hub.cache.put(basis.clone(), outcome.clone());
    let (raised, seen) = std::sync::mpsc::channel();
    let job = PolledJob::start("tune-mini-sweep", 1, move |control| {
        while !control.cancelled() {
            std::thread::yield_now();
        }
        let _ = raised.send(());
        outcome
    })
    .expect("the thread starts");
    hub.run = Some((job, basis.clone(), None));

    hub.rest();
    assert!(hub.run.is_none());
    assert_eq!(seen.recv_timeout(Duration::from_secs(60)), Ok(()));
    assert!(hub.cache.get(&basis).is_some());

    hub.rest();
    assert!(hub.run.is_none());
    assert!(hub.cache.get(&basis).is_some());
}

#[test]
fn the_legend_rows_keep_the_editors_ranges_and_shown_flags() {
    let measured = [SweepRow {
        angle_deg: -41.0,
        is_current: true,
        metrics: Some(RowMetrics {
            brilliance_pct: 77.0,
            windowing_pct: 8.0,
            extinction_pct: 5.0,
            fire_index: 1.0,
            scintillation_pct: 20.0,
            yield_pct: None,
            warning_count: 0,
            has_girdle: true,
            active_energy: None,
            budget: None,
            appearance: None,
            ladder: None,
            fire_unpaired_pct: None,
            fire_spread_deg: None,
            rock_difference: None,
            aset: None,
            tilt: None,
        }),
        notes: Vec::new(),
    }];
    let mut visible = Visibility::default();
    assert!(visible.toggle(1));
    let rows = metrics::rows(&measured, visible);
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0].index, 0);
    assert_eq!(rows[0].range_text.as_str(), "Brilliance 77.00 to 77.00 %");
    assert!(rows[0].shown && !rows[1].shown);
}
