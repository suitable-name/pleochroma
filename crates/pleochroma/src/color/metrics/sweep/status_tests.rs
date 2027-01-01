use super::*;

fn assert_round_trip(observation: Observation<TiltMeans>, status: &str, reason: Option<&str>) {
    let encoded = toml::to_string(&observation).expect("serializes");
    let payload: toml::Value = toml::from_str(&encoded).expect("valid TOML");
    assert_eq!(
        payload.get("status").and_then(toml::Value::as_str),
        Some(status)
    );
    assert_eq!(payload.get("reason").and_then(toml::Value::as_str), reason);
    let decoded: Observation<TiltMeans> = toml::from_str(&encoded).expect("decodes");
    assert_eq!(decoded, observation);
}

#[test]
fn tilt_reduction_round_trips_zero_partial_and_empty_coverage() {
    let measured = |values| {
        Observation::new(
            Some(values),
            ObservationCoverage::new(ObservationStatus::Measured, 1, 1),
        )
    };
    let complete = reduce_tilt(4, 0.0, |_, _| measured([0.0, 0.0, 0.0]));
    assert_eq!(
        complete.coverage,
        ObservationCoverage::new(ObservationStatus::Measured, 4, 4)
    );
    let zero = complete.value.expect("zero is a measurement");
    assert_eq!(zero.brilliance.to_bits(), 0.0_f32.to_bits());
    assert_eq!(zero.windowing.to_bits(), 0.0_f32.to_bits());
    assert_eq!(zero.extinction.to_bits(), 0.0_f32.to_bits());
    assert_round_trip(complete, "measured", None);

    let partial = reduce_tilt(4, 0.0, |axis, _| match axis {
        0 => measured([0.0, 0.0, 0.0]),
        1 => measured([2.0, 4.0, 6.0]),
        2 => measured([f32::INFINITY, 0.0, 0.0]),
        _ => Observation::unavailable(ObservationReason::NoHits, 1),
    });
    let expected = ObservationStatus::Estimated(ObservationReason::PartialCoverage);
    assert_eq!(partial.coverage, ObservationCoverage::new(expected, 2, 4));
    let means = partial.value.expect("two usable inputs");
    assert_eq!(means.brilliance.to_bits(), 1.0_f32.to_bits());
    assert_eq!(means.extinction.to_bits(), 2.0_f32.to_bits());
    assert_eq!(means.windowing.to_bits(), 3.0_f32.to_bits());
    assert_round_trip(partial, "estimated", Some("partial_coverage"));

    let empty = reduce_tilt(4, 0.0, |_, _| UNSAMPLED);
    assert_eq!(
        empty,
        Observation::unavailable(ObservationReason::NoSamples, 4)
    );
    assert_round_trip(empty, "unavailable", Some("no_samples"));

    let invalid = reduce_tilt(4, 0.0, |_, _| measured([f32::NAN, 0.0, 0.0]));
    assert_eq!(
        invalid,
        Observation::unavailable(ObservationReason::NonFinite, 4)
    );
    assert_round_trip(invalid, "unavailable", Some("non_finite"));
}

#[test]
fn declined_tilt_window_keeps_cancelled_status_and_expected_poses() {
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&[]));
    let material = GemMaterial::diamond();
    let cancel = AtomicBool::new(true);
    for (degrees, expected) in [(0, 1), (90, 721)] {
        let Err(coverage) =
            evaluate_tilt_window_observed(stone, &material, Some(1), degrees, &cancel)
        else {
            panic!("declined batch must not publish a window");
        };
        assert_eq!(
            coverage,
            ObservationCoverage::new(
                ObservationStatus::Cancelled(ObservationReason::CallerStopped),
                0,
                expected,
            )
        );
        assert_round_trip(
            Observation::<TiltMeans>::new(None, coverage),
            "cancelled",
            Some("caller_stopped"),
        );
    }
}

