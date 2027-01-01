use super::*;
use crate::stats::observations::{LossAvailability, RunTelemetry, UpdateBoundary};
use pleochroma_ai::training::ImitationMetrics;

const VIEW: ChartView = ChartView {
    logical: (600.0_f32.to_bits(), 200.0_f32.to_bits()),
    physical: (600, 200),
    scale_bits: 1.0_f32.to_bits(),
    recent: false,
};

fn control_plot(xs: &[usize], ys: &[Option<f32>], goal: Option<f32>, step: bool) -> Option<Plot> {
    plot(
        || xs.iter().copied().zip(ys.iter().copied()),
        goal,
        step,
        false,
        None,
    )
}

fn some(values: &[f32]) -> Vec<Option<f32>> {
    values.iter().copied().map(Some).collect()
}

#[test]
fn a_rising_series_runs_from_bottom_left_to_top_right() {
    let plot = control_plot(&[0, 10], &some(&[0.0, 1.0]), None, false).expect("plot");
    assert_eq!(plot.commands, "M 0.0 400.0 L 1000.0 0.0");
    assert_eq!((plot.y_min, plot.y_max), (0.0, 1.0));
    assert_eq!((plot.x_first, plot.x_last), (0, 10));
    assert_eq!(plot.latest, 1.0);
    assert_eq!(plot.reference, "");
}

#[test]
fn nothing_to_draw_gives_none() {
    assert!(control_plot(&[], &[], None, false).is_none());
    assert!(control_plot(&[1, 2], &[None, Some(f32::NAN)], None, false).is_none());
}

#[test]
fn gaps_start_a_new_run() {
    let ys = vec![Some(1.0), Some(2.0), None, Some(3.0), Some(4.0)];
    let plot = control_plot(&[0, 1, 2, 3, 4], &ys, None, false).expect("plot");
    assert_eq!(plot.commands.matches('M').count(), 2);
}

#[test]
fn nan_values_leave_gaps_like_none() {
    let ys = vec![Some(1.0), Some(f32::NAN), Some(2.0), Some(3.0)];
    let plot = control_plot(&[0, 1, 2, 3], &ys, None, false).expect("plot");
    assert_eq!(plot.commands.matches('M').count(), 2);
    assert_eq!(plot.latest, 3.0);
}

#[test]
fn a_single_point_is_a_centred_tick() {
    let plot = control_plot(&[5], &some(&[2.0]), None, false).expect("plot");
    assert_eq!(plot.commands, "M 494.0 200.0 L 506.0 200.0");
    assert_eq!((plot.x_first, plot.x_last), (5, 5));
}

#[test]
fn a_flat_series_gets_a_symmetric_margin() {
    let plot = control_plot(&[0, 1, 2], &some(&[4.0, 4.0, 4.0]), None, false).expect("plot");
    assert!(plot.y_min < 4.0 && plot.y_max > 4.0);
    assert!(plot.commands.contains("200.0"));
    let zero = control_plot(&[0, 1], &some(&[0.0, 0.0]), None, false).expect("plot");
    assert_eq!((zero.y_min, zero.y_max), (-1.0, 1.0));
}

#[test]
fn the_reference_extends_the_range_and_is_drawn() {
    let plot = control_plot(&[0, 1], &some(&[0.2, 0.4]), Some(0.8), false).expect("plot");
    assert_eq!(plot.y_max, f64::from(0.8_f32));
    assert_eq!(plot.reference, "M 0 0.0 L 1000 0.0");
    let inside = control_plot(&[0, 1], &some(&[0.0, 1.0]), Some(0.5), false).expect("plot");
    assert_eq!(inside.reference, "M 0 200.0 L 1000 200.0");
}

#[test]
fn step_series_hold_the_value_until_the_next_x() {
    let plot = control_plot(&[0, 10], &some(&[0.0, 1.0]), None, true).expect("plot");
    assert_eq!(plot.commands, "M 0.0 400.0 L 1000.0 400.0 L 1000.0 0.0");
}

#[test]
fn figures_keep_a_useful_number_of_digits() {
    assert_eq!(format_figure(0.0), "0");
    assert_eq!(format_figure(1234.56), "1235");
    assert_eq!(format_figure(123.456), "123.5");
    assert_eq!(format_figure(std::f64::consts::PI), "3.14");
    assert_eq!(format_figure(0.12345), "0.123");
    assert_eq!(format_figure(0.000_123_4), "1.2e-4");
    assert_eq!(format_figure(f64::NAN), "—");
}

