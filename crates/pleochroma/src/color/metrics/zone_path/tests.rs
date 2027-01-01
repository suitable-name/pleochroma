//! The face-up tone and the region lightness read the color zones of the stone.

use std::{f32::consts::FRAC_PI_2, sync::atomic::AtomicBool};

use glam::{DVec3, Vec3};

use super::{NO_ZONE_PATH, ZoneTrace, zoned_transmittance};
use crate::{
    color::{
        metrics::{
            FACE_GRID, FaceUpTone, FinishedStone, REGION_LIGHTNESS_GRID, STANDARD_HEAD_DEG,
            TiltWindow, canonical_environment, evaluate_gem_optical_metrics_with_tone_geom,
            evaluate_region_lightness_finished, evaluate_tilt_window_finished_threaded,
            ledger::{Head, Sky, trace_pose},
            pattern::{PatternRequest, PatternStack, evaluate_pattern_stack_finished},
            prepared::PreparedEval,
            tone::{PrincipalRay, ToneAccumulator, ToneIlluminant, sink::ToneSink},
        },
        principal_axes::principal_alphas,
    },
    geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
    observation::ObservationStatus,
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::{AbsorptionUnit, GemMaterial},
        raytracer::{EnvironmentSource, LightingPreset, camera::FACE_UP_PITCH},
        zoning::{Zone, ZoneAbsorption, ZoneFrame, ZoneShape, ZonedAbsorption},
    },
};

fn tensor(peak_per_mm: f32) -> AbsorptionTensor {
    AbsorptionTensor::isotropic(vec![AbsorptionBand::new(540.0, 80.0, peak_per_mm)])
}

fn clear() -> ZoneAbsorption {
    ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new()))
}

fn colored(peak_per_mm: f32) -> ZoneAbsorption {
    ZoneAbsorption::per_mm(tensor(peak_per_mm))
}

/// A half-space zone: the side `normal` points to, from the plane `normal . x = offset` (mm).
fn half_space(normal: DVec3, offset: f64, absorption: ZoneAbsorption) -> Zone {
    Zone {
        shape: ZoneShape::HalfSpace { normal, offset },
        absorption,
    }
}

/// A zone that covers the whole stone (its plane is far on the other side).
fn everywhere(absorption: ZoneAbsorption) -> Zone {
    half_space(DVec3::X, -1.0e6, absorption)
}

fn zoning(base: ZoneAbsorption, zones: Vec<Zone>, softness_mm: f32) -> ZonedAbsorption {
    ZonedAbsorption {
        frame: ZoneFrame::IDENTITY,
        base,
        zones,
        boundary_softness_mm: softness_mm,
        follows_axis: false,
    }
}

/// `material` with `zoning`, per millimetre at `scale` millimetres per model unit.
fn zoned_on(material: GemMaterial, scale: f32, zoning: ZonedAbsorption) -> GemMaterial {
    let mut material = material
        .with_zoning(zoning)
        .with_absorption_path_scale(scale);
    material.absorption_unit = AbsorptionUnit::PerMm;
    material
}

fn probe() -> GemMaterial {
    GemMaterial::new_custom("zoned probe", 1.76, 0.0, 0.0, [0.0, 0.0, 0.0])
}

/// A cubic non-dispersive probe stone with the given zones on a clear or given base, at scale 1.
fn zoned_probe(base: ZoneAbsorption, zones: Vec<Zone>) -> GemMaterial {
    zoned_on(probe(), 1.0, zoning(base, zones, 0.0))
}

/// The same stone without zones, its absorption the given tensor, at `scale`.
fn plain_on(material: GemMaterial, tensor: AbsorptionTensor, scale: f32) -> GemMaterial {
    let mut material = material
        .with_chromophore_absorption(tensor)
        .with_absorption_path_scale(scale);
    material.absorption_unit = AbsorptionUnit::PerMm;
    material
}

fn plain_probe(tensor: AbsorptionTensor) -> GemMaterial {
    plain_on(probe(), tensor, 1.0)
}

fn clear_stone() -> GemMaterial {
    plain_probe(AbsorptionTensor::isotropic(Vec::new()))
}

fn environment() -> EnvironmentSource<'static> {
    LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95)
}

fn round_brilliant() -> Vec<crate::geometry::GpuFacetPlane> {
    StandardGemCuts::standard_round_brilliant()
}

