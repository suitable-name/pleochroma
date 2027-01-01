//! Pure model-space girdle-width measurement: it turns Girdle Width (in millimeters) into the
//! scale of the body color ([`crate::render_setup::apply_material_overrides`]'s
//! `stone_width_mm` override).
//!
//! [`measure_model_width`] enumerates every feasible plane-triple intersection of the design
//! ([`crate::geometry::stone_metrics::measure_solid`]): measuring walks the solid. A caller that
//! prepares several materials or frames for one design measures once and calls
//! [`crate::render_setup::material_for_measured_stone`] with the width. The desktop keeps the
//! width per design in its own `StoneWidthCache`
//! (`apps/pleochroma-cut/src/bridge/frame_cache/stone_width.rs`), keyed on
//! [`crate::render_setup::hash_planes`]; that state stays app-side, it is not render physics.
//!
//! The width that anchors millimetres is the rotating-caliper width ([`anchor_width`]): the
//! smallest width of the girdle outline over all directions. It does not depend on how the
//! design is turned about its vertical axis, so a stone has one size in millimetres.
//!
//! # The width terms
//!
//! - Model width: this module's measured girdle width of the design, in model units.
//! - Stone (effective) width: the millimetres the user asks for, 7 mm when omitted, zero,
//!   negative or not finite (`effective_stone_width_mm`).
//! - Reference width: [`REFERENCE_MODEL_WIDTH`], the model width of the standard round brilliant,
//!   in which `MODEL_UNIT_FACE_UP_PATH` is measured.
//!
//! The stone width is not the face-up optical distance: light returned face up travels about
//! `MODEL_UNIT_FACE_UP_PATH` model units of a reference-width stone, several times the width. The
//! render and the swatch paths size a stone with the same
//! `absorption_path_scale_for` rule.

use crate::geometry::{
    plane::GpuFacetPlane,
    stone_metrics::{SolidMetrics, measure_solid},
};
use glam::DVec3;

#[cfg(doc)]
use crate::render_setup::REFERENCE_MODEL_WIDTH;

/// The width that anchors millimetres: the smallest width of the girdle outline over all
/// directions (rotating calipers), so a turn about the vertical axis does not change it.
///
/// `planes` are in `measure_solid`'s `n . x <= m` convention. `None` when the arrangement
/// bounds no measurable solid or the width is not a positive finite number.
#[must_use]
pub fn anchor_width(planes: &[(DVec3, f64)]) -> Option<f64> {
    measure_solid(planes).and_then(|metrics| anchor_width_of(&metrics))
}

/// [`anchor_width`] of a solid that is already measured.
///
/// The rotating-caliper width, `None` unless that is a positive finite number. A caller that
/// holds the metrics of the solid it anchors takes the width from here and measures nothing
/// twice.
#[must_use]
pub fn anchor_width_of(metrics: &SolidMetrics) -> Option<f64> {
    Some(metrics.width_caliper).filter(|width| width.is_finite() && *width > 0.0)
}

/// Converts `planes` (`GpuFacetPlane { normal, d }`, whose inside half-space is
/// `n . x + d <= 0`) into `measure_solid`'s own `n . x <= m` convention (`m = -d`).
fn solid_planes(planes: &[GpuFacetPlane]) -> Vec<(DVec3, f64)> {
    planes
        .iter()
        .map(|p| {
            (
                DVec3::new(
                    f64::from(p.normal[0]),
                    f64::from(p.normal[1]),
                    f64::from(p.normal[2]),
                ),
                -f64::from(p.d),
            )
        })
        .collect()
}

/// Measures the design's girdle width in model units: its rotating-caliper width
/// ([`anchor_width`]), the width that anchors millimetres.
///
/// A design turned about its vertical axis measures the same width. The printed proportions
/// are ratios against `SolidMetrics::width_axis` and keep that width; this one is the stone's
/// size.
///
/// Converts `planes` (`GpuFacetPlane { normal, d }`, whose inside half-space is
/// `n . x + d <= 0`) into `measure_solid`'s own `n . x <= m` convention (`m = -d`),
/// then measures the resulting solid. `None` when the plane arrangement doesn't bound
/// a measurable solid (e.g. an in-progress custom design missing its closing planes). The
/// scale then follows `absorption_path_scale_for` with no model width:
/// a `ModelUnit` material is scaled at the reference width ([`REFERENCE_MODEL_WIDTH`]),
/// a `PerMm` material keeps its scale untouched (there is no millimetres-per-unit ratio).
/// A stone width that is omitted, zero, negative or not finite reads as the 7 mm default.
#[must_use]
pub fn measure_model_width(planes: &[GpuFacetPlane]) -> Option<f64> {
    #[cfg(test)]
    MEASUREMENTS.with(|count| count.set(count.get() + 1));
    anchor_width(&solid_planes(planes))
}