#[test]
fn legacy_tilt_window_rejects_excess_axes_and_out_of_range_window_metadata() {
    let zero = AxisProfile::from(([0.0; 181], [0.0; 181], [0.0; 181]));
    let mut window = TiltWindow {
        max_tilt_deg: 20,
        axes: vec![zero.clone(); 3],
    };
    let partial = observe_tilt_window_means(&window, 0);
    assert_eq!(
        partial.coverage,
        ObservationCoverage::new(
            ObservationStatus::Estimated(ObservationReason::PartialCoverage),
            3,
            4
        )
    );
    assert!(tilt_window_means_within(&window, 0).is_none());
    assert!(small_tilt_windowing(&window).is_none());

    window.axes.extend([zero.clone(), zero]);
    for (limits, axes) in [(20, 5), (91, 4)] {
        window.max_tilt_deg = limits;
        window.axes.truncate(axes);
        let result = observe_tilt_window_means(&window, 0);
        assert_eq!(
            result.coverage,
            ObservationCoverage::new(
                ObservationStatus::Failed(ObservationReason::InvalidInput),
                0,
                4
            )
        );
        assert!(result.value.is_none());
        assert!(tilt_window_means_within(&window, 0).is_none());
        assert!(small_tilt_windowing(&window).is_none());
    }
}

#[test]
fn nonfinite_pose_arrays_and_nested_tilt_values_cannot_be_deserialized_as_observations() {
    let pose =
        "value = [0.0, nan, 0.0]\nstatus = 'measured'\nvalid_samples = 1\nexpected_samples = 1\n";
    assert!(toml::from_str::<Observation<[f32; 3]>>(pose).is_err());
    let partial = "status = 'estimated'\nreason = 'partial_coverage'\nvalid_samples = 1\nexpected_samples = 2\n[value]\nbrilliance = 0.0\nwindowing = inf\nextinction = 0.0\n";
    assert!(toml::from_str::<Observation<TiltMeans>>(partial).is_err());
    let contradictory = "status = 'measured'\nvalid_samples = 1\nexpected_samples = 2\n[value]\nbrilliance = 0.0\nwindowing = 0.0\nextinction = 0.0\n";
    assert!(toml::from_str::<Observation<TiltMeans>>(contradictory).is_err());

    let coverage = ObservationCoverage::new(ObservationStatus::Measured, 1, 1);
    let corrupt = Observation {
        value: Some(TiltMeans {
            brilliance: 0.0,
            windowing: 0.0,
            extinction: f32::NAN,
        }),
        coverage,
    };
    assert!(toml::to_string(&corrupt).is_err());
    assert!(corrupt.measured_value().is_none());
}

/// A stone whose tool carves the whole body away traces no ray into the stone. Every pose
/// of the window then reports no hits, so the 85/5/5 placeholder of the display curves cannot
/// pass a windowing filter or enter a tilt mean.
#[test]
fn a_fully_carved_stone_has_no_hits_at_any_pose_and_no_tilt_mean() {
    let planes = crate::geometry::cuts::StandardGemCuts::standard_round_brilliant();
    let tools = [crate::geometry::tool::ToolPrimitive::ball(
        glam::Vec3::ZERO,
        50.0,
    )];
    let stone = FinishedStone::polished(StoneGeometry {
        planes: &planes,
        tools: &tools,
    });
    let material = GemMaterial::diamond();
    // The ball leaves no entry surface: a ray aimed at the stone from any side meets nothing, so
    // the NoHits below come from the real evaluator's miss, not from a stone that never prepared.
    // The ball (radius 50) holds every point of the stone (a brilliant of radius about 1, its
    // extreme points at most 2 from the origin), so the stone minus the tool is empty.
    for point in [
        glam::Vec3::ZERO,
        glam::Vec3::new(1.0, 0.0, 0.0),
        glam::Vec3::new(0.0, 0.32, 0.0),
        glam::Vec3::new(0.0, -2.0, 0.0),
        glam::Vec3::new(1.5, 0.5, -1.5),
    ] {
        assert!(tools[0].contains(point), "the ball holds {point:?}");
    }
    let prepared = PreparedEval::new_finished(stone, &material)
        .expect("the planes are not empty, so the stone prepares");
    for dir in [
        glam::Vec3::NEG_Y,
        glam::Vec3::Y,
        glam::Vec3::X,
        glam::Vec3::NEG_Z,
    ] {
        let ray = crate::optics::raytracer::Ray {
            origin: -dir * 5.0,
            dir,
        };
        assert!(
            prepared.stone().intersect(ray).is_none(),
            "a ray along {dir:?} meets the carved stone"
        );
    }
    let cancel = AtomicBool::new(false);
    let window = evaluate_tilt_window_observed(stone, &material, Some(1), 5, &cancel)
        .expect("an uncancelled window publishes its poses");
    for axis in 0..PROFILE_AZIMUTHS_DEG.len() {
        for slot in 85..=95 {
            let reading = window
                .pose(axis, slot)
                .expect("every slot of the window exists");
            assert_eq!(
                reading.coverage.status,
                ObservationStatus::Unavailable(ObservationReason::NoHits),
                "axis {axis} slot {slot}"
            );
            assert!(
                reading.measured_value().is_none(),
                "axis {axis} slot {slot}"
            );
        }
    }
    let means = window.means_within(5);
    assert!(means.measured_value().is_none());
    assert!(means.value.is_none());
    let display = window.into_display();
    assert!(display.axes.iter().all(|axis| !axis.measured));
    assert!(observe_tilt_window_means(&display, 5).value.is_none());
    assert!(tilt_window_means_within(&display, 5).is_none());
    assert!(small_tilt_windowing(&display).is_none());
}

