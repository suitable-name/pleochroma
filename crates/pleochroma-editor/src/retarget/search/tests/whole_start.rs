//! The second start at the whole change of the critical angle: which run is reported, when no
//! second run happens, that the search runs from both starts, and what the report and the
//! estimate say.

use super::*;
use pleochroma_vault::test_designs::{self, TestDesign};

/// The run from the whole change replaces the first run only when its best option
/// scores better: a lower loss wins, a tie keeps the first run, a run without an option loses,
/// and under the look gate a run that does not keep the look loses.
#[test]
fn the_better_of_the_two_starts_is_reported() {
    let first = ran_with(&[(40.0, false)]);
    assert!(whole_replaces(&first, &ran_with(&[(39.5, false)]), false));
    assert!(
        !whole_replaces(&first, &ran_with(&[(40.0, false)]), false),
        "a tie stays with the first run"
    );
    assert!(
        !whole_replaces(&first, &ran_with(&[(41.0, false)]), false),
        "a worse best option loses"
    );
    assert!(!whole_replaces(&first, &ran_with(&[]), false), "no option");
    assert!(
        whole_replaces(&ran_with(&[]), &ran_with(&[(90.0, false)]), false),
        "any option beats none"
    );
    // The first option of a run is its best: only that one is compared.
    assert!(!whole_replaces(
        &first,
        &ran_with(&[(41.0, false), (10.0, false)]),
        false
    ));

    // Under the look gate the whole run must keep the look as well.
    let keeps = ran_with(&[(40.0, false)]);
    let changes = ran_with(&[(30.0, true)]);
    assert!(!whole_replaces(&keeps, &changes, true));
    assert!(whole_replaces(&keeps, &changes, false));
    assert!(whole_replaces(&keeps, &ran_with(&[(30.0, false)]), true));
}

/// The whole-stage seam: it requests one run from the whole change of the critical angle, with
/// the gate it was given and the first start as the start it left; the whole run takes over the
/// report only when its best option scores better, and its evaluations count either way.
#[test]
fn the_whole_stage_reports_the_whole_run_only_when_it_scores_better() {
    let design = brilliant_at(1.72);
    let plan = build_shift_plan(&design, &target_at(1.55), CrownShift::default(), &[])
        .expect("valid Shift plan");
    assert!(plan.part < 1.0, "the Shift moves only part of the change");
    let settings = quick_without_look();
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("the design solves and closes");
    let (start, _) = choose_start(&inputs, &original, &|| false).expect("not stopped");
    let cancel = AtomicBool::new(false);

    let requested = std::cell::RefCell::new(Vec::new());
    let mut better = |whole: &Start,
                      look: Option<&std::sync::Arc<pleochroma_cut_core::LookBaseline>>,
                      also: Option<&Start>|
     -> Result<Ran, SearchError> {
        assert!(look.is_none(), "without the look there is no gate");
        assert_eq!(also.map(|other| other.point), Some(start.point));
        requested.borrow_mut().push(whole.point);
        Ok(ran_with(&[(30.0, false)]))
    };
    let (ran, replaced, evaluations) = whole_stage(
        &inputs,
        &original,
        &cancel,
        None,
        &start,
        ran_with(&[(40.0, false)]),
        &mut better,
    )
    .expect("the stage works");
    assert!(replaced);
    assert_eq!(requested.into_inner(), vec![StartPoint::Whole]);
    assert_eq!(ran.candidates[0].numbers.score, 30.0);
    assert_eq!(evaluations, 10, "the whole run's evaluations count");

    let mut worse = |_: &Start,
                     _: Option<&std::sync::Arc<pleochroma_cut_core::LookBaseline>>,
                     _: Option<&Start>|
     -> Result<Ran, SearchError> { Ok(ran_with(&[(50.0, false)])) };
    let (ran, replaced, evaluations) = whole_stage(
        &inputs,
        &original,
        &cancel,
        None,
        &start,
        ran_with(&[(40.0, false)]),
        &mut worse,
    )
    .expect("the stage works");
    assert!(!replaced);
    assert_eq!(ran.candidates[0].numbers.score, 40.0);
    assert_eq!(
        evaluations, 10,
        "the refused whole run still spent its evaluations"
    );
}

