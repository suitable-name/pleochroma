//! Showing and hiding a curve only draws the curves again.

use super::super::{Deps, HUB, Hub, actions, metrics};
use crate::{
    MainWindow, TuneModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{state::EditorState, trials::test_support::brilliant},
        solid_preview::preview_state::{NullSink, SolidPreviewState},
        window_local,
    },
};
use pleochroma_editor::{
    sweep::{RowMetrics, SweepOutcome, SweepRow},
    tune_view::{Basis, FIGURES, Visibility},
};
use slint::{ComponentHandle, Model};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

#[test]
fn hiding_a_curve_rebuilds_nothing() {
    let mut hub = Hub {
        dirty: false,
        ..Hub::default()
    };
    assert!(hub.toggle_curve(1));
    assert!(!hub.visible_metrics.shown(1));
    assert!(!hub.dirty);
    assert!(hub.toggle_curve(1));
    assert!(hub.visible_metrics.shown(1));
    assert!(!hub.dirty);
    let shown = hub.visible_metrics;
    let past = i32::try_from(FIGURES.len()).expect("few curves");
    for index in [-1, past] {
        assert!(!hub.toggle_curve(index), "{index}");
        assert_eq!(hub.visible_metrics, shown);
        assert!(!hub.dirty);
    }
}

/// The window's hub with one measured row on show and nothing to rebuild.
fn hub_with_a_sweep(ui: &MainWindow) -> Hub {
    let outcome = SweepOutcome {
        tier: 5,
        tier_name: "Pavilion Main".to_owned(),
        current_deg: -41.0,
        requested: 1,
        cancelled: false,
        tilt_average: false,
        rows: vec![SweepRow {
            angle_deg: -41.0,
            is_current: true,
            metrics: Some(RowMetrics {
                brilliance_pct: 77.0,
                windowing_pct: 8.0,
                extinction_pct: 5.0,
                fire_index: 1.0,
                scintillation_pct: 20.0,
                yield_pct: None,
                warning_count: 0,
                has_girdle: true,
                active_energy: None,
                budget: None,
                appearance: None,
                ladder: None,
                fire_unpaired_pct: None,
                fire_spread_deg: None,
                rock_difference: None,
                aset: None,
                tilt: None,
            }),
            notes: Vec::new(),
        }],
    };
    Hub {
        ui: Some(ui.as_weak()),
        deps: Some(Rc::new(Deps {
            state: Rc::new(RefCell::new(EditorState::fresh())),
            render_ctx: Arc::new(Mutex::new(RenderContext::default())),
            preview_state: SolidPreviewState::new(Arc::new(NullSink)),
            solid_last_solved: Arc::new(Mutex::new(None)),
        })),
        shown: Some((Basis::of(&brilliant(), 0, 5), outcome)),
        dirty: false,
        ..Hub::default()
    }
}

#[test]
fn a_hidden_curve_shows_in_the_model_without_a_tick() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        HUB.set(hub_with_a_sweep(&ui));
        actions::wire(&ui);
        let model = ui.global::<TuneModel>();
        let shown = || model.get_metrics().row_data(1).map(|row| row.shown);

        model.invoke_metric_toggled(1);
        assert_eq!(shown(), Some(false));
        assert!(!model.get_readout_text().is_empty());
        assert!(!HUB.with(|hub| hub.dirty));

        let readout = model.get_readout_text();
        model.invoke_metric_toggled(99);
        assert_eq!(shown(), Some(false));
        assert_eq!(model.get_readout_text(), readout);
        assert!(!HUB.with(|hub| hub.dirty));

        // No finished sweep: the legend has no range and the readout nothing to say.
        HUB.with_mut(|hub| hub.shown = None);
        model.invoke_metric_toggled(1);
        assert_eq!(
            model.get_metrics().row_data(1),
            metrics::rows(&[], Visibility::default()).get(1).cloned()
        );
        assert!(model.get_readout_text().is_empty());
        assert!(!HUB.with(|hub| hub.dirty));
        window_local::release_all();
    });
}
