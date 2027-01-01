use super::{
    super::codec::{read_message, write_message},
    *,
};
use pleochroma::color::metrics::{
    ActiveEnergy, FIGURE_MODEL_VERSION, FaceAppearance, HeadLadder, LightBudget,
};

fn sample_request() -> PatternScoreRequest {
    PatternScoreRequest {
        request_id: 42,
        scene: crate::messages::test_scene::scene(1, 1),
        model_version: PATTERN_MODEL_VERSION,
        figure_model_version: FIGURE_MODEL_VERSION,
        tilt_rating_range_deg: 30,
        rock: PatternRequest::rock(),
        second: PatternRequest::second_grid(),
        dark_pocket_min_poses: 10,
    }
}

/// A window whose entries inside the range are distinct and whose others are `0.0`.
fn sample_window(max_tilt_deg: u16) -> TiltWindow {
    let axes = (0..TILT_CURVE_AXIS_COUNT)
        .map(|axis| {
            let mut profile = AxisProfile {
                brilliance: [0.0; TILT_CURVE_POINTS_PER_AXIS],
                extinction: [0.0; TILT_CURVE_POINTS_PER_AXIS],
                windowing: [0.0; TILT_CURVE_POINTS_PER_AXIS],
                measured: true,
                extras: None,
            };
            let base = f32::from(u16::try_from(axis).unwrap()) * 1000.0;
            for index in entry_range(max_tilt_deg) {
                let step = f32::from(u16::try_from(index).unwrap());
                profile.brilliance[index] = base + step;
                profile.extinction[index] = base + step + 0.25;
                profile.windowing[index] = base + step + 0.5;
            }
            profile
        })
        .collect();
    TiltWindow { max_tilt_deg, axes }
}

fn sample_metrics() -> GemOpticalMetrics {
    GemOpticalMetrics {
        brilliance_pct: 88.5,
        fire_index: 12.25,
        scintillation_pct: 40.0,
        windowing_pct: 4.5,
        extinction_pct: 7.0,
        doubling_arcmin: 0.0,
        aset: Some(AsetAreaShares {
            red_pct: 30.0,
            green_pct: 40.0,
            blue_pct: 10.0,
            leak_pct: 4.5,
            lost_pct: 2.5,
            contrast: 55.0,
        }),
        measured: true,
        fire_and_scintillation_measured: true,
        fire_measured: true,
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
        status: Some(ObservationStatus::Measured),
        active_energy: Some(ActiveEnergy {
            brilliance_pct: 11.0,
            glare_pct: 12.0,
            brightness_pct: 23.0,
            head_shadow_pct: 13.0,
            unresolved_pct: 0.5,
            samples: 14,
            unresolved_bounds_error: true,
        }),
        budget: Some(LightBudget {
            brilliance_pct: 21.0,
            glare_pct: 22.0,
            head_shadow_pct: 23.0,
            leak_pct: 24.0,
            dark_sky_pct: 9.5,
            unresolved_pct: 0.5,
            samples: 25,
        }),
        appearance: Some(FaceAppearance {
            lit_pct: 31.0,
            window_pct: 32.0,
            extinct_pct: 37.0,
            extinct_by_head_pct: 33.0,
        }),
        ladder: Some(HeadLadder {
            brilliance: [41.0, 42.0, 43.0, 44.0, 45.0],
            glare: [1.0, 2.0, 3.0, 4.0, 5.0],
            sky_brightness: [51.0, 52.0, 53.0],
        }),
    }
}

fn sample_figures(seed: f32) -> PatternFigures {
    let region = |offset: f32| RegionFigures {
        lit_pct: seed + offset,
        observer_pct: 10.0,
        dark_pct: 5.0,
        zone_pct: [30.0, 40.0, 30.0],
        zone_evenness: 0.8,
        static_pct: 12.0,
        flip_pct: 20.0,
        grain_pct: 3.0,
        edge_pct: 25.0,
        direction_spread_deg: 15.0,
        virtual_facets: 9,
        overhead_contrast: 18.0,
    };
    PatternFigures {
        center: region(0.0),
        mid: region(1.0),
        rim: region(2.0),
        face: region(3.0),
    }
}

pub fn sample_result(max_tilt_deg: u16) -> PatternScoreResult {
    PatternScoreResult {
        request_id: 42,
        model_version: PATTERN_MODEL_VERSION,
        figures: sample_figures(50.0),
        second_figures: sample_figures(51.0),
        dark_pocket_pct: 1.5,
        region_lightness: Some([62.0, 48.5, 30.25]),
        table_up: sample_metrics().into(),
        tilt: TiltWindowEntries::from(&sample_window(max_tilt_deg)),
    }
}

