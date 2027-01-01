//! The M1 proposal and the cut a path delivers can have different angles.

use super::{culet_params, path_of, path_sentence, result_of};
use crate::{
    EditorSession,
    explore_view::{
        ApplyPlan, SheetChangeTag, card_view, plan_apply, plan_apply_step, sheet_change_rows,
        step_rows,
    },
    test_support::tier_with_indices,
};
use pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference;
use pleochroma_cut_core::{
    Design, History, PreformSpec,
    explore::{MoveFamily, MoveParams, Path, PathStep, WeaknessKind, realized_params},
};

const TEETH: [f64; 10] = [0.0, 10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0, 90.0];

/// Two pavilion tiers form the corner. P1 deliberately shares the new tier's index set.
fn decagon() -> Design {
    let mut base = Design::fresh(PreformSpec::block(2.0, 2.0, 2.0), 100, 10, 1.76);
    let offset = TEETH.map(|tooth| tooth + 5.0);
    base.tiers.extend([
        tier_with_indices("Girdle", 90.0, &TEETH, ScaleReference(0.70)),
        tier_with_indices("P1", -42.5, &TEETH, ScaleReference(0.59)),
        tier_with_indices("P2", -46.5, &offset, ScaleReference(0.59)),
        tier_with_indices("Crown", 33.0, &TEETH, ScaleReference(0.46)),
        tier_with_indices("Table", 0.0, &[0.0], ScaleReference(0.27)),
    ]);
    base.ensure_tier_ids();
    base
}

/// Keep the proposal in all three records, as a cached result can hold it.
/// M1 lists the added tier's code first, but only the corner's positions in `tiers`.
pub(super) fn culet_path(angle: f64) -> Path {
    let mut seed = culet_params();
    seed.tiers = vec![1, 2];
    seed.corner_tiers.clone_from(&seed.tiers);
    seed.tier_codes = vec!["P3".into(), "P1".into(), "P2".into()];
    seed.index_set = TEETH.to_vec();
    seed.angle_offset_deg = Some(-4.0);

    let mut path = path_of(1, seed, WeaknessKind::Static);
    path.design = decagon();
    path.base_figures.shape.tier_count = path.design.tiers.len();
    let mast = 0.785 * angle.to_radians().cos();
    path.design.tiers.push(tier_with_indices(
        "P3",
        -angle,
        &TEETH,
        ScaleReference(mast),
    ));
    path.design.ensure_tier_ids();
    path.figures.shape.tier_count = path.design.tiers.len();
    path.figures.shape.facet_count = 51;
    path.steps[0].design.clone_from(&path.design);
    path.steps[0].figures = Some(path.figures.clone());
    path
}

fn assert_cut(base: &Design, preview: &Design, plan: ApplyPlan, angle: f64, printed: &str) {
    let mut session = EditorSession::with_history(base.clone(), History::new());
    session
        .try_apply_mapped(plan.edit, Some(&plan.label))
        .expect("apply the proposed edit");
    let applied = &session.design;
    assert_eq!(applied, preview);
    assert_eq!(applied.tiers.len(), base.tiers.len() + 1);
    let added = &applied.tiers[base.tiers.len()];
    assert_eq!(added.name, "P3");
    assert_eq!(added.indices, TEETH);
    assert_eq!(added.angle_deg, -angle);

    let rows = sheet_change_rows(base, applied);
    let mut new = rows.iter().filter(|row| row.tag == SheetChangeTag::New);
    let row = new.next().expect("the added tier on the sheet");
    assert!(new.next().is_none());
    assert_eq!(row.code, "P3");
    assert_eq!(row.to, format!("{printed} 100-10-20-30-40-50-60-70-80-90"));
}

fn assert_sentence(path: &Path, expected: &str) {
    let sentence = path_sentence(path, &[]);
    let (description, _) = sentence.split_once(": ").expect("move then effect");
    assert_eq!(description, expected);
    let result = result_of(vec![path.clone()], Vec::new());
    assert_eq!(card_view(&result, &result.paths[0]).sentence, sentence);
}

