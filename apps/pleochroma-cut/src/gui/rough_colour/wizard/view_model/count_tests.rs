//! The counts the window words, and a window built as it is.

use super::{accept_state, push_zones, windows_text};
use crate::{
    RoughColourWindow,
    gui::rough_colour::wizard::{
        state::State,
        test_fixtures::{Planner, fitted_state, wizard},
        zone_rows::{ShapeKind, default_shape},
    },
};
use glam::DVec3;
use pleochroma_cut_core::rough_plan::colour_fit::zones::ZoneSuggestion;
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use slint::Model as _;
use std::sync::Arc;

/// A suggestion seen in `views_supporting` views.
fn suggestion(views_supporting: usize) -> ZoneSuggestion {
    ZoneSuggestion {
        shape: default_shape(ShapeKind::Cylinder, DVec3::ZERO, 12.0),
        score: 0.5,
        views_supporting,
        rms_mm: 0.1,
        boundary_points: 10,
        labels: [0, 1],
        target_label: 0,
        target_centre: [0.0; 3],
    }
}

/// A shown fit of `zones` zones.
fn fit_of(zones: usize) -> State {
    let mut state = fitted_state();
    let shown = state.fit.as_mut().expect("a fit");
    Arc::make_mut(&mut shown.output).fit.n_zones = zones;
    state
}

#[test]
fn the_window_counts_faces_zones_and_views() {
    for (count, sentence) in [
        (0, "0 faces are painted as polished windows."),
        (1, "1 face is painted as a polished window."),
        (2, "2 faces are painted as polished windows."),
        (40, "40 faces are painted as polished windows."),
    ] {
        assert_eq!(windows_text(count), sentence);
    }
    for (zones, start, row) in [
        (
            2,
            "2 zones, residual rms 1.50 sigma",
            "Fitted 2 zones; residual rms 1.50 sigma; Smooth Spectrum Model (B).",
        ),
        (
            1,
            "1 zone, residual rms 1.50 sigma",
            "Fitted 1 zone; residual rms 1.50 sigma; Smooth Spectrum Model (B).",
        ),
    ] {
        let (text, _) = accept_state(&fit_of(zones));
        assert!(text.starts_with(start), "{text}");
        on_ui_thread(move || {
            let mut state = fit_of(zones);
            state.suggestions = vec![suggestion(1), suggestion(2)];
            let host = wizard(&Planner::default(), state);
            push_zones(&host);
            let first = host.window.get_fit_rows().row_data(0).expect("a fit row");
            assert_eq!(first.text.as_str(), row);
            let shown: Vec<String> = host
                .window
                .get_suggestions()
                .iter()
                .map(|text| text.to_string())
                .collect();
            assert_eq!(
                shown,
                [
                    "Cylinder (score 0.50, 1 view)",
                    "Cylinder (score 0.50, 2 views)"
                ]
            );
        });
    }
}

#[test]
fn the_wizard_window_opens_without_the_zone_settings() {
    on_ui_thread(|| {
        let window = RoughColourWindow::new().expect("the wizard window");
        for step in 0..=7 {
            window.set_step(step);
            pump(0);
            assert_eq!(window.get_step(), step);
        }
    });
}
