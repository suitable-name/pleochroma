//! Physical checks on the irradiance table and traced maps.
use super::{
    build::{BuildSettings, TrayShadowInput, build_with_settings},
    lights::LightTable,
    *,
};
use crate::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{
        materials::GemMaterial,
        raytracer::environment::{LightingPreset, rig_irradiance_over_pi},
    },
};
use glam::Vec3;
use std::sync::atomic::AtomicBool;

#[test]
fn gather_table_total_is_the_open_irradiance() {
    for preset in LightingPreset::ALL {
        if preset.is_uv_lamp() || preset == LightingPreset::Aset {
            continue;
        }
        for (yaw, pitch) in [(0.0, 0.0), (0.7, 0.3), (-1.1, -0.2)] {
            let actual = LightTable::gather(preset, yaw, pitch).total;
            let expected =
                std::f64::consts::PI * f64::from(rig_irradiance_over_pi(preset, yaw, pitch));
            assert!(
                (actual - expected).abs() <= expected * 1e-6,
                "{preset:?}: {actual} vs {expected}"
            );
        }
    }
}

fn plate() -> Vec<GpuFacetPlane> {
    [
        (Vec3::X, -10.0),
        (Vec3::NEG_X, -10.0),
        (Vec3::Y, -0.5),
        (Vec3::NEG_Y, -0.5),
        (Vec3::Z, -10.0),
        (Vec3::NEG_Z, -10.0),
    ]
    .into_iter()
    .map(|(n, d)| GpuFacetPlane::new(n, d))
    .collect()
}

fn map(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    preset: LightingPreset,
    size: u32,
    dirs: u32,
    photons: u64,
) -> TrayShadowMap {
    let input = TrayShadowInput {
        geom: StoneGeometry::planes_only(planes),
        material,
        preset,
        yaw: 0.0,
        pitch: 0.6,
        max_bounces: 32,
    };
    // Past the scope check of the public builders: these checks are about the builder's
    // physics, some of them under the even dome.
    let (map, _energy) = super::build::build_with_energy(
        &input,
        TrayShadowQuality::Preview,
        &AtomicBool::new(false),
        &mut |_| {},
        BuildSettings {
            resolution: size,
            directions: dirs,
            photons,
            threads: 1,
            photon_chunk_size: 4_096,
            stream: 0,
        },
    )
    .expect("valid shadow");
    map
}

fn diffuse_transmittance() -> f32 {
    let mut sum = 0.0;
    for i in 0..10_000 {
        let theta = (i as f32 + 0.5) * std::f32::consts::FRAC_PI_2 / 10_000.0;
        let r = crate::renderer::whitted::fresnel::fresnel_unpolarised_f32(theta.cos(), 1.0 / 1.5);
        sum +=
            2.0 * (1.0 - r) / (1.0 + r) * theta.cos() * theta.sin() * std::f32::consts::FRAC_PI_2
                / 10_000.0;
    }
    sum
}

/// Centre wavelength of band `b`, in nanometres.
const fn band_nm(b: usize) -> f32 {
    TRAY_SHADOW_BAND_WIDTH_NM.mul_add(b as f32, TRAY_SHADOW_FIRST_CENTER_NM)
}

/// Mean ratio under the neutral nondispersive plate. All 20 bands have the same physical
/// response, so pooling them preserves the incident sample count of the patch estimate.
fn neutral_plate_centre_mean(m: &TrayShadowMap) -> f32 {
    let mut sum = 0.0;
    for iy in -1..=1 {
        for ix in -1..=1 {
            for band in 0..TRAY_SHADOW_BANDS {
                sum += m.factor_at([ix as f32 * 0.05, iy as f32 * 0.05], band_nm(band));
            }
        }
    }
    sum / (9 * TRAY_SHADOW_BANDS) as f32
}