#[test]
fn the_sentence_names_the_angle_on_the_sheet() {
    let base = decagon();
    let mut path = culet_path(40.2);
    assert_cut(
        &base,
        &path.design,
        plan_apply(&base, &path).expect("apply the whole path"),
        40.2,
        "40.20°",
    );
    let delivered = realized_params(
        &path.params,
        (&base, &path.base_figures.shape),
        (&path.design, &path.figures.shape),
    );
    assert_eq!(delivered.angle_deg, Some(40.2));
    assert_eq!(delivered.count_change, Some(10));
    path.params.clone_from(&delivered);
    path.chain[0].clone_from(&delivered);
    path.steps[0].params = delivered;
    assert_sentence(&path, "Adds 10 culet facets at 40.2°");
}

#[test]
fn a_cached_seed_cannot_override_the_delivered_angle() {
    let path = culet_path(40.2);
    assert_eq!(path.params.angle_deg, Some(38.5));
    assert_eq!(path.chain[0], path.params);
    assert_eq!(path.steps[0].params, path.params);
    assert_sentence(&path, "Adds 10 culet facets at 40.2°");
}

#[test]
fn the_sentence_omits_an_angle_when_the_added_tier_cannot_be_identified() {
    let mut ambiguous = culet_path(40.2);
    ambiguous.params.tier_codes.clear();
    ambiguous.chain[0].tier_codes.clear();
    ambiguous.steps[0].params.tier_codes.clear();
    assert_sentence(&ambiguous, "Adds culet facets");

    // P1 exists and matches every tooth, but it was already on the base stone.
    let mut existing = culet_path(40.2);
    existing.params.tier_codes.swap(0, 1);
    existing.chain[0].clone_from(&existing.params);
    existing.steps[0].params.clone_from(&existing.params);
    assert_sentence(&existing, "Adds culet facets");

    let mut missing = culet_path(40.2);
    missing.design = decagon();
    missing.steps[0].design.clone_from(&missing.design);
    assert_sentence(&missing, "Adds culet facets");
}

#[test]
fn each_step_previews_and_applies_its_own_culet_angle() {
    let base = decagon();
    let mut path = culet_path(39.4);
    let first = realized_params(
        &path.params,
        (&base, &path.base_figures.shape),
        (&path.design, &path.figures.shape),
    );
    assert_eq!(first.angle_deg, Some(39.4));
    path.chain[0].clone_from(&first);
    path.steps[0].params = first;

    // The second proposal was shallower. Its delivered tiers all went deeper.
    let mut proposal = MoveParams::new(MoveFamily::Pavilion);
    proposal.amount = Some(0.97);
    proposal.tiers = vec![1, 2, 5];
    proposal.tier_codes = vec!["P1".into(), "P2".into(), "P3".into()];
    path.design = culet_path(40.2).design;
    path.design.tiers[1].angle_deg = -43.3;
    path.design.tiers[2].angle_deg = -47.3;
    let intermediate = &path.steps[0];
    let figures = intermediate.figures.as_ref().expect("first step scored");
    let second = realized_params(
        &proposal,
        (&intermediate.design, &figures.shape),
        (&path.design, &path.figures.shape),
    );
    let ratio = |from: f64, to: f64| to.to_radians().tan() / from.to_radians().tan();
    let expected = (ratio(42.5, 43.3) + ratio(46.5, 47.3) + ratio(39.4, 40.2)) / 3.0;
    let factor = second.amount.expect("second step has three pavilion tiers");
    assert!(
        (factor - expected).abs() < 1e-12,
        "step two must include the first step's 39.4° culet: got {factor}, expected {expected}"
    );
    path.family = second.family;
    path.chain.push(second.clone());
    path.params = second;
    path.steps.push(PathStep {
        family: path.family,
        params: path.params.clone(),
        design: path.design.clone(),
        utility: path.utility,
        full_figures: true,
        figures: Some(path.figures.clone()),
    });

    let result = result_of(vec![path.clone()], Vec::new());
    let rows = step_rows(&result, &path);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].phrase, "Culet facets");
    assert_eq!(rows[1].phrase, "Deeper pavilion");
    let sentence = path_sentence(&path, &[]);
    assert!(sentence.starts_with("2 steps: culet facets, deeper pavilion: "));
    assert!(!sentence.contains("38.5°"));
    for (number, angle, printed) in [(1, 39.4, "39.40°"), (2, 40.2, "40.20°")] {
        assert_cut(
            &base,
            &path.steps[number - 1].design,
            plan_apply_step(&base, &path, number).expect("apply up to this step"),
            angle,
            printed,
        );
    }
    assert_eq!(path.steps[1].design, path.design);
}
