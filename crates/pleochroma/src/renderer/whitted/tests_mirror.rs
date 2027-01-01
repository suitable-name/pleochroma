//! CPU checks of the tray reflection split at the chain's escape sites (no GPU needed). The
//! worklist-overflow fallback is tested beside `Worklist` in `chain.rs`.

use glam::Vec3;

use super::{
    WhittedEnv, WhittedPrep,
    chain::{ChainCutoff, ChainStart, trace_chain, trace_chain_counting_pruned},
    fresnel::fresnel_unpolarised_f32,
    tests_shadow::{EXPOSURE, PITCH, RATIOS, TRAY, YAW, bits, lit, map},
};
use crate::{
    geometry::GpuFacetPlane,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, LightingPreset, Ray, build_plane_soa,
            environment::TrayMirror,
        },
    },
    renderer::{engine::RayOptions, frame_scene::FrameScene},
};

const OBSERVER: Vec3 = Vec3::Y;
/// A diamond-like index; the cube's reflectance at the test angle is well above a percent.
const N: f32 = 2.417;

/// The largest per-channel difference, relative to the larger magnitude (at least 1).
fn distance(a: Vec3, b: Vec3) -> f32 {
    (a - b).abs().max_element() / a.abs().max_element().max(b.abs().max_element()).max(1.0)
}

/// A cube of half-width 0.5 about the origin.
fn cube() -> Vec<GpuFacetPlane> {
    [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ]
    .map(|normal| GpuFacetPlane::new(normal, -0.5))
    .to_vec()
}

/// Schlick reflectance at `cos`, evaluated in f64 independently of the kernel's code.
fn schlick(r0: f32, cos: f32) -> f32 {
    let m = 1.0 - f64::from(cos);
    let r0 = f64::from(r0);
    // A reflectance in [0, 1].
    crate::cast::f64_to_f32((1.0 - r0).mul_add(m.powi(5), r0))
}

/// The chain's radiance for `ray` over `planes`, with `max_bounces` bounding the depth.
fn trace(
    planes: &[GpuFacetPlane],
    environment: EnvironmentSource<'_>,
    max_bounces: u32,
    ray: Ray,
) -> Vec3 {
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::diamond();
    let soa = build_plane_soa(planes);
    let scene = FrameScene {
        camera: &camera,
        width: 4,
        height: 4,
        planes,
        facet_finishes: &[],
        material: &material,
        max_bounces,
        environment,
    };
    let prep = WhittedPrep::new(
        &scene,
        Fluorescence::none(),
        RayOptions {
            aa_taps: 1,
            fire: false,
        },
    )
    .expect("prep");
    trace_chain(
        &scene,
        crate::geometry::tool::PreparedTools::none(),
        &soa,
        &prep,
        ChainStart::new(ray, N, OBSERVER),
        None,
    )
}

#[test]
fn a_full_mirror_straight_down_reads_the_sky_straight_up() {
    let mirror = TrayMirror::new(-1.0, 1.0).expect("mirror");
    let ray = Ray {
        origin: Vec3::new(0.0, 1.0, 0.0),
        dir: Vec3::NEG_Y,
    };
    // The eye looks along the sky direction here, so the default head shadow would darken it.
    let source = || lit(TRAY).with_head_shadow(0.0);
    let actual = trace(&[], source().with_tray_mirror(Some(mirror)), 12, ray);
    let sky = WhittedEnv::new(source()).leaf(Vec3::Y, OBSERVER);
    assert!(sky.max_element() > 0.0);
    assert!(distance(actual, sky) < 1e-6, "{actual:?} vs {sky:?}");
}

#[test]
fn a_four_percent_tray_mixes_paper_and_reflection_by_schlick() {
    let mirror = TrayMirror::new(-1.0, 0.04).expect("mirror");
    let dir = Vec3::new(0.6, -0.5, 0.2).normalize();
    let ray = Ray {
        origin: Vec3::new(0.0, 1.0, 0.0),
        dir,
    };
    let actual = trace(&[], lit(TRAY).with_tray_mirror(Some(mirror)), 12, ray);
    let env = WhittedEnv::new(lit(TRAY));
    let fresnel = schlick(0.04, -dir.y);
    assert!(fresnel > 0.04 && fresnel < 1.0);
    let reflected = Vec3::new(dir.x, -dir.y, dir.z);
    let expected = (1.0 - fresnel) * env.leaf_at(ray.origin, dir, OBSERVER)
        + fresnel * env.leaf_at(ray.origin, reflected, OBSERVER);
    assert!(
        distance(actual, expected) < 1e-5,
        "{actual:?} vs {expected:?}"
    );
    // The reflection really contributes: the matte tray alone is a different color.
    let matte = trace(&[], lit(TRAY), 12, ray);
    assert!(distance(actual, matte) > 1e-4);
}