fn round_trip<T>(value: &T) -> T
where
    T: Serialize + serde::de::DeserializeOwned,
{
    let mut buf = Vec::new();
    write_message(&mut buf, value).unwrap();
    read_message(&mut std::io::Cursor::new(buf)).unwrap()
}

#[test]
fn pattern_score_request_round_trips() {
    let request = sample_request();
    assert_eq!(round_trip(&request), request);
    assert_eq!(request.validate_fields(), Ok(()));
}

#[test]
fn pattern_score_response_scored_round_trips() {
    let response = PatternScoreResponse::Scored(Box::new(sample_result(30)));
    assert_eq!(round_trip(&response), response);
}

#[test]
fn region_lightness_round_trips_with_and_without_a_value() {
    let request = sample_request();
    for lightness in [Some([62.0, 48.5, 30.25]), None] {
        let mut result = sample_result(30);
        result.region_lightness = lightness;
        assert_eq!(result.validate_for(&request), Ok(()));
        let response = PatternScoreResponse::Scored(Box::new(result));
        assert_eq!(round_trip(&response), response);
    }
    let mut high = sample_result(30);
    high.region_lightness = Some([50.0, 101.0, 50.0]);
    assert!(high.validate_for(&request).is_err());
    let mut nan = sample_result(30);
    nan.region_lightness = Some([f32::NAN, 50.0, 50.0]);
    assert!(nan.validate_for(&request).is_err());
}

#[test]
fn pattern_score_response_cancelled_and_error_round_trip() {
    let cancelled = PatternScoreResponse::Cancelled { request_id: 7 };
    assert_eq!(round_trip(&cancelled), cancelled);
    let error = PatternScoreResponse::Error(ErrorMsg {
        code: 5,
        message: "pattern model 2 is not run here".to_string(),
        request_id: Some(7),
    });
    assert_eq!(round_trip(&error), error);
}

/// Variant order is the wire format: `Scored`, `Cancelled`, `Error`.
#[test]
fn the_response_variants_keep_their_indices() {
    let first = |r: &PatternScoreResponse| postcard::to_allocvec(r).unwrap()[0];
    assert_eq!(
        first(&PatternScoreResponse::Scored(Box::new(sample_result(5)))),
        0
    );
    assert_eq!(first(&PatternScoreResponse::Cancelled { request_id: 1 }), 1);
    assert_eq!(
        first(&PatternScoreResponse::Error(ErrorMsg {
            code: 2,
            message: String::new(),
            request_id: None
        })),
        2
    );
}

#[test]
fn a_window_keeps_exactly_the_entries_of_its_range() {
    let window = sample_window(30);
    let entries = TiltWindowEntries::from(&window);
    assert_eq!(entries.max_tilt_deg, 30);
    assert_eq!(entries.axes.len(), TILT_CURVE_AXIS_COUNT);
    for axis in &entries.axes {
        assert_eq!(axis.brilliance.len(), 61);
        assert_eq!(axis.extinction.len(), 61);
        assert_eq!(axis.windowing.len(), 61);
    }
    // The middle entry is table-up, the first is tilt -30.
    assert_eq!(entries.axes[1].brilliance[30], 1000.0 + 90.0);
    assert_eq!(entries.axes[1].brilliance[0], 1000.0 + 60.0);
    assert_eq!(entries.validate(), Ok(()));
}

#[test]
fn a_window_survives_the_wire_and_the_conversions() {
    for max_tilt_deg in [0, 5, 30, 90] {
        let window = sample_window(max_tilt_deg);
        let entries = TiltWindowEntries::from(&window);
        let decoded = round_trip(&entries);
        assert_eq!(decoded, entries);
        assert_eq!(TiltWindow::try_from(&decoded), Ok(window));
    }
}

#[test]
fn a_window_with_a_wrong_shape_is_refused() {
    let ok = TiltWindowEntries::from(&sample_window(30));
    assert_eq!(ok.validate(), Ok(()));

    let mut short = ok.clone();
    short.axes[2].extinction.pop();
    assert!(short.validate().unwrap_err().contains("axis 2"));

    let mut nan = ok.clone();
    nan.axes[0].windowing[5] = f32::NAN;
    assert!(nan.validate().unwrap_err().contains("non-finite"));

    let mut three = ok.clone();
    three.axes.pop();
    assert!(three.validate().unwrap_err().contains("axes"));

    let mut wide = ok;
    wide.max_tilt_deg = 91;
    assert!(wide.validate().is_err());
    assert!(TiltWindow::try_from(&wide).is_err());
}