#[cfg(test)]
thread_local! {
    /// How many times this thread ran [`measure_model_width`]; tests read it through
    /// [`model_width_measurements_on_this_thread`] to see how often a path measures.
    static MEASUREMENTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The number of [`measure_model_width`] calls this thread has made (test instrumentation).
#[cfg(test)]
pub(crate) fn model_width_measurements_on_this_thread() -> usize {
    MEASUREMENTS.with(std::cell::Cell::get)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geometry::cuts::StandardGemCuts, optics::materials::GemMaterial,
        render_setup::material_for_stone,
    };

    #[test]
    fn measures_the_standard_round_brilliant_girdle_width() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let width = measure_model_width(&planes).expect("SRB must measure");
        assert!(width > 0.0, "width {width}");
    }

    #[test]
    fn differs_between_two_different_designs() {
        let srb = StandardGemCuts::standard_round_brilliant();
        let emerald = StandardGemCuts::emerald_cut();
        assert_ne!(measure_model_width(&srb), measure_model_width(&emerald));
    }

    fn plane(normal: [f32; 3], offset: f32) -> GpuFacetPlane {
        GpuFacetPlane { normal, d: -offset }
    }

    /// A box `lx` by `lz`, 1 high, its sides turned `turn_deg` about the vertical axis.
    fn box_planes(lx: f32, lz: f32, turn_deg: f64) -> Vec<GpuFacetPlane> {
        let mut planes = vec![
            plane([1.0, 0.0, 0.0], lx / 2.0),
            plane([-1.0, 0.0, 0.0], lx / 2.0),
            plane([0.0, 0.0, 1.0], lz / 2.0),
            plane([0.0, 0.0, -1.0], lz / 2.0),
        ];
        turn(&mut planes, turn_deg);
        planes.push(plane([0.0, 1.0, 0.0], 0.5));
        planes.push(plane([0.0, -1.0, 0.0], 0.5));
        planes
    }

    /// Turns every normal about the vertical axis; the offsets stay.
    fn turn(planes: &mut [GpuFacetPlane], turn_deg: f64) {
        let (sin, cos) = turn_deg.to_radians().sin_cos();
        for p in planes {
            let (x, z) = (f64::from(p.normal[0]), f64::from(p.normal[2]));
            p.normal[0] = crate::cast::f64_to_f32(x.mul_add(cos, z * sin));
            p.normal[2] = crate::cast::f64_to_f32((-x).mul_add(sin, z * cos));
        }
    }

    /// A regular 16-gon of apothem 3 (flat sides at 0 and 90 degrees) stretched along x by
    /// 8/6: an 8 by 6 oval-like outline, then turned.
    fn stretched_16_gon(turn_deg: f64) -> Vec<GpuFacetPlane> {
        let stretch = 8.0_f64 / 6.0;
        let mut planes: Vec<GpuFacetPlane> = (0..16)
            .map(|k| {
                let angle = f64::from(k) * 22.5_f64.to_radians();
                let (nx, nz) = (angle.cos() / stretch, angle.sin());
                let len = nx.hypot(nz);
                plane(
                    [
                        crate::cast::f64_to_f32(nx / len),
                        0.0,
                        crate::cast::f64_to_f32(nz / len),
                    ],
                    crate::cast::f64_to_f32(3.0 / len),
                )
            })
            .collect();
        turn(&mut planes, turn_deg);
        planes.push(plane([0.0, 1.0, 0.0], 0.5));
        planes.push(plane([0.0, -1.0, 0.0], 0.5));
        planes
    }

    const TURNS: [f64; 6] = [0.0, 10.0, 30.0, 45.0, 77.5, 90.0];

    fn assert_turn_invariant(name: &str, straight: &[GpuFacetPlane], expected: f64, tol: f64) {
        let wanted = measure_model_width(straight).expect("the straight stone measures");
        assert!(
            (wanted - expected).abs() <= tol * expected,
            "{name}: {wanted} against {expected}"
        );
        for turn_deg in TURNS {
            let mut turned = straight.to_vec();
            turn(&mut turned, turn_deg);
            let width = measure_model_width(&turned).expect("the turned stone measures");
            assert!(
                (width - wanted).abs() <= 1e-5 * wanted,
                "{name} turned {turn_deg}: {width} against {wanted}"
            );
        }
    }

    /// The width that anchors millimetres is the rotating-caliper width: a side-2
    /// square, a 2 by 3 rectangle, an 8 by 6 oval-like outline and the standard round
    /// brilliant keep their width at every turn about the vertical axis.
    #[test]
    fn a_design_turned_about_its_vertical_axis_keeps_its_width_scale_and_weight() {
        assert_turn_invariant("square", &box_planes(2.0, 2.0, 0.0), 2.0, 1e-5);
        assert_turn_invariant("rectangle", &box_planes(2.0, 3.0, 0.0), 2.0, 1e-5);
        assert_turn_invariant("oval", &stretched_16_gon(0.0), 6.0, 1e-6);
        let brilliant = StandardGemCuts::standard_round_brilliant();
        let caliper = measure_solid(&solid_planes(&brilliant))
            .expect("the brilliant measures")
            .width_caliper;
        assert_turn_invariant("brilliant", &brilliant, caliper, 1e-3);
    }

    /// Through the material path the stone size gives the same absorption scale for a
    /// design and for the same design turned, with another design measured in between.
    #[test]
    fn a_turned_design_keeps_its_width_scale_through_the_material_path() {
        let straight = box_planes(2.0, 3.0, 0.0);
        let turned = box_planes(2.0, 3.0, 30.0);
        let other = StandardGemCuts::emerald_cut();
        let scale = |planes: &[GpuFacetPlane]| {
            material_for_stone(GemMaterial::sapphire(), 6.0, planes).absorption_path_scale
        };
        let first = scale(&straight);
        let _ = scale(&other);
        let second = scale(&turned);
        assert!(
            (f64::from(first) - f64::from(second)).abs() <= 1e-5 * f64::from(first),
            "{first} against {second}"
        );
    }

    #[test]
    fn an_empty_plane_set_does_not_measure() {
        assert_eq!(measure_model_width(&[]), None);
    }
}