#[test]
fn the_store_keeps_at_most_max_points() {
    let mut store = ChartStore::default();
    for i in 0..MAX_POINTS + 25 {
        store.push(test_point(i));
    }
    assert_eq!(store.live_len(), MAX_POINTS);
    assert_eq!(store.live.front().map(|p| p.iteration), Some(25));
}

#[test]
fn a_new_generation_clears_the_live_points() {
    let mut store = ChartStore::default();
    assert!(!store.note_generation(1));
    store.push(test_point(1));
    assert!(!store.note_generation(1));
    assert_eq!(store.live_len(), 1);
    assert!(store.note_generation(2));
    assert_eq!(store.live_len(), 0);
}

#[test]
fn the_ratio_needs_a_validation_and_a_usable_oracle() {
    let mut point = test_point(1);
    assert_eq!(ratio_of(&point), None);
    point.val_improvement = Some(4.0);
    point.val_improvement_oracle = Some(5.0);
    assert_eq!(ratio_of(&point), Some(0.8));
    point.val_improvement_oracle = Some(0.0);
    assert_eq!(ratio_of(&point), None);
}

#[test]
fn the_phase_help_names_the_latest_timings() {
    assert!(phase_help(None).starts_with("Wall time"));
    let mut point = test_point(1);
    point.rollout_secs = 2.0;
    point.label_secs = 0.5;
    point.update_secs = 1.0;
    let text = phase_help(Some(&point));
    assert!(text.contains("rollout 2.0 s") && text.contains("update 1.0 s"));
    // Without update_of_iteration the update time adds to the rollout time.
    assert_eq!(iteration_secs(&point), Some(3.0));
    // An overlapping update: only the wait adds to the rollout.
    point.update_secs = 6.0;
    point.update_wait_secs = 0.5;
    point.update_of_iteration = Some(0);
    let text = phase_help(Some(&point));
    assert!(text.contains("update 6.0 s (waited 0.5 s)"), "{text}");
    assert_eq!(iteration_secs(&point), Some(2.5));
}

#[test]
fn empty_and_measured_charts_follow_their_typed_source() {
    let mut store = ChartStore::default();
    for kind in ChartKind::ALL {
        let chart = store.refresh(kind, VIEW).expect("initial chart");
        assert!(!chart.has_data && !chart.empty_text.is_empty());
    }
    for i in 1..=3 {
        let mut point = test_point(i);
        point.imitation_loss = 1.0 / i as f32;
        point.imitation_loss_availability = Some(LossAvailability::Measured(point.imitation_loss));
        point.train_cosine = (i > 1).then_some(0.5);
        store.push(point);
    }
    let chart = store
        .refresh(ChartKind::Cosine, VIEW)
        .expect("measured cosine");
    assert!(chart.has_data);
    assert_eq!(chart.reference_label.as_str(), "Goal 0.7");
    assert!(store.refresh(ChartKind::Loss, VIEW).unwrap().has_data);
    assert!(!store.refresh(ChartKind::Ratio, VIEW).unwrap().has_data);
    assert!(!store.refresh(ChartKind::Seconds, VIEW).unwrap().has_data);
}

#[test]
fn exact_zero_final_drain_is_drawn_at_its_source_rollout() {
    let mut store = ChartStore::default();
    store.push(test_point(4));
    assert!(!store.refresh(ChartKind::Loss, VIEW).unwrap().has_data);
    store.push_update(4, Some(0.0));
    let live = store.refresh(ChartKind::Loss, VIEW).expect("live drain");
    assert!(live.has_data);
    assert_eq!(live.latest.as_str(), "0");
    assert_eq!(live.x_last.as_str(), "4");
    let mut run = test_run(vec![test_point(8)]);
    let mut telemetry = RunTelemetry::new();
    telemetry.updates.push(UpdateEvent {
        rollout: 7,
        boundary: UpdateBoundary::Drain,
        received_after_iteration: 8,
        adam_before: 0,
        adam_generation: 0,
        adam_after: 1,
        host_secs: 1.0,
        weight_export_secs: 0.0,
        ppo: None,
        imitation: Some(ImitationMetrics {
            updates: 1,
            attempted_minibatches: 1,
            ..ImitationMetrics::default()
        }),
    });
    run.telemetry = Some(telemetry);
    store.set_imported(Some(Arc::new(run)));
    let imported = store
        .refresh(ChartKind::Loss, VIEW)
        .expect("imported drain");
    assert!(imported.has_data);
    assert_eq!(imported.x_last.as_str(), "8");
    assert_eq!(imported.latest.as_str(), "0");
    assert_eq!(
        store.tooltip(ChartKind::Loss, 1.0).as_deref(),
        Some("Iteration 8 · 0")
    );
}

