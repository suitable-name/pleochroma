//! The tilt job and the zone shares of the metrics answer.

use super::*;

/// The tilt sweep sizes its material by the scene's stone width exactly as the desktop does
/// (`material_for_stone(material, stone_width_mm, planes)`). The width is a tilt input, while the
/// other render-time overrides are not.
#[test]
fn the_tilt_material_is_sized_by_the_stone_width_like_the_desktop() {
    let design = template_design(1);
    let material = MaterialSpec {
        overrides: MaterialOverridesSpec {
            inclusion_sigma_s: 0.3,
            c_axis_override: None,
            edge_rounding_radius: 0.02,
            stone_width_mm: 10.87,
            c_axis_second: None,
        },
        ..MaterialSpec::catalogue("Emerald")
    };
    let (spec, planes) = scene_of(&design, material);
    let params = TiltParams::from_scene(&spec);
    assert_eq!(params.material.overrides.stone_width_mm, 10.87);
    assert_eq!(params.material.overrides.inclusion_sigma_s, 0.0);
    assert_eq!(params.material.overrides.edge_rounding_radius, 0.0);

    let traced =
        resolve_scene_material(&tilt_material_spec(&params.material), &planes).expect("built-in");
    let bare = find_material(&[], "Emerald").cloned().expect("built-in");
    let desktop = pleochroma::render_setup::material_for_stone(bare, 10.87, &planes);
    assert_eq!(traced, desktop);
    assert!(
        (desktop.absorption_path_scale
            - 10.87 / 7.0 / pleochroma::render_setup::MODEL_UNIT_FACE_UP_PATH)
            .abs()
            < 1e-6
    );

    // A different stone size is a different tilt request.
    let mut other = spec;
    other.material.overrides.stone_width_mm = 6.0;
    assert_ne!(params, TiltParams::from_scene(&other));
}

/// The tilt sweep traces the stone in the orientation the scene renders it: the Crystal Axis and
/// the Second Axis reach the traced material, and a new axis is a new tilt request.
#[test]
fn the_tilt_material_keeps_the_stones_crystal_axes() {
    let design = template_design(1);
    let material = MaterialSpec {
        overrides: MaterialOverridesSpec {
            c_axis_override: Some([1.0, 0.0, 0.0]),
            c_axis_second: Some([0.0, 0.0, 1.0]),
            ..MaterialOverridesSpec::default()
        },
        ..MaterialSpec::catalogue("Tanzanite")
    };
    let (spec, planes) = scene_of(&design, material);
    let params = TiltParams::from_scene(&spec);
    assert_eq!(
        params.material.overrides.c_axis_override,
        Some([1.0, 0.0, 0.0])
    );
    assert_eq!(
        params.material.overrides.c_axis_second,
        Some([0.0, 0.0, 1.0])
    );

    let traced =
        resolve_scene_material(&tilt_material_spec(&params.material), &planes).expect("built-in");
    assert_eq!(traced.c_axis, glam::Vec3::X);
    assert_eq!(traced.alpha_axis, Some(glam::Vec3::Z));

    let mut other = spec.clone();
    other.material.overrides.c_axis_override = Some([0.0, 1.0, 0.0]);
    assert_ne!(params, TiltParams::from_scene(&other));
    let mut turned = spec;
    turned.material.overrides.c_axis_second = Some([0.0, 1.0, 0.0]);
    assert_ne!(params, TiltParams::from_scene(&turned));
}