pub(super) fn quick_without_look() -> SearchSettings {
    SearchSettings {
        keep_look: false,
        ..quick()
    }
}

/// A Shift that is the whole change (`plan.part == 1.0`) has no second start: the
/// search spends exactly the evaluations of one run from the Shift start and reports no whole
/// start.
#[test]
fn a_shift_that_is_the_whole_change_runs_no_second_search() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    assert_eq!(plan.part.to_bits(), 1.0_f64.to_bits(), "the whole change");
    let settings = quick_without_look();
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("the design solves and closes");
    assert!(
        whole_start(&inputs, &original, &|| false)
            .expect("not stopped")
            .is_none(),
        "no second start at a part of 1"
    );
    let (start, _) = choose_start(&inputs, &original, &|| false).expect("not stopped");
    let live = RatedStone::new(&design, &original, &inputs).expect("a measurable stone");
    let ranking = ranking_for(&inputs, &live);
    let single = search_from(
        &inputs,
        &live,
        &start,
        None,
        None,
        RunContext {
            ranking: &ranking,
            cancel: &AtomicBool::new(false),
        },
        &|_, _| {},
    )
    .expect("the run works");

    let report = run(&design, &plan, &settings).expect("the search runs");
    assert!(!report.whole_start());
    assert_ne!(report.start, StartPoint::Whole);
    assert_eq!(report.evaluations, single.evaluations);
}

/// A template design moved to a material with a clearly higher critical angle (a part
/// under 1) is searched from the Shift start and from the whole change; the report is the
/// better of the two runs and counts the evaluations of both.
#[test]
fn the_search_also_starts_from_the_whole_change() {
    let design = brilliant_at(1.72);
    let plan = build_shift_plan(&design, &target_at(1.55), CrownShift::default(), &[])
        .expect("valid Shift plan");
    assert!(plan.part < 1.0, "the Shift moves only part of the change");
    let settings = quick_without_look();
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("the design solves and closes");
    let (start, _) = choose_start(&inputs, &original, &|| false).expect("not stopped");
    let whole = whole_start(&inputs, &original, &|| false)
        .expect("not stopped")
        .expect("the whole change of this move is a valid start");
    assert_eq!(whole.point, StartPoint::Whole);
    assert!(
        whole.fraction > 1.0 || whole.fraction.is_infinite(),
        "{}",
        whole.fraction
    );

    let cancel = AtomicBool::new(false);
    let live = RatedStone::new(&design, &original, &inputs).expect("a measurable stone");
    let ranking = ranking_for(&inputs, &live);
    let context = RunContext {
        ranking: &ranking,
        cancel: &cancel,
    };
    let from_shift = search_from(&inputs, &live, &start, None, None, context, &|_, _| {})
        .expect("the run from the Shift start works");
    let from_whole = search_from(
        &inputs,
        &live,
        &whole,
        None,
        Some(&start),
        context,
        &|_, _| {},
    )
    .expect("the run from the whole change works");

    let report = run(&design, &plan, &settings).expect("the search runs");
    assert_eq!(
        report.evaluations,
        from_shift.evaluations + from_whole.evaluations,
        "both runs are counted"
    );
    assert_eq!(report.whole_start(), report.start == StartPoint::Whole);
    let best = report.best().expect("an option").numbers.score;
    for (name, ran) in [("Shift", &from_shift), ("whole", &from_whole)] {
        if let Some(other) = ran.candidates.first() {
            assert!(
                best <= other.numbers.score,
                "the report ({best}) is no worse than the run from the {name} start ({})",
                other.numbers.score
            );
        }
    }
    if report.whole_start() {
        let first = from_shift.candidates.first().map(|c| c.numbers.score);
        assert!(
            first.is_none_or(|first| best < first),
            "the whole run is reported only when it scores better: {best} against {first:?}"
        );
    }
}