fn clear_plate_material() -> GemMaterial {
    let material = GemMaterial::new_custom("clear", 1.5, 0.0, 0.0, [0.0; 3]);
    let first_index = material.dispersion.evaluate(band_nm(0)).to_bits();
    for band in 1..TRAY_SHADOW_BANDS {
        assert_eq!(
            material.dispersion.evaluate(band_nm(band)).to_bits(),
            first_index,
            "the neutral plate pools bands and requires a constant index",
        );
    }
    material
}

fn check_clear_plate(size: u32, dirs: u32, photons: u64) {
    let m = map(
        &plate(),
        &clear_plate_material(),
        LightingPreset::IsoHemisphere,
        size,
        dirs,
        photons,
    );
    let value = neutral_plate_centre_mean(&m);
    let expected = diffuse_transmittance();
    assert!(
        (value - expected).abs() < 0.02 * expected,
        "centre {value}, diffuse transmittance {expected}"
    );
}

#[test]
fn a_clear_plate_transmits_its_diffuse_transmittance() {
    // Pool 800,000 incident photons across physically identical bands at the same 2% gate.
    check_clear_plate(32, 64, 800_000);
}

#[test]
#[ignore = "full-resolution photon reference is expensive; run with --ignored"]
fn a_clear_plate_transmits_its_diffuse_transmittance_full() {
    check_clear_plate(512, 1024, 12_000_000);
}

/// A haze coefficient so thick that no photon crosses any interior segment of a stone: the
/// transmitted share `exp(-sigma_s * length)` is zero for every length above `1e-4`.
const THICK_HAZE: f32 = 1.0e6;

#[test]
fn light_reaches_the_paper_under_a_clear_plate() {
    // A thickly hazed body transmits nothing (C is zero) but blocks identically, so the
    // difference of the two maps is the redirected fraction C itself.
    let clear = clear_plate_material();
    let mut matte = clear.clone();
    matte.scattering_sigma_s = THICK_HAZE;
    let build = |material: &GemMaterial| {
        map(
            &plate(),
            material,
            LightingPreset::IsoHemisphere,
            32,
            64,
            200_000,
        )
    };
    let redirected =
        neutral_plate_centre_mean(&build(&clear)) - neutral_plate_centre_mean(&build(&matte));
    let expected = diffuse_transmittance();
    assert!(
        redirected > 0.5 * expected,
        "redirected fraction {redirected} under a clear plate, diffuse transmittance {expected}"
    );
}

#[test]
fn an_opaque_plate_casts_a_full_shadow() {
    // `new_custom` converts RGB peaks to three Gaussian absorption bands; the
    // finite peaks below extinguish paths across the visible spectrum without
    // switching to the scattering shortcut.
    let material = GemMaterial::new_custom("opaque", 1.5, 0.0, 0.0, [1.0e6; 3]);
    let m = map(
        &plate(),
        &material,
        LightingPreset::IsoHemisphere,
        32,
        64,
        200_000,
    );
    assert!(m.factor_at([0.0, 0.0], 550.0) < 0.02);
    assert!(m.factor_at([0.95, 0.0], 550.0) > 0.98);
}

#[test]
fn the_stone_never_creates_light() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let input = TrayShadowInput {
        geom: StoneGeometry::planes_only(&planes),
        material: &material,
        preset: LightingPreset::DaylightDome,
        yaw: 0.0,
        pitch: 0.6,
        max_bounces: 32,
    };
    let (_, energy) = super::build::build_with_energy(
        &input,
        TrayShadowQuality::Preview,
        &AtomicBool::new(false),
        &mut |_| {},
        BuildSettings {
            resolution: 32,
            directions: 64,
            photons: 200_000,
            threads: 1,
            photon_chunk_size: 65_536,
            stream: 0,
        },
    )
    .expect("valid shadow");
    for (band, balance) in energy.iter().enumerate() {
        assert!(
            *balance >= 0.0,
            "band {band}: net absorbed irradiance {balance}"
        );
    }
}

