//! Tests of the compare window's measuring calls, the tilt averages and the tilt ranges.

use super::*;
use crate::metric_deltas::{
    DEFAULT_SUBJECT, DeltaMetric, describe_metric_deltas, describe_metric_deltas_within, judge,
    tests::{base, tilt},
};
use pleochroma::{
    color::metrics::{
        canonical_environment, evaluate_all_axes_profiles_stepped_finished_threaded,
        evaluate_gem_optical_metrics_finished,
    },
    geometry::cuts::StandardGemCuts,
    optics::raytracer::FacetFinish,
};

#[test]
fn a_stone_with_no_geometry_has_no_figures() {
    let material = GemMaterial::new_custom("Flat", 1.7, 0.0, 0.0, [0.0; 3]);
    let empty = measure_table_up(&[], &material);
    for metric in [
        DeltaMetric::Brilliance,
        DeltaMetric::Windowing,
        DeltaMetric::Extinction,
        DeltaMetric::Fire,
        DeltaMetric::Scintillation,
    ] {
        assert!(
            metric.value(&empty).is_nan(),
            "{metric:?} of an empty stone is not a figure"
        );
        assert!(judge(metric, metric.value(&empty), 50.0, false).is_none());
    }
}

/// A stone with no planes has no tilt curves; no average is made or stored from the
/// placeholder profiles, and the averaging skips unmeasured profiles.
#[test]
fn a_stone_with_no_planes_has_no_tilt_curves() {
    let material = GemMaterial::new_custom("Flat", 1.7, 0.0, 0.0, [0.0; 3]);
    let stone = || FinishedStone::polished(StoneGeometry::planes_only(&[]));
    assert!(
        measure_tilt_profiles_finished(stone(), &material, &mut |_| true)
            .expect("the workers start")
            .is_none()
    );
    assert!(
        measure_tilt_average_finished(stone(), &material, &mut |_| true)
            .expect("the workers start")
            .is_none()
    );
    assert!(
        measure_tilt_average_within_finished(stone(), &material, 30.0, &mut |_| true)
            .expect("the workers start")
            .is_none()
    );
    let placeholder = AxisProfile {
        brilliance: [85.0; 181],
        extinction: [5.0; 181],
        windowing: [5.0; 181],
        measured: false,
        extras: None,
    };
    let traced = AxisProfile {
        brilliance: [40.0; 181],
        extinction: [10.0; 181],
        windowing: [20.0; 181],
        measured: true,
        extras: None,
    };
    assert!(!any_axis_profile_measured(std::slice::from_ref(
        &placeholder
    )));
    let mixed = [placeholder, traced];
    assert!(any_axis_profile_measured(&mixed));
    let all = average_axis_profiles(&mixed).expect("one profile is measured");
    assert!((all.brilliance_pct - 40.0).abs() < 1e-4);
    let within = average_axis_profiles_within(&mixed, 30.0).expect("one profile is measured");
    assert!((within.windowing_pct - 20.0).abs() < 1e-4);
}

/// A set with no measured profile has no average at all; the averaging functions give
/// `None` instead of a 0/0/0 that would pass every windowing filter.
#[test]
fn an_all_unmeasured_profile_set_has_no_average() {
    let placeholder = AxisProfile {
        brilliance: [85.0; 181],
        extinction: [5.0; 181],
        windowing: [5.0; 181],
        measured: false,
        extras: None,
    };
    let unmeasured: [AxisProfile; 4] = std::array::from_fn(|_| placeholder.clone());
    assert_eq!(average_axis_profiles(&unmeasured), None);
    assert_eq!(average_axis_profiles_within(&unmeasured, 30.0), None);
    assert_eq!(average_axis_profiles(&[]), None);
    assert_eq!(average_axis_profiles_within(&[], 30.0), None);
}

#[test]
fn the_tilt_average_is_the_mean_of_every_point_of_every_axis() {
    let axis = |b: f32, w: f32, e: f32| AxisProfile {
        brilliance: [b; 181],
        extinction: [e; 181],
        windowing: [w; 181],
        measured: true,
        extras: None,
    };
    let averages = average_axis_profiles(&[
        axis(40.0, 10.0, 30.0),
        axis(60.0, 20.0, 10.0),
        axis(50.0, 30.0, 20.0),
    ])
    .expect("measured axes");
    assert!((averages.brilliance_pct - 50.0).abs() < 1e-4);
    assert!((averages.windowing_pct - 20.0).abs() < 1e-4);
    assert!((averages.extinction_pct - 20.0).abs() < 1e-4);
    assert!(average_axis_profiles(&[]).is_none(), "no axes, no mean");
}

