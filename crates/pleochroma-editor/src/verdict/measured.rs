//! Measuring the finished stone and deriving reasons from its optical figures.

use super::{
    BRILLIANCE_CHECK_BELOW_PCT, BRILLIANCE_PROBLEM_BELOW_PCT, EXTINCTION_CHECK_PCT,
    EXTINCTION_PROBLEM_PCT, Level, Reason, ReasonKind, TiltWindowing, WINDOWING_CHECK_PCT,
    WINDOWING_CHECK_READS_TILT, WINDOWING_PROBLEM_PCT, WINDOWING_TILT_CHECK_PCT,
    WINDOWING_TILT_PROBLEM_PCT, reason,
};
use crate::{
    rating::PreparedStone,
    retarget::metrics::{MetricColumn, measure_column_finished},
};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::Design;

/// Measure the finished stone table up under the grading tray.
///
/// Pass the design's existing solve and its resolved, already sized material.
/// A missing or invalid stone yields no column. This never solves again or resizes the gem.
#[must_use]
pub fn measure_optics(
    design: &Design,
    solved: &[SolvedTier],
    gem: &GemMaterial,
) -> Option<MetricColumn> {
    let stone = PreparedStone::new(design, solved).ok()?;
    measure_column_finished(stone.finished(), gem)
}

/// The windowing reason, when the figures call for one.
///
/// With `reads_tilt` on and a tilted reading that is the larger of the two readings, the tilted
/// limits judge it and the sentence names the tilt it was measured at and gives the table-up
/// figure. Otherwise the table-up figure alone is judged.
fn windowing_reason(
    table_up: f32,
    small_tilt: Option<TiltWindowing>,
    reads_tilt: bool,
) -> Option<Reason> {
    let triggering_tilt = small_tilt.filter(|tilted| {
        reads_tilt && tilted.pct > table_up && tilted.pct > WINDOWING_TILT_CHECK_PCT
    });
    if let Some(tilted) = triggering_tilt {
        let level = if tilted.pct > WINDOWING_TILT_PROBLEM_PCT {
            Level::Problem
        } else {
            Level::Check
        };
        return Some(reason(
            ReasonKind::OpticalWindowing,
            level,
            format!(
                "About {:.0} % of the face is a window when the stone is tilted by {:.0}\u{b0}: you look straight through it (windowing). Table up it is about {table_up:.0} %.",
                tilted.pct, tilted.tilt_deg
            ),
        ));
    }
    if table_up > WINDOWING_CHECK_PCT {
        let level = if table_up > WINDOWING_PROBLEM_PCT {
            Level::Problem
        } else {
            Level::Check
        };
        return Some(reason(
            ReasonKind::OpticalWindowing,
            level,
            format!(
                "About {table_up:.0} % of the face is a window: you look straight through it (windowing)."
            ),
        ));
    }
    None
}

/// The sentence of an Extinction of `total` percent of the face, of which `by_head` percent
/// show the viewer's own shadow.
///
/// The two parts are rounded the way the whole is and add up to it. Without the head's share,
/// or with one that is no part of the whole, the sentence states the whole alone.
fn extinction_sentence(total: f32, by_head: Option<f32>) -> String {
    let whole = total.round_ties_even();
    // Half a point past the whole is rounding; more is not a share of it.
    by_head
        .filter(|share| (0.0..=total + 0.5).contains(share))
        .map_or_else(
            || format!("About {whole:.0} % of the face reads dark (extinction)."),
            |share| {
                let shadow = share.round_ties_even().min(whole);
                let other = whole - shadow;
                format!(
                    "About {whole:.0} % of the face reads dark (extinction): {shadow:.0} % shows the viewer's own shadow, {other:.0} % reads dark for other reasons."
                )
            },
        )
}

/// Whether every measured figure of `column` is finite.
///
/// A non-finite figure means the optics were not measured ([`super::VerdictInputs::with_optics`],
/// [`super::evaluate`]).
pub(super) const fn figures_are_finite(column: &MetricColumn) -> bool {
    column.windowing_pct.is_finite()
        && column.brilliance_pct.is_finite()
        && column.extinction_pct.is_finite()
}

