//! Tests of the phone's figures: the table-up request, late and dark replies, what moves the
//! figures, and the rows, card and copied text built from a reading.

use pleochroma::{
    color::metrics::{FinishedStone, GemOpticalMetrics, evaluate_gem_optical_metrics_finished},
    geometry::{GpuFacetPlane, tool::StoneGeometry},
    optics::{LightingPreset, raytracer::camera::FACE_UP_PITCH},
};
use pleochroma_web_core::{
    scene::resolve_scene_material,
    solve::{
        ActiveEnergyData, LightBudgetData, MetricsResultData, ScoredUnder,
        run_metrics_with_geometry,
    },
};

use super::{
    tests::{bare_reading, radiance_file, solved_state, wait_idle},
    worker::{Outcome, Params},
    *,
};
use crate::design_props::{lighting_view, set_light_values, set_lighting};

const DARK: &str = "this lighting gives white paper no light";

fn choose(state: &mut AppState, preset: LightingPreset) {
    set_lighting(state, preset.label()).expect("an offered rig");
}

fn set_head(state: &mut AppState, degrees: f32) {
    let mut values = lighting_view(state).values;
    values.head_shadow_deg = degrees;
    set_light_values(state, values);
}

fn metrics_key(state: &AppState) -> Key {
    Key::new(state, Kind::Metrics).expect("a solve is current")
}

/// The request as `request_metrics` makes it, registered as the newest job but not sent to
/// the thread, so a test decides when it is answered.
pub(super) fn asked(state: &AppState) -> worker::Job {
    super::fixtures::ask_metrics(state)
        .expect("a solved design")
        .0
}

/// What the analysis thread computes for `job`.
fn answer(state: &AppState, job: &worker::Job) -> Outcome {
    worker::run(&state.analysis.shared, job, &mut None)
}

fn reading_of(outcome: &Outcome) -> MetricsReading {
    match outcome {
        Outcome::Metrics(reading) => *reading,
        _ => panic!("the view was not measured"),
    }
}

pub(super) fn deliver(state: &AppState, job: &worker::Job, outcome: Outcome) {
    worker::finish(&state.analysis.shared, job, outcome);
}

fn value_of<'a>(view: &'a MetricsView, label: &str) -> &'a str {
    &view
        .rows
        .iter()
        .find(|row| row.label == label)
        .unwrap_or_else(|| panic!("no row {label}"))
        .value
}

fn params_of(job: &worker::Job) -> &MetricsParams {
    match &job.params {
        Params::Metrics(params, _) => params,
        Params::Tilt(_) => panic!("a tilt job"),
    }
}

/// The library called directly: the stone of `params`, table up under the Grading tray with a
/// head of `head_deg`.
fn direct(params: &MetricsParams, head_deg: f32) -> GemOpticalMetrics {
    let planes: Vec<GpuFacetPlane> = params
        .planes
        .iter()
        .copied()
        .map(GpuFacetPlane::from)
        .collect();
    let material = resolve_scene_material(&params.material, &planes).expect("a material");
    evaluate_gem_optical_metrics_finished(
        FinishedStone::polished(StoneGeometry::planes_only(&planes)),
        &material,
        0.0,
        FACE_UP_PITCH,
        LightingPreset::IsoHemisphere
            .studio(1.0, 0.0, 0.0)
            .with_head_shadow(head_deg),
    )
}