/// The same balance at a larger extent: a low sun lengthens the map to eight radii (and doubles
/// its resolution), so the energy stages run on a different frame than the dome's.
#[test]
fn a_low_sun_stone_never_creates_light_either() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let input = TrayShadowInput {
        geom: StoneGeometry::planes_only(&planes),
        material: &material,
        preset: LightingPreset::DaylightSun,
        yaw: 0.0,
        pitch: 0.15,
        max_bounces: 32,
    };
    let (m, energy) = super::build::build_with_energy(
        &input,
        TrayShadowQuality::Preview,
        &AtomicBool::new(false),
        &mut |_| {},
        BuildSettings {
            resolution: 32,
            directions: 64,
            photons: 200_000,
            threads: 1,
            photon_chunk_size: 65_536,
            stream: 0,
        },
    )
    .expect("valid shadow");
    let (_, minimum, _) = brilliant_frames(0.15);
    assert!(
        m.half_extent() > minimum.half_extent,
        "the map is the larger frame"
    );
    for (band, balance) in energy.iter().enumerate() {
        assert!(
            *balance >= 0.0,
            "band {band}: net absorbed irradiance {balance}"
        );
    }
}

/// The total weight the photons of one chunk deposit on the tray, through a brilliant with the
/// haze coefficient `sigma_s`.
fn deposited_weight(sigma_s: f32) -> f64 {
    let planes = StandardGemCuts::standard_round_brilliant();
    deposited_weight_through(StoneGeometry::planes_only(&planes), sigma_s, true)
}

/// [`deposited_weight`] through `geom`, with the photon tracer told the stone is `convex` or not.
fn deposited_weight_through(geom: StoneGeometry<'_>, sigma_s: f32, convex: bool) -> f64 {
    use super::{
        geometry::{StoneFrame, StoneHit},
        photons::{PhotonCtx, trace_chunk},
    };
    use crate::renderer::whitted::tint::BinnedAbsorption;
    let frame = StoneFrame::new(geom).expect("valid stone");
    let stone = StoneHit::new(geom);
    assert!(stone.hits(
        frame.sphere_center + Vec3::Y * (2.0 * frame.sphere_radius),
        Vec3::NEG_Y
    ));
    let lights = LightTable::emission(LightingPreset::DaylightDome, 0.0, 0.6);
    let absorption = BinnedAbsorption::NONE;
    let context = PhotonCtx {
        frame: &frame,
        stone: &stone,
        table: &lights,
        n: [1.5; TRAY_SHADOW_BANDS],
        absorption: &absorption,
        zoned: None,
        sigma_s,
        convex,
        max_bounces: 8,
        weight: 1.0,
    };
    let mut deposits = Vec::new();
    assert!(trace_chunk(&context, 0, 0, 4096, &mut deposits, |_| false));
    deposits.iter().map(|d| f64::from(d.weight)).sum()
}

/// On a convex stone the outside-intersection fast path agrees with testing every exit.
#[test]
fn convex_early_escape_agrees_with_boundary_checks() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let geom = StoneGeometry::planes_only(&planes);
    let retested = deposited_weight_through(geom, 0.0, false);
    let fast = deposited_weight_through(geom, 0.0, true);
    assert!(retested > 0.0 && fast > 0.0);
    assert!(
        (retested - fast).abs() <= 1e-9 * fast,
        "{retested} vs {fast}"
    );
}

/// A thick haze dims the stone's deposit; this alone also passes under a binary opaque
/// rule, so the continuous guard is `a_haze_dims_the_deposited_light_continuously`.
#[test]
fn a_thick_haze_lets_almost_no_light_through_the_stone() {
    // Only the surface reflections that leave the entry facet downward reach the tray.
    let clear = deposited_weight(0.0);
    let thick = deposited_weight(THICK_HAZE);
    assert!(clear > 0.0);
    assert!(
        thick < 0.25 * clear,
        "thick haze deposits {thick}, a clear stone {clear}"
    );
}

