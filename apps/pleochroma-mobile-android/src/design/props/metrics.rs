//! The Checks tab's Metrics section and the Tilt Curves sheet.
//!
//! The measuring happens on the core's analysis thread (`pleochroma_mobile_core::analysis`);
//! this module requests it, shows the newest results, and pushes progress. The analysis
//! thread calls a notifier when something changed; the notifier hops to the UI thread and
//! re-pushes the Props tabs (not the whole Design page).

use std::sync::Arc;

use pleochroma_mobile_core::{
    analysis::{
        self, AnalysisStatus, MetricsView, Notifier, TiltReading, copy_figures_text, metrics_view,
        picture_card_rows, request_metrics, request_tilt, tilt_view,
    },
    app_state::AppState,
};
use slint::{ComponentHandle, ModelRc, VecModel};

use super::{HANDLE, Pushed, bind0, bind1, string_model};
use crate::{AppWindow, PleoFigure, PropsModel, ViewportModel, design::Shared, push::toast};

/// What the last push wrote for the analysis surfaces.
pub(super) struct AnalysisPushed {
    metrics: Option<MetricsView>,
    /// The tilt curves on screen: the reading's address and the axis drawn.
    tilt: Option<(usize, usize)>,
}

impl AnalysisPushed {
    /// Nothing pushed yet.
    pub(super) const EMPTY: Self = Self {
        metrics: None,
        tilt: None,
    };
}

/// Connects the Metrics section's and the Tilt sheet's callbacks and the analysis notifier.
pub(super) fn wire(window: &AppWindow, state: &Shared) {
    let props = window.global::<PropsModel>();
    props.set_tilt_axis_names(string_model(TiltReading::axis_names()));
    props.on_metrics_compute(bind0(window, state, compute_metrics));
    props.on_tilt_opened(bind0(window, state, tilt_opened));
    props.on_tilt_run(bind0(window, state, run_tilt));
    props.on_tilt_cancel(bind0(window, state, cancel_tilt));
    props.on_tilt_axis_picked(bind1(window, state, axis_picked));
    props.on_tilt_copy(bind0(window, state, copy_data));
    window
        .global::<ViewportModel>()
        .on_figures_copy(bind0(window, state, copy_figures));

    let weak = window.as_weak();
    let notifier: Notifier = Arc::new(move || {
        let queued = weak.upgrade_in_event_loop(|window| {
            if let Some(state) = HANDLE.with(|handle| handle.borrow().clone()) {
                super::push(&window, &state.borrow());
            }
        });
        if queued.is_err() {
            tracing::debug!("the window closed before an analysis result could be shown");
        }
    });
    state.borrow().analysis.set_notifier(Some(notifier));
}

/// Removes the notifier (see `props::forget`).
pub(super) fn unwire(state: &Shared) {
    if let Ok(app) = state.try_borrow() {
        app.analysis.set_notifier(None);
    }
}

/// "Compute" on the Metrics section.
fn compute_metrics(window: &AppWindow, state: &Shared) {
    let result = request_metrics(&mut state.borrow_mut());
    if let Err(message) = result {
        toast::show(window, &message);
    }
    super::push(window, &state.borrow());
}

/// The Tilt sheet opened: sweep unless the curves already describe this stone.
fn tilt_opened(window: &AppWindow, state: &Shared) {
    let status = tilt_view(&state.borrow()).status;
    if matches!(
        status,
        AnalysisStatus::NotComputed | AnalysisStatus::Stale | AnalysisStatus::Failed
    ) {
        run_tilt(window, state);
    } else {
        super::push(window, &state.borrow());
    }
}

/// "Run" on the Tilt sheet.
fn run_tilt(window: &AppWindow, state: &Shared) {
    let result = request_tilt(&mut state.borrow_mut());
    if let Err(message) = result {
        toast::show(window, &message);
    }
    super::push(window, &state.borrow());
}

/// "Cancel" on the Tilt sheet: the curves already on screen stay.
fn cancel_tilt(window: &AppWindow, state: &Shared) {
    state.borrow().analysis.cancel_tilt();
    super::push(window, &state.borrow());
}

/// An axis chip was picked: redraw the curves of that azimuth.
fn axis_picked(window: &AppWindow, state: &Shared, _index: i32) {
    // The sheet already wrote the index into `tilt-axis`; the push reads it back.
    super::push(window, &state.borrow());
}

/// The figures card was tapped.
fn copy_figures(window: &AppWindow, state: &Shared) {
    let said = figures_to_clipboard(&state.borrow());
    toast::show(window, &said);
}