#[test]
fn the_table_up_metrics_convert_both_ways_without_loss() {
    let metrics = sample_metrics();
    let wire = TableUpMetrics::from(metrics);
    assert_eq!(round_trip(&wire), wire);
    let back = GemOpticalMetrics::from(wire);
    assert_eq!(TableUpMetrics::from(back), wire);
    assert_eq!(back.aset.map(|aset| aset.contrast), Some(55.0));

    let bare = GemOpticalMetrics {
        aset: None,
        ..metrics
    };
    assert_eq!(TableUpMetrics::from(bare).aset, None);
}

/// the four figure groups travel with their values, and a group that was not measured
/// stays absent. Fails when a conversion drops a group, mixes two or fills an absent one.
#[test]
fn the_result_round_trips_with_a_budget() {
    let response = PatternScoreResponse::Scored(Box::new(sample_result(30)));
    let PatternScoreResponse::Scored(result) = round_trip(&response) else {
        panic!("a scored reply decodes as one");
    };
    let sent = sample_metrics();
    let back = GemOpticalMetrics::from(result.table_up);
    assert_eq!(back.active_energy, sent.active_energy);
    assert_eq!(back.budget, sent.budget);
    assert_eq!(back.appearance, sent.appearance);
    assert_eq!(back.ladder, sent.ladder);
    assert_eq!(back.active_energy.map(|g| g.glare_pct), Some(12.0));
    assert_eq!(back.budget.map(|g| g.leak_pct), Some(24.0));
    assert_eq!(back.appearance.map(|g| g.window_pct), Some(32.0));
    assert_eq!(
        back.ladder.map(|g| g.sky_brightness),
        Some([51.0, 52.0, 53.0])
    );
    assert_eq!(back.status, Some(ObservationStatus::Measured));

    let bare = GemOpticalMetrics {
        measured: false,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
        ..sent
    };
    let back = GemOpticalMetrics::from(round_trip(&TableUpMetrics::from(bare)));
    assert_eq!(back.active_energy, None);
    assert_eq!(back.budget, None);
    assert_eq!(back.appearance, None);
    assert_eq!(back.ladder, None);
    assert_eq!(back.status, None);
    assert!(!back.measured);
}

/// One way to spoil a group of a reply.
struct Spoiling {
    /// The group, in the words the refusal names it with.
    name: &'static str,
    /// Puts a value that is no number into the group.
    spoil: fn(&mut TableUpMetrics),
}

/// a group with a value that is no number, or a group missing from a measured pose, is
/// refused; a value of zero and the groups of an unmeasured pose are not asked for.
#[test]
fn a_reply_with_a_malformed_group_is_refused() {
    let request = sample_request();
    let broken = [
        Spoiling {
            name: "active energy",
            spoil: |t| t.active_energy.as_mut().unwrap().glare_pct = f32::NAN,
        },
        Spoiling {
            name: "light budget",
            spoil: |t| t.budget.as_mut().unwrap().leak_pct = f32::INFINITY,
        },
        Spoiling {
            name: "area classes",
            spoil: |t| t.appearance.as_mut().unwrap().lit_pct = f32::NAN,
        },
        Spoiling {
            name: "head ladder",
            spoil: |t| t.ladder.as_mut().unwrap().glare[2] = f32::NAN,
        },
    ];
    for Spoiling { name, spoil } in broken {
        let mut result = sample_result(30);
        spoil(&mut result.table_up);
        let error = result.validate_for(&request).unwrap_err();
        assert!(error.contains(name), "{name}: {error}");
    }

    let mut missing = sample_result(30);
    missing.table_up.budget = None;
    let error = missing.validate_for(&request).unwrap_err();
    assert!(error.contains("no light budget"), "{error}");
    missing.table_up.measured = false;
    assert_eq!(missing.validate_for(&request), Ok(()));

    let mut zero = sample_result(30);
    zero.table_up.budget.as_mut().unwrap().leak_pct = 0.0;
    assert_eq!(zero.validate_for(&request), Ok(()));
}