/// The tilt sweep equals the four direct `evaluate_full_axis_profile_at_azimuth_finished_threaded`
/// calls, under the bare resolved material and the scene's facet finishes. The request's
/// overrides change nothing.
#[test]
fn the_tilt_sweep_equals_the_four_direct_axis_profiles() {
    let template = TEMPLATES
        .iter()
        .position(|t| t.name == "Simple Teaching Design")
        .expect("the template exists");
    let design = template_design(i32::try_from(template).expect("few templates") + 1);
    let with_overrides = MaterialSpec {
        overrides: MaterialOverridesSpec {
            inclusion_sigma_s: 2.0,
            c_axis_override: None,
            edge_rounding_radius: 0.02,
            stone_width_mm: 0.0,
            c_axis_second: None,
        },
        ..MaterialSpec::catalogue("Sapphire")
    };
    let (spec, planes) = scene_of(&design, with_overrides);

    // The request as a caller that forgot to drop the overrides would send it.
    let params = TiltParams {
        material: spec.material.clone(),
        ..TiltParams::from_scene(&spec)
    };
    assert_ne!(params, TiltParams::from_scene(&spec));
    let reports = std::cell::RefCell::new(Vec::new());
    let cancel = AtomicBool::new(false);
    let got = run_tilt(
        &params,
        &SolveHooks {
            on_sweep: &|p| reports.borrow_mut().push(p),
            ..SolveHooks::quiet(&cancel)
        },
    );
    let SolveResponse::TiltCurves(result) = got else {
        panic!("expected tilt curves, got {got:?}");
    };

    let bare = find_material(&[], "Sapphire").expect("built-in");
    // The scene's finishes are part of the stone the sweep scores.
    let finishes = resolve_finishes(&spec.finishes, &planes).expect("a girdle list fits");
    assert_eq!(result.axes.len(), PROFILE_AZIMUTHS_DEG.len());
    for (axis, &azimuth) in result.axes.iter().zip(&PROFILE_AZIMUTHS_DEG) {
        let (b, e, w) = evaluate_full_axis_profile_at_azimuth_finished_threaded(
            FinishedStone::new(StoneGeometry::planes_only(&planes), &finishes),
            bare,
            azimuth,
            None,
        );
        assert_eq!(axis.azimuth_deg.to_bits(), azimuth.to_bits());
        let profile = axis.to_profile().expect("181 points each");
        for (name, got, want) in [
            ("brilliance", &profile.brilliance, &b),
            ("extinction", &profile.extinction, &e),
            ("windowing", &profile.windowing, &w),
        ] {
            let got: Vec<u32> = got.iter().map(|v| v.to_bits()).collect();
            let want: Vec<u32> = want.iter().map(|v| v.to_bits()).collect();
            assert_eq!(got, want, "axis {azimuth} {name}");
        }
    }

    // Progress: one report per evaluation, in order, over all 721.
    let reports = reports.into_inner();
    assert_eq!(reports.len(), 721);
    assert!(reports.windows(2).all(|w| w[1].done == w[0].done + 1));
    assert_eq!((reports[0].axis, reports[720].axis), (0, 3));
    assert!(!cancel.load(Ordering::Relaxed));
}

/// The first axis of a tilt response, as the three curves' bits.
fn first_axis_bits(response: SolveResponse) -> Vec<u32> {
    let SolveResponse::TiltCurves(result) = response else {
        panic!("expected tilt curves, got {response:?}");
    };
    let profile = result.axes[0].to_profile().expect("181 points each");
    profile
        .brilliance
        .iter()
        .chain(&profile.extinction)
        .chain(&profile.windowing)
        .map(|v| v.to_bits())
        .collect()
}

/// An all-polished stone is the plain `evaluate_full_axis_profile_at_azimuth` sweep, bit for
/// bit, since an empty finish list changes nothing. The fixture's frosted girdle moves the
/// curves, so the request's finishes reach the sweep.
#[test]
fn the_tilt_sweep_honours_the_finishes_and_a_polished_stone_is_the_plain_sweep() {
    let design = template_design(1);
    let (spec, planes) = scene_of(&design, MaterialSpec::catalogue("Diamond"));
    assert_eq!(spec.finishes, FinishSpec::FrostedGirdle);
    let mut polished = spec.clone();
    polished.finishes = FinishSpec::AllPolished;

    let plain = {
        let bare = find_material(&[], "Diamond").expect("built-in");
        let (b, e, w) =
            evaluate_full_axis_profile_at_azimuth(&planes, bare, PROFILE_AZIMUTHS_DEG[0]);
        b.iter()
            .chain(&e)
            .chain(&w)
            .map(|v| v.to_bits())
            .collect::<Vec<u32>>()
    };
    let swept_polished = first_axis_bits(no_hooks(|hooks| {
        run_tilt(&TiltParams::from_scene(&polished), hooks)
    }));
    assert_eq!(swept_polished, plain, "no frosting is the plain sweep");

    let swept_frosted = first_axis_bits(no_hooks(|hooks| {
        run_tilt(&TiltParams::from_scene(&spec), hooks)
    }));
    assert_ne!(
        swept_frosted, swept_polished,
        "a frosted girdle moves the curves"
    );

    // A finish list longer than the planes is a failed request, not a flat answer.
    let mut too_long = polished;
    too_long.finishes = FinishSpec::PerFacet(vec![true; planes.len() + 1]);
    assert!(matches!(
        no_hooks(|hooks| run_tilt(&TiltParams::from_scene(&too_long), hooks)),
        SolveResponse::AnalysisFailed { .. }
    ));
}

