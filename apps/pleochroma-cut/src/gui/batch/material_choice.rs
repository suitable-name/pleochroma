//! Which of the materials that fit a design's refractive index its cached previews and
//! tilt curves are rendered in.
//!
//! Refractive index only narrows the field: several presets usually sit within the match
//! tolerance of a design's index and differ in body color, absorption and dispersion.
//! The kept material is the one that serves the stone best across a balanced set of
//! measures, not the one that minimises any single figure: a stone that windows 0% while
//! most of its light is extinguished is a poor match. Windowing, extinction and (flipped)
//! brilliance therefore count equally, each averaged over a table-up and two tilted poses.
//!
//! # Stone size
//!
//! This module only PICKS the material. It scores the candidates unsized
//! (`material_for_stone` at width `0.0`, the 7 mm calibration), because the pick is
//! persisted write-once: it must depend on the design's geometry and index alone.
//!
//! The batches size the picked material by the design's girdle width
//! (`super::catalogue_material::catalogue_material_checked`), as the editor's viewport and the
//! exports do. A design whose file names a material is drawn in that material instead (the
//! editor's own rule). A design with neither (an angle-table design, an `.asc` alone, a file
//! without a girdle width) keeps the unsized pick.
//!
//! Approximation: for a design that sets a girdle width but names no material, the pick
//! was scored at 7 mm, so at a much different size another shortlist candidate could be
//! better. The pick is not redone per size, so it stays stable.

use pleochroma::{
    color::metrics::{canonical_environment, evaluate_gem_optical_metrics},
    geometry::plane::GpuFacetPlane,
    optics::{materials::GemMaterial, raytracer::camera::FACE_UP_PITCH},
};
use pleochroma_vault::model::material_match::{RiPresetCandidate, pick_ri_preset_by};

/// Camera pitches the candidates are measured at: table-up, then 60 and 30 degrees.
const SCORE_PITCHES: [f32; 3] = [FACE_UP_PITCH, 60.0_f32.to_radians(), 30.0_f32.to_radians()];

/// `material`'s balanced loss on `planes` (0-100, LOWER is better): the mean over
/// [`SCORE_PITCHES`] of the equal-weight mean of windowing, extinction and
/// `100 - brilliance`, scored under the grading standard (`canonical_environment`), as every
/// tilt curve is. Infinite for a stone with no planes, which has no measured figures.
///
/// `None` when `cancel` was raised before a pose.
#[must_use]
pub fn balanced_loss(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Option<f32> {
    let mut total = 0.0_f32;
    for pitch in SCORE_PITCHES {
        if cancel() {
            return None;
        }
        let m =
            evaluate_gem_optical_metrics(planes, material, 0.0, pitch, canonical_environment());
        if !m.measured {
            // No geometry: the figures are placeholders, so no candidate has a loss.
            return Some(f32::INFINITY);
        }
        total += (m.windowing_pct + m.extinction_pct + (100.0 - m.brilliance_pct)) / 3.0;
    }
    Some(total / SCORE_PITCHES.len() as f32)
}

/// Index of the shortlist entry with the lowest [`balanced_loss`]; the first on a tie
/// and for a name that is not a built-in material, so the choice is deterministic. `None` when
/// `cancel` was raised during the comparison.
#[must_use]
pub fn best_balanced(
    planes: &[GpuFacetPlane],
    shortlist: &[&RiPresetCandidate],
    cancel: &(dyn Fn() -> bool + Sync),
) -> Option<usize> {
    let mut best = (0, f32::INFINITY);
    // One design, several materials: the width is measured once.
    let width = pleochroma::render_setup::measure_model_width(planes);
    for (index, candidate) in shortlist.iter().enumerate() {
        let Some(material) = GemMaterial::by_name(&candidate.name) else {
            continue;
        };
        let material =
            pleochroma::render_setup::material_for_measured_stone(material, 0.0, width, None);
        let loss = balanced_loss(planes, &material, cancel)?;
        if loss.is_finite() && loss < best.1 {
            best = (index, loss);
        }
    }
    Some(best.0)
}

/// What [`pick_balanced_material`] decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked {
    /// The material to take.
    Name(String),
    /// No candidate fits the index.
    NoFit,
    /// The batch was cancelled during the comparison.
    Cancelled,
}

