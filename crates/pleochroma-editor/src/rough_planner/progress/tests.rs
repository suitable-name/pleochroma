use super::*;

/// The bands of `bands` in the order the path runs them.
fn in_running_order(bands: &Bands, plain: bool) -> Vec<Span> {
    let mut spans = vec![bands.grid, bands.dp, bands.alternatives];
    if plain {
        spans.extend([bands.uniform, bands.refine]);
        spans.extend(bands.fit);
    } else {
        spans.extend(bands.fit);
        spans.extend([bands.uniform, bands.refine]);
    }
    spans
}

#[test]
fn the_bands_follow_the_running_order_and_stay_inside_the_bar() {
    for (path, plain) in [(PlanPath::PlainBlock, true), (PlanPath::Shaped, false)] {
        let spans = in_running_order(bands_for(path), plain);
        let mut cursor = 0.0_f32;
        for span in &spans {
            assert!(
                span.start >= cursor - 1e-6,
                "{span:?} starts before {cursor}"
            );
            assert!(span.len > 0.0);
            cursor = span.start + span.len;
        }
        assert!(cursor <= 1.0 + 1e-6, "the last band ends at {cursor}");
    }
}

#[test]
fn fit_events_from_several_lanes_add_up_to_one_progress_figure() {
    let mut progress = PlanProgress::new(PlanPath::Shaped);
    progress.on_hint(&PlanHint::Fit(FitStage::Screen, 4));
    let fit = |done| PlanProgressEvent::Fit {
        stage: FitStage::Screen,
        done,
        total: 2,
    };
    // Two lanes with two designs each: the local `done` restarts per lane.
    for event in [fit(0), fit(0)] {
        progress.on_event(&event);
        let text = progress.line(None);
        assert!(text.ends_with("screening 0 / 4"), "{text}");
    }
    let mut last = 0.0;
    for event in [fit(1), fit(1), fit(2), fit(2)] {
        progress.on_event(&event);
        let within = progress.fraction();
        assert!(within >= last);
        last = within;
    }
    progress.on_event(&fit(0));
    let text = progress.line(None);
    assert!(text.ends_with("screening 4 / 4"), "{text}");
    let screen = bands_for(PlanPath::Shaped).fit[0];
    assert!((progress.fraction() - (screen.start + screen.len)).abs() < 1e-6);
}

/// Before any `Alternatives` event a `Grid` event is the first sizing stage and counts
/// against the announced total; after one, `Grid` and `Dp` events belong to the round
/// and show the alternatives line at the band position of the last `Alternatives`
/// event (`1 / 3` into the band, by the band's own definition), touching neither
/// first-stage counter.
#[test]
fn the_grid_and_dp_events_of_an_alternative_round_stay_on_the_alternatives_stage() {
    let mut progress = PlanProgress::new(PlanPath::Shaped);
    progress.on_hint(&PlanHint::Grid(4));
    let grid = PlanProgressEvent::Grid { done: 1, total: 4 };
    let dp = PlanProgressEvent::Dp { order: 0, of: 6 };
    progress.on_event(&grid);
    assert_eq!(progress.line(None), "Planning: sizing the pieces");
    let first_stage = progress.stage();

    let band = bands_for(PlanPath::Shaped).alternatives;
    progress.on_event(&PlanProgressEvent::Alternatives { done: 1, total: 3 });
    let line = progress.line(None);
    assert_eq!(line, "Planning: alternatives 1 / 3");
    let at_label = progress.fraction();
    assert!((at_label - band.at(1.0 / 3.0)).abs() < 1e-6);
    let alternatives_stage = progress.stage();
    assert_ne!(first_stage, alternatives_stage);

    for event in [grid, dp, grid] {
        progress.on_event(&event);
        assert_eq!(progress.line(None), "Planning: alternatives 1 / 3");
        assert!(progress.fraction() >= at_label - 1e-6);
        assert_eq!(progress.stage(), alternatives_stage);
    }
    // The first-stage counters did not move during the alternatives round: one sizing
    // step in all, and no cut-order event counted against the dp band.
    assert_eq!(progress.grid_steps, 1);
    assert_eq!(progress.dp_steps, 0);
}

#[test]
fn the_line_under_the_bar_names_the_layouts_the_best_weight_and_the_time_left() {
    let left = Some(100.0);
    assert_eq!(
        best_so_far_text(6, 29.431, left),
        "6 layouts so far \u{b7} best 29.43 ct \u{b7} 1:40 left"
    );
    assert_eq!(
        best_so_far_text(1, 2.0, None),
        "1 layout so far \u{b7} best 2.00 ct"
    );
    // Without layouts the line only has the time left, and without that nothing.
    assert_eq!(best_so_far_text(0, 0.0, left), "1:40 left");
    assert_eq!(best_so_far_text(0, 0.0, Some(45.0)), "45 s left");
    assert_eq!(best_so_far_text(0, 0.0, None), "");
}

/// The time left is rounded up, so it never reads `0 s` while the plan still runs.
#[test]
fn the_remaining_time_is_rounded_up_and_never_reads_zero_while_running() {
    for (left, text) in [
        (45.0, "45 s left"),
        (44.1, "45 s left"),
        (0.1, "1 s left"),
        (0.0, "0 s left"),
        (-3.0, "0 s left"),
        (60.0, "1:00 left"),
        (100.0, "1:40 left"),
        (7_325.0, "122:05 left"),
    ] {
        assert_eq!(best_so_far_text(0, 0.0, Some(left)), text, "{left}");
    }
}

#[test]
fn the_cut_orders_set_the_count_and_the_heaviest_weight_never_goes_down() {
    let mut progress = PlanProgress::new(PlanPath::PlainBlock);
    let best_line = |progress: &PlanProgress| {
        best_so_far_text(progress.found_layouts(), progress.found_best_carat(), None)
    };
    assert_eq!(best_line(&progress), "");
    progress.on_hint(&PlanHint::Found {
        layouts: 6,
        best_ct: 12.5,
    });
    progress.on_hint(&PlanHint::Found {
        layouts: 7,
        best_ct: 9.0,
    });
    assert_eq!(
        best_line(&progress),
        "7 layouts so far \u{b7} best 12.50 ct"
    );
}

#[test]
fn dp_ticks_are_counted_against_the_announced_total() {
    let mut progress = PlanProgress::new(PlanPath::PlainBlock);
    progress.on_hint(&PlanHint::Dp(4));
    progress.on_hint(&PlanHint::OrderFinished);
    let dp = PlanProgressEvent::Dp { order: 0, of: 6 };
    progress.on_event(&dp);
    assert_eq!(
        progress.line(None),
        "Planning: cut orders (1 of 6 finished)"
    );
    let mut last = progress.fraction();
    for _ in 0..8 {
        progress.on_event(&dp);
        let next = progress.fraction();
        assert!(next >= last);
        last = next;
    }
    let band = bands_for(PlanPath::PlainBlock).dp;
    assert!(
        (last - (band.start + band.len)).abs() < 1e-6,
        "clamped at the end"
    );
}

#[test]
fn a_refused_planner_thread_stops_the_events_and_is_remembered() {
    let mut progress = PlanProgress::new(PlanPath::PlainBlock);
    progress.on_event(&PlanProgressEvent::Pareto);
    assert!(!progress.lane_spawn_failed());
    progress.on_event(&PlanProgressEvent::LaneSpawnFailed);
    assert!(progress.lane_spawn_failed());
    assert_eq!(
        progress.line(None),
        "Planning: a planner thread could not be started"
    );
}