/// Fails when the request carries another pose than the ratings', or the turn of a map
/// takes the picture camera's yaw.
#[test]
fn the_phones_figures_are_measured_table_up() {
    let (mut state, _mock) = solved_state();
    crate::hdr::import(&mut state, &radiance_file("sky.hdr", 0)).expect("the map imports");
    state.update_settings(|settings| {
        settings.lighting.hdr_yaw_deg = 30.0;
        settings.lighting.hdr_follows_camera = true;
    });
    state.viewport.camera.yaw = 1.0;

    let job = asked(&state);
    let params = params_of(&job);
    assert_eq!(params.yaw.to_bits(), 0.0_f32.to_bits());
    assert_eq!(params.pitch.to_bits(), FACE_UP_PITCH.to_bits());
    // 30 degrees, the map's own turn: pi / 6.
    assert!(
        (params.hdr_yaw - std::f32::consts::FRAC_PI_6).abs() < 1e-5,
        "{}",
        params.hdr_yaw
    );
    let outcome = answer(&state, &job);
    assert!(reading_of(&outcome).table_up);
}

/// Fails when the phone's figures are not those of the library for the stone table up
/// with the scene's head.
#[test]
fn the_figures_are_those_of_a_direct_call() {
    let (mut state, _mock) = solved_state();
    choose(&mut state, LightingPreset::IsoHemisphere);
    set_head(&mut state, 16.0);
    let job = asked(&state);
    let expected = direct(params_of(&job), 16.0);
    state.analysis.cancel_all();
    request_metrics(&mut state).expect("queued");
    wait_idle(&state);

    let reading = state.analysis.latest_metrics().expect("a result");
    assert_eq!(
        reading.brilliance_pct.to_bits(),
        expected.brilliance_pct.to_bits()
    );
    assert_eq!(
        reading.windowing_pct.to_bits(),
        expected.windowing_pct.to_bits()
    );
    assert_eq!(reading.fire_index, Some(expected.fire_index));
    assert_eq!(reading.scintillation_pct, Some(expected.scintillation_pct));
    assert_eq!(reading.head_deg, Some(16.0));
}

/// Fails when a head change leaves the reading current, stales the tilt curves, or an
/// older reply, success or failure, replaces the newer one or its copied text.
#[test]
fn head_change_invalidates_only_metrics() {
    let (mut state, _mock) = solved_state();
    choose(&mut state, LightingPreset::IsoHemisphere);
    set_head(&mut state, 16.0);
    let tilt = Key::new(&state, Kind::Tilt).expect("a solve is current");

    let old_job = asked(&state);
    let old_outcome = answer(&state, &old_job);
    let old = reading_of(&old_outcome);
    set_head(&mut state, 0.0);
    assert_eq!(Key::new(&state, Kind::Tilt), Some(tilt));

    let new_job = asked(&state);
    let new_outcome = answer(&state, &new_job);
    let new = reading_of(&new_outcome);
    assert_ne!(new, old);
    assert_eq!(
        new.brilliance_pct.to_bits(),
        direct(params_of(&new_job), 0.0).brilliance_pct.to_bits()
    );
    deliver(&state, &new_job, new_outcome);
    let shown = metrics_view(&state);
    assert_eq!(shown.status, AnalysisStatus::Current);
    // No head keeps no light from the stone: a measured zero, not a missing figure.
    assert_eq!(value_of(&shown, "Head shadow"), "0.0 %");
    let copied = copy_figures_text(&shown).expect("current numbers");
    assert!(copied.contains("Head shadow\t0.0 %"), "{copied}");

    deliver(&state, &old_job, old_outcome);
    deliver(&state, &old_job, Outcome::Failed("late".to_owned()));
    assert_eq!(metrics_view(&state), shown);
    assert_eq!(state.analysis.latest_metrics(), Some(new));
    assert_eq!(copy_figures_text(&metrics_view(&state)), Ok(copied));
    assert!(!state.analysis.busy());
    assert!(state.analysis.latest_tilt().is_none(), "no sweep was asked");
}