/// The reasons the measured optics give.
///
/// `small_tilt_windowing` is the tilted windowing reading with the tilt it was measured at; it
/// counts only while [`WINDOWING_CHECK_READS_TILT`] is on.
pub(super) fn optics_reasons(
    optics: &MetricColumn,
    small_tilt_windowing: Option<TiltWindowing>,
) -> Vec<Reason> {
    optics_reasons_with(optics, small_tilt_windowing, WINDOWING_CHECK_READS_TILT)
}

/// [`optics_reasons`] with the tilt switch given, so a test can try both states.
pub(super) fn optics_reasons_with(
    optics: &MetricColumn,
    small_tilt_windowing: Option<TiltWindowing>,
    reads_tilt: bool,
) -> Vec<Reason> {
    let mut reasons = Vec::new();
    reasons.extend(windowing_reason(
        optics.windowing_pct,
        small_tilt_windowing,
        reads_tilt,
    ));
    let extinction = optics.extinction_pct;
    if extinction > EXTINCTION_CHECK_PCT {
        let level = if extinction > EXTINCTION_PROBLEM_PCT {
            Level::Problem
        } else {
            Level::Check
        };
        reasons.push(reason(
            ReasonKind::OpticalExtinction,
            level,
            extinction_sentence(extinction, optics.extinct_by_head_pct),
        ));
    }
    let brilliance = optics.brilliance_pct;
    if brilliance < BRILLIANCE_CHECK_BELOW_PCT {
        let level = if brilliance < BRILLIANCE_PROBLEM_BELOW_PCT {
            Level::Problem
        } else {
            Level::Check
        };
        reasons.push(reason(
            ReasonKind::OpticalBrilliance,
            level,
            format!(
                "Only about {brilliance:.0} % of the light comes back through the stone to the eye with the table up."
            ),
        ));
    }
    reasons
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        retarget::metrics::reference::{canonical_column, column_under, count_columns},
        solve_policy::{design_to_gpu_planes_from_solved, tests::over_the_plane_cap},
        test_support::{PAVILION_MAIN, brilliant_session},
    };
    use pleochroma::{
        color::metrics::{
            FinishedStone, canonical_environment,
            evaluate_gem_optical_metrics_with_tone_finished_core,
        },
        geometry::{StoneGeometry, meet_solver::SolveStrategy},
        optics::{
            LightingPreset, materials::body_color::BODY_COLOR_PRESETS, raytracer::FacetFinish,
        },
        render_setup::material_for_stone,
    };
    use pleochroma_cut_core::{Edit, TierFrosting};

    #[test]
    fn verdict_measures_the_carved_stone_in_the_supplied_material() {
        let mut design = Design::concave_fixture();
        design.girdle_diameter_mm = Some(6.5);
        let solved = design.solve().expect("the fixture solves");
        let planes = design_to_gpu_planes_from_solved(&design, &solved);
        let gem = material_for_stone(
            GemMaterial::sapphire().with_body_color(BODY_COLOR_PRESETS[1].absorption_rgb),
            6.5,
            &planes,
        );
        let (tools, _) = design
            .concave_tools_from_planes(&design.planes_from_solved(&solved))
            .expect("all tools resolve on the fixture");
        assert_eq!(tools.len(), 12);
        let carved = canonical_column(&design, &gem);
        let mut shell = design.clone();
        shell.concave_tiers.clear();
        assert_ne!(carved, canonical_column(&shell, &gem));
        // The caller already sized this gem. A second sizing from the design
        // would change the result, even though its geometry is identical.
        design.girdle_diameter_mm = Some(18.0);
        let resized = material_for_stone(gem.clone(), 18.0, &planes);
        // The column is traced without the body color, so the second sizing shows in the tone;
        // the supplied gem keeps its own scale in the measured column.
        let tone = |gem: &GemMaterial| {
            let (_, tone) = evaluate_gem_optical_metrics_with_tone_finished_core(
                FinishedStone::polished(StoneGeometry::planes_only(&planes)),
                gem,
                0.0,
                std::f32::consts::FRAC_PI_2,
                canonical_environment(),
            );
            tone.value.expect("the tone is measured").l_star.to_bits()
        };
        assert_ne!(tone(&gem), tone(&resized));
        let (measured, calls) = count_columns(|| measure_optics(&design, &solved, &gem));
        assert_eq!(measured, Some(carved));
        assert_eq!(calls, 1);
    }

    #[test]
    fn verdict_measures_frosted_and_polished_pavilion_facets() {
        let mut design = brilliant_session().design;
        let gem = GemMaterial::diamond();
        let solved = design.solve().expect("the brilliant solves");
        let polished = canonical_column(&design, &gem);
        assert_ne!(
            polished,
            column_under(&design, &gem, LightingPreset::RingLights)
        );
        assert_eq!(measure_optics(&design, &solved, &gem), Some(polished));

        design
            .apply_edit(Edit::SetTierFrosting {
                index: PAVILION_MAIN,
                frosting: Some(TierFrosting::Tier),
            })
            .expect("the pavilion main exists");
        let frosted = design.solve().expect("the same brilliant solves");
        let planes = design_to_gpu_planes_from_solved(&design, &frosted);
        let finishes = design.facet_finishes_from_solved(&frosted, &planes);
        assert!(finishes.contains(&FacetFinish::Frosted));
        let expected = canonical_column(&design, &gem);
        assert_ne!(expected, polished);
        assert_eq!(measure_optics(&design, &frosted, &gem), Some(expected));
    }

    fn assert_unmeasured(design: &Design, solved: &[SolvedTier]) {
        let gem = GemMaterial::diamond();
        let (measured, calls) = count_columns(|| measure_optics(design, solved, &gem));
        assert_eq!(measured, None);
        assert_eq!(calls, 0, "reject the solve before tracing it");
    }

    #[test]
    fn verdict_does_not_trace_the_shell_when_concave_tools_cannot_be_placed() {
        let (mut design, solved) = crate::rating::tests::unplaceable_design();
        assert_unmeasured(&design, &solved);

        // Only the concave tiers change. The same flat facets and masts still give a column.
        design.concave_tiers.clear();
        let gem = GemMaterial::diamond();
        let shell = canonical_column(&design, &gem);
        let (measured, calls) = count_columns(|| measure_optics(&design, &solved, &gem));
        assert_eq!(measured, Some(shell));
        assert_eq!(calls, 1);
    }

    #[test]
    fn verdict_rejects_misaligned_failed_or_nonfinite_masts() {
        let design = brilliant_session().design;
        let solved = design.solve().expect("every tier is pinned");
        assert_unmeasured(&design, &solved[1..]);

        let mut failed = solved.clone();
        failed[PAVILION_MAIN].strategy = SolveStrategy::Failed;
        assert_unmeasured(&design, &failed);

        // A finite mast can still overflow the tracer's plane representation.
        for mast in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX] {
            let mut invalid = solved.clone();
            invalid[PAVILION_MAIN].mast = mast;
            assert_unmeasured(&design, &invalid);
        }
    }

    #[test]
    fn verdict_has_no_column_for_missing_collapsed_or_over_limit_geometry() {
        let empty = crate::EditorSession::fresh().design;
        assert_eq!(empty.tiers, [] as [pleochroma_cut_core::ConstraintTier; 0]);
        assert_unmeasured(&empty, &[]);

        // A fresh solve would succeed here. The supplied masts leave no volume.
        let design = brilliant_session().design;
        let mut collapsed = design.solve().expect("every tier is pinned");
        for tier in &mut collapsed {
            tier.mast = 0.0;
        }
        assert_unmeasured(&design, &collapsed);

        // A closed block of rough with every facet outside it is also missing the cut stone.
        let mut rough_only = design.solve().expect("every tier is pinned");
        for tier in &mut rough_only {
            tier.mast = 100.0;
        }
        assert_unmeasured(&design, &rough_only);

        let over_limit = over_the_plane_cap();
        let placeholder = SolvedTier {
            mast: 0.0,
            strategy: SolveStrategy::ScaleReference,
            detail: String::new(),
        };
        let placeholders = vec![placeholder; over_limit.tiers.len()];
        assert_unmeasured(&over_limit, &placeholders);
    }
}