/// The search calls `on_progress` with one count over all its runs: the second run continues
/// the count of the first instead of starting again from zero, and the total stays within the
/// budget the estimate names.
#[test]
fn the_progress_count_never_falls_back_and_stays_within_the_budget() {
    let design = brilliant_at(1.72);
    let plan = build_shift_plan(&design, &target_at(1.55), CrownShift::default(), &[])
        .expect("valid Shift plan");
    assert!(plan.part < 1.0, "the Shift moves only part of the change");
    let settings = quick_without_look();
    let inputs = inputs(&design, &plan, &settings);
    let counts = std::cell::RefCell::new(Vec::new());
    let report = run_search(&inputs, &AtomicBool::new(false), &|count, _| {
        counts.borrow_mut().push(count);
    })
    .expect("the search runs");
    let counts = counts.into_inner();
    assert!(!counts.is_empty(), "the search reports its progress");
    assert!(
        counts.windows(2).all(|pair| pair[0] <= pair[1]),
        "the count never falls back: {counts:?}"
    );
    assert_eq!(
        counts.last().copied(),
        Some(report.evaluations),
        "the last count is the evaluations spent: {counts:?}"
    );
    let budget = settings.search_budget(report.free_tiers, plan.part);
    assert!(
        report.evaluations <= budget.most_steps(),
        "{} evaluations against a budget of {budget:?}",
        report.evaluations
    );
}

/// The report says where the options come from when the whole change won, and the
/// estimate counts one more run for a Shift that is only part of the change.
#[test]
fn the_report_and_the_estimate_name_the_second_start() {
    let mut report = bare_report(StartPoint::Whole, 3);
    assert!(report.whole_start());
    report.shift_validity = RetargetValidity {
        status: ValidityStatus::Valid,
        reasons: Vec::new(),
        ..RetargetValidity::unchecked(&InvalidReason::GirdleGone)
    };
    let notes = report.notes();
    assert!(
        notes[0].contains("whole change of the critical angle"),
        "{notes:?}"
    );
    assert!(!report.shift_changes_nothing());

    let settings = SearchSettings::default();
    let one = settings.total_steps(5);
    let without_look = SearchSettings {
        keep_look: false,
        ..SearchSettings::default()
    };
    assert_eq!(
        without_look.search_budget(5, 1.0),
        SearchBudget {
            per_run: one,
            runs: 1,
        }
    );
    assert_eq!(without_look.search_budget(5, 0.4).runs, 2);
    assert_eq!(without_look.search_budget(5, 0.0).runs, 2);
    assert_eq!(settings.search_budget(5, 1.0).runs, 3);
    assert_eq!(settings.search_budget(5, 0.4).runs, 4);
    assert_eq!(settings.search_budget(5, 0.0).runs, 4);
    assert_eq!(settings.search_budget(5, 0.4).most_steps(), 4 * one);
}

/// The library design `design` as a stone cut in a material of index 2.417, or `None` (with a
/// reported skip) when the library lacks it or its text does not read.
fn library_stone(design: TestDesign) -> Option<Design> {
    let text = test_designs::asc(design)?;
    let schedule = match pleochroma_formats::asc::parse_asc(&text) {
        Ok(schedule) => schedule,
        Err(error) => {
            test_designs::report_skip(&format!("{} does not read ({error})", design.name()));
            return None;
        }
    };
    let mut stone =
        Design::from_asc_schedule_with_meets(PreformSpec::block(2.0, 1.0, 2.0), &schedule);
    stone.material = selection_at(2.417);
    Some(stone)
}