/// Fails when the newest reply for inputs the app has left is reported as current, its
/// failure is shown, or a matching unavailable reply keeps numbers or cannot be recovered.
#[test]
fn a_reply_is_compared_with_the_current_inputs() {
    let (mut state, _mock) = solved_state();
    choose(&mut state, LightingPreset::IsoHemisphere);
    set_head(&mut state, 16.0);

    let job = asked(&state);
    set_head(&mut state, 0.0);
    deliver(&state, &job, Outcome::Failed("late".to_owned()));
    let view = metrics_view(&state);
    assert_eq!(view.status, AnalysisStatus::NotComputed);
    assert_eq!(view.message, "Tap Compute to measure this stone.");

    let job = asked(&state);
    let outcome = answer(&state, &job);
    set_head(&mut state, 16.0);
    deliver(&state, &job, outcome);
    let view = metrics_view(&state);
    assert_eq!(view.status, AnalysisStatus::Stale);
    assert_eq!(view.status.card_notice(), "Numbers are out of date");
    assert_eq!(
        copy_figures_text(&view),
        Err("These numbers are from before the last change. Compute them again.")
    );

    let job = asked(&state);
    deliver(&state, &job, Outcome::Unavailable(DARK));
    let view = metrics_view(&state);
    assert_eq!(view.status, AnalysisStatus::Failed);
    assert_eq!(view.rows, [] as [MetricRow; 0]);
    assert_eq!(copy_figures_text(&view), Err("Compute the metrics first."));

    let job = asked(&state);
    let outcome = answer(&state, &job);
    deliver(&state, &job, outcome);
    let view = metrics_view(&state);
    assert_eq!(view.status, AnalysisStatus::Current);
    assert_eq!(view.status.card_notice(), "");
    assert_eq!(view.rows.len(), 7, "with Head shadow and Contrast");
}

/// Fails when Fire or Scintillation without a complete measurement reads as a number.
#[test]
fn an_unmeasured_figure_is_a_dash_and_a_measured_zero_a_number() {
    let (mut state, _mock) = solved_state();
    choose(&mut state, LightingPreset::IsoHemisphere);
    let job = asked(&state);
    let response = run_metrics_with_geometry(&mut None, params_of(&job), None, &job.tools);
    let pleochroma_web_core::solve::SolveResponse::Metrics(data) = response else {
        panic!("the view was not measured");
    };
    let shown = |data: MetricsResultData| {
        let job = asked(&state);
        deliver(&state, &job, Outcome::Metrics(data.into()));
        metrics_view(&state)
    };

    let view = shown(MetricsResultData {
        fire_measured: false,
        scintillation_measured: false,
        ..data
    });
    assert_eq!(value_of(&view, "Fire"), "");
    assert_eq!(value_of(&view, "Scintillation"), "");
    let copied = copy_figures_text(&view).expect("current numbers");
    // As on the desktop, a figure that was not measured is not copied; the others stay.
    assert!(!copied.contains("Fire"), "{copied}");
    assert!(!copied.contains("Scintillation"), "{copied}");
    assert!(copied.contains("\nWindowing\t"), "{copied}");

    let view = shown(MetricsResultData {
        fire_index: 0.0,
        scintillation_pct: 0.0,
        ..data
    });
    assert_eq!(value_of(&view, "Fire"), "0.0 %");
    assert_eq!(value_of(&view, "Scintillation"), "0.0 %");
}

/// Fails when a lighting setting that moves no figure stales the reading (or does move
/// one), or a head shadow of a lit model does not.
#[test]
fn a_setting_that_moves_no_figure_is_not_in_the_key() {
    let (mut state, _mock) = solved_state();
    choose(&mut state, LightingPreset::IsoHemisphere);
    let key = metrics_key(&state);
    let job = asked(&state);
    let reading = reading_of(&answer(&state, &job));

    // The standard sky stays with the viewer: the light's position is no input.
    let mut values = lighting_view(&state).values;
    values.azimuth_deg = (values.azimuth_deg + 90.0) % 360.0;
    set_light_values(&mut state, values);
    assert_eq!(metrics_key(&state), key);
    let job = asked(&state);
    assert_eq!(reading_of(&answer(&state, &job)), reading);

    // The Contrast view has the figures of the Grading tray.
    choose(&mut state, LightingPreset::Aset);
    assert_eq!(metrics_key(&state), key);

    // A studio light has no head shadow.
    choose(&mut state, LightingPreset::Daylight);
    set_head(&mut state, 16.0);
    let studio = metrics_key(&state);
    set_head(&mut state, 0.0);
    assert_eq!(metrics_key(&state), studio);

    // A lit model does.
    choose(&mut state, LightingPreset::LightTent);
    set_head(&mut state, 16.0);
    let tent = metrics_key(&state);
    set_head(&mut state, 0.0);
    assert_ne!(metrics_key(&state), tent);
}