#[test]
fn the_reflected_branch_reaches_the_stone() {
    // The ray lands on the tray beside the cube (x = 0.8), so it never meets the stone on the
    // way down; its reflection climbs back into the cube's +x face.
    let planes = cube();
    let mirror = TrayMirror::new(-0.501, 0.5).expect("mirror");
    let origin = Vec3::new(2.0, 0.0, 0.0);
    let dir = (Vec3::new(0.8, -0.501, 0.0) - origin).normalize();
    let ray = Ray { origin, dir };
    let floor = mirror.hit(origin, dir).expect("floor");
    assert!(floor.point.x > 0.5);
    let env = WhittedEnv::new(lit(TRAY));
    let down = env.leaf_at(origin, dir, OBSERVER);
    let up = env.leaf_at(floor.point, floor.reflected, OBSERVER);
    assert!(up.element_sum() > 0.0);
    // Depth 1: the reflected branch is traced, but the stone's refracted children (depth 2) are
    // dropped. What remains is the paper plus the stone's surface reflection of the mirrored sky
    // off the +x face (cosine `|reflected.x|`, index ratio `1 / N`), leaving with x flipped.
    let actual = trace(&planes, lit(TRAY).with_tray_mirror(Some(mirror)), 1, ray);
    let off_the_stone = Vec3::new(-floor.reflected.x, floor.reflected.y, 0.0);
    let surface = fresnel_unpolarised_f32(floor.reflected.x.abs(), 1.0 / N);
    let reflection = floor.fresnel * surface * env.leaf_at(floor.point, off_the_stone, OBSERVER);
    assert!(reflection.max_element() > 1e-4, "{reflection:?}");
    let expected = (1.0 - floor.fresnel) * down + reflection;
    assert!(
        distance(actual, expected) < 1e-5,
        "{actual:?} vs {expected:?}"
    );
}

#[test]
fn a_shadowed_tray_and_a_mirror_work_together() {
    // No stone: the ray lands on the shadow map's plane. The paper part reads the shadowed
    // tray, the reflected part (upward) never reads the map.
    let shadow = map(RATIOS);
    let mirror = TrayMirror::new(-0.9, 0.5).expect("mirror");
    let origin = Vec3::new(0.0, 1.0, 0.0);
    let dir = Vec3::new(0.3, -0.5, 0.1).normalize();
    let ray = Ray { origin, dir };
    let floor = mirror.hit(origin, dir).expect("floor");
    let source = lit(TRAY).with_tray_shadow(Some(&shadow));
    let actual = trace(&[], source.with_tray_mirror(Some(mirror)), 12, ray);
    let env = WhittedEnv::new(source);
    let expected = (1.0 - floor.fresnel) * env.leaf_at(origin, dir, OBSERVER)
        + floor.fresnel * env.leaf_at(floor.point, floor.reflected, OBSERVER);
    assert!(
        distance(actual, expected) < 1e-5,
        "{actual:?} vs {expected:?}"
    );
    // The shadow really reaches the result: the unshadowed mirror frame differs.
    let unshadowed = trace(&[], lit(TRAY).with_tray_mirror(Some(mirror)), 12, ray);
    assert!(distance(actual, unshadowed) > 1e-4);
}