#[test]
fn a_set_cancel_flag_stops_the_sweep_early() {
    let design = template_design(1);
    let (spec, _) = scene_of(&design, MaterialSpec::catalogue("Diamond"));
    let cancel = AtomicBool::new(false);
    let seen = std::cell::Cell::new(0usize);
    let got = run_tilt(
        &TiltParams::from_scene(&spec),
        &SolveHooks {
            on_sweep: &|_| {
                seen.set(seen.get() + 1);
                if seen.get() == 3 {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
            ..SolveHooks::quiet(&cancel)
        },
    );
    assert_eq!(got, SolveResponse::Cancelled);
    assert_eq!(seen.get(), 3, "no evaluation is started after the cancel");
}

#[test]
fn the_status_line_names_the_axis_and_the_points() {
    let text = sweep_status(SweepProgress {
        axis: 1,
        done: 300,
        total: 721,
    });
    assert_eq!(
        text,
        "Tilt sweep: axis 2 of 4 (45\u{b0}) \u{2014} 300 of 721 points"
    );
    let half = sweep_fraction(SweepProgress {
        axis: 2,
        done: 362,
        total: 721,
    });
    // The share of the whole sweep, all four axes: 362 of its 721 points. The count is odd,
    // so no number of points is exactly one half.
    assert!((half - 362.0 / 721.0).abs() < 1e-6, "{half}");
}

/// The Zones (ASET-style) shares and Contrast the Worker sends are the desktop call's
/// `GemOpticalMetrics::aset`, bit for bit.
#[test]
fn the_zone_shares_equal_the_desktop_call_bit_for_bit() {
    let design = template_design(1);
    let (mut spec, planes) = scene_of(&design, MaterialSpec::catalogue("Diamond"));
    spec.finishes = FinishSpec::AllPolished;
    let direct = evaluate_gem_optical_metrics(
        &planes,
        &GemMaterial::diamond(),
        0.61,
        0.47,
        LightingPreset::LightTent.studio(1.0, 0.84, 0.93),
    );
    let want = direct.aset.expect("a stone with geometry has zone shares");
    let got = metrics_of(run_metrics(&mut None, &MetricsParams::from_scene(&spec)));
    let sent = got.aset.expect("the Worker forwards the shares");
    assert_eq!(AsetAreaShares::from(sent), want);
    assert!((0.0..=100.0).contains(&sent.contrast));
}

/// `AsetSharesData` round-trips through postcard and through the core's type, with and
/// without shares in a `MetricsResultData`.
#[test]
fn zone_shares_round_trip_through_postcard() {
    let shares = AsetAreaShares {
        red_pct: 44.0,
        green_pct: 19.0,
        blue_pct: 16.0,
        leak_pct: 9.0,
        lost_pct: 12.0,
        contrast: 27.3,
    };
    assert_eq!(AsetAreaShares::from(AsetSharesData::from(shares)), shares);
    for aset in [Some(AsetSharesData::from(shares)), None] {
        let data = MetricsResultData {
            brilliance_pct: 60.0,
            fire_index: 1.0,
            scintillation_pct: 40.0,
            windowing_pct: 9.0,
            extinction_pct: 30.0,
            scored_under: ScoredUnder::Preset(1),
            doubling_arcmin: 0.0,
            aset,
            measurement: MeasurementData::Measured,
            fire_measured: true,
            scintillation_measured: true,
            active_energy: None,
            budget: None,
            appearance: None,
            ladder: None,
            head_deg: Some(16.0),
            table_up: false,
        };
        let bytes = postcard::to_allocvec(&data).expect("encodes");
        let back: MetricsResultData = postcard::from_bytes(&bytes).expect("decodes");
        assert_eq!(back, data);
    }
}