/// The face-up tone of `material` on the round brilliant, table-up.
fn tone_of(material: &GemMaterial) -> FaceUpTone {
    let planes = round_brilliant();
    let (_, tone) = evaluate_gem_optical_metrics_with_tone_geom(
        StoneGeometry::planes_only(&planes),
        material,
        0.0,
        FRAC_PI_2,
        environment(),
    );
    tone.value.expect("the tone is measured")
}

fn tone_bits(tone: &FaceUpTone) -> [u32; 4] {
    [
        tone.l_star.to_bits(),
        tone.chroma.to_bits(),
        tone.hue_deg.to_bits(),
        tone.mean_path_units.to_bits(),
    ]
}

fn regions_of(material: &GemMaterial) -> [f32; 3] {
    let planes = round_brilliant();
    evaluate_region_lightness_finished(
        FinishedStone::polished(StoneGeometry::planes_only(&planes)),
        material,
        environment(),
        Some(1),
        &|| false,
    )
    .expect("not cancelled")
}

/// A segment that crosses a zone plane splits over the zones by the kernel's fractions, and
/// the split adds up to the segment's length; a segment inside one zone keeps all of it.
#[test]
fn a_segment_is_split_over_the_zones_it_crosses() {
    let material = zoned_probe(clear(), vec![half_space(DVec3::X, 0.0, colored(0.4))]);
    let trace = ZoneTrace::new(&material).expect("the zoning applies");
    let mut path = NO_ZONE_PATH;
    trace.add_segment(
        &mut path,
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::X,
        2.0,
        [1.0, 0.0, 0.0],
    );
    assert!((path[0][0] - 1.0).abs() < 1e-3, "{path:?}");
    assert!((path[1][0] - 1.0).abs() < 1e-3, "{path:?}");
    let total: f32 = path.iter().flatten().sum();
    assert!((total - 2.0).abs() < 1e-5, "the split loses path: {total}");

    let mut inside = NO_ZONE_PATH;
    trace.add_segment(
        &mut inside,
        Vec3::new(0.5, 0.0, 0.0),
        Vec3::X,
        1.5,
        [0.0, 1.0, 0.0],
    );
    assert_eq!(inside[1], [0.0, 1.5, 0.0]);
}

/// The zone-by-zone transmittance equals the analytic slab sum
/// `exp(-s (alpha_0 D_0 + alpha_1 D_1))`, per ray, weighted by the Fresnel weights; uniform zones
/// (the whole path in one zone) and reversed layers (the paths swapped) give the swapped zones'
/// sums.
#[test]
fn the_zoned_transmittance_is_the_analytic_slab_sum() {
    let (a, b) = (0.1_f32, 0.3_f32);
    let zoned = zoning(
        ZoneAbsorption::per_mm(tensor(a)),
        vec![half_space(DVec3::X, 0.0, ZoneAbsorption::per_mm(tensor(b)))],
        0.0,
    );
    let lambda = 540.0;
    let alpha = |peak: f32| principal_alphas(&tensor(peak), lambda)[0];
    let (alpha_0, alpha_1) = (alpha(a), alpha(b));
    let scale = 1.7_f64;
    let ray = |weight: f32| PrincipalRay {
        weight,
        path_len: 3.0,
        principal_path: [3.0, 0.0, 0.0],
    };
    let rays = [ray(0.6), ray(0.4)];
    let mut layered = NO_ZONE_PATH;
    layered[0][0] = 1.0;
    layered[1][0] = 2.0;
    let mut reversed = NO_ZONE_PATH;
    reversed[0][0] = 2.0;
    reversed[1][0] = 1.0;
    let got = zoned_transmittance(&rays, &[layered, reversed], &zoned, scale, lambda);
    let depth = |d0: f64, d1: f64| (-scale * alpha_0.mul_add(d0, alpha_1 * d1)).exp();
    let expected = 0.6_f64.mul_add(depth(1.0, 2.0), 0.4 * depth(2.0, 1.0));
    assert!((got - expected).abs() < 1e-6, "{got} against {expected}");

    // Uniform zones: all the path in the base zone, then all in the shaped zone.
    let mut base_only = NO_ZONE_PATH;
    base_only[0][0] = 3.0;
    let mut zone_only = NO_ZONE_PATH;
    zone_only[1][0] = 3.0;
    let one = [ray(1.0)];
    let in_base = zoned_transmittance(&one, &[base_only], &zoned, scale, lambda);
    let in_zone = zoned_transmittance(&one, &[zone_only], &zoned, scale, lambda);
    assert!((in_base - depth(3.0, 0.0)).abs() < 1e-6);
    assert!((in_zone - depth(0.0, 3.0)).abs() < 1e-6);
    assert!(in_zone < in_base, "the stronger zone is darker");
}