/// The weight falls strictly with the haze and a haze of 1e-6 stays within 1e-3 of the
/// clear stone; a binary opaque rule (any `sigma_s` above zero blocks the photon) fails the
/// second assertion.
#[test]
fn a_haze_dims_the_deposited_light_continuously() {
    // Each step of the haze removes light: the deposited weight falls strictly, and a haze of
    // 1e-6 changes it by no more than its own optical thickness over the stone allows.
    let weights = [0.0, 1.0e-6, 0.3, 1.0, 3.0, THICK_HAZE].map(deposited_weight);
    for pair in weights.windows(2) {
        assert!(pair[1] < pair[0], "weights not decreasing: {weights:?}");
    }
    assert!(
        weights[1] > 0.999 * weights[0],
        "a trace of haze must not cast a shadow: {weights:?}"
    );
}

/// The centre of the shadow darkens strictly with the haze and a thick haze casts a full
/// shadow; a binary opaque rule makes the middle values equal.
#[test]
fn a_haze_darkens_the_shadow_monotonically() {
    let centre = |sigma_s: f32| {
        let mut material = clear_plate_material();
        material.scattering_sigma_s = sigma_s;
        neutral_plate_centre_mean(&map(
            &plate(),
            &material,
            LightingPreset::IsoHemisphere,
            32,
            64,
            200_000,
        ))
    };
    let values = [0.0, 0.5, 2.0, 8.0, THICK_HAZE].map(centre);
    assert!(
        values[1] < values[0] - 1.0e-3,
        "the centre of the shadow must darken with the haze: {values:?}"
    );
    for pair in values.windows(2) {
        assert!(
            pair[1] < pair[0],
            "the centre of the shadow must darken with the haze: {values:?}"
        );
    }
    assert!(
        values[4] < 0.05,
        "a thick haze casts a full shadow: {values:?}"
    );
}

#[test]
fn ruby_absorption_transmits_more_red_than_green() {
    let material = GemMaterial::ruby();
    let environment = LightingPreset::LightTent.studio(1.0, 0.0, 0.6);
    let absorption = crate::renderer::whitted::tint::binned_absorption_for(&material, environment);
    let transmission = super::photons::band_transmittance(&absorption, Vec3::Y, 1.0);
    let red = transmission[12..20].iter().sum::<f32>() / 8.0;
    let green = transmission[6..=8].iter().sum::<f32>() / 3.0;
    assert!(red > green, "red {red}, green {green}");
}

#[test]
fn diamond_has_normal_dispersion_between_shadow_bands() {
    let material = GemMaterial::diamond();
    assert!(material.dispersion.evaluate(390.0) > material.dispersion.evaluate(770.0));
}

#[test]
fn a_ruby_casts_a_red_shadow() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let m = map(
        &planes,
        &GemMaterial::ruby(),
        LightingPreset::LightTent,
        32,
        64,
        200_000,
    );
    let red = (12..20)
        .map(|b| m.factor_at([0.0, 0.0], band_nm(b)))
        .sum::<f32>()
        / 8.0;
    let green = (6..=8)
        .map(|b| m.factor_at([0.0, 0.0], band_nm(b)))
        .sum::<f32>()
        / 3.0;
    assert!(red >= 1.2 * green, "red {red}, green {green}");
}