/// Puts the figures of the reading on screen on the clipboard (`copy_figures_text`), only
/// while they describe the design and lighting as they are. Returns the line to show.
fn figures_to_clipboard(app: &AppState) -> String {
    match copy_figures_text(&metrics_view(app)) {
        Ok(text) => app
            .platform()
            .set_clipboard_text(&text)
            .map_or_else(|error| error.message, |()| "Numbers copied.".to_owned()),
        Err(sentence) => sentence.to_owned(),
    }
}

/// "Copy Data": the whole sweep as a tab-separated table.
fn copy_data(window: &AppWindow, state: &Shared) {
    let app = state.borrow();
    let Some(curves) = app.analysis.latest_tilt() else {
        toast::show(window, "Run the sweep first.");
        return;
    };
    app.platform()
        .set_clipboard_text(&curves.to_tsv())
        .map_or_else(
            |error| toast::show(window, &error.message),
            |()| toast::show(window, "Tilt data copied."),
        );
}

/// Pushes the Metrics section and the Tilt sheet. Also stops a job whose inputs changed
/// under it.
pub(super) fn push(props: &PropsModel, state: &AppState, pushed: &mut Pushed) {
    analysis::supersede_stale(state);
    push_metrics(props, state, &mut pushed.analysis);
    push_tilt(props, state, &mut pushed.analysis);
}

/// The list the card on the picture draws: the rows the core picks from `view`.
fn card_figures(view: &MetricsView) -> Vec<PleoFigure> {
    picture_card_rows(&view.rows)
        .into_iter()
        .map(|row| PleoFigure {
            name: row.label.into(),
            short: row.short.into(),
            value: row.value.into(),
            ..PleoFigure::default()
        })
        .collect()
}

/// The Metrics section.
fn push_metrics(props: &PropsModel, state: &AppState, pushed: &mut AnalysisPushed) {
    let view = metrics_view(state);
    if pushed.metrics.as_ref() == Some(&view) {
        return;
    }
    props.set_metrics_state(view.status.code());
    props.set_metrics_note(view.message.as_str().into());
    props.set_metric_labels(string_model(
        view.rows.iter().map(|row| row.label.to_owned()),
    ));
    props.set_metric_values(string_model(view.rows.iter().map(|row| row.value.clone())));
    props.set_metric_meanings(string_model(
        view.rows.iter().map(|row| row.meaning.to_owned()),
    ));
    props.set_picture_card_rows(ModelRc::new(VecModel::from(card_figures(&view))));
    props.set_picture_card_notice(view.status.card_notice().into());
    props.set_picture_card_caption(view.lines.caption.as_str().into());
    pushed.metrics = Some(view);
}