#[test]
fn a_new_import_has_its_own_revision_even_with_the_same_length() {
    let mut store = ChartStore::default();
    store.push(test_point(1));
    let live = store.refresh(ChartKind::Reward, VIEW).unwrap();
    assert!(live.has_data);
    store.set_imported(Some(Arc::new(test_run(Vec::new()))));
    assert!(!store.refresh(ChartKind::Reward, VIEW).unwrap().has_data);
    store.set_imported(Some(Arc::new(test_run(Vec::new()))));
    assert!(!store.refresh(ChartKind::Reward, VIEW).unwrap().has_data);
    assert_eq!(store.import_renders, 2);
    assert!(store.refresh(ChartKind::Reward, VIEW).is_none());
    store.set_imported(None);
    assert_eq!(
        store.refresh(ChartKind::Reward, VIEW).unwrap().commands,
        live.commands
    );
}

#[test]
fn omitted_iterations_break_rollout_paths_but_sparse_update_events_still_connect() {
    let samples = [(1, Some(1.0)), (3, Some(2.0)), (4, Some(3.0))];
    for (dense_iterations, moves) in [(true, 2), (false, 1)] {
        let geometry = plot(
            || samples.into_iter(),
            None,
            true,
            dense_iterations,
            NonZeroUsize::new(1),
        )
        .unwrap();
        assert_eq!(geometry.commands.matches('M').count(), moves);
    }
}

#[test]
fn pixel_budget_preserves_spikes_tail_order_and_gaps_of_full_series() {
    let points = 30_001;
    let columns = 240;
    let spike = 17_111;
    let dip = spike + 1;
    let last = points - 1;
    let measurements = || {
        (0..points).map(|x| {
            (
                x,
                match x {
                    x if x == spike => Some(12.0),
                    x if x == dip => Some(-18.0),
                    x if x == last => Some(4.0),
                    4000..=7000 => None,
                    11_012 => Some(f32::NAN),
                    _ => Some(1.0),
                },
            )
        })
    };
    let full = plot(measurements, None, false, true, None).unwrap();
    let reduced = plot(measurements, None, false, true, NonZeroUsize::new(columns)).unwrap();
    assert_eq!(
        (reduced.x_first, reduced.x_last),
        (full.x_first, full.x_last)
    );
    assert_eq!((reduced.y_min, reduced.y_max), (full.y_min, full.y_max));
    assert_eq!(reduced.latest, full.latest);
    assert_eq!(
        reduced.commands.matches('M').count(),
        full.commands.matches('M').count()
    );
    assert_eq!(reduced.commands.matches('M').count(), 3);
    assert!(reduced.commands.matches('L').count() <= 4 * columns);
    assert!(full.commands.len() > 20 * reduced.commands.len());
    let control = "570.4 0.0 L 570.4 400.0";
    assert!(full.commands.contains(control));
    assert!(reduced.commands.contains(control));
    assert!(reduced.commands.ends_with("L 1000.0 106.7"));
    assert!(full.commands.ends_with("L 1000.0 106.7"));
}

#[test]
fn alternating_missing_values_never_create_bridges_even_with_one_pixel() {
    let samples = || {
        (0..10_001).map(|x| {
            (
                x,
                match x {
                    3050 => Some(-2.0),
                    3052 => Some(2.0),
                    3051 => Some(f32::NAN),
                    x if x % 2 == 0 => Some(1.0),
                    _ => None,
                },
            )
        })
    };
    let full = plot(samples, None, false, true, None).unwrap();
    let reduced = plot(samples, None, false, true, NonZeroUsize::new(1)).unwrap();
    assert_eq!(
        (reduced.y_min, reduced.y_max, reduced.latest),
        (full.y_min, full.y_max, full.latest)
    );
    assert_eq!(full.commands.matches('M').count(), 5001);
    assert_eq!(reduced.commands.matches('M').count(), 4);
    assert!(
        reduced
            .commands
            .split("M ")
            .skip(1)
            .all(|tick| tick.matches('L').count() == 1)
    );
    for ordinate in [" 0.0", " 400.0"] {
        assert!(reduced.commands.contains(ordinate));
    }
}

#[test]
fn chart_bounds_preserve_negative_and_above_one_hundred_values() {
    let plot = control_plot(&[1, 2, 3], &some(&[-35.0, 175.0, 120.0]), None, false).unwrap();
    assert_eq!((plot.y_min, plot.y_max), (-35.0, 175.0));
    assert_eq!(plot.latest, 120.0);
    assert!(plot.commands.contains("500.0 0.0"));
}