#[test]
fn a_diamond_spreads_its_caustics_by_wavelength() {
    // A wedge gives a known refraction direction, unlike a many-facet centroid whose
    // sign depends on its mix of paths. It is still a diamond dispersion curve.
    let slope = 0.25_f32;
    let normal = Vec3::new(0.0, 1.0, -slope).normalize();
    let planes: Vec<_> = [
        (Vec3::X, -2.0),
        (Vec3::NEG_X, -2.0),
        (Vec3::NEG_Y, -0.5),
        (Vec3::Z, -2.0),
        (Vec3::NEG_Z, -2.0),
        (normal, -0.5 / slope.mul_add(slope, 1.0).sqrt()),
    ]
    .into_iter()
    .map(|(n, d)| GpuFacetPlane::new(n, d))
    .collect();
    let diamond = GemMaterial::diamond();
    let m = map(
        &planes,
        &diamond,
        LightingPreset::DaylightSun,
        32,
        64,
        200_000,
    );
    let mut absorber = diamond.clone();
    absorber.scattering_sigma_s = THICK_HAZE;
    let blocked = map(
        &planes,
        &absorber,
        LightingPreset::DaylightSun,
        32,
        64,
        200_000,
    );
    let side = usize::try_from(m.resolution()).expect("resolution fits usize");
    let centroid = |band: usize| {
        let mut weighted = Vec3::ZERO;
        let mut sum = 0.0;
        for y in 0..side {
            for x in 0..side {
                let index = (y * side + x) * 20 + band;
                let value = (m.factors()[index] - blocked.factors()[index]).max(0.0);
                weighted += Vec3::new(x as f32, 0.0, y as f32) * value;
                sum += value;
            }
        }
        if sum > 0.0 { weighted / sum } else { weighted }
    };
    let incoming = -crate::optics::studio_rig::StudioRig::new(0.0, 0.6).key_dir;
    let predicted = |wavelength| {
        let n = diamond.dispersion.evaluate(wavelength);
        let inside =
            crate::renderer::whitted::fresnel::refract(incoming, normal, 1.0 / n).expect("entry");
        let out = crate::renderer::whitted::fresnel::refract(inside, Vec3::Y, n).expect("exit");
        let entry = Vec3::new(0.0, 0.5, 0.0);
        let exit = entry + inside * ((-0.5 - entry.y) / inside.y);
        out.z.mul_add((-0.51 - exit.y) / out.y, exit.z)
    };
    let expected = predicted(390.0) - predicted(770.0);
    let actual = centroid(0).z - centroid(19).z;
    assert!(
        actual * expected > 0.0,
        "centroid shift {actual}, predicted {expected}"
    );
}

#[test]
fn a_round_brilliant_separates_extreme_band_caustics() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();
    let m = map(
        &planes,
        &diamond,
        LightingPreset::DaylightSun,
        32,
        64,
        200_000,
    );
    let mut absorber = diamond;
    absorber.scattering_sigma_s = THICK_HAZE;
    let blocked = map(
        &planes,
        &absorber,
        LightingPreset::DaylightSun,
        32,
        64,
        200_000,
    );
    let side = usize::try_from(m.resolution()).expect("resolution fits usize");
    let centroid = |band: usize| {
        let mut weighted = Vec3::ZERO;
        let mut sum = 0.0;
        for y in 0..side {
            for x in 0..side {
                let index = (y * side + x) * 20 + band;
                let value = (m.factors()[index] - blocked.factors()[index]).max(0.0);
                weighted += Vec3::new(x as f32, 0.0, y as f32) * value;
                sum += value;
            }
        }
        if sum > 0.0 { weighted / sum } else { weighted }
    };
    // The centroids are in texel units: float noise is far below a thousandth of a texel.
    assert!((centroid(0) - centroid(19)).length() > 1e-3);
}

/// The frame of the round brilliant for a sun at `pitch`, with the stone's vertices and the
/// frame of the minimum extent.
fn brilliant_frames(
    pitch: f32,
) -> (
    super::geometry::StoneFrame,
    super::geometry::StoneFrame,
    Vec<Vec3>,
) {
    use super::{geometry::StoneFrame, lights::shadow_light_dirs};
    use crate::optics::raytracer::environment::tray_plane::solid_vertices;
    let planes = StandardGemCuts::standard_round_brilliant();
    let geom = StoneGeometry::planes_only(&planes);
    let dirs = shadow_light_dirs(LightingPreset::DaylightSun, 0.0, pitch);
    assert!(!dirs.is_empty(), "a sun is a discrete light");
    (
        StoneFrame::for_lights(geom, &dirs).expect("valid stone"),
        StoneFrame::new(geom).expect("valid stone"),
        solid_vertices(geom).expect("closed stone"),
    )
}