/// Four axes whose three curves differ at every tilt, so a wrong window shows in the mean.
fn sloped_axes() -> [AxisProfile; 4] {
    std::array::from_fn(|axis| {
        let curve = |scale: f32| -> [f32; 181] {
            std::array::from_fn(|index| {
                let tilt = index as f32 - 90.0;
                (axis as f32).mul_add(3.0, tilt * tilt * scale)
            })
        };
        AxisProfile {
            brilliance: curve(0.004),
            extinction: curve(0.002),
            windowing: curve(0.001),
            measured: true,
            extras: None,
        }
    })
}

#[test]
fn the_windowed_tilt_average_is_the_hand_mean_of_the_four_by_sixty_one_entries() {
    let axes = sloped_axes();
    let mut hand = [0.0_f64; 3];
    let mut entries = 0_u32;
    for axis in &axes {
        // Entries 60 to 120 are the tilts -30 to +30 degrees.
        for ((b, w), e) in axis.brilliance[60..=120]
            .iter()
            .zip(&axis.windowing[60..=120])
            .zip(&axis.extinction[60..=120])
        {
            hand[0] += f64::from(*b);
            hand[1] += f64::from(*w);
            hand[2] += f64::from(*e);
            entries += 1;
        }
    }
    assert_eq!(entries, 4 * 61, "four axes of 61 entries");
    let entries = f64::from(entries);
    let within = average_axis_profiles_within(&axes, 30.0).expect("measured");
    assert!((f64::from(within.brilliance_pct) - hand[0] / entries).abs() < 1e-4);
    assert!((f64::from(within.windowing_pct) - hand[1] / entries).abs() < 1e-4);
    assert!((f64::from(within.extinction_pct) - hand[2] / entries).abs() < 1e-4);
    let full = average_axis_profiles(&axes).expect("measured");
    assert!(
        (within.brilliance_pct - full.brilliance_pct).abs() > 1.0,
        "the 30 degree window is not the +-90 degree mean"
    );
}

#[test]
fn a_window_of_ninety_degrees_is_the_plus_minus_ninety_mean_bit_for_bit() {
    let axes = sloped_axes();
    assert_eq!(
        average_axis_profiles_within(&axes, 90.0),
        average_axis_profiles(&axes)
    );
    let table_up = average_axis_profiles_within(&axes, 0.0).expect("measured");
    let hand = axes
        .iter()
        .map(|axis| f64::from(axis.brilliance[90]))
        .sum::<f64>()
        / 4.0;
    assert!((f64::from(table_up.brilliance_pct) - hand).abs() < 1e-4);
}

#[test]
fn the_plus_minus_ninety_mean_is_still_every_point_of_every_axis() {
    let axes = sloped_axes();
    let mut sum = 0.0_f64;
    for axis in &axes {
        for value in &axis.brilliance {
            sum += f64::from(*value);
        }
    }
    let full = average_axis_profiles(&axes).expect("measured");
    assert!((f64::from(full.brilliance_pct) - sum / (4.0 * 181.0)).abs() < 1e-4);
}

#[test]
fn the_windowed_measurement_stops_when_the_step_refuses() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let mut calls = 0_usize;
    let stopped = measure_tilt_average_within_finished(
        FinishedStone::polished(StoneGeometry::planes_only(&planes)),
        &material,
        30.0,
        &mut |_| {
            calls += 1;
            calls < 5
        },
    )
    .expect("the workers start");
    assert!(stopped.is_none());
    assert_eq!(calls, 5, "nothing is asked for after the refusal");
}

#[test]
fn the_profile_measurement_stops_when_the_step_refuses() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let mut calls = 0_usize;
    let stopped = measure_tilt_profiles_finished(
        FinishedStone::polished(StoneGeometry::planes_only(&planes)),
        &material,
        &mut |_| {
            calls += 1;
            calls < 3
        },
    )
    .expect("the workers start");
    assert!(stopped.is_none());
    assert_eq!(calls, 3, "nothing is asked for after the refusal");
}

#[test]
fn the_displayed_range_defaults_to_every_tilt() {
    assert_eq!(DEFAULT_DISPLAY_TILT_WINDOW_DEG, 90);
    assert_eq!(
        DISPLAY_TILT_WINDOW_CHOICES_DEG,
        [15, 20, 30, 45, 60, 90],
        "the six choices the preference and the command line offer"
    );
    assert!(DISPLAY_TILT_WINDOW_CHOICES_DEG.contains(&DEFAULT_DISPLAY_TILT_WINDOW_DEG));
}

