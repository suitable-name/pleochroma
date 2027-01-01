//! Set as Baseline and Compare to Baseline through their handlers, the measuring and landing of a
//! comparison, the shared-cache filter both read through, and the guard of the Retarget
//! original's background solve.

use super::super::tests::closed_bipyramid;
use super::{
    Compared, ComparedData, RETARGET_ORIGINAL, baseline_clone, baseline_marker,
    compare_request::{BASELINE_REPLACED_TEXT, CompareRequest, DESIGN_MOVED_TEXT},
    current_cached_masts, fill_original_masts, hold_original_before_retarget, install_baseline,
    land_comparison, measure, setup_snapshot_callbacks, snapshot_for_compare,
};
use crate::{
    EditorModel, RetargetModel,
    gui::{
        background::{Lost, Question},
        editor::{baseline, callbacks::test_window::TestWindow},
        solid_preview::preview_state::{LastSolved, SolidLastSolved},
    },
};
use pleochroma::geometry::meet_solver::{SolveStrategy, SolvedTier};
use pleochroma_cut_core::{ConstraintTier, Design, Edit, PreformSpec, ScheduleMeta};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use pleochroma_editor::snapshot::{
    DesignSnapshot, NO_BASELINE, SnapshotOrigin, snapshot_summary,
};
use slint::{ComponentHandle, Model};
use std::sync::{Arc, Mutex};

fn masts(count: usize) -> Vec<SolvedTier> {
    (0..count)
        .map(|index| SolvedTier {
            mast: index as f64,
            strategy: SolveStrategy::DependencyOrder,
            detail: String::new(),
        })
        .collect()
}

fn cache_of(generation: u64, count: usize) -> SolidLastSolved {
    Arc::new(Mutex::new(Some(LastSolved::without_design(
        generation,
        masts(count),
    ))))
}

fn round_brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

fn held(design: Design, label: &str) -> DesignSnapshot {
    DesignSnapshot {
        design,
        solved: None,
        label: label.to_owned(),
        origin: SnapshotOrigin::Taken,
    }
}

fn wired_window(design: Design) -> TestWindow {
    let window = TestWindow::on(design);
    setup_snapshot_callbacks(
        &window.ui,
        &window.state,
        &window.render_ctx,
        &window.solid_last_solved,
    );
    window
}

/// The press stores the design at once, with the cached masts or without any, and asks for no
/// solve; a design opened afterwards replaces it and nothing late puts it back.
#[test]
fn set_baseline_holds_the_design_at_the_press() {
    on_ui_thread(|| {
        let window = wired_window(round_brilliant());
        baseline::setup_baseline(&window.ui, &window.state, &window.render_ctx);
        let editor = window.ui.global::<EditorModel>();
        let (design, generation) = {
            let state = window.state.borrow();
            (state.design.clone(), state.current_generation())
        };
        let tiers = design.tiers.len();

        editor.invoke_snapshot_design();
        let (_, stored) = baseline_clone().expect("held at the press");
        assert_eq!(format!("{:?}", stored.design), format!("{design:?}"));
        assert!(stored.solved.is_none());
        assert!(editor.get_has_snapshot());
        assert_eq!(window.message().1, "success");
        baseline::on_solved(&std::sync::Arc::new(design), &masts(tiers), generation);
        let filled = baseline_clone().and_then(|(_, held)| held.solved);
        assert_eq!(filled.map(|masts| masts.len()), Some(tiers));

        *window.solid_last_solved.lock().unwrap() =
            Some(LastSolved::without_design(generation, masts(tiers)));
        editor.invoke_snapshot_design();
        let cached = baseline_clone().and_then(|(_, held)| held.solved);
        assert_eq!(cached.map(|masts| masts.len()), Some(tiers));

        window.answer_settle(2);
        let epoch = baseline_marker().0;
        editor.invoke_snapshot_design();
        assert_eq!(baseline_marker().0, epoch);

        window.answer_settle(0);
        window
            .state
            .borrow_mut()
            .apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(6.0),
            })
            .expect("the edit applies");
        install_baseline(held(closed_bipyramid(), "Opened"));
        pump(5000);
        let (shown, _) = snapshot_for_compare().expect("a Baseline is held");
        assert_eq!(format!("{shown:?}"), format!("{:?}", closed_bipyramid()));
    });
}