/// At 2 mm per model unit a plane at 1 mm splits a segment from model x = 0 to 1 at model
/// x = 0.5 (not at 1.0 or 0.0): half the path lies in each zone, and the zoned transmittance of
/// that segment is the analytic `exp(-s (alpha_0 * 0.5 + alpha_1 * 0.5))`.
#[test]
fn an_offset_plane_at_a_scale_other_than_one_splits_where_millimetres_say() {
    let (a, b) = (0.1_f32, 0.3_f32);
    let zones = zoning(
        ZoneAbsorption::per_mm(tensor(a)),
        vec![half_space(DVec3::X, 1.0, ZoneAbsorption::per_mm(tensor(b)))],
        0.0,
    );
    let material = zoned_on(probe(), 2.0, zones.clone());
    let trace = ZoneTrace::new(&material).expect("the zoning applies");
    let mut path = NO_ZONE_PATH;
    trace.add_segment(&mut path, Vec3::ZERO, Vec3::X, 1.0, [1.0, 0.0, 0.0]);
    assert!((path[0][0] - 0.5).abs() < 1e-5, "{path:?}");
    assert!((path[1][0] - 0.5).abs() < 1e-5, "{path:?}");

    let lambda = 540.0;
    let alpha = |peak: f32| principal_alphas(&tensor(peak), lambda)[0];
    let ray = [PrincipalRay {
        weight: 1.0,
        path_len: 1.0,
        principal_path: [1.0, 0.0, 0.0],
    }];
    let got = zoned_transmittance(&ray, &[path], &zones, 2.0, lambda);
    let expected = (-2.0 * alpha(a).mul_add(0.5, alpha(b) * 0.5)).exp();
    assert!((got - expected).abs() < 1e-6, "{got} against {expected}");
}

/// A soft boundary spreads the split over the band, but the shares still add up to the
/// segment, and a segment off the plane's center splits differently from the sharp plane.
#[test]
fn a_soft_boundary_changes_the_split_and_keeps_the_total() {
    let sharp = zoned_probe(clear(), vec![half_space(DVec3::X, 0.0, colored(0.4))]);
    let soft = zoned_on(
        probe(),
        1.0,
        zoning(clear(), vec![half_space(DVec3::X, 0.0, colored(0.4))], 1.0),
    );
    let split = |material: &GemMaterial| {
        let trace = ZoneTrace::new(material).expect("the zoning applies");
        let mut path = NO_ZONE_PATH;
        trace.add_segment(
            &mut path,
            Vec3::new(-0.3, 0.0, 0.0),
            Vec3::X,
            0.4,
            [1.0, 0.0, 0.0],
        );
        path
    };
    let (sharp_path, soft_path) = (split(&sharp), split(&soft));
    for path in [sharp_path, soft_path] {
        let total: f32 = path.iter().flatten().sum();
        assert!((total - 0.4).abs() < 1e-5, "{path:?}");
    }
    assert!((sharp_path[1][0] - 0.1).abs() < 1e-4, "{sharp_path:?}");
    assert!(
        (soft_path[1][0] - sharp_path[1][0]).abs() > 1e-4,
        "soft {soft_path:?} against sharp {sharp_path:?}"
    );
}

/// A stone colored only by a zone (clear base) reads as that color in the tone; a
/// tone read from the base tensor alone would call it clear.
#[test]
fn a_stone_colored_only_by_a_zone_is_not_clear_in_the_tone() {
    let clear_tone = tone_of(&clear_stone());
    let zoned = tone_of(&zoned_probe(clear(), vec![everywhere(colored(0.4))]));
    assert!(
        clear_tone.l_star > 95.0 && clear_tone.chroma < 1.0,
        "{clear_tone:?}"
    );
    assert!(
        zoned.l_star < clear_tone.l_star - 5.0,
        "{zoned:?} against {clear_tone:?}"
    );
    assert!(zoned.chroma > 5.0, "{zoned:?}");
}

