//! Verify selected paths, full-score chains, seed accounting and utility arithmetic.

use pleochroma::{cast::f64_to_f32, observation::ObservationStatus};

use super::{Fixture, detector_review::excess};
use crate::explore::{
    Cost, ExploreResult, GuardedFigure, MoveFamily, Path, PathId, ScoredOn, SenseInputs, WeaknessKind,
    utility::{free_band, scale},
};

type Step = (MoveFamily, usize, &'static [&'static str]);
type ChosenPath = (WeaknessKind, &'static [Step]);

fn expected(fixture: Fixture) -> &'static [ChosenPath] {
    use MoveFamily::{Culet, Pavilion, Remove};
    use WeaknessKind::{Cuttability, OneNoteCenter};
    const FIRST: Step = (Culet, 0, &["P4", "P1", "P2"]);
    match fixture {
        Fixture::Pentalume | Fixture::StepEmerald | Fixture::StepSapphire => &[],
        Fixture::RoundBrilliant => &[(Cuttability, &[(Remove, 0, &["Culet"])])],
        Fixture::FloatingTier => &[
            (OneNoteCenter, &[FIRST]),
            (OneNoteCenter, &[(Pavilion, 0, &["P1", "P2", "P3"])]),
        ],
        Fixture::FloatingTierSteps => &[
            (OneNoteCenter, &[FIRST, (Remove, 0, &["P3"])]),
            (OneNoteCenter, &[FIRST, (Remove, 1, &["C3"])]),
        ],
    }
}

pub(super) fn check_report(fixture: Fixture, run: &ExploreResult) {
    let label = fixture.name();
    assert_eq!(run.observations.base, ObservationStatus::Measured, "{label}");
    assert_eq!(run.scored_on, ScoredOn::ThisComputer, "{label}");
    assert!(!run.stopped_early, "{label}");
    assert_eq!(run.tilt_rating_range_deg, 30, "{label}");
    let selected = expected(fixture);
    assert_eq!(run.paths.len(), selected.len(), "{label}: path count");
    for (index, (path, &(target, steps))) in run.paths.iter().zip(selected).enumerate() {
        assert_eq!(path.id, PathId(u32::try_from(index).expect("fixture path ID")), "{label}");
        assert_eq!(path.parent, None, "{label}");
        assert_eq!(path.addresses, target, "{label}");
        assert_eq!(path.steps.len(), steps.len(), "{label}");
        assert_eq!(path.chain.len(), steps.len(), "{label}");
        for ((step, params), &(family, ordinal, codes)) in path.steps.iter().zip(&path.chain).zip(steps) {
            assert_eq!(step.family, family, "{label}");
            assert_eq!(step.params.family, family, "{label}");
            assert_eq!(step.params.ordinal, ordinal, "{label}");
            assert_eq!(step.params.tier_codes.as_slice(), codes, "{label}");
            assert_eq!(&step.params, params, "{label}");
            assert!(step.full_figures && step.figures.is_some(), "{label}");
        }
        let last = path.steps.last().expect("each selected path has its last move");
        assert_eq!(last.family, path.family, "{label}");
        assert_eq!(last.params, path.params, "{label}");
        assert_eq!(last.design, path.design, "{label}");
        assert_eq!(last.figures.as_ref(), Some(&path.figures), "{label}");
        assert_eq!(last.utility.to_bits(), path.utility.to_bits(), "{label}");
        assert_eq!(path.base_figures, run.base.figures, "{label}");
    }
    check_counts(run, label);
}

fn check_counts(run: &ExploreResult, label: &str) {
    assert_eq!(run.tried.families.len(), 12, "{label}");
    for (counts, family) in run.tried.families.iter().zip(MoveFamily::ALL) {
        assert_eq!(counts.family, family, "{label}");
        assert_eq!(
            counts.shown,
            run.paths.iter().filter(|path| path.family == family).count(),
            "{label}: {family:?} paths shown"
        );
        let failures: usize = counts.gate_failures.values().sum();
        assert_eq!(
            counts.seeds,
            failures + counts.too_sensitive + counts.same_as_earlier + counts.shown + counts.worse,
            "{label}: {family:?} seed disposition"
        );
        if counts.not_tried.is_some() {
            assert_eq!(counts.seeds, 0, "{label}: {family:?} was skipped");
        }
    }
    let mut measured = 0;
    for batch in &run.observations.finalist_batches {
        assert_eq!(batch.scored_on, ScoredOn::ThisComputer, "{label}");
        measured += batch.statuses.iter().filter(|&&s| s == ObservationStatus::Measured).count();
    }
    assert!(measured >= run.paths.len(), "{label}: selected paths need measured finalists");
}