/// The two early returns of the Compare handler: a refused typed text, and no Baseline.
#[test]
fn compare_without_a_baseline_says_so() {
    on_ui_thread(|| {
        let window = wired_window(round_brilliant());
        let editor = window.ui.global::<EditorModel>();
        let retarget = window.ui.global::<RetargetModel>();

        window.answer_settle(2);
        editor.invoke_compare_to_snapshot();
        assert_eq!(window.message().0, "");
        assert!(!retarget.get_compare_open());

        window.answer_settle(0);
        editor.invoke_compare_to_snapshot();
        assert_eq!(window.message().0, NO_BASELINE);
        assert!(!retarget.get_compare_open());
    });
}

/// The closed bipyramid and the same stone with its second tier at -44 degrees.
fn bipyramid_pair() -> (Design, Design) {
    let before = closed_bipyramid();
    let mut after = before.clone();
    after.tiers[1].angle_deg = -44.0;
    (before, after)
}

fn compared_data(design_masts: bool) -> ComparedData {
    let (before, after) = bipyramid_pair();
    let masts_before = before.solve().expect("the bipyramid solves");
    let masts_after = after.solve().expect("the changed bipyramid solves");
    let mut baseline = held(before, "Start");
    baseline.solved = Some(masts_before);
    ComparedData {
        baseline,
        design: Arc::new(after),
        design_masts: design_masts.then_some(masts_after),
        custom: Arc::default(),
    }
}

/// The rows and the sentence come from the data alone, so a worker can produce them.
#[test]
fn the_comparison_is_measured_without_a_window() {
    let data = compared_data(true);
    let (before, after) = bipyramid_pair();
    let expected = snapshot_summary(
        &before,
        data.baseline.solved.as_deref(),
        &after,
        data.design_masts.as_deref(),
        &[],
    );
    let compared = std::thread::spawn(move || measure(&data))
        .join()
        .expect("the measuring ends");
    assert_eq!(compared.rows.len(), 2);
    assert_eq!(compared.rows[1].status.label(), "Changed");
    assert_eq!(compared.sentence, expected);
    assert!(!compared.sentence.starts_with("No optical comparison"));

    let data = compared_data(false);
    let compared = std::thread::spawn(move || measure(&data))
        .join()
        .expect("the measuring ends");
    assert_eq!(
        compared.sentence,
        "No optical comparison: one of the two designs does not close into a stone, or its \
         material cannot be rated."
    );
}

/// A question about the window's design and the Baseline "Start" of `epoch`, asked now.
fn question_of(
    window: &TestWindow,
    asked: &Question,
    epoch: u64,
) -> std::rc::Rc<super::compare_request::CompareQuestion> {
    let state = window.state.borrow();
    CompareRequest::new(
        asked.ask(),
        epoch,
        &state,
        "Now".to_owned(),
        held(state.design.clone(), "Start"),
        None,
        None,
    )
    .into_parts(Arc::default())
    .0
}

fn good_answer() -> Compared {
    Compared {
        rows: measure(&compared_data(true)).rows,
        sentence: "S.".to_owned(),
    }
}

/// A lost answer is told; a wanted one opens the panel with its rows and its sentence at once.
#[test]
fn a_comparison_opens_with_rows_and_sentence_at_once() {
    on_ui_thread(|| {
        let window = TestWindow::on(round_brilliant());
        let retarget = window.ui.global::<RetargetModel>();
        let asked = Question::default();
        let question = question_of(&window, &asked, baseline_marker().0);

        land_comparison(&window.ui, &question, Err(Lost::Panicked));
        assert!(!retarget.get_compare_open());
        assert_eq!(
            window.message(),
            (
                "The comparison with the Baseline could not be worked out: the work stopped \
                 because of an internal error."
                    .to_owned(),
                "error".to_owned()
            )
        );

        let answer = good_answer();
        let rows = answer.rows.len();
        land_comparison(&window.ui, &question, Ok(answer));
        assert!(retarget.get_compare_open());
        assert_eq!(retarget.get_compare_rows().row_count(), rows);
        assert_eq!(
            retarget.get_compare_label(),
            "\"Start\" vs. current (\"Now\")\nS."
        );
    });
}