/// A zone covering the whole stone gives the tone of the unzoned stone of the same
/// absorption, at scale 1 and at 2 mm per model unit (the path is the same, only its bookkeeping
/// differs).
#[test]
fn a_zone_covering_the_whole_stone_matches_the_unzoned_tone() {
    for scale in [1.0_f32, 2.0] {
        let unzoned = tone_of(&plain_on(probe(), tensor(0.4), scale));
        let zoned = tone_of(&zoned_on(
            probe(),
            scale,
            zoning(clear(), vec![everywhere(colored(0.4))], 0.0),
        ));
        assert!(
            (unzoned.l_star - zoned.l_star).abs() < 0.5,
            "{scale}: {unzoned:?} {zoned:?}"
        );
        assert!(
            (unzoned.chroma - zoned.chroma).abs() < 0.5,
            "{scale}: {unzoned:?} {zoned:?}"
        );
    }
}

/// Half the stone colored (a plane at 1 mm of a stone at 2 mm per model unit, so
/// at model 0.5) lies between the clear stone and the wholly colored one, in the whole-stone tone
/// and in every region.
#[test]
fn a_half_colored_stone_lies_between_clear_and_fully_colored() {
    let full = zoned_on(
        probe(),
        2.0,
        zoning(clear(), vec![everywhere(colored(0.4))], 0.0),
    );
    let half = zoned_on(
        probe(),
        2.0,
        zoning(clear(), vec![half_space(DVec3::X, 1.0, colored(0.4))], 0.0),
    );
    let clear_material = plain_on(probe(), AbsorptionTensor::isotropic(Vec::new()), 2.0);
    let (tone_clear, tone_full, tone_half) =
        (tone_of(&clear_material), tone_of(&full), tone_of(&half));
    assert!(
        tone_full.l_star < tone_half.l_star && tone_half.l_star < tone_clear.l_star,
        "{tone_full:?} {tone_half:?} {tone_clear:?}"
    );
    let (r_clear, r_full, r_half) = (
        regions_of(&clear_material),
        regions_of(&full),
        regions_of(&half),
    );
    for region in 0..3 {
        assert!(
            r_full[region] < r_half[region] && r_half[region] < r_clear[region],
            "region {region}: {r_full:?} {r_half:?} {r_clear:?}"
        );
    }
}

/// The table-up tone of `material` on the round brilliant, read from the leaves under the
/// standard sky and head.
fn tone_on_leaves(material: &GemMaterial) -> FaceUpTone {
    let planes = round_brilliant();
    let environment = canonical_environment();
    let prepared = PreparedEval::new(StoneGeometry::planes_only(&planes), material)
        .expect("the brilliant has planes");
    let mut sink = ToneSink::new(
        prepared.tone_accumulator(),
        Sky::standard(),
        Head::soft(STANDARD_HEAD_DEG),
        Vec3::Y,
    );
    trace_pose(&prepared, 0.0, FACE_UP_PITCH, FACE_GRID, Some(1), &mut sink).expect("traced");
    sink.into_accumulator()
        .observe_returning(material, ToneIlluminant::for_environment(environment), 0.5)
        .value
        .expect("the tone is measured")
}

/// Fails when the tone read from the leaves does not read the color zones.
#[test]
fn a_half_colored_stone_on_leaves_lies_between_clear_and_fully_colored() {
    let full = zoned_on(
        probe(),
        2.0,
        zoning(clear(), vec![everywhere(colored(0.4))], 0.0),
    );
    let half = zoned_on(
        probe(),
        2.0,
        zoning(clear(), vec![half_space(DVec3::X, 1.0, colored(0.4))], 0.0),
    );
    let clear_material = plain_on(probe(), AbsorptionTensor::isotropic(Vec::new()), 2.0);
    let (tone_clear, tone_full, tone_half) = (
        tone_on_leaves(&clear_material),
        tone_on_leaves(&full),
        tone_on_leaves(&half),
    );
    assert!(
        tone_full.l_star < tone_half.l_star && tone_half.l_star < tone_clear.l_star,
        "{tone_full:?} {tone_half:?} {tone_clear:?}"
    );
}

/// Reversed layers. The colored half on the left equals the colored half on the
/// right up to the stone's mirror symmetry, and both are colored (two halves that read as clear
/// would also count as "mirrored").
#[test]
fn swapping_the_layers_mirrors_the_stone() {
    let clear_tone = tone_of(&clear_stone());
    let left = tone_of(&zoned_probe(
        clear(),
        vec![half_space(DVec3::NEG_X, 0.0, colored(0.4))],
    ));
    let right = tone_of(&zoned_probe(
        clear(),
        vec![half_space(DVec3::X, 0.0, colored(0.4))],
    ));
    assert!(
        left.l_star < clear_tone.l_star - 1.0,
        "{left:?} against {clear_tone:?}"
    );
    assert!(
        right.l_star < clear_tone.l_star - 1.0,
        "{right:?} against {clear_tone:?}"
    );
    assert!(
        (left.l_star - right.l_star).abs() < 1.0,
        "{left:?} {right:?}"
    );
}