#[test]
fn normalize_keeps_each_choice_and_turns_anything_else_into_ninety() {
    for choice in DISPLAY_TILT_WINDOW_CHOICES_DEG {
        assert_eq!(normalize_display_tilt_window_deg(i64::from(choice)), choice);
    }
    for odd in [
        -90,
        -1,
        0,
        10,
        25,
        89,
        91,
        120,
        180,
        256,
        i64::MAX,
        i64::MIN,
    ] {
        assert_eq!(normalize_display_tilt_window_deg(odd), 90, "{odd}");
    }
}

#[test]
fn the_caption_and_sentence_words_follow_the_range() {
    assert_eq!(display_tilt_window_caption(90), "to \u{b1}90\u{b0}");
    assert_eq!(display_tilt_window_caption(30), "to \u{b1}30\u{b0}");
    assert_eq!(display_tilt_window_plain(90), "to 90\u{b0}");
    assert_eq!(display_tilt_window_plain(15), "to 15\u{b0}");
    for choice in DISPLAY_TILT_WINDOW_CHOICES_DEG {
        let caption = display_tilt_window_caption(choice);
        assert!(caption.starts_with("to \u{b1}") && caption.ends_with('\u{b0}'));
        assert_eq!(
            display_tilt_window_plain(choice),
            caption.replace('\u{b1}', ""),
            "the plain word is the caption word without the plus-minus sign"
        );
    }
}

#[test]
fn the_angle_count_is_two_per_degree_plus_one() {
    assert_eq!(tilt_angles_within(90), 181);
    assert_eq!(tilt_angles_within(30), 61);
    assert_eq!(tilt_angles_within(15), 31);
    assert_eq!(usize::from(tilt_angles_within(90)), TILT_ANGLES_DEG.len());
}

#[test]
fn the_tilt_sentence_names_a_narrow_range_and_says_all_tilts_at_ninety() {
    assert_eq!(tilt_sentence_lead(90), "Averaged over all tilts");
    assert_eq!(tilt_sentence_lead(30), "Averaged over tilts up to 30\u{b0}");
    assert_eq!(tilt_sentence_lead(15), "Averaged over tilts up to 15\u{b0}");
    let before = tilt(50.0, 20.0, 20.0);
    for (after, changes) in [
        (tilt(48.0, 23.0, 20.0), "the after design shows more windowing (+3 %)."),
        (
            tilt(47.0, 23.0, 20.0),
            "the after design returns less light (\u{2212}3 %) and shows more windowing (+3 %).",
        ),
    ] {
        let pair = Some((&before, &after));
        for (window, lead) in [
            (30, "Averaged over tilts up to 30\u{b0}"),
            (DEFAULT_DISPLAY_TILT_WINDOW_DEG, "Averaged over all tilts"),
        ] {
            let lines = describe_metric_deltas_within(DEFAULT_SUBJECT, &base(), &base(), pair, window);
            let expected = format!("{lead}, {changes}");
            assert_eq!(lines.last().map(String::as_str), Some(expected.as_str()));
            if window == DEFAULT_DISPLAY_TILT_WINDOW_DEG {
                assert_eq!(
                    lines,
                    describe_metric_deltas(&base(), &base(), pair),
                    "describe_metric_deltas uses the default range"
                );
            }
        }
    }
}

#[test]
fn the_table_up_measurement_of_a_round_brilliant_is_in_range_and_repeatable() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let first = measure_table_up(&planes, &material);
    let second = measure_table_up(&planes, &material);
    assert_eq!(first, second);
    for percent in [
        first.brilliance_pct,
        first.windowing_pct,
        first.extinction_pct,
        first.scintillation_pct,
    ] {
        assert!((0.0..=100.0).contains(&percent), "{percent}");
    }
    assert!(first.fire_index > 0.0);
}

#[test]
fn the_geometry_measurements_agree_bit_for_bit_with_the_planar_ones_without_tools() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    assert_eq!(
        measure_table_up(&planes, &material),
        measure_table_up_geom(StoneGeometry::planes_only(&planes), &material)
    );
    let plain = measure_tilt_average(&planes, &material, &mut |_| true).expect("the workers start");
    let geom =
        measure_tilt_average_geom(StoneGeometry::planes_only(&planes), &material, &mut |_| {
            true
        })
        .expect("the workers start");
    assert!(plain.is_some(), "the planar sweep ran every pose");
    assert_eq!(geom, plain, "both sweep every pose, with the same average");
}