pub(super) fn full_reading() -> MetricsReading {
    MetricsReading {
        budget: Some(LightBudgetData {
            brilliance_pct: 60.0,
            glare_pct: 4.0,
            head_shadow_pct: 3.44,
            leak_pct: 20.0,
            dark_sky_pct: 12.56,
            unresolved_pct: 0.0,
            samples: 100,
        }),
        contrast: Some(27.31),
        doubling_arcmin: 3.46,
        ..bare_reading()
    }
}

/// Fails when the Head shadow row moves, loses its value or meaning, or is listed for a
/// reading without a budget.
#[test]
fn the_rows_are_in_the_desktops_order_with_head_shadow_after_extinction() {
    let rows = metric_rows(&full_reading());
    let labels: Vec<_> = rows.iter().map(|row| row.label).collect();
    assert_eq!(
        labels,
        [
            "Brilliance",
            "Fire",
            "Scintillation",
            "Windowing",
            "Extinction",
            "Head shadow",
            "Contrast",
            "Doubling"
        ]
    );
    assert_eq!(rows[5].value, "3.4 %");
    assert_eq!(rows[5].meaning, "Light your own head keeps from the stone.");
    assert_eq!(rows[6].value, "27");
    assert_ne!(rows[6].meaning, "");

    let without = metric_rows(&MetricsReading {
        budget: None,
        ..full_reading()
    });
    assert!(without.iter().all(|row| row.label != "Head shadow"));
    assert_eq!(without.len(), 7);
}

/// What the Checks tab and the card take from `reading`, accepted as the answer to a request
/// for the app as it stands.
fn accept(state: &AppState, reading: MetricsReading) -> MetricsView {
    let job = asked(state);
    deliver(state, &job, Outcome::Metrics(reading));
    metrics_view(state)
}

fn listed(view: &MetricsView) -> Vec<(&str, &str)> {
    view.rows
        .iter()
        .map(|row| (row.label, row.value.as_str()))
        .collect()
}

fn on_the_card(view: &MetricsView) -> Vec<(&'static str, String)> {
    picture_card_rows(&view.rows)
        .into_iter()
        .map(|row| (row.label, row.value))
        .collect()
}

/// The copied text with every row of [`full_reading`] under the Grading tray with a head of
/// 16 degrees. 3.44 reads 3.4 and 12.56 reads 12.6; Contrast 27.31 reads 27.
const FULL_COPY: &str = "Scored under the grading tray, head shadow 16\u{b0}\n\
    Brilliance\t60.0 %\n\
    Fire\t3.0 %\n\
    Scintillation\t40.0 %\n\
    Windowing\t5.0 %\n\
    Extinction\t12.0 %\n\
    Head shadow\t3.4 %\n\
    Contrast\t27\n\
    Light: Brilliance 60.0 % \u{b7} Glare 4.0 % \u{b7} Head shadow 3.4 % \u{b7} \
    Leak 20.0 % \u{b7} Dark sky 12.6 %";

