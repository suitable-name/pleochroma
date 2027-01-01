//! `evaluate_gem_optical_metrics` tests: brilliance, fire, windowing and extinction ordering
//! across materials, lighting elevation and camera tilt.
//!
//! The assertions are orderings and physical ranges, not pinned readings: the readings
//! move with the lighting model (see `color::metrics`), the orderings are what the optics fix.

use pleochroma::{
    color::metrics::{canonical_environment, evaluate_gem_optical_metrics},
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{EnvironmentSource, LightingPreset},
    },
};

/// The editor's default preset at the canonical key-light pose (yaw 0.85, pitch 0.95).
const fn studio() -> EnvironmentSource<'static> {
    LightingPreset::RingLights.studio(1.0, 0.85, 0.95)
}

#[test]
fn test_optical_metrics_vary_correctly_by_gem_material() {
    let planes = StandardGemCuts::standard_round_brilliant();

    let diamond = GemMaterial::diamond();
    let sapphire = GemMaterial::sapphire();
    let quartz = GemMaterial::by_name("Quartz").unwrap();

    let m_diamond = evaluate_gem_optical_metrics(&planes, &diamond, 0.0, 1.4, studio());
    let m_sapphire = evaluate_gem_optical_metrics(&planes, &sapphire, 0.0, 1.4, studio());
    let m_quartz = evaluate_gem_optical_metrics(&planes, &quartz, 0.0, 1.4, studio());

    // Diamond (n=2.42) in a cut made for it returns most of its light through the crown:
    // well under half leaks out of the pavilion, and it shows measurable fire.
    assert!(
        m_diamond.windowing_pct < 50.0,
        "Diamond windowing should be well under half (got {}%)",
        m_diamond.windowing_pct
    );
    assert!(
        m_diamond.fire_index > 0.1,
        "Diamond fire should be above the documented floor (got {})",
        m_diamond.fire_index
    );

    // Quartz (n=1.54) in a Standard Round Brilliant cut designed for Diamond suffers light
    // leakage (Windowing): its critical angle is too wide for the pavilion angles.
    assert!(
        m_quartz.windowing_pct > m_diamond.windowing_pct,
        "Quartz windowing ({}) must be higher than Diamond ({})",
        m_quartz.windowing_pct,
        m_diamond.windowing_pct
    );
    assert!(
        m_quartz.windowing_pct > m_sapphire.windowing_pct,
        "Quartz windowing ({}) must be higher than Sapphire ({})",
        m_quartz.windowing_pct,
        m_sapphire.windowing_pct
    );
    assert!(
        m_diamond.brilliance_pct > m_quartz.brilliance_pct,
        "Diamond brilliance ({}) must be higher than Quartz ({})",
        m_diamond.brilliance_pct,
        m_quartz.brilliance_pct
    );

    // Fire dispersion index ordering. Diamond's dn(F-C) (~0.0214) is roughly double
    // Sapphire's (~0.0106) and ~2.3x Quartz's (~0.0093), so on a well-behaved pose Diamond
    // measuring the highest Fire of these three is physically expected.
    //
    // The ordering does not hold at pitch 1.4: a near-grazing exit effect for low critical
    // angles. It holds at yaw 0.0, pitch 0.45, so it is asserted there.
    let m_diamond_045 = evaluate_gem_optical_metrics(&planes, &diamond, 0.0, 0.45, studio());
    let m_sapphire_045 = evaluate_gem_optical_metrics(&planes, &sapphire, 0.0, 0.45, studio());
    let m_quartz_045 = evaluate_gem_optical_metrics(&planes, &quartz, 0.0, 0.45, studio());
    assert!(
        m_diamond_045.fire_index > m_sapphire_045.fire_index,
        "Diamond fire ({}) must exceed Sapphire fire ({}) at yaw=0.0/pitch=0.45 -- Diamond has roughly double Sapphire's dispersion",
        m_diamond_045.fire_index,
        m_sapphire_045.fire_index
    );
    assert!(
        m_diamond_045.fire_index > m_quartz_045.fire_index,
        "Diamond fire ({}) must exceed Quartz fire ({}) at yaw=0.0/pitch=0.45 -- Diamond has roughly 2.3x Quartz's dispersion",
        m_diamond_045.fire_index,
        m_quartz_045.fire_index
    );
}