/// The answer of a newer press, a moved design or a replaced Baseline leaves the panel closed.
#[test]
fn a_comparison_that_is_not_wanted_any_more_stays_closed() {
    on_ui_thread(|| {
        let window = TestWindow::on(round_brilliant());
        let retarget = window.ui.global::<RetargetModel>();

        let asked = Question::default();
        let question = question_of(&window, &asked, baseline_marker().0);
        let _newer = asked.ask();
        land_comparison(&window.ui, &question, Ok(good_answer()));
        assert!(!retarget.get_compare_open());
        assert_eq!(window.message().0, "");

        let asked = Question::default();
        let question = question_of(&window, &asked, baseline_marker().0);
        window
            .state
            .borrow_mut()
            .apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(6.0),
            })
            .expect("the edit applies");
        land_comparison(&window.ui, &question, Ok(good_answer()));
        assert!(!retarget.get_compare_open());
        assert_eq!(
            window.message(),
            (DESIGN_MOVED_TEXT.to_owned(), "info".to_owned())
        );

        let asked = Question::default();
        let question = question_of(&window, &asked, baseline_marker().0);
        install_baseline(held(closed_bipyramid(), "Other"));
        land_comparison(&window.ui, &question, Ok(good_answer()));
        assert!(!retarget.get_compare_open());
        assert_eq!(
            window.message(),
            (BASELINE_REPLACED_TEXT.to_owned(), "info".to_owned())
        );
    });
}

fn guided_request(window: &TestWindow, asked: &Question) -> CompareRequest {
    use crate::gui::editor::guide::{claim_guide_compare, guide_compare_press};

    let baseline = held(closed_bipyramid(), "Original");
    let epoch = install_baseline(baseline.clone());
    guide_compare_press(&window.ui, || {
        let guide = claim_guide_compare(&window.ui).expect("the guide dispatched Compare");
        assert!(claim_guide_compare(&window.ui).is_none());
        CompareRequest::new(
            asked.ask(),
            epoch,
            &window.state.borrow(),
            "Now".to_owned(),
            baseline,
            None,
            Some(guide),
        )
    })
}

fn assert_guide_keeps_waiting(ui: &crate::MainWindow) {
    crate::gui::editor::guide::advance_compare_wait(ui);
    let guide = ui.global::<crate::GuideModel>();
    assert!(guide.get_perform_busy());
    assert!(!guide.get_perform_failed());
    assert!(!guide.get_step_done());
}