/// The material that fits `target_ri` best among `candidates`, the balanced choice among
/// equally fitting ones: [`Picked::Name`], or [`Picked::NoFit`] when none fits, or
/// [`Picked::Cancelled`] when `cancel` was raised during the comparison. Measures nothing when
/// only one fits.
///
/// It touches no database: the caller reads what is already stored, calls this WITHOUT holding
/// the database lock (the measuring is ray tracing), then persists the answer under the lock
/// (`Database::ensure_preview_material_by`, see `super::catalogue_material::catalogue_material_checked`).
#[must_use]
pub fn pick_balanced_material(
    target_ri: f64,
    candidates: &[RiPresetCandidate],
    tolerance: f64,
    planes: &[GpuFacetPlane],
    cancel: &(dyn Fn() -> bool + Sync),
) -> Picked {
    let mut cancelled = false;
    let picked = pick_ri_preset_by(target_ri, candidates, tolerance, &mut |shortlist| {
        best_balanced(planes, shortlist, cancel).unwrap_or_else(|| {
            cancelled = true;
            0
        })
    })
    .map(|picked| picked.name.clone());
    if cancelled {
        Picked::Cancelled
    } else {
        picked.map_or(Picked::NoFit, Picked::Name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bridge::preview_render, gui::batch::preview::RI_MATCH_TOLERANCE};
    use pleochroma::geometry::cuts::StandardGemCuts;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn candidate(name: &str, refractive_index: f64) -> RiPresetCandidate {
        RiPresetCandidate {
            name: name.to_string(),
            refractive_index,
        }
    }

    #[test]
    fn a_cancel_stops_the_comparison_before_the_next_trace() {
        let asked = AtomicUsize::new(0);
        let cancel = || asked.fetch_add(1, Ordering::SeqCst) >= 1;
        let picked = pick_balanced_material(
            1.77,
            &preview_render::ri_candidates(),
            RI_MATCH_TOLERANCE,
            &StandardGemCuts::standard_round_brilliant(),
            &cancel,
        );
        assert_eq!(picked, Picked::Cancelled);
        assert_eq!(asked.load(Ordering::SeqCst), 2, "one pose was traced");
    }

    #[test]
    fn the_pick_answers_with_a_name_no_fit_or_the_only_candidate() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let asked = AtomicUsize::new(0);
        let cancel = || {
            asked.fetch_add(1, Ordering::SeqCst);
            false
        };
        let pick = |candidates: &[RiPresetCandidate], ri: f64, planes: &[GpuFacetPlane]| {
            asked.store(0, Ordering::SeqCst);
            let picked =
                pick_balanced_material(ri, candidates, RI_MATCH_TOLERANCE, planes, &cancel);
            (picked, asked.load(Ordering::SeqCst))
        };
        let name = |name: &str| Picked::Name(name.to_string());
        let quartz = candidate("Quartz", 1.545);
        let amethyst = candidate("Amethyst", 1.545);

        assert_eq!(pick(&[], 1.54, &planes), (Picked::NoFit, 0));
        let only = std::slice::from_ref(&quartz);
        assert_eq!(pick(only, 1.54, &planes), (name("Quartz"), 0));
        assert_eq!(pick(only, 9.0, &planes), (Picked::NoFit, 0));

        let both = [quartz.clone(), amethyst];
        let (picked, calls) = pick(&both, 1.545, &planes);
        assert!(
            picked == name("Quartz") || picked == name("Amethyst"),
            "{picked:?}"
        );
        assert_eq!(calls, 6);
        // No finite loss: the first one stays.
        assert_eq!(pick(&both, 1.545, &[]).0, name("Quartz"));

        let with_unknown = [candidate("Nowhere", 1.545), quartz];
        assert_eq!(pick(&with_unknown, 1.545, &planes), (name("Quartz"), 3));
    }

    #[test]
    fn the_material_choice_is_scored_under_the_grading_standard() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let quartz = GemMaterial::by_name("Quartz").expect("a built-in material");
        let mut total = 0.0_f32;
        for pitch in SCORE_PITCHES {
            let m = evaluate_gem_optical_metrics(
                &planes,
                &quartz,
                0.0,
                pitch,
                canonical_environment(),
            );
            total += (m.windowing_pct + m.extinction_pct + (100.0 - m.brilliance_pct)) / 3.0;
        }
        let expected = total / 3.0;
        let loss = balanced_loss(&planes, &quartz, &|| false).expect("not cancelled");
        assert_eq!(loss.to_bits(), expected.to_bits());
    }
}