/// the figure model is checked beside the pattern model, and the two are not mixed.
#[test]
fn a_request_of_another_figure_model_is_refused() {
    let mut other = sample_request();
    other.figure_model_version = 1;
    assert_eq!(other.validate_versions(1), Ok(()));
    assert_eq!(
        other.validate_versions(2),
        Err("the request is for figure model 1, this build runs model 2".to_string())
    );
    assert!(
        other
            .validate_fields()
            .unwrap_err()
            .contains("figure model 1")
    );

    other.model_version = PATTERN_MODEL_VERSION + 1;
    let both = other.validate_versions(2).unwrap_err();
    assert!(both.contains("pattern model"), "{both}");
}

#[test]
fn a_request_of_another_model_or_with_bad_numbers_is_refused() {
    let mut other_model = sample_request();
    other_model.model_version = PATTERN_MODEL_VERSION + 1;
    assert!(other_model.validate_fields().unwrap_err().contains("model"));

    let mut wide_range = sample_request();
    wide_range.tilt_rating_range_deg = 91;
    assert!(wide_range.validate_fields().is_err());

    let mut tiny_grid = sample_request();
    tiny_grid.rock.grid = 2;
    assert!(tiny_grid.validate_fields().unwrap_err().contains("rock"));

    let mut huge_grid = sample_request();
    huge_grid.second.grid = 5000;
    assert!(huge_grid.validate_fields().unwrap_err().contains("second"));

    let mut flat_rock = sample_request();
    flat_rock.rock.rock_deg[1] = f32::NAN;
    assert!(flat_rock.validate_fields().is_err());
    flat_rock.rock.rock_deg[1] = 90.0;
    assert!(flat_rock.validate_fields().is_err());
    flat_rock.rock.rock_deg[1] = MAX_PATTERN_ROCK_DEG;
    assert_eq!(flat_rock.validate_fields(), Ok(()));
    flat_rock.rock.rock_deg[1] = -0.5;
    assert!(flat_rock.validate_fields().unwrap_err().contains("rock"));
    flat_rock.rock.rock_deg[1] = 0.0;
    assert_eq!(flat_rock.validate_fields(), Ok(()));

    let mut axes = sample_request();
    axes.second.rock_axes_deg[1] = MAX_PATTERN_AXIS_DEG;
    assert_eq!(axes.validate_fields(), Ok(()));
    axes.second.rock_axes_deg[1] = -MAX_PATTERN_AXIS_DEG;
    assert_eq!(axes.validate_fields(), Ok(()));
    axes.second.rock_axes_deg[1] = MAX_PATTERN_AXIS_DEG + 0.5;
    assert!(axes.validate_fields().unwrap_err().contains("second"));
    axes.second.rock_axes_deg[1] = 1.0e30;
    assert!(axes.validate_fields().is_err());
    axes.second.rock_axes_deg[1] = f32::NAN;
    assert!(axes.validate_fields().is_err());

    let mut grids = sample_request();
    grids.rock.grid = MIN_PATTERN_GRID;
    grids.second.grid = MAX_PATTERN_GRID;
    assert_eq!(grids.validate_fields(), Ok(()));
    grids.rock.grid = MIN_PATTERN_GRID - 1;
    assert!(grids.validate_fields().is_err());
    grids.rock.grid = MIN_PATTERN_GRID;
    grids.second.grid = MAX_PATTERN_GRID + 1;
    assert!(grids.validate_fields().is_err());

    let mut poses = sample_request();
    poses.dark_pocket_min_poses = 200;
    assert!(poses.validate_fields().is_err());
}

#[test]
fn a_reply_is_checked_against_its_request() {
    let request = sample_request();
    assert_eq!(sample_result(30).validate_for(&request), Ok(()));

    let mut other_id = sample_result(30);
    other_id.request_id = 43;
    assert!(other_id.validate_for(&request).unwrap_err().contains("43"));

    let mut other_model = sample_result(30);
    other_model.model_version += 1;
    assert!(other_model.validate_for(&request).is_err());

    assert!(
        sample_result(20)
            .validate_for(&request)
            .unwrap_err()
            .contains("range")
    );

    let mut bad_figure = sample_result(30);
    bad_figure.second_figures.rim.edge_pct = f32::INFINITY;
    assert!(bad_figure.validate_for(&request).is_err());

    let mut bad_pocket = sample_result(30);
    bad_pocket.dark_pocket_pct = f32::NAN;
    assert!(bad_pocket.validate_for(&request).is_err());

    let mut bad_table_up = sample_result(30);
    bad_table_up.table_up.brilliance_pct = f32::NAN;
    assert!(bad_table_up.validate_for(&request).is_err());
}