pub(super) fn check_score(
    path: &Path,
    before: &SenseInputs,
    after: &SenseInputs,
    fired: &[WeaknessKind],
    label: &str,
) {
    let (utility, costs) = score(before, after, path.addresses, fired);
    assert_eq!(path.utility.to_bits(), utility.to_bits(), "{label}: utility");
    assert_eq!(path.costs, costs, "{label}: itemized costs");
}

pub(super) fn check_chain_score(
    before: &SenseInputs,
    after: &SenseInputs,
    fired: &[WeaknessKind],
    label: &str,
    utility: f32,
) -> WeaknessKind {
    let best = fired.iter().copied().map(|kind| (kind, score(before, after, kind, fired).0))
        .reduce(|first, next| if next.1 > first.1 { next } else { first })
        .expect("a multi-step fixture fired at least one root detector");
    assert_eq!(utility.to_bits(), best.1.to_bits(), "{label}: full chain utility");
    best.0
}

fn score(
    base: &SenseInputs,
    candidate: &SenseInputs,
    target: WeaknessKind,
    fired: &[WeaknessKind],
) -> (f32, Vec<Cost>) {
    assert_ne!(target, WeaknessKind::ViewerReflection, "none of the scored fixture targets is S1");
    let primary = |kind, inputs: &SenseInputs| excess(kind, inputs, &inputs.figures.pattern);
    let shifted = |kind, inputs: &SenseInputs| excess(kind, inputs, &inputs.figures.pattern_second_grid);
    let readings = |kind| [
        (primary(kind, base), primary(kind, candidate)),
        (shifted(kind, base), shifted(kind, candidate)),
    ];
    let gain = readings(target).map(|(before, after)| {
        if before > after {
            (before - after) / before.max(1.0)
        } else {
            before.min(1.0) - after.min(1.0)
        }
    }).into_iter().fold(f32::INFINITY, f32::min);
    let before = &base.figures;
    let after = &candidate.figures;
    let before_yield = before.shape.volumetric_yield.expect("base finished/rough volume ratio");
    let after_yield = after.shape.volumetric_yield.expect("path finished/rough volume ratio");
    let worsening = [
        (GuardedFigure::TableUpBrilliance, before.table_up.brilliance_pct - after.table_up.brilliance_pct),
        (GuardedFigure::TableUpWindowing, after.table_up.windowing_pct - before.table_up.windowing_pct),
        (GuardedFigure::RatedTiltBrilliance, before.tilt_means.brilliance - after.tilt_means.brilliance),
        (GuardedFigure::RatedTiltWindowing, after.tilt_means.windowing - before.tilt_means.windowing),
        (GuardedFigure::Yield, f64_to_f32(100.0 * (before_yield - after_yield) / before_yield)),
        (GuardedFigure::FacetCount, after.shape.facet_count as f32 - before.shape.facet_count as f32),
    ];
    let others = fired.iter().copied().filter(|&kind| kind != target).map(|kind| {
        let [first, second] = readings(kind).map(|(before, after)| after.min(1.0) - before.min(1.0));
        (GuardedFigure::OtherWeakness(kind), first.max(second))
    });
    let costs: Vec<_> = worsening.into_iter().chain(others)
        .filter(|&(_, worsening)| worsening > 0.0)
        .map(|(figure, worsening)| Cost {
            figure,
            worsening,
            cost: (worsening - free_band(figure)).max(0.0) / scale(figure),
        }).collect();
    let spent: f32 = costs.iter().map(|cost| cost.cost).sum();
    (gain - spent, costs)
}
