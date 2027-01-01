//! An analytical replay of the six fixture results, separate from the text comparator.

use super::{
    Fixture, detector_review, first_run, move_review, path_review, pattern_review, pose_review,
    shape_review,
};
use crate::{
    design::Design,
    explore::{BaseAnalysis, PathFigures, SenseInputs, SensedStone, WeaknessKind, detect, reference_fire_index},
};
use pleochroma::{
    color::metrics::{StoneOutline, canonical_environment, evaluate_region_lightness_finished},
    optics::materials::GemMaterial,
};

struct Review<'a> {
    material: &'a GemMaterial,
    gravity: Option<f64>,
    reference_fire: Option<f32>,
}

#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu", target_arch = "x86_64")),
    ignore = "pinned on x86_64 Linux with glibc: scripts/run_pins.sh"
)]
fn six_design_paths_results_have_independent_measurements_and_accounting() {
    let mut asymmetric = false;
    for fixture in Fixture::ALL {
        let run = first_run(fixture);
        path_review::check_report(fixture, run);
        let design = fixture.design();
        let material = fixture.material();
        let replay = Review {
            material: &material,
            gravity: design.material.effective_specific_gravity(),
            reference_fire: reference_fire_index(&material),
        };
        let label = fixture.name();
        let (base, analysis, direction_matters) =
            replay.check_stone(&design, &run.base.figures, label);
        asymmetric |= direction_matters;
        assert_eq!(run.base.floating, analysis.floating, "{label}");
        assert_eq!(run.base.girdle, analysis.girdle_state(), "{label}");
        assert_eq!(run.base.tier_count, base.figures.shape.tier_count, "{label}");
        assert_eq!(run.base.facet_count, base.figures.shape.facet_count, "{label}");
        assert_eq!(run.weaknesses, detect(&base), "{label}: weaknesses on reproduced inputs");
        detector_review::check(&base, &run.weaknesses, label);
        let fired = run.weaknesses.iter().map(|weakness| weakness.kind).collect::<Vec<_>>();
        let mut previous_prefix = None;
        for path in &run.paths {
            let path_label = format!("{label} path {}", path.id.0);
            move_review::check(&design, path, &material, &path_label);
            let (after, analysis, direction_matters) =
                replay.check_stone(&path.design, &path.figures, &path_label);
            asymmetric |= direction_matters;
            assert_eq!(path.gated.planes_hash, analysis.planes_hash, "{path_label}");
            assert_eq!(path.gated.meets, analysis.cut_meets, "{path_label}");
            assert_eq!(path.gated.floating, analysis.floating, "{path_label}");
            assert_eq!(path.gated.girdle, analysis.girdle_state(), "{path_label}");
            assert_eq!(path.gated.shape, path.figures.shape, "{path_label}");
            path_review::check_score(path, &base, &after, &fired, &path_label);
            if path.steps.len() > 1 {
                let target = path_review::check_chain_score(&base, &after, &fired, &path_label, path.utility);
                assert_eq!(target, path.addresses, "{path_label}: the best root target");
                let prefix = &path.steps[0];
                if let Some(first) = previous_prefix {
                    assert_eq!(prefix, first, "{path_label}: both chains preserve the same first move");
                } else {
                    let prefix_label = format!("{label} carried Culet step");
                    let (carried, _, direction_matters) = replay.check_stone(
                        &prefix.design,
                        prefix.figures.as_ref().expect("the carried step has full figures"),
                        &prefix_label,
                    );
                    asymmetric |= direction_matters;
                    let prefix_target = path_review::check_chain_score(
                        &base, &carried, &fired, &prefix_label, prefix.utility,
                    );
                    assert_eq!(prefix_target, WeaknessKind::OneNoteCenter, "{prefix_label}");
                    previous_prefix = Some(prefix);
                }
            }
        }
    }
    assert!(asymmetric, "at least one measured signed tilt is sensitive to reversal");
}

impl Review<'_> {
    fn check_stone(
        &self,
        design: &Design,
        figures: &PathFigures,
        label: &str,
    ) -> (SenseInputs, BaseAnalysis, bool) {
        let analysis = BaseAnalysis::build(design, self.material, self.gravity)
            .unwrap_or_else(|| panic!("{label}: the fixture design does not close"));
        let raw = SensedStone::of(design, &analysis.solved, &analysis.planes);
        let stone = raw.finished();
        let outline = StoneOutline::measure(stone.geometry().planes);
        let stone = stone.with_outline(&outline);
        assert_eq!(
            figures.table_up, pose_review::table_up(stone, self.material, label),
            "{label}: independent table-up pose"
        );
        let asymmetric = pose_review::tilt(stone, self.material, figures, label);
        pattern_review::check(stone, self.material, figures, label);
        shape_review::check(&analysis, self.gravity, &figures.shape, label);
        let region_lightness = self.material.absorbs().then(|| {
            evaluate_region_lightness_finished(
                stone, self.material, canonical_environment(), Some(1), &|| false,
            ).unwrap_or_else(|| panic!("{label}: the absorbing material's regions were not measured"))
        });
        let inputs = SenseInputs {
            figures: figures.clone(),
            warnings: analysis.warnings.clone(),
            cut_meets: analysis.cut_meets.clone(),
            girdle_level: analysis.girdle_level.clone(),
            yield_report: analysis.yield_report.clone(),
            material: analysis.material.clone(),
            reference_fire_index: self.reference_fire,
            region_lightness,
        };
        (inputs, analysis, asymmetric)
    }
}