/// Keep the original diamond-to-quartz change and try the default
/// crown first. A whole change this large can fail the geometry gate for
/// every row of a small library, so also try the editor's crown controls.
/// Only a strict win against a scored Shift option proves the comparison.
#[test]
fn a_library_row_where_the_whole_change_starts_scores_better_than_the_shift_only_run() {
    if test_designs::library_path().is_none() {
        test_designs::report_skip(
            "a_library_row_where_the_whole_change_starts_scores_better_than_the_shift_only_run: \
             the design library is missing",
        );
        return;
    }
    let settings = quick_without_look();
    // The meet-preserving projection refuses the whole change of almost every library row at
    // 1.54. At 2.0 the Octahedron's whole start wins on the merits (53.62 against 57.10).
    let target = target_at(2.0);
    let stones: Vec<_> = TestDesign::ALL
        .into_iter()
        .filter(|design| *design != TestDesign::OctabarXGcs)
        .take(20)
        .filter_map(|design| library_stone(design).map(|stone| (design.name(), stone)))
        .collect();
    assert!(
        !stones.is_empty(),
        "the comparison needs an ASC library design"
    );
    let mut walked = Vec::new();
    for crown in [
        CrownShift::default(),
        CrownShift::fixed(),
        SAPPHIRE_CROWN,
        EMERALD_CROWN,
    ] {
        for (name, stone) in &stones {
            let plan = build_shift_plan(stone, &target, crown, &[]).expect("valid Shift plan");
            let inputs = inputs(stone, &plan, &settings);
            match compare_library_starts(&inputs) {
                Ok((first, second)) if second < first => return,
                outcome => walked.push(format!(
                    "{name}: {crown:?}, part {}, {outcome:?}",
                    plan.part
                )),
            }
        }
    }
    panic!("no strict Whole winner in the ASC library: {walked:?}");
}

/// Preflight the two stones before paying for the optical searches.
/// When both starts exist, check the selection and exact score against
/// separate runs, including ties and runs that did not offer an option.
fn compare_library_starts(inputs: &SearchInputs<'_>) -> Result<(f32, f32), String> {
    let original = analyze(inputs.design, true).map_err(|why| why.message())?;
    let whole = whole_start(inputs, &original, &|| false)
        .expect("not stopped")
        .ok_or("no distinct valid whole start")?;
    let (start, _) = choose_start(inputs, &original, &|| false).expect("not stopped");
    let cancel = AtomicBool::new(false);
    let live = RatedStone::new(inputs.design, &original, inputs).map_err(|why| why.message())?;
    let ranking = ranking_for(inputs, &live);
    let context = RunContext {
        ranking: &ranking,
        cancel: &cancel,
    };
    let shift = search_from(inputs, &live, &start, None, None, context, &|_, _| {})
        .expect("the Shift run works");
    let second = search_from(
        inputs,
        &live,
        &whole,
        None,
        Some(&start),
        context,
        &|_, _| {},
    )
    .expect("the whole run works");
    let report = run_search(inputs, &cancel, &|_, _| {}).expect("both starts run");
    assert_eq!(report.evaluations, shift.evaluations + second.evaluations);
    let first = shift.candidates.first().map(|c| c.numbers.score);
    let other = second.candidates.first().map(|c| c.numbers.score);
    let wins = other.is_some_and(|score| first.is_none_or(|old| score < old));
    let winner = if wins { StartPoint::Whole } else { start.point };
    assert_eq!(report.start, winner);
    let expected = if wins { &second } else { &shift };
    assert_eq!(report.candidates, expected.candidates);
    assert_eq!(
        report.best().map(|c| c.numbers.score.to_bits()),
        first
            .into_iter()
            .chain(other)
            .min_by(f32::total_cmp)
            .map(f32::to_bits)
    );
    first
        .zip(other)
        .ok_or_else(|| format!("Shift {first:?}, whole {other:?}"))
}
