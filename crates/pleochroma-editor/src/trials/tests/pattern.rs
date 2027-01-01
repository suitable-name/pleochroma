//! Measuring a trial's pattern: a stone that does not close or a mast list that does not match
//! the design gives no figures; the trial is traced before the Baseline.

use crate::{
    material_lookup::{EditorMaterialLookup, resolve_stone_material},
    trials::{
        BaselinePattern, NO_STONE_PATTERN_TEXT, NoPattern, RESCORE_FIRST_TEXT, TrialDraft,
        TrialList, TrialOrigin, at_own_width, measure_pattern, measured_pattern, pattern::finished,
        pattern_subject, trial_key,
    },
};
use pleochroma::{color::metrics::PatternFigures, optics::materials::GemMaterial};
use pleochroma_cut_core::{
    ConstraintTier, Design, MaterialSelection, PreformSpec, ScheduleMeta, StoneRenderEffects,
    material::pattern::{PatternAxis, TemplateId, template},
};

/// "Measure the Pattern" traces the stone the trial's figures describe: a trial filed under
/// the axis of the design now is traced in it, one of another axis in its own, and one of
/// other material or optics is refused until it is scored again.
#[test]
fn the_pattern_is_traced_under_the_optics_the_trial_is_filed_under() {
    let at = |tilt: f64| StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: tilt,
        ..StoneRenderEffects::default()
    };
    let named = |name: &str| MaterialSelection {
        name: Some(name.to_owned()),
        ..MaterialSelection::none()
    };
    let rutile = named("Rutile");
    let mut stored = design();
    stored.material = rutile.clone();
    stored.render_effects = at(0.0);
    let (own, turned) = (at(0.0), at(45.0));
    let key = |effects: &StoneRenderEffects| trial_key(&rutile, effects, None);

    let mut list = TrialList::new();
    // Scored again under the turned axis: the key names it, the stored design does not.
    let number = list.push(TrialDraft {
        design: stored,
        solved: None,
        metrics: None,
        material_key: key(&turned),
        design_epoch: 1,
        label: String::new(),
        origin: TrialOrigin::Manual,
    });
    let trial = list.get(number).expect("kept");
    let traced = pattern_subject(trial, &key(&turned), &turned).expect("same material");
    assert_eq!(traced.render_effects, turned);
    let traced = pattern_subject(trial, &key(&own), &own).expect("same material");
    assert_eq!(traced.render_effects, own, "another axis: its own design's");

    let other = trial_key(&named("Quartz"), &own, None);
    assert_eq!(
        pattern_subject(trial, &other, &own).err(),
        Some(RESCORE_FIRST_TEXT)
    );
}

fn design() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

fn stone() -> crate::material_lookup::StoneMaterial {
    resolve_stone_material(
        &MaterialSelection {
            refractive_index_override: Some(1.54),
            ..MaterialSelection::none()
        },
        1.54,
        &EditorMaterialLookup::new(&[]),
    )
    .expect("a typed index resolves")
}

fn material() -> GemMaterial {
    stone().rendered(0.0)
}

/// The girdle width rule: each stone's overrides are sized for its own width.
#[test]
fn each_side_of_a_measurement_is_sized_for_its_own_stone() {
    // Zones that start off the center: their place in millimeters follows the width.
    let mut pattern = template(TemplateId::Tricolor, PatternAxis::TABLE_NORMAL);
    for at in pattern.unsolved_colors() {
        pattern.set_color_bands(at, vec![[520.0, 40.0, 0.3]]);
    }
    let selection = MaterialSelection {
        refractive_index_override: Some(1.54),
        ..MaterialSelection::none()
    }
    .with_color_pattern(Some(pattern));
    let stone = resolve_stone_material(&selection, 1.54, &EditorMaterialLookup::new(&[]))
        .expect("resolves");
    let sized = |width: Option<f64>| {
        let mut design = design();
        design.girdle_diameter_mm = width;
        design
    };
    let (six, twelve) = (sized(Some(6.0)), sized(Some(12.0)));
    assert_eq!(at_own_width(&six, &stone), stone.rendered(6.0));
    assert_eq!(at_own_width(&twelve, &stone), stone.rendered(12.0));
    assert_ne!(
        stone.rendered(6.0),
        stone.rendered(12.0),
        "control: the width matters"
    );
    assert_eq!(at_own_width(&sized(None), &stone), stone.rendered(0.0));
}

#[test]
fn a_known_baseline_is_not_traced_again() {
    let design = design();
    let solved = design.solve().expect("every tier is pinned");
    let short = solved[..solved.len() - 1].to_vec();
    let stone = stone();
    let mut marked = PatternFigures::default();
    marked.center.observer_pct = 77.0;
    let run = |baseline: BaselinePattern<'_>| {
        measured_pattern((&design, Some(&solved)), baseline, &stone, &|| false)
            .expect("the trial closes")
    };
    let trial = measure_pattern(
        &design,
        Some(&solved),
        &at_own_width(&design, &stone),
        &|| false,
    )
    .expect("the trial closes");

    let none = run(BaselinePattern::Known(None));
    let known = run(BaselinePattern::Known(Some(&marked)));
    let traced = run(BaselinePattern::Trace(&design, Some(&solved)));
    let open = run(BaselinePattern::Trace(&design, Some(&short)));
    for measured in [none, known, traced, open] {
        assert_eq!(measured.trial, trial);
    }
    assert_eq!(none.baseline, None);
    assert_eq!(known.baseline, Some(marked));
    assert_eq!(traced.baseline, Some(trial));
    assert_eq!(open.baseline, None);
}

#[test]
fn a_short_mast_list_gives_no_figures() {
    let design = design();
    let solved = design.solve().expect("every tier is pinned");
    let short = solved[..solved.len() - 1].to_vec();
    assert_eq!(
        measure_pattern(&design, Some(&short), &material(), &|| false).err(),
        Some(NoPattern::NoStone)
    );
}

/// Fails when a cancelled measurement says something, or a design without a stone does
/// not.
#[test]
fn only_a_design_without_a_stone_has_a_sentence() {
    assert_eq!(NoPattern::NoStone.problem(), Some(NO_STONE_PATTERN_TEXT));
    assert_eq!(NoPattern::Cancelled.problem(), None);
}

#[test]
fn a_trial_without_a_stone_gives_no_measured_pattern() {
    let design = design();
    let solved = design.solve().expect("every tier is pinned");
    let short = solved[..solved.len() - 1].to_vec();
    let measured = measured_pattern(
        (&design, Some(&short)),
        BaselinePattern::Trace(&design, None),
        &stone(),
        &|| false,
    );
    assert_eq!(
        measured.err(),
        Some(NoPattern::NoStone),
        "the trial is measured first, and without a stone the Baseline is not reported either"
    );
}

#[test]
fn a_cancelled_measurement_gives_no_figures() {
    let design = design();
    let solved = design.solve().expect("every tier is pinned");
    assert_eq!(
        measure_pattern(&design, Some(&solved), &material(), &|| true).err(),
        Some(NoPattern::Cancelled)
    );
    assert_eq!(
        measured_pattern(
            (&design, Some(&solved)),
            BaselinePattern::Trace(&design, Some(&solved)),
            &stone(),
            &|| true,
        )
        .err(),
        Some(NoPattern::Cancelled)
    );
    // A cancel that comes while the Baseline is traced.
    let figures = PatternFigures::default();
    assert_eq!(
        finished(figures, Some(figures), true).err(),
        Some(NoPattern::Cancelled)
    );
    let done = finished(figures, None, false).expect("not cancelled");
    assert_eq!(done.baseline, None);
}