/// The Tilt sheet: status and progress on every push, the curves only when they or the
/// chosen axis changed.
fn push_tilt(props: &PropsModel, state: &AppState, pushed: &mut AnalysisPushed) {
    let view = tilt_view(state);
    props.set_tilt_state(view.status.code());
    props.set_tilt_note(view.message.as_str().into());
    props.set_tilt_progress(view.progress.unwrap_or(-1.0));
    props.set_tilt_stage(view.stage.as_str().into());

    let axis = usize::try_from(props.get_tilt_axis()).unwrap_or(0);
    let key = view
        .curves
        .as_ref()
        .map(|curves| (Arc::as_ptr(curves) as usize, axis));
    if pushed.tilt == key {
        return;
    }
    pushed.tilt = key;
    let drawn = view.curves.as_ref().and_then(|curves| {
        let paths = curves.paths(axis)?;
        let data = curves.axis(axis)?;
        Some((paths, data.clone()))
    });
    if let Some(([brilliance, extinction, windowing], data)) = drawn {
        props.set_tilt_brilliance_path(brilliance.as_str().into());
        props.set_tilt_extinction_path(extinction.as_str().into());
        props.set_tilt_windowing_path(windowing.as_str().into());
        props.set_tilt_brilliance(ModelRc::new(VecModel::from(data.brilliance)));
        props.set_tilt_extinction(ModelRc::new(VecModel::from(data.extinction)));
        props.set_tilt_windowing(ModelRc::new(VecModel::from(data.windowing)));
        props.set_tilt_has_curves(true);
    } else {
        props.set_tilt_brilliance_path("".into());
        props.set_tilt_extinction_path("".into());
        props.set_tilt_windowing_path("".into());
        props.set_tilt_brilliance(ModelRc::default());
        props.set_tilt_extinction(ModelRc::default());
        props.set_tilt_windowing(ModelRc::default());
        props.set_tilt_has_curves(false);
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::atomic::AtomicBool,
        time::{Duration, Instant},
    };

    use pleochroma::optics::raytracer::LightingPreset;
    use pleochroma_cut_core::templates::TEMPLATES;
    use pleochroma_editor::{
        EditorSession,
        host_readings::{HOST_READINGS, HostReading},
    };
    use pleochroma_mobile_core::{
        analysis::{
            MetricRow, ReadingLines,
            fixtures::{AskedMetrics, answer_reading, ask_metrics},
        },
        design_props::{lighting_view, select_material, set_light_values, set_lighting},
        design_state::{Installed, begin_solve, install, run_solve},
        platform::Platform,
        platform_mock::MockPlatform,
    };

    use super::*;

    /// A state over the first template with its solve installed.
    fn solved_state() -> (AppState, Arc<MockPlatform>) {
        let mock = Arc::new(MockPlatform::default());
        let platform: Arc<dyn Platform> = mock.clone();
        let mut state = AppState::new(platform);
        let template = &TEMPLATES[0];
        state.session = EditorSession::from_template(
            template.fresh_spec(template.default_material_selection()),
            1,
        );
        let job = begin_solve(&mut state).expect("a design with no answer gets a job");
        let response = run_solve(&job, &AtomicBool::new(false));
        let took = Duration::from_millis(5);
        assert_eq!(
            install(&mut state, job.generation, response, took),
            Installed::Applied
        );
        (state, mock)
    }

    /// Fails when the list of the card, its caption and the clipboard are not those
    /// of the one measured reading, or a tap after a change of the head copies it.
    #[test]
    fn accepted_reading_drives_all_three_outputs() {
        let (mut state, mock) = solved_state();
        // A light whose figures have a head, so that a change of the head stales them.
        set_lighting(&mut state, LightingPreset::IsoHemisphere.label()).expect("an offered rig");
        let mut values = lighting_view(&state).values;
        values.head_shadow_deg = 16.0;
        set_light_values(&mut state, values);
        request_metrics(&mut state).expect("queued");
        let deadline = Instant::now() + Duration::from_secs(300);
        while state.analysis.busy() {
            assert!(Instant::now() < deadline, "the analysis never finished");
            std::thread::sleep(Duration::from_millis(10));
        }
        let view = metrics_view(&state);
        assert_eq!(view.status, AnalysisStatus::Current);
        assert!(view.lines.caption.starts_with("Under "), "{view:?}");

        assert_eq!(figures_to_clipboard(&state), "Numbers copied.");
        let copied = mock.clipboard_texts();
        assert_eq!(copied.len(), 1);
        let lines: Vec<&str> = copied[0].lines().collect();
        assert_eq!(
            lines[0],
            format!("Scored {}", view.lines.caption.replacen('U', "u", 1))
        );
        // Every figure of the card is a copied line with the same value.
        let card = card_figures(&view);
        assert_eq!(card.len(), 6, "five figures and Contrast");
        for figure in card {
            let line = format!("{}\t{}", figure.name, figure.value);
            assert!(lines.contains(&line.as_str()), "{line} is not in {lines:?}");
        }

        values.head_shadow_deg = 0.0;
        set_light_values(&mut state, values);
        let outdated = metrics_view(&state);
        assert_eq!(outdated.lines, ReadingLines::default());
        assert_eq!(outdated.status.card_notice(), "Numbers are out of date");
        assert_eq!(
            figures_to_clipboard(&state),
            "These numbers are from before the last change. Compute them again."
        );
        assert_eq!(mock.clipboard_texts(), copied, "nothing more was copied");
    }

    /// The card's `(short name, value)` pairs and the line a tap copies, for each answer of
    /// the shared host sequence, written by hand; no pair and no line without figures.
    const CARDS: [(&[&str], Option<&str>); 5] = [
        (
            &["0.0 %", "1.5 %", "40.0 %", "5.0 %", "29.0 %", "27"],
            Some(
                "Scored under the grading tray, head shadow 16\u{b0}\nBrilliance\t0.0 %\n\
                 Fire\t1.5 %\nScintillation\t40.0 %\nWindowing\t5.0 %\n\
                 Extinction\t29.0 %\nContrast\t27",
            ),
        ),
        (
            &["0.0 %", "", "", "5.0 %", "29.0 %", "27"],
            Some(
                "Scored under the grading tray, head shadow 17\u{b0}\nBrilliance\t0.0 %\n\
                 Windowing\t5.0 %\nExtinction\t29.0 %\nContrast\t27",
            ),
        ),
        (&[], None),
        (&[], None),
        (
            &["62.0 %", "2.5 %", "35.0 %", "6.0 %", "18.0 %", "41"],
            Some(
                "Scored under the grading tray, head shadow 22\u{b0}\nBrilliance\t62.0 %\n\
                 Fire\t2.5 %\nScintillation\t35.0 %\nWindowing\t6.0 %\n\
                 Extinction\t18.0 %\nContrast\t41",
            ),
        ),
    ];

    /// Sets the head and material of `reading` and makes its request.
    fn ask(state: &mut AppState, reading: &HostReading) -> AskedMetrics {
        select_material(state, reading.material).expect("a built-in material");
        let mut values = lighting_view(state).values;
        values.head_shadow_deg = reading.head_deg;
        set_light_values(state, values);
        let asked = ask_metrics(state).expect("a solved design");
        assert_eq!(asked.inputs(), Some((reading.head_deg, reading.material)));
        asked
    }

    /// Fails when the card shows a measured zero as a dash or a placeholder as a
    /// number, when a tap copies a figure that is not there, or when a late answer of an
    /// earlier request replaces the recovery on the card or in the copy.
    #[test]
    fn host_readings_keep_zero_absence_and_identity() {
        let (mut state, mock) = solved_state();
        set_lighting(&mut state, LightingPreset::IsoHemisphere.label()).expect("an offered rig");
        let values_of = |state: &AppState| -> Vec<String> {
            card_figures(&metrics_view(state))
                .iter()
                .map(|figure| figure.value.to_string())
                .collect()
        };

        let mut asked = Vec::new();
        let mut copies = Vec::new();
        for (reading, (values, copy)) in HOST_READINGS.iter().zip(CARDS) {
            let job = ask(&mut state, reading);
            answer_reading(&state, &job, reading);
            assert_eq!(values_of(&state), values, "request {}", reading.request);
            let said = figures_to_clipboard(&state);
            if let Some(copy) = copy {
                assert_eq!(said, "Numbers copied.");
                copies.push(copy.to_owned());
            } else {
                assert_eq!(said, "Compute the metrics first.");
            }
            assert_eq!(mock.clipboard_texts(), copies);
            asked.push(job);
        }
        assert_eq!(asked.len(), 5);

        // With a newer request in flight, the first answer arrives again.
        let next = ask(&mut state, &HOST_READINGS[4]);
        answer_reading(&state, &asked[0], &HOST_READINGS[0]);
        assert_eq!(values_of(&state), CARDS[4].0);
        assert_eq!(metrics_view(&state).status, AnalysisStatus::Busy);
        answer_reading(&state, &next, &HOST_READINGS[4]);
        assert_eq!(values_of(&state), CARDS[4].0);
        assert_eq!(figures_to_clipboard(&state), "Numbers copied.");
        assert_eq!(
            mock.clipboard_texts().last().map(String::as_str),
            CARDS[4].1
        );
    }

    /// Fails when the card's list is picked by position: Head shadow at index 5 would
    /// take the place of Contrast, and Doubling must stay off.
    #[test]
    fn the_cards_list_names_contrast_behind_the_head_shadow_row() {
        let row = |label: &'static str, value: &str| MetricRow {
            label,
            value: value.to_owned(),
            meaning: "",
        };
        let view = MetricsView {
            status: AnalysisStatus::Current,
            message: String::new(),
            lines: ReadingLines::default(),
            rows: vec![
                row("Brilliance", "60.0 %"),
                row("Fire", "7.3 %"),
                row("Scintillation", "40.0 %"),
                row("Windowing", "5.0 %"),
                row("Extinction", "12.0 %"),
                row("Head shadow", "3.4 %"),
                row("Contrast", "27"),
                row("Doubling", "3.5 arcmin"),
            ],
        };
        let figures = card_figures(&view);
        let shown: Vec<_> = figures
            .iter()
            .map(|figure| (figure.short.as_str(), figure.value.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                ("Bril", "60.0 %"),
                ("Fire", "7.3 %"),
                ("Scint", "40.0 %"),
                ("Wind", "5.0 %"),
                ("Ext", "12.0 %"),
                ("Contr", "27")
            ]
        );
        assert_eq!(figures[5].name, "Contrast");
    }
}