#[test]
fn a_tilt_average_that_is_stopped_is_none() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let mut calls = 0_usize;
    let stopped = measure_tilt_average(&planes, &material, &mut |_| {
        calls += 1;
        calls < 5
    })
    .expect("the workers start");
    assert!(stopped.is_none());
    assert_eq!(calls, 5, "nothing is asked for after the refusal");
}

#[test]
fn an_unfrosted_finish_list_measures_the_geometry_call_bit_for_bit() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let geom = StoneGeometry::planes_only(&planes);
    let polished = measure_table_up_geom(geom, &material);
    let all_polished = vec![FacetFinish::Polished; planes.len()];
    for finishes in [&[][..], all_polished.as_slice()] {
        assert_eq!(
            measure_table_up_finished(FinishedStone::new(geom, finishes), &material),
            polished
        );
    }
    let unfrosted =
        measure_tilt_profiles_finished(FinishedStone::new(geom, &[]), &material, &mut |_| true)
            .expect("the workers start");
    let finished = measure_tilt_profiles_finished(
        FinishedStone::new(geom, &all_polished),
        &material,
        &mut |_| true,
    )
    .expect("the workers start");
    assert!(
        unfrosted.is_some(),
        "the empty finish list traced every pose"
    );
    assert!(
        finished.is_some(),
        "the all-polished finish list traced every pose"
    );
    assert_eq!(unfrosted, finished);
}

#[test]
fn a_frosted_stone_measures_differently_and_repeatably_and_its_tilt_average_stops() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let geom = StoneGeometry::planes_only(&planes);
    let frosted = vec![FacetFinish::Frosted; planes.len()];
    let stone = FinishedStone::new(geom, &frosted);
    let polished = measure_table_up_geom(geom, &material);
    let first = measure_table_up_finished(stone, &material);
    assert_ne!(first, polished, "frosted facets scatter the traced light");
    assert_eq!(
        first,
        measure_table_up_finished(stone, &material),
        "a frosted measurement repeats exactly"
    );

    let mut calls = 0_usize;
    let stopped = measure_tilt_average_finished(stone, &material, &mut |_| {
        calls += 1;
        calls < 5
    })
    .expect("the workers start");
    assert!(stopped.is_none());
    assert_eq!(calls, 5, "nothing is asked for after the refusal");
}

#[test]
fn finished_comparison_matches_the_canonical_pose_profiles_and_tilt_window() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let finishes = vec![FacetFinish::Frosted; planes.len()];
    let stone = FinishedStone::new(StoneGeometry::planes_only(&planes), &finishes);
    let pose = evaluate_gem_optical_metrics_finished(
        stone,
        &material,
        0.0,
        std::f32::consts::FRAC_PI_2,
        canonical_environment(),
    );
    assert!(pose.measured && pose.fire_and_scintillation_measured);
    let expected = OpticalFigures::from(pose);
    assert_eq!(measure_table_up_finished(stone, &material), expected);
    assert_ne!(measure_table_up(&planes, &material), expected);

    let axes =
        evaluate_all_axes_profiles_stepped_finished_threaded(stone, &material, None, &mut |_| true)
            .expect("the workers start")
            .expect("all poses requested");
    assert_eq!(axes.len(), 4);
    assert!(axes.iter().all(|axis| axis.measured));
    let full = average_axis_profiles(&axes).expect("all poses");
    let limited = average_axis_profiles_within(&axes, 30.0).expect("central poses");
    assert_ne!(limited, full);
    assert_eq!(
        measure_tilt_average_finished(stone, &material, &mut |_| true).expect("workers"),
        Some(full)
    );
    assert_eq!(
        measure_tilt_average_within_finished(stone, &material, 30.0, &mut |_| true)
            .expect("workers"),
        Some(limited)
    );
    assert_eq!(
        measure_tilt_profiles_finished(stone, &material, &mut |_| true).expect("workers"),
        Some(axes)
    );
}

#[test]
fn the_tilt_profiles_are_traced_under_the_canonical_environment() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let expected =
        evaluate_all_axes_profiles_stepped_finished_threaded(stone, &material, None, &mut |_| true)
            .expect("the workers start")
            .filter(|axes| any_axis_profile_measured(axes));
    assert!(expected.is_some(), "the round brilliant has tilt curves");
    let measured =
        measure_tilt_profiles_finished(stone, &material, &mut |_| true).expect("the workers start");
    assert_eq!(measured, expected);
}