#[test]
fn the_guide_waits_for_its_masts_and_measurement_past_the_tick_limit() {
    use super::compare_request::{Missing, Step};
    use crate::gui::editor::guide::advance_compare_wait;
    use pleochroma_editor::guide::solving_events::COMPARE_OPENED;

    on_ui_thread(|| {
        let window = TestWindow::on(round_brilliant());
        let guide = window.ui.global::<crate::GuideModel>();
        let weak = window.ui.as_weak();
        guide.on_event(move |name| {
            assert_eq!(name.as_str(), COMPARE_OPENED);
            let owner = weak.upgrade().expect("Compare reported to the original window");
            let guide = owner.global::<crate::GuideModel>();
            guide.invoke_notify(guide.get_current().completion);
        });
        let asked = Question::default();
        let mut request = guided_request(&window, &asked);
        let epoch = request.epoch();
        let Step::Solve(before @ Missing::Baseline(_)) = request.step(epoch) else {
            panic!("the Baseline still needs masts");
        };
        assert_guide_keeps_waiting(&window.ui);
        assert!(request.land(&before, Ok(masts(closed_bipyramid().tiers.len()))).is_ok());
        let Step::Solve(after @ Missing::Design(_)) = request.step(epoch) else {
            panic!("the current stone still needs masts");
        };
        assert_guide_keeps_waiting(&window.ui);
        assert!(request.land(&after, Ok(masts(round_brilliant().tiers.len()))).is_ok());
        assert!(matches!(request.step(epoch), Step::Show));

        let (question, _) = request.into_parts(Arc::default());
        assert_guide_keeps_waiting(&window.ui);
        let retarget = window.ui.global::<RetargetModel>();
        assert!(!retarget.get_compare_open());
        land_comparison(&window.ui, &question, Ok(good_answer()));
        drop(question);
        assert!(retarget.get_compare_open());
        assert!(guide.get_step_done());
        advance_compare_wait(&window.ui);
        assert!(!guide.get_perform_busy());
        assert!(!guide.get_perform_failed());
    });
}

#[test]
fn a_refused_or_dropped_guide_comparison_ends_the_wait() {
    use crate::gui::editor::guide::{advance_compare_wait, guide_compare_cancel};

    on_ui_thread(|| {
        let window = TestWindow::on(round_brilliant());
        let guide = window.ui.global::<crate::GuideModel>();
        let retarget = window.ui.global::<RetargetModel>();
        let asked = Question::default();

        let (question, _) = guided_request(&window, &asked).into_parts(Arc::default());
        assert_guide_keeps_waiting(&window.ui);
        land_comparison(&window.ui, &question, Err(Lost::NotStarted("refused".to_owned())));
        drop(question);
        assert_eq!(window.message().1, "error");
        advance_compare_wait(&window.ui);
        assert!(guide.get_perform_failed());
        assert!(!retarget.get_compare_open());

        let request = guided_request(&window, &asked);
        assert_guide_keeps_waiting(&window.ui);
        drop(request);
        advance_compare_wait(&window.ui);
        assert!(guide.get_perform_failed());
        assert!(!guide.get_perform_busy());
        assert!(!retarget.get_compare_open());
        guide_compare_cancel(&window.ui);
    });
}

#[test]
fn another_window_or_press_cannot_adopt_a_departed_guides_comparison() {
    use crate::gui::editor::guide::{advance_compare_wait, guide_compare_cancel, guide_compare_press};

    on_ui_thread(|| {
        let window = TestWindow::on(round_brilliant());
        let other = TestWindow::on(round_brilliant());
        let asked = Question::default();
        let (question, _) = guided_request(&window, &asked).into_parts(Arc::default());
        assert_guide_keeps_waiting(&window.ui);
        land_comparison(&other.ui, &question, Ok(good_answer()));
        assert!(!other.ui.global::<RetargetModel>().get_compare_open());
        guide_compare_cancel(&window.ui);
        guide_compare_press(&window.ui, || ());
        land_comparison(&window.ui, &question, Ok(good_answer()));
        assert!(!window.ui.global::<RetargetModel>().get_compare_open());
        assert!(!question.guide_is_waiting(&window.ui, baseline_marker().0));
        advance_compare_wait(&window.ui);
        let guide = window.ui.global::<crate::GuideModel>();
        assert!(guide.get_perform_failed());
        assert!(!guide.get_step_done());
        guide_compare_cancel(&window.ui);
    });
}