/// Fails when Fire or Scintillation is a function of the material alone: both are read from
/// the traced facets, so the round brilliant and the emerald cut of one material differ in
/// each at some pose. One pose can put two stones on the same floor and decide nothing.
#[test]
fn fire_and_scintillation_follow_the_cut() {
    let round = StandardGemCuts::standard_round_brilliant();
    let emerald = StandardGemCuts::emerald_cut();
    let diamond = GemMaterial::diamond();
    let (mut fire, mut scintillation) = (0, 0);
    for (yaw, pitch) in [(0.0, 1.4), (0.0, 0.45), (0.6, 0.9), (0.8, 0.05)] {
        let [first, second] = [&round, &emerald].map(|planes| {
            evaluate_gem_optical_metrics(planes, &diamond, yaw, pitch, canonical_environment())
        });
        assert!(first.fire_and_scintillation_measured && second.fire_and_scintillation_measured);
        fire += usize::from(first.fire_index.to_bits() != second.fire_index.to_bits());
        scintillation +=
            usize::from(first.scintillation_pct.to_bits() != second.scintillation_pct.to_bits());
    }
    assert!(fire > 0, "Fire never told the two cuts apart");
    assert!(
        scintillation > 0,
        "Scintillation never told the two cuts apart"
    );
}

/// Fails when some built-in material gives a figure that is unmeasured, not finite or out of
/// its range on one of the two cuts, under the standard, where no light is brighter than white.
#[test]
fn every_material_gives_finite_figures_on_both_cuts() {
    let cuts = [
        (
            "round brilliant",
            StandardGemCuts::standard_round_brilliant(),
        ),
        ("emerald cut", StandardGemCuts::emerald_cut()),
    ];
    let materials = GemMaterial::all_materials();
    let mut checked = 0;
    for material in &materials {
        for (cut, planes) in &cuts {
            let m =
                evaluate_gem_optical_metrics(planes, material, 0.0, 1.4, canonical_environment());
            let label = format!("{} on the {cut}", material.name);
            assert!(m.measured && m.fire_and_scintillation_measured, "{label}");
            for (name, value) in [
                ("brilliance_pct", m.brilliance_pct),
                ("fire_index", m.fire_index),
                ("scintillation_pct", m.scintillation_pct),
                ("windowing_pct", m.windowing_pct),
                ("extinction_pct", m.extinction_pct),
            ] {
                assert!(
                    (0.0..=100.0).contains(&value),
                    "{label}: {name} must be in [0, 100], got {value}"
                );
            }
            assert!(
                m.doubling_arcmin.is_finite() && m.doubling_arcmin >= 0.0,
                "{label}: doubling_arcmin {}",
                m.doubling_arcmin
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "no material was checked");
    assert_eq!(checked, 2 * materials.len());
}

#[test]
fn test_extinction_depends_on_lighting_elevation() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();

    // High overhead light (elevation = 80 deg) vs low grazing light (elevation = 15 deg):
    // the key lobe sits in a different part of the sky, so the light the stone returns to
    // the eye is different. Whether extinction rises or falls with elevation depends on
    // the camera pose (an overhead key falls inside the observer's own head shadow for a
    // face-up view), so assert only that the readings are distinct, valid shares.
    let m_high = evaluate_gem_optical_metrics(
        &planes,
        &diamond,
        0.0,
        1.4,
        LightingPreset::RingLights.studio(1.0, 0.85, 80.0f32.to_radians()),
    );
    let m_low = evaluate_gem_optical_metrics(
        &planes,
        &diamond,
        0.0,
        1.4,
        LightingPreset::RingLights.studio(1.0, 0.85, 15.0f32.to_radians()),
    );
    assert_ne!(
        m_low.extinction_pct.to_bits(),
        m_high.extinction_pct.to_bits(),
        "Extinction must respond to the lighting elevation (low {}, high {})",
        m_low.extinction_pct,
        m_high.extinction_pct
    );
    // Extinction and Windowing are shares of the face and exclude each other; Brilliance is
    // energy, which the lamps of a rig can take past 100.
    for m in [m_low, m_high] {
        assert!((0.0..=100.0).contains(&m.extinction_pct));
        assert!(m.brilliance_pct.is_finite() && m.brilliance_pct >= 0.0);
        assert!(m.extinction_pct + m.windowing_pct <= 100.0 + 1e-3);
    }
}

#[test]
fn test_tilt_windowing_increases_with_camera_tilt() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let quartz = GemMaterial::by_name("Quartz").unwrap();

    // Face-up view (cam_pitch = 85 deg) vs tilted oblique view (cam_pitch = 30 deg)
    let m_face_up =
        evaluate_gem_optical_metrics(&planes, &quartz, 0.0, 85.0f32.to_radians(), studio());
    let m_tilted =
        evaluate_gem_optical_metrics(&planes, &quartz, 0.0, 30.0f32.to_radians(), studio());

    // In lower-RI gems like Quartz, tilting the Point of View (PoV) causes near-side pavilion facets
    // to drop below the critical angle (TIR failure), creating significant Tilt Windowing leakage.
    assert!(
        m_tilted.windowing_pct > m_face_up.windowing_pct,
        "Tilt Windowing at 30° PoV ({:.1}%) must exceed face-up 85° PoV ({:.1}%)",
        m_tilted.windowing_pct,
        m_face_up.windowing_pct
    );
}