/// A pleochroic zone (strong ordinary, no extraordinary absorption) covering the stone gives
/// the tone of the unzoned stone with the same pleochroic tensor: the zones force the principal
/// split of the path.
#[test]
fn a_pleochroic_zone_is_split_over_the_principal_axes() {
    let band = |peak: f32| vec![AbsorptionBand::new(540.0, 80.0, peak)];
    let pleochroic = AbsorptionTensor::uniaxial(band(0.8), Vec::new());
    let unzoned = tone_of(&plain_probe(pleochroic.clone()));
    let isotropic_mean = tone_of(&plain_probe(tensor(0.8)));
    let zoned_material = zoned_probe(
        clear(),
        vec![everywhere(ZoneAbsorption::per_mm(pleochroic))],
    );
    assert!(super::zones_are_pleochroic(&zoned_material));
    let zoned = tone_of(&zoned_material);
    assert!(
        (unzoned.l_star - zoned.l_star).abs() < 0.5,
        "{unzoned:?} {zoned:?}"
    );
    assert!(
        (unzoned.chroma - zoned.chroma).abs() < 0.5,
        "{unzoned:?} {zoned:?}"
    );
    assert!(
        (isotropic_mean.l_star - zoned.l_star).abs() > 0.1,
        "the pleochroic zone is not read as an isotropic one"
    );
}

/// A birefringent zoned stone (sapphire, every ray a mode pair) takes the pair fold with the
/// zone path: a colored zone everywhere equals the same absorption on the plain stone, and is
/// darker than the clear zone.
#[test]
fn a_zoned_birefringent_stone_folds_its_mode_pairs_with_the_zone_paths() {
    let clear_zoned = tone_of(&zoned_on(
        GemMaterial::sapphire(),
        1.0,
        zoning(clear(), vec![everywhere(clear())], 0.0),
    ));
    let zoned = tone_of(&zoned_on(
        GemMaterial::sapphire(),
        1.0,
        zoning(clear(), vec![everywhere(colored(0.4))], 0.0),
    ));
    let plain = tone_of(&plain_on(GemMaterial::sapphire(), tensor(0.4), 1.0));
    assert!(
        zoned.l_star < clear_zoned.l_star - 3.0,
        "{zoned:?} against {clear_zoned:?}"
    );
    assert!(
        (zoned.l_star - plain.l_star).abs() < 0.5,
        "{zoned:?} against {plain:?}"
    );
}

/// A closed cube shell of half edge `half` mm about the origin (12 consistently wound triangles).
fn cube_shape(half: f64) -> ZoneShape {
    let sign = |bit: bool| if bit { half } else { -half };
    let raw: Vec<[f64; 3]> = (0..8u32)
        .map(|i| [sign(i & 1 != 0), sign(i & 2 != 0), sign(i & 4 != 0)])
        .collect();
    let order = [0usize, 1, 3, 2, 4, 5, 7, 6];
    ZoneShape::MeshShell {
        vertices: order.iter().map(|&i| raw[i]).collect(),
        triangles: vec![
            [0, 3, 2],
            [0, 2, 1],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [3, 7, 6],
            [3, 6, 2],
            [0, 4, 7],
            [0, 7, 3],
            [1, 2, 6],
            [1, 6, 5],
        ],
    }
}

/// A mesh-shell zone big enough to hold the stone colors it as a half-space everywhere does.
#[test]
fn a_mesh_shell_zone_around_the_stone_colors_it() {
    let mesh = zoned_probe(
        clear(),
        vec![Zone {
            shape: cube_shape(100.0),
            absorption: colored(0.4),
        }],
    );
    assert!(ZoneTrace::new(&mesh).is_some(), "the shell zoning applies");
    let everywhere_tone = tone_of(&zoned_probe(clear(), vec![everywhere(colored(0.4))]));
    let mesh_tone = tone_of(&mesh);
    assert!(
        (mesh_tone.l_star - everywhere_tone.l_star).abs() < 0.5,
        "{mesh_tone:?}"
    );
    assert!(mesh_tone.l_star < tone_of(&clear_stone()).l_star - 5.0);
}