/// The whole-profile sweeps (`evaluate_all_axes_profiles*`, plain and stepped) of a stone
/// whose tool removes every point mark every axis unmeasured and carry only the neutral
/// placeholder, so a windowing filter cannot read them and no tilt mean takes them in.
#[test]
fn the_full_sweeps_of_a_fully_carved_stone_are_unmeasured_placeholders() {
    let planes = crate::geometry::cuts::StandardGemCuts::standard_round_brilliant();
    let tools = [crate::geometry::tool::ToolPrimitive::ball(
        glam::Vec3::ZERO,
        50.0,
    )];
    let geom = StoneGeometry {
        planes: &planes,
        tools: &tools,
    };
    let material = GemMaterial::diamond();
    let placeholder = super::super::evaluate::placeholder_metrics();
    let placeholder_bits = [
        placeholder.brilliance_pct.to_bits(),
        placeholder.extinction_pct.to_bits(),
        placeholder.windowing_pct.to_bits(),
    ];
    let profiles = evaluate_all_axes_profiles_geom_threaded(geom, &material, Some(2));
    assert_eq!(profiles.len(), PROFILE_AZIMUTHS_DEG.len());
    for (axis, profile) in profiles.iter().enumerate() {
        assert!(!profile.measured, "axis {axis}");
        for slot in 0..profile.brilliance.len() {
            let bits = [
                profile.brilliance[slot].to_bits(),
                profile.extinction[slot].to_bits(),
                profile.windowing[slot].to_bits(),
            ];
            assert_eq!(bits, placeholder_bits, "axis {axis} slot {slot}");
        }
    }
    let stepped = evaluate_all_axes_profiles_stepped_finished_threaded(
        FinishedStone::polished(geom),
        &material,
        Some(2),
        &mut |_| true,
    )
    .expect("the workers start")
    .expect("the hook never stops the sweep");
    assert_eq!(stepped, profiles);
    let window = TiltWindow {
        max_tilt_deg: 90,
        axes: profiles,
    };
    assert!(observe_tilt_window_means(&window, 90).value.is_none());
    assert!(tilt_window_means_within(&window, 90).is_none());
}