#[test]
fn a_light_at_forty_five_degrees_keeps_the_minimum_extent_bit_for_bit() {
    let (frame, minimum, _) = brilliant_frames(std::f32::consts::FRAC_PI_4);
    assert_eq!(frame.half_extent.to_bits(), minimum.half_extent.to_bits());
    assert_eq!(frame.resolution_scale.to_bits(), 1.0_f32.to_bits());
}

#[test]
fn lighting_without_a_discrete_light_keeps_the_minimum_extent() {
    use super::lights::shadow_light_dirs;
    assert_eq!(
        shadow_light_dirs(LightingPreset::IsoHemisphere, 0.0, 0.15),
        [] as [Vec3; 0]
    );
    assert_eq!(
        shadow_light_dirs(LightingPreset::DaylightDome, 0.0, 0.15),
        [] as [Vec3; 0]
    );
}

#[test]
fn a_built_map_follows_its_extent_and_resolution() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let input = TrayShadowInput {
        geom: StoneGeometry::planes_only(&planes),
        material: &material,
        preset: LightingPreset::DaylightSun,
        yaw: 0.0,
        pitch: 0.15,
        max_bounces: 8,
    };
    let (frame, minimum, _) = brilliant_frames(0.15);
    let m = build_with_settings(
        &input,
        TrayShadowQuality::Preview,
        &AtomicBool::new(false),
        &mut |_| {},
        BuildSettings {
            resolution: 8,
            directions: 8,
            photons: 4_097,
            photon_chunk_size: 256,
            stream: 0,
            threads: 1,
        },
    )
    .expect("small map");
    assert_eq!(m.half_extent().to_bits(), frame.half_extent.to_bits());
    assert!(m.half_extent() > minimum.half_extent);
    let grown = crate::cast::f32_to_u32((8.0 * frame.resolution_scale).round());
    assert!(grown > 8 && grown <= 16, "the frame grows the resolution");
    assert_eq!(m.resolution(), grown);
    let side = usize::try_from(grown).expect("resolution fits usize");
    assert_eq!(m.factors().len(), side * side * TRAY_SHADOW_BANDS);
}

/// The side of a built map is its base size times the frame scale, so a
/// small frame (a sun at 45 degrees, whose shadows fit the minimum map) keeps the base size and a
/// large frame (a low sun) gets a larger map, never beyond twice the base; `physics.md` states
/// the Final size as a base that grows with the frame.
#[test]
fn a_small_frame_keeps_the_base_size_and_a_large_frame_grows_it() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let side_for = |pitch: f32| {
        let input = TrayShadowInput {
            geom: StoneGeometry::planes_only(&planes),
            material: &material,
            preset: LightingPreset::DaylightSun,
            yaw: 0.0,
            pitch,
            max_bounces: 8,
        };
        build_with_settings(
            &input,
            TrayShadowQuality::Final,
            &AtomicBool::new(false),
            &mut |_| {},
            BuildSettings {
                resolution: 8,
                directions: 8,
                photons: 4_097,
                photon_chunk_size: 256,
                stream: 0,
                threads: 1,
            },
        )
        .expect("small map")
        .resolution()
    };
    let small = side_for(std::f32::consts::FRAC_PI_4);
    let large = side_for(0.15);
    assert_eq!(
        small, 8,
        "a frame that fits the minimum map keeps the base size"
    );
    assert!(
        large > small && large <= 16,
        "a large frame grows the map, at most twice: {large}"
    );
}