/// A stone without zones carries no zone state (no kernel, the histogram accumulator for a
/// non-pleochroic material), and a zoning that does not apply (absorption per model unit) is
/// the unzoned stone exactly: the tone has the very bits of the same stone with no zoning.
#[test]
fn a_stone_without_applicable_zones_keeps_the_plain_tone_bit_for_bit() {
    let plain = plain_probe(tensor(0.4));
    assert!(ZoneTrace::new(&plain).is_none());
    let planes = round_brilliant();
    let prepared = PreparedEval::new(StoneGeometry::planes_only(&planes), &plain)
        .expect("the brilliant has planes");
    assert!(!prepared.is_pleochroic());
    assert!(prepared.stone_with_principal().zones.is_none());

    let mut model_unit = zoned_probe(clear(), vec![everywhere(colored(0.9))]);
    model_unit.absorption_unit = AbsorptionUnit::ModelUnit;
    assert!(ZoneTrace::new(&model_unit).is_none());
    let mut unzoned = model_unit.clone();
    unzoned.zoning = None;
    assert_eq!(
        tone_bits(&tone_of(&model_unit)),
        tone_bits(&tone_of(&unzoned)),
        "a zoning that does not apply is the base tone"
    );
}

/// Feeding a ray with no zone path to a zone accumulator (the plain `offer_principal`)
/// makes its tone unavailable; it never falls back to the base tensor. A complete feed measures.
#[test]
fn a_zone_accumulator_never_falls_back_silently() {
    let material = zoned_probe(clear(), vec![everywhere(colored(0.4))]);
    let illuminant = ToneIlluminant::for_environment(environment());
    let observe = |complete: bool| {
        let mut accumulator = ToneAccumulator::with_zone_paths(1.0);
        if complete {
            let mut path = NO_ZONE_PATH;
            path[1][0] = 1.0;
            accumulator.offer_zoned(0.9, 1.0, [1.0, 0.0, 0.0], path);
        } else {
            accumulator.offer_principal(0.9, 1.0, [1.0, 0.0, 0.0]);
        }
        accumulator.observe_returning(&material, illuminant, 1.0)
    };
    let measured = observe(true);
    assert!(matches!(
        measured.coverage.status,
        ObservationStatus::Measured
    ));
    assert!(measured.value.is_some());
    let refused = observe(false);
    assert!(refused.value.is_none());
    assert!(matches!(
        refused.coverage.status,
        ObservationStatus::Unavailable(_)
    ));

    // A zone accumulator on a material that has no zoning is refused too.
    let mut accumulator = ToneAccumulator::with_zone_paths(1.0);
    accumulator.offer_zoned(0.9, 1.0, [1.0, 0.0, 0.0], NO_ZONE_PATH);
    let unzoned = accumulator.observe_returning(&clear_stone(), illuminant, 1.0);
    assert!(unzoned.value.is_none());
}

/// The figures that read no absorption do not move with zones: the pattern stack, the tilt
/// window and the table-up metrics of a zoned stone are those of the clear stone, bit for bit
/// (only the face-up tone and the region lightness read the zones).
#[test]
fn pattern_and_tilt_figures_do_not_move_with_zones() {
    let planes = round_brilliant();
    let stone = || FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let clear_material = clear_stone();
    let zoned = zoned_probe(clear(), vec![half_space(DVec3::X, 0.0, colored(0.9))]);

    let pattern = |material: &GemMaterial| -> PatternStack {
        let request = PatternRequest {
            grid: REGION_LIGHTNESS_GRID,
            rock_deg: [0.0; 3],
            rock_axes_deg: [0.0, 90.0],
            half_cell_shift: false,
        };
        evaluate_pattern_stack_finished(stone(), material, &request, Some(1), &|| false)
            .expect("not cancelled")
    };
    assert_eq!(pattern(&clear_material), pattern(&zoned));

    let tilt = |material: &GemMaterial| -> TiltWindow {
        evaluate_tilt_window_finished_threaded(
            stone(),
            material,
            Some(1),
            5,
            &AtomicBool::new(false),
        )
        .expect("not cancelled")
    };
    assert_eq!(tilt(&clear_material), tilt(&zoned));

    let metrics = |material: &GemMaterial| {
        evaluate_gem_optical_metrics_with_tone_geom(
            StoneGeometry::planes_only(&planes),
            material,
            0.0,
            FRAC_PI_2,
            environment(),
        )
        .0
    };
    assert_eq!(
        format!("{:?}", metrics(&clear_material)),
        format!("{:?}", metrics(&zoned))
    );
}