/// A square plate 2 wide and 0.05 thick just below 10 above the model origin
/// (`9.95 <= y <= 10`, `|x| <= 1`, `|z| <= 1`).
///
/// What the cells of a pose do with it: the square about the origin reaches 1 percent past the
/// widest vertex. Edge-on (tilt +-90, the camera looks horizontally) that vertex is at height
/// 10, so the half side is 10.1, the 48 cells are `20.2 / 48 = 0.4208` wide and the highest
/// row runs at `10.1 - 0.2104 = 9.8896`, below the plate; every other row is lower, so no
/// ray meets it: `NoHits`. Table-up and the poses within 5 degrees: the plate covers cells,
/// the light passes its top and leaves through the bottom (windowing near 100), and what it
/// sends back leaves within twice the tilt of the eye, at most 10 degrees, inside the 14
/// degrees the soft head of 16 degrees blocks fully: a measured brilliance of 0.
fn offset_plate() -> Vec<GpuFacetPlane> {
    [
        (glam::Vec3::Y, -10.0),
        (glam::Vec3::NEG_Y, 9.95),
        (glam::Vec3::X, -1.0),
        (glam::Vec3::NEG_X, -1.0),
        (glam::Vec3::Z, -1.0),
        (glam::Vec3::NEG_Z, -1.0),
    ]
    .iter()
    .map(|&(normal, d)| GpuFacetPlane::new(normal, d))
    .collect()
}

/// One real sweep with both kinds of zero (the plate of [`offset_plate`], with the
/// numbers derived there). Table-up hits it and reads a brilliance of
/// exactly 0 (a measurement); the edge-on poses at tilt +-90 miss it with every ray
/// (`NoHits`, no reading). The real zeros stay measurements (a window of 5 degrees takes them
/// in), the misses keep the whole profile unmeasured and show the placeholder, never the zero,
/// and the unmeasured profile enters no mean.
#[test]
fn a_sweep_with_real_zero_readings_and_misses_keeps_the_two_apart() {
    let planes = offset_plate();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let material = GemMaterial::diamond();
    let cancel = AtomicBool::new(false);
    let full = evaluate_tilt_window_observed(stone, &material, Some(2), 90, &cancel)
        .expect("an uncancelled sweep publishes its poses");
    for axis in 0..PROFILE_AZIMUTHS_DEG.len() {
        let table_up = full.pose(axis, 90).expect("the slot exists");
        assert!(table_up.coverage.is_measured(), "axis {axis}");
        let [brilliance, _, windowing] = table_up.measured_value().expect("a real reading");
        assert_eq!(
            brilliance.to_bits(),
            0.0_f32.to_bits(),
            "axis {axis}: a real zero"
        );
        assert!(
            windowing > 80.0,
            "axis {axis}: the plate leaks, windowing {windowing}"
        );
        for slot in [0, 180] {
            let edge_on = full.pose(axis, slot).expect("the slot exists");
            assert_eq!(
                edge_on.coverage.status,
                ObservationStatus::Unavailable(ObservationReason::NoHits),
                "axis {axis} slot {slot}"
            );
            assert!(
                edge_on.measured_value().is_none(),
                "axis {axis} slot {slot}"
            );
        }
    }
    let near = full.means_within(5);
    let zero = near
        .measured_value()
        .expect("the poses within 5 degrees all hit");
    // A ray of an oblique pose that enters near the thin side wall may leave past the head, so
    // the mean of the window is near, not exactly, 0; the table-up reading above is exactly 0.
    assert!(
        zero.brilliance < 1.0,
        "real near-zeros enter the mean: {}",
        zero.brilliance
    );
    assert!(zero.windowing > 80.0, "windowing {}", zero.windowing);
    assert!(
        !full.means_within(90).coverage.is_measured(),
        "the misses are not zeros: the mean over the whole profile is incomplete"
    );

    let placeholder = super::super::evaluate::placeholder_metrics();
    let display = full.into_display();
    for (axis, profile) in display.axes.iter().enumerate() {
        assert!(!profile.measured, "axis {axis}");
        assert_eq!(
            profile.brilliance[90].to_bits(),
            0.0_f32.to_bits(),
            "axis {axis}"
        );
        assert!(profile.windowing[90] > 80.0, "axis {axis}");
        for slot in [0, 180] {
            assert_eq!(
                profile.brilliance[slot].to_bits(),
                placeholder.brilliance_pct.to_bits(),
                "axis {axis} slot {slot}"
            );
            assert_eq!(
                profile.windowing[slot].to_bits(),
                placeholder.windowing_pct.to_bits(),
                "axis {axis} slot {slot}"
            );
        }
    }
    assert!(observe_tilt_window_means(&display, 90).value.is_none());
}