/// Fails when a label, position or value differs between the Checks tab, the card and
/// the copied text; when Contrast and Head shadow do not come and go on their own; when
/// Doubling reaches the card or the copy; when a zero reads as a dash; when a late or stale
/// reply keeps a caption; or when a map that did not light the reading is named.
#[test]
fn accepted_reading_drives_all_three_outputs() {
    let (mut state, _mock) = solved_state();
    choose(&mut state, LightingPreset::IsoHemisphere);
    set_head(&mut state, 16.0);
    let full = MetricsReading {
        scored_under: ScoredUnder::Preset(LightingPreset::IsoHemisphere.index()),
        head_deg: Some(16.0),
        ..full_reading()
    };

    let view = accept(&state, full);
    let caption = "Under the grading tray, head shadow 16\u{b0}";
    assert_eq!(view.lines.caption, caption);
    assert_eq!(view.message, caption);
    assert_eq!(
        listed(&view),
        [
            ("Brilliance", "60.0 %"),
            ("Fire", "3.0 %"),
            ("Scintillation", "40.0 %"),
            ("Windowing", "5.0 %"),
            ("Extinction", "12.0 %"),
            ("Head shadow", "3.4 %"),
            ("Contrast", "27"),
            ("Doubling", "3.5 arcmin"),
        ]
    );
    let card = [
        ("Brilliance", "60.0 %"),
        ("Fire", "3.0 %"),
        ("Scintillation", "40.0 %"),
        ("Windowing", "5.0 %"),
        ("Extinction", "12.0 %"),
        ("Contrast", "27"),
    ]
    .map(|(label, value)| (label, value.to_owned()));
    assert_eq!(on_the_card(&view), card);
    assert_eq!(copy_figures_text(&view).as_deref(), Ok(FULL_COPY));

    each_row_comes_and_goes_on_its_own(&state, full, &card);
    a_zero_is_a_number_and_an_unmeasured_figure_is_not_copied(&state, full);
    a_change_leaves_no_caption(&mut state, full);
    the_caption_names_the_map_that_lit_the_reading(&mut state, full);
}