/// With a unit environment, no absorption and no cutoff, the light a chain returns plus
/// the weight cut at the depth cap is exactly the light sent in.
#[test]
fn a_mirror_over_a_clear_stone_conserves_energy() {
    // A constant environment of radiance 1 and no absorption: every split sums to one.
    let planes = cube();
    let soa = build_plane_soa(&planes);
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::diamond();
    let scene = FrameScene {
        camera: &camera,
        width: 4,
        height: 4,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 64,
        environment: lit(TRAY),
    };
    let mirror = TrayMirror::new(-0.501, 0.5).expect("mirror");
    let origin = Vec3::new(2.0, 0.0, 0.0);
    let dir = (Vec3::new(0.8, -0.501, 0.0) - origin).normalize();
    let mut capped_at = Vec::new();
    for max_depth in [64, 8, 2] {
        let prep = WhittedPrep::for_tests(1.5, Vec3::ZERO, Vec3::ONE, max_depth, 1);
        let prep = WhittedPrep {
            env: prep.env.with_mirror(Some(mirror)),
            ..prep
        };
        let tally = trace_chain_counting_pruned(
            &scene,
            crate::geometry::tool::PreparedTools::none(),
            &soa,
            &prep,
            ChainStart::new(Ray { origin, dir }, 1.5, OBSERVER),
            None,
            ChainCutoff {
                cutoff: 0.0,
                primary: None,
            },
        );
        assert_eq!(tally.pruned, 0, "cutoff 0 prunes nothing");
        let missing = (tally.sum + tally.capped - Vec3::ONE).abs().max_element();
        assert!(
            missing <= 1.0e-4,
            "depth {max_depth}: {tally:?} is {missing} off the light sent in"
        );
        capped_at.push(tally.capped.max_element());
    }
    // Each split keeps a Fresnel fraction of a few percent, so the weight left at depth 64 is
    // below what f32 holds: the production cap loses no light here. The shallow caps cut
    // something, which is what makes the tally a check.
    assert!(
        capped_at[0] < 1.0e-6,
        "the depth-64 cap cuts no measurable light: {capped_at:?}"
    );
    assert!(
        capped_at[1] > 0.0,
        "the depth-8 cap cuts something: {capped_at:?}"
    );
    assert!(
        capped_at[2] > capped_at[1],
        "a lower cap cuts more: {capped_at:?}"
    );
}

/// Under a light that stays with the viewer the Ray-Traced sampler reads neither an
/// attached shadow map nor an attached mirror, and the paper stays lit. Fails if the sampler
/// takes either one past the scope; the control is the lit studio of the other tests here.
#[test]
fn a_viewer_lighting_reads_no_attached_map_or_mirror() {
    let shadow = map([0.05; 3]);
    let mirror = TrayMirror::new(-1.0, 0.5).expect("mirror");
    let ray = Ray {
        origin: Vec3::new(0.0, 1.0, 0.0),
        dir: Vec3::new(0.3, -0.9, 0.1).normalize(),
    };
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        let plain = preset.studio(EXPOSURE, YAW, PITCH).with_backdrop(TRAY);
        let attached = plain
            .with_tray_shadow(Some(&shadow))
            .with_tray_mirror(Some(mirror));
        let env = WhittedEnv::new(attached);
        assert!(env.mirror().is_none(), "{preset:?}");
        assert_eq!(
            bits(env.leaf_at(ray.origin, ray.dir, OBSERVER)),
            bits(WhittedEnv::new(plain).leaf_at(ray.origin, ray.dir, OBSERVER)),
            "{preset:?}"
        );
        assert_eq!(
            bits(trace(&[], attached, 12, ray)),
            bits(trace(&[], plain, 12, ray)),
            "{preset:?}"
        );
        assert!(
            env.leaf(Vec3::NEG_Y, OBSERVER).max_element() > 0.0,
            "{preset:?}: the paper is still lit"
        );
    }
    let attached = lit(TRAY)
        .with_tray_shadow(Some(&shadow))
        .with_tray_mirror(Some(mirror));
    assert_ne!(
        bits(trace(&[], attached, 12, ray)),
        bits(trace(&[], lit(TRAY), 12, ray)),
        "the control: the lit studio reads both"
    );
}

#[test]
fn without_a_mirror_the_chain_is_the_lit_tray_lookup() {
    let ray = Ray {
        origin: Vec3::new(0.0, 1.0, 0.0),
        dir: Vec3::new(0.6, -0.5, 0.2).normalize(),
    };
    let expected = WhittedEnv::new(lit(TRAY)).leaf_at(ray.origin, ray.dir, OBSERVER);
    let plain = trace(&[], lit(TRAY), 12, ray);
    assert_eq!(bits(plain), bits(expected));
    let none = trace(&[], lit(TRAY).with_tray_mirror(None), 12, ray);
    assert_eq!(bits(none), bits(expected));
    // As Lit has no tray to polish: the source drops the mirror.
    let mirror = TrayMirror::new(-1.0, 0.5).expect("mirror");
    let as_lit = trace(&[], lit(0.0).with_tray_mirror(Some(mirror)), 12, ray);
    let as_lit_expected = WhittedEnv::new(lit(0.0)).leaf_at(ray.origin, ray.dir, OBSERVER);
    assert_eq!(bits(as_lit), bits(as_lit_expected));
    // ASET is a direction-only table with no tray to hit: the sampler drops the mirror too.
    let aset = LightingPreset::Aset
        .studio(EXPOSURE, YAW, PITCH)
        .with_backdrop(TRAY)
        .with_tray_mirror(Some(mirror));
    assert!(WhittedEnv::new(aset).mirror().is_none());
}