#[test]
fn a_guide_comparison_waits_only_for_the_original_press_baseline_and_design() {
    use crate::gui::editor::guide::{advance_compare_wait, guide_compare_cancel};

    on_ui_thread(|| {
        let window = TestWindow::on(round_brilliant());
        let asked = Question::default();
        let guide = window.ui.global::<crate::GuideModel>();

        let (press, _) = guided_request(&window, &asked).into_parts(Arc::default());
        assert_guide_keeps_waiting(&window.ui);
        let unrelated = question_of(&window, &asked, baseline_marker().0);
        advance_compare_wait(&window.ui);
        assert!(guide.get_perform_failed());
        assert!(!press.guide_is_waiting(&window.ui, baseline_marker().0));
        assert!(!unrelated.guide_is_waiting(&window.ui, baseline_marker().0));

        let (baseline, _) = guided_request(&window, &asked).into_parts(Arc::default());
        assert_guide_keeps_waiting(&window.ui);
        install_baseline(held(round_brilliant(), "Replaced"));
        advance_compare_wait(&window.ui);
        assert!(guide.get_perform_failed());
        assert!(!baseline.guide_is_waiting(&window.ui, baseline_marker().0));

        let (design, _) = guided_request(&window, &asked).into_parts(Arc::default());
        let kept = window.state.borrow().current_design_id();
        assert_guide_keeps_waiting(&window.ui);
        window.state.borrow_mut().apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(6.0),
        }).expect("the current design changes");
        advance_compare_wait(&window.ui);
        assert!(guide.get_perform_failed());
        assert!(!design.guide_is_waiting(&window.ui, baseline_marker().0));
        assert!(window.state.borrow_mut().undo().expect("Undo succeeds").is_some());
        assert_eq!(window.state.borrow().current_design_id(), kept);
        assert_eq!(design.standing(baseline_marker().0), super::compare_request::Standing::Wanted);
        assert!(!design.guide_is_waiting(&window.ui, baseline_marker().0));
        land_comparison(&window.ui, &design, Ok(good_answer()));
        assert!(!window.ui.global::<RetargetModel>().get_compare_open());
        assert!(guide.get_perform_failed());
        assert!(!guide.get_step_done());
        guide_compare_cancel(&window.ui);
    });
}

/// The original's epoch belongs to the thread that holds the original: an original held on
/// another thread does not stop this thread's masts from arriving. It fails when the epoch is
/// one counter of the whole process.
#[test]
fn an_original_held_on_another_thread_leaves_this_one_current() {
    let design = || {
        Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        )
    };
    let epoch = hold_original_before_retarget(design(), None, "Start");
    std::thread::scope(|scope| {
        scope.spawn(|| {
            hold_original_before_retarget(design(), None, "Other");
        });
    });
    fill_original_masts(epoch, Some(masts(design().tiers.len())));
    let filled = RETARGET_ORIGINAL.with(|cell| {
        cell
            .as_ref()
            .is_some_and(|held| held.solved.is_some())
    });
    assert!(filled);
}

/// Set as Baseline and Compare take the shared cache only when its
/// generation is the design's now and it has one mast per tier; an older generation, a
/// different tier count or an empty cache falls through to the background solve.
#[test]
fn the_baseline_cache_answers_only_for_the_current_generation_and_tier_count() {
    let cache = cache_of(7, 5);
    let hit = current_cached_masts(&cache, 7, 5).expect("the current solve answers");
    assert_eq!(hit.len(), 5);
    assert!((hit[3].mast - 3.0).abs() < f64::EPSILON);
    assert!(current_cached_masts(&cache, 8, 5).is_none(), "edited since");
    assert!(
        current_cached_masts(&cache, 6, 5).is_none(),
        "ahead of the cache"
    );
    assert!(
        current_cached_masts(&cache, 7, 4).is_none(),
        "tier count moved"
    );
    assert!(
        current_cached_masts(&cache, 7, 6).is_none(),
        "tier count moved"
    );
    let empty: SolidLastSolved = Arc::new(Mutex::new(None));
    assert!(current_cached_masts(&empty, 7, 5).is_none());
}

#[test]
fn request_numbers_move_on_and_never_start_again() {
    let baseline = super::SNAPSHOT_EPOCH.get();
    let original = super::ORIGINAL_EPOCH.get();
    super::release_window_state();
    crate::gui::window_local::release_all();
    assert!(super::SNAPSHOT_EPOCH.get() > baseline);
    assert!(super::ORIGINAL_EPOCH.get() > original);
}