/// The part of [`accepted_reading_drives_all_three_outputs`] that takes Contrast, the
/// budget and the measured light away one by one.
fn each_row_comes_and_goes_on_its_own(
    state: &AppState,
    full: MetricsReading,
    card: &[(&'static str, String)],
) {
    // Without Contrast, Head shadow stays; the card has five rows.
    let view = accept(
        state,
        MetricsReading {
            contrast: None,
            ..full
        },
    );
    assert_eq!(on_the_card(&view), card[..5]);
    assert_eq!(
        copy_figures_text(&view),
        Ok(FULL_COPY.replace("Contrast\t27\n", ""))
    );

    // Without a budget, Contrast stays; a light that was measured keeps its own line, with
    // Unresolved from the share that rounds to 0.1.
    let measured = MetricsReading {
        budget: None,
        active_energy: Some(ActiveEnergyData {
            brilliance_pct: 71.25,
            glare_pct: 4.0,
            brightness_pct: 75.25,
            head_shadow_pct: 12.0,
            unresolved_pct: 0.06,
            samples: 1,
            unresolved_bounds_error: false,
        }),
        ..full
    };
    let view = accept(state, measured);
    assert_eq!(on_the_card(&view), card);
    let rows = "Scored under the grading tray, head shadow 16\u{b0}\nBrilliance\t60.0 %\n\
        Fire\t3.0 %\nScintillation\t40.0 %\nWindowing\t5.0 %\nExtinction\t12.0 %\nContrast\t27";
    // 71.25 and 75.25 are exact in binary: the tie goes to the even digit.
    assert_eq!(
        copy_figures_text(&view),
        Ok(format!(
            "{rows}\nLight: Brilliance 71.2 % + Glare 4.0 % = Brightness 75.2 % \u{b7} \
             Unresolved 0.1 %"
        ))
    );
    // Neither: no line at all.
    let view = accept(
        state,
        MetricsReading {
            active_energy: None,
            ..measured
        },
    );
    assert_eq!(copy_figures_text(&view).as_deref(), Ok(rows));
}

/// The part of [`accepted_reading_drives_all_three_outputs`] with a measured zero and an
/// unmeasured figure.
fn a_zero_is_a_number_and_an_unmeasured_figure_is_not_copied(
    state: &AppState,
    full: MetricsReading,
) {
    let view = accept(
        state,
        MetricsReading {
            brilliance_pct: 0.0,
            fire_index: Some(0.0),
            scintillation_pct: None,
            ..full
        },
    );
    assert_eq!(value_of(&view, "Brilliance"), "0.0 %");
    assert_eq!(value_of(&view, "Fire"), "0.0 %");
    assert_eq!(value_of(&view, "Scintillation"), "");
    assert_eq!(
        copy_figures_text(&view),
        Ok(FULL_COPY
            .replace("Brilliance\t60.0 %", "Brilliance\t0.0 %")
            .replace("Fire\t3.0 %", "Fire\t0.0 %")
            .replace("Scintillation\t40.0 %\n", ""))
    );
}

/// The part of [`accepted_reading_drives_all_three_outputs`] with a head change under a
/// running request: the rows stay, dimmed by the status, without a caption; the late reply
/// does not bring one back; unavailable leaves nothing.
fn a_change_leaves_no_caption(state: &mut AppState, full: MetricsReading) {
    accept(state, full);
    let old_job = asked(state);
    set_head(state, 0.0);
    let busy = metrics_view(state);
    assert_eq!(busy.status, AnalysisStatus::Busy);
    assert_eq!(busy.lines, ReadingLines::default());
    deliver(state, &old_job, Outcome::Metrics(full));
    let outdated = metrics_view(state);
    assert_eq!(outdated.status, AnalysisStatus::Stale);
    assert_eq!(outdated.rows.len(), 8);
    assert_eq!(outdated.lines, ReadingLines::default());
    assert_eq!(
        outdated.message,
        "These numbers are from before the last change. Compute them again."
    );
    assert_eq!(outdated.status.card_notice(), "Numbers are out of date");
    assert!(copy_figures_text(&outdated).is_err());

    let job = asked(state);
    deliver(state, &job, Outcome::Unavailable(DARK));
    let gone = metrics_view(state);
    assert_eq!(gone.rows, [] as [MetricRow; 0]);
    assert_eq!(gone.lines, ReadingLines::default());
    assert_eq!(copy_figures_text(&gone), Err("Compute the metrics first."));
}

/// The map part of [`accepted_reading_drives_all_three_outputs`]: a preset that stood in
/// for the chosen map, a long map name, a map without a name and another map afterwards.
fn the_caption_names_the_map_that_lit_the_reading(state: &mut AppState, full: MetricsReading) {
    const LONG: &str = "photo_studio_loft_hall_with_north_facing_windows_4k.hdr";
    set_head(state, 16.0);
    crate::hdr::import(state, &radiance_file(LONG, 0)).expect("the map imports");
    let view = accept(state, full);
    assert_eq!(
        view.lines.caption,
        "Under the grading tray, head shadow 16\u{b0}"
    );

    let under_map = MetricsReading {
        scored_under: ScoredUnder::HdrMap(1),
        head_deg: None,
        ..full
    };
    let view = accept(state, under_map);
    assert_eq!(view.lines.caption, format!("Under {LONG}, no head shadow"));
    assert_eq!(view.message, view.lines.caption);
    assert_eq!(
        view.lines.scored,
        format!("Scored under {LONG}, no head shadow")
    );

    // Another map: the reading of the first one says nothing, also when it arrives late.
    let late = asked(state);
    crate::hdr::import(state, &radiance_file("b.hdr", 0)).expect("the map imports");
    deliver(state, &late, Outcome::Metrics(under_map));
    let view = metrics_view(state);
    assert_eq!(view.status, AnalysisStatus::Stale);
    assert_eq!(view.lines, ReadingLines::default());
    let view = accept(state, under_map);
    assert_eq!(view.lines.caption, "Under b.hdr, no head shadow");

    crate::hdr::import(state, &radiance_file("  ", 0)).expect("the map imports");
    let view = accept(state, under_map);
    assert_eq!(view.lines.caption, "Under the HDR map, no head shadow");
}

/// Fails when an unmeasured figure reaches the Checks tab, the card or the copied text
/// as a number, when a measured zero is left out, when a reading that gave no figures keeps
/// a row, a caption or a text of the one before, or when the next reading does not return.
#[test]
fn zero_is_not_missing() {
    let (mut state, _mock) = solved_state();
    choose(&mut state, LightingPreset::IsoHemisphere);
    set_head(&mut state, 16.0);
    let full = MetricsReading {
        scored_under: ScoredUnder::Preset(LightingPreset::IsoHemisphere.index()),
        head_deg: Some(16.0),
        ..full_reading()
    };
    let zero = MetricsReading {
        brilliance_pct: 0.0,
        fire_index: Some(0.0),
        ..full
    };
    let zero_copy = FULL_COPY
        .replace("Brilliance\t60.0 %", "Brilliance\t0.0 %")
        .replace("Fire\t3.0 %", "Fire\t0.0 %");
    let view = accept(&state, zero);
    assert_eq!(value_of(&view, "Fire"), "0.0 %");
    assert_eq!(on_the_card(&view)[1], ("Fire", "0.0 %".to_owned()));
    assert_eq!(copy_figures_text(&view), Ok(zero_copy.clone()));

    // Fire alone is missing: its row stays without a value and gets no line.
    let view = accept(
        &state,
        MetricsReading {
            fire_index: None,
            ..zero
        },
    );
    assert_eq!(value_of(&view, "Fire"), "");
    assert_eq!(value_of(&view, "Brilliance"), "0.0 %");
    assert_eq!(on_the_card(&view)[1], ("Fire", String::new()));
    assert_eq!(
        copy_figures_text(&view),
        Ok(zero_copy.replace("Fire\t0.0 %\n", ""))
    );

    // A failure and a view without light each leave nothing of the reading before.
    for reason in ["there is no usable stone to measure", DARK] {
        accept(&state, zero);
        let job = asked(&state);
        deliver(&state, &job, Outcome::Unavailable(reason));
        let gone = metrics_view(&state);
        assert_eq!(gone.rows, [] as [MetricRow; 0], "{reason}");
        assert_eq!(on_the_card(&gone), [] as [(&str, String); 0], "{reason}");
        assert_eq!(gone.lines, ReadingLines::default(), "{reason}");
        assert_eq!(gone.message, format!("The measurement failed: {reason}"));
        assert_eq!(copy_figures_text(&gone), Err("Compute the metrics first."));
    }

    let view = accept(&state, full);
    assert_eq!(value_of(&view, "Brilliance"), "60.0 %");
    assert_eq!(value_of(&view, "Fire"), "3.0 %");
    assert_eq!(copy_figures_text(&view).as_deref(), Ok(FULL_COPY));
}

/// Fails when the card picks rows by position, or lists Head shadow or Doubling.
#[test]
fn the_picture_card_still_lists_contrast_after_the_new_row() {
    let card = picture_card_rows(&metric_rows(&full_reading()));
    let names: Vec<_> = card.iter().map(|row| (row.label, row.short)).collect();
    assert_eq!(
        names,
        [
            ("Brilliance", "Bril"),
            ("Fire", "Fire"),
            ("Scintillation", "Scint"),
            ("Windowing", "Wind"),
            ("Extinction", "Ext"),
            ("Contrast", "Contr")
        ]
    );
    assert_eq!(card[5].value, "27");

    let no_contrast = picture_card_rows(&metric_rows(&MetricsReading {
        contrast: None,
        ..full_reading()
    }));
    assert_eq!(no_contrast.len(), 5);
    assert_eq!(no_contrast[4].label, "Extinction");
}
