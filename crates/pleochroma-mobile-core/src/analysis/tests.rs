//! Tests of the analysis thread: requests, supersession, staleness, notification and
//! shutdown, on the standard round brilliant template.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use pleochroma::optics::LightingPreset;
use pleochroma_cut_core::templates::TEMPLATES;
use pleochroma_editor::EditorSession;
use pleochroma_web_core::solve::{MeasurementData, ScoredUnder, TiltAxisData};

use super::{
    figure_tests::{asked, deliver, full_reading},
    worker::Outcome,
    *,
};
use crate::{
    design_props::{lighting_view, set_light_values},
    design_state::{Installed, begin_solve, install, run_solve},
    platform::Platform,
    platform_mock::MockPlatform,
};

/// A state over template 0 with its solve installed. The mock must outlive the state.
pub(super) fn solved_state() -> (AppState, Arc<MockPlatform>) {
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
    let installed = install(
        &mut state,
        job.generation,
        response,
        Duration::from_millis(5),
    );
    assert_eq!(installed, Installed::Applied);
    (state, mock)
}

/// Waits until the analysis thread has nothing queued or running.
pub(super) fn wait_idle(state: &AppState) {
    let deadline = Instant::now() + Duration::from_secs(300);
    while state.analysis.busy() {
        assert!(Instant::now() < deadline, "the analysis never finished");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Moves the light so every stored key differs.
fn nudge_light(state: &mut AppState) {
    let mut values = lighting_view(state).values;
    values.azimuth_deg = (values.azimuth_deg + 90.0) % 360.0;
    set_light_values(state, values);
}

/// A flat Radiance file of 32 x 16 texels, `lit` in the rows from `first_lit_row` down
/// (row 0 is the zenith) and black above. The pixels avoid the run-length markers.
pub(super) fn radiance_file(name: &str, first_lit_row: usize) -> crate::platform::PickedFile {
    let (width, height) = (32_usize, 16_usize);
    let mut bytes =
        format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {height} +X {width}\n").into_bytes();
    for y in 0..height {
        for x in 0..width {
            if y < first_lit_row {
                bytes.extend([0_u8; 4]);
                continue;
            }
            bytes.extend([
                100 + u8::try_from(x * 3 % 100).expect("below 100"),
                100 + u8::try_from(y * 5 % 100).expect("below 100"),
                120,
                129,
            ]);
        }
    }
    crate::platform::PickedFile {
        display_name: name.to_owned(),
        bytes,
    }
}

/// The HDR map's turn is an input of the metrics, not of the tilt sweep (which never uses the
/// map). The reading is that of the camera at yaw 0, so the Turns with the Camera switch
/// alone moves no figure; without a map the turn moves none either.
#[test]
fn the_map_turn_is_part_of_the_metrics_key_only() {
    let (mut state, _mock) = solved_state();
    let unlit = Key::new(&state, Kind::Metrics).expect("a solve is current");
    state.update_settings(|settings| settings.lighting.hdr_yaw_deg = 30.0);
    assert_eq!(
        Key::new(&state, Kind::Metrics).expect("a solve is current"),
        unlit,
        "no map, no turn"
    );
    crate::hdr::import(&mut state, &radiance_file("sky.hdr", 0)).expect("the map imports");
    let metrics = Key::new(&state, Kind::Metrics).expect("a solve is current");
    let tilt = Key::new(&state, Kind::Tilt).expect("a solve is current");

    state.update_settings(|settings| settings.lighting.hdr_yaw_deg = 30.0);
    let turned = Key::new(&state, Kind::Metrics).expect("a solve is current");
    assert_ne!(turned, metrics);
    assert_eq!(
        Key::new(&state, Kind::Tilt).expect("a solve is current"),
        tilt
    );

    state.update_settings(|settings| settings.lighting.hdr_follows_camera = true);
    assert_eq!(
        Key::new(&state, Kind::Metrics).expect("a solve is current"),
        turned
    );

    // Another map under the same name is another map.
    crate::hdr::import(&mut state, &radiance_file("sky.hdr", 0)).expect("the map imports");
    state.update_settings(|settings| settings.lighting.hdr_yaw_deg = 30.0);
    assert_ne!(
        Key::new(&state, Kind::Metrics).expect("a solve is current"),
        turned
    );
    assert_eq!(
        Key::new(&state, Kind::Tilt).expect("a solve is current"),
        tilt
    );
}

/// The lighting rig and the light position are inputs of the metrics, not of the tilt sweep
/// (which is scored under the tilt standard): moving the light stales the metrics only.
#[test]
fn the_light_is_part_of_the_metrics_key_only() {
    let (mut state, _mock) = solved_state();
    let metrics = Key::new(&state, Kind::Metrics).expect("a solve is current");
    let tilt = Key::new(&state, Kind::Tilt).expect("a solve is current");

    nudge_light(&mut state);
    assert_ne!(
        Key::new(&state, Kind::Metrics).expect("a solve is current"),
        metrics
    );
    assert_eq!(
        Key::new(&state, Kind::Tilt).expect("a solve is current"),
        tilt
    );

    let name = crate::design_props::lighting_rows()[1].name.clone();
    crate::design_props::set_lighting(&mut state, &name).expect("a real rig");
    assert_eq!(
        Key::new(&state, Kind::Tilt).expect("a solve is current"),
        tilt,
        "another rig does not stale the tilt curves"
    );
}

fn synthetic_axis(azimuth_deg: f32, offset: f32) -> TiltAxisData {
    let curve = |scale: f32| -> Vec<f32> {
        (0..TILT_POINTS)
            .map(|i| {
                let step = scale * i as f32;
                (offset + step).clamp(0.0, 100.0)
            })
            .collect()
    };
    TiltAxisData {
        azimuth_deg,
        brilliance: curve(0.3),
        extinction: curve(0.2),
        windowing: curve(0.1),
        extras: None,
    }
}

fn synthetic_tilt() -> TiltReading {
    TiltReading {
        axes: vec![
            synthetic_axis(0.0, 1.0),
            synthetic_axis(45.0, 2.0),
            synthetic_axis(90.0, 3.0),
            synthetic_axis(135.0, 4.0),
        ],
    }
}

#[test]
fn nothing_to_measure_without_a_solve() {
    let mock = Arc::new(MockPlatform::default());
    let platform: Arc<dyn Platform> = mock;
    let mut state = AppState::new(platform);
    let error = request_metrics(&mut state).expect_err("no solve yet");
    assert!(error.contains("Solve"), "{error}");
    assert!(request_tilt(&mut state).is_err());
    assert!(!state.analysis.busy());
    assert_eq!(metrics_view(&state).status, AnalysisStatus::NeedsSolve);
    assert_eq!(tilt_view(&state).status, AnalysisStatus::NeedsSolve);
}

#[test]
fn metrics_for_a_solved_template_are_finite_and_list_contrast() {
    let (mut state, _mock) = solved_state();
    assert_eq!(metrics_view(&state).status, AnalysisStatus::NotComputed);
    request_metrics(&mut state).expect("queued");
    wait_idle(&state);

    let reading = state.analysis.latest_metrics().expect("a result");
    for value in [
        reading.brilliance_pct,
        reading.windowing_pct,
        reading.extinction_pct,
    ] {
        assert!(value.is_finite(), "{reading:?}");
    }
    assert!(
        reading.fire_index.is_some_and(f32::is_finite),
        "{reading:?}"
    );
    assert!(
        reading.scintillation_pct.is_some_and(f32::is_finite),
        "{reading:?}"
    );
    assert!(reading.contrast.is_some_and(f32::is_finite), "{reading:?}");
    assert!(matches!(reading.scored_under, ScoredUnder::Preset(_)));
    let view = metrics_view(&state);
    assert_eq!(view.status, AnalysisStatus::Current);
    // The five light-return rows and Contrast; the isotropic diamond has no Doubling row.
    assert_eq!(view.rows.len(), 6);
    let labels: Vec<&str> = view.rows.iter().map(|row| row.label).collect();
    assert_eq!(
        labels,
        [
            "Brilliance",
            "Fire",
            "Scintillation",
            "Windowing",
            "Extinction",
            "Contrast"
        ]
    );
    assert!(
        view.rows
            .iter()
            .all(|row| !row.value.is_empty() && !row.meaning.is_empty())
    );

    // A change of light makes the numbers stale, not gone.
    nudge_light(&mut state);
    let after_nudge = metrics_view(&state);
    assert_eq!(after_nudge.status, AnalysisStatus::Stale);
    assert_eq!(after_nudge.rows.len(), 6);
}

#[test]
fn metrics_are_scored_under_the_chosen_hdr_map() {
    let (mut state, _mock) = solved_state();
    crate::hdr::import(&mut state, &radiance_file("sky.hdr", 0)).expect("the map imports");
    assert!(state.hdr.is_selected());

    request_metrics(&mut state).expect("queued");
    wait_idle(&state);
    let reading = state.analysis.latest_metrics().expect("a result");
    assert!(
        matches!(reading.scored_under, ScoredUnder::HdrMap(_)),
        "the map lights the measurement"
    );
    assert!(reading.brilliance_pct.is_finite());
    let view = metrics_view(&state);
    assert_eq!(view.status, AnalysisStatus::Current);
    assert_eq!(view.message, "Under sky.hdr, no head shadow");

    // Choosing a rig again changes what the numbers are scored under: they go stale.
    let name = crate::design_props::lighting_rows()[0].name.clone();
    crate::design_props::set_lighting(&mut state, &name).expect("a real rig");
    assert_eq!(metrics_view(&state).status, AnalysisStatus::Stale);
}

/// Fails when a map that gives white paper no light leaves the earlier numbers on
/// screen, or lists the placeholder numbers of the unmeasured view.
#[test]
fn a_map_without_light_leaves_no_rows() {
    let (mut state, _mock) = solved_state();
    request_metrics(&mut state).expect("queued");
    wait_idle(&state);
    assert_eq!(metrics_view(&state).rows.len(), 6, "a measured view first");

    // Lit below the horizon only: the import refuses a wholly black file, and white paper
    // lying flat gets no light from this one.
    crate::hdr::import(&mut state, &radiance_file("dark.hdr", 8)).expect("the map imports");
    request_metrics(&mut state).expect("queued");
    wait_idle(&state);

    let view = metrics_view(&state);
    assert_eq!(view.rows, [] as [MetricRow; 0]);
    assert_eq!(view.status, AnalysisStatus::Failed);
    assert_eq!(
        view.message,
        "The measurement failed: this lighting gives white paper no light"
    );
}

#[test]
fn a_design_edit_makes_the_numbers_stale() {
    let (mut state, _mock) = solved_state();
    request_metrics(&mut state).expect("queued");
    wait_idle(&state);
    assert_eq!(metrics_view(&state).status, AnalysisStatus::Current);
    // Any design edit moves the generation; no solve is current for the new one.
    let before = state.session.current_generation();
    let angle = state.session.design.tiers[4].angle_deg.abs();
    let _ = crate::design_state::set_angle_value(&mut state, 4, angle + 0.5, Duration::ZERO);
    assert_ne!(before, state.session.current_generation());
    let view = metrics_view(&state);
    assert_eq!(view.status, AnalysisStatus::Stale);
    assert_eq!(view.rows.len(), 6, "the old numbers stay visible");
}

/// The metrics scene carries the facet finishes: a frosted girdle reaches the request (so the
/// pass scores the frosted stone) and is a different job from the polished one.
#[test]
fn a_frosted_girdle_reaches_the_metrics_request() {
    use pleochroma_web_core::scene::FinishSpec;

    let (mut state, _mock) = solved_state();
    let polished = scene_inputs(&state).expect("a solved design");
    assert_eq!(polished.spec.finishes, FinishSpec::AllPolished);

    assert_eq!(
        crate::design_props::set_frosted_girdle(&mut state, true),
        Ok(true)
    );
    // A finish edit moves no mast: the solve stays current and needs no new job.
    assert!(begin_solve(&mut state).is_none());

    let frosted = scene_inputs(&state).expect("a solved design");
    assert_ne!(frosted.spec.finishes, FinishSpec::AllPolished);
    assert_ne!(
        MetricsParams::from_scene(&polished.spec),
        MetricsParams::from_scene(&frosted.spec),
        "a frosting edit is a different metrics job"
    );
    assert_eq!(
        MetricsParams::from_scene(&frosted.spec).finishes,
        frosted.spec.finishes
    );
}

#[test]
fn a_newer_request_supersedes_and_the_notifier_fires() {
    let (mut state, _mock) = solved_state();
    let calls = Arc::new(AtomicUsize::new(0));
    {
        let calls = Arc::clone(&calls);
        state.analysis.set_notifier(Some(Arc::new(move || {
            calls.fetch_add(1, Ordering::Relaxed);
        })));
    }
    request_metrics(&mut state).expect("first");
    request_metrics(&mut state).expect("second supersedes the first");
    wait_idle(&state);
    assert_eq!(metrics_view(&state).status, AnalysisStatus::Current);
    assert!(calls.load(Ordering::Relaxed) >= 2, "queued and finished");
    state.analysis.set_notifier(None);
}

#[test]
fn a_running_sweep_is_cancelled_when_its_inputs_change() {
    let (mut state, _mock) = solved_state();
    request_tilt(&mut state).expect("queued");
    assert!(state.analysis.tilt_busy());
    assert!(!supersede_stale(&state), "nothing changed yet");
    assert!(state.analysis.tilt_busy());

    // The light is no input of the sweep (it is scored under the tilt standard), so the
    // frosted girdle stands in for an input that changes under it.
    assert_eq!(
        crate::design_props::set_frosted_girdle(&mut state, true),
        Ok(true)
    );
    assert!(supersede_stale(&state), "the stone changed under the sweep");
    assert!(!state.analysis.tilt_busy());
    // The worker winds down; nothing is stored for the cancelled sweep.
    std::thread::sleep(Duration::from_millis(50));
    state.analysis.shutdown();
    assert!(state.analysis.latest_tilt().is_none());
}

#[test]
fn shutdown_ends_the_thread_and_refuses_new_work() {
    let (mut state, _mock) = solved_state();
    request_tilt(&mut state).expect("queued");
    let started = Instant::now();
    state.analysis.shutdown();
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "shutdown is bounded"
    );
    assert!(!state.analysis.busy());
    assert_eq!(
        request_metrics(&mut state),
        Err("The app is closing.".to_owned())
    );
}

#[test]
fn cancelling_the_sweep_stops_it_being_busy() {
    let (mut state, _mock) = solved_state();
    request_tilt(&mut state).expect("queued");
    state.analysis.cancel_tilt();
    assert!(!state.analysis.tilt_busy());
    state.analysis.shutdown();
}

/// A reading of a rig: no budget, no head, no Contrast and no Doubling.
pub(super) const fn bare_reading() -> MetricsReading {
    MetricsReading {
        brilliance_pct: 60.0,
        fire_index: Some(3.0),
        scintillation_pct: Some(40.0),
        windowing_pct: 5.0,
        extinction_pct: 12.0,
        scored_under: ScoredUnder::Preset(0),
        doubling_arcmin: 0.0,
        contrast: None,
        measurement: MeasurementData::Measured,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
        head_deg: None,
        table_up: true,
    }
}

#[test]
fn metric_rows_read_with_units() {
    let rows = metric_rows(&MetricsReading {
        brilliance_pct: 62.34,
        fire_index: Some(7.31),
        windowing_pct: 5.55,
        ..bare_reading()
    });
    assert_eq!(rows[0].value, "62.3 %");
    assert_eq!(rows[1].value, "7.3 %");
    assert_eq!(rows[2].value, "40.0 %");
    assert_eq!(rows.len(), 5);
}

#[test]
fn doubling_is_listed_only_for_a_birefringent_stone() {
    let reading = |doubling_arcmin: f32| MetricsReading {
        doubling_arcmin,
        ..bare_reading()
    };
    // An isotropic stone measures zero, so only the five light-return rows are listed.
    assert_eq!(metric_rows(&reading(0.0)).len(), 5);
    let rows = metric_rows(&reading(3.46));
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[5].label, "Doubling");
    assert_eq!(rows[5].value, "3.5 arcmin");
    assert_ne!(rows[5].meaning, "");
}

/// Fails when the Extinction row speaks of light that is lost instead of the face.
#[test]
fn the_extinction_row_says_the_face_reads_dark() {
    let rows = metric_rows(&MetricsReading {
        extinction_pct: 62.0,
        ..bare_reading()
    });
    let row = rows
        .iter()
        .find(|row| row.label == "Extinction")
        .expect("the Extinction row");
    assert_eq!(row.value, "62.0 %");
    assert_eq!(row.meaning, "The part of the face that reads dark.");
}

/// Fails when a row's meaning differs from its exact words (Brilliance,
/// Windowing, Extinction, Contrast) or from the cards' sentences (Fire, Scintillation).
#[test]
fn the_row_meanings_have_their_exact_wording() {
    let meanings: Vec<_> = metric_rows(&full_reading())
        .iter()
        .map(|row| (row.label, row.meaning))
        .collect();
    assert_eq!(
        meanings[..7],
        [
            (
                "Brilliance",
                "The light that comes back through the stone to your eye."
            ),
            (
                "Fire",
                "Light that comes back able to show a spectral color under a small lamp."
            ),
            (
                "Scintillation",
                "How much a spot of the face changes between bright and dark when the stone \
                 rocks by 3\u{b0}."
            ),
            ("Windowing", "The part of the face that is see-through."),
            ("Extinction", "The part of the face that reads dark."),
            ("Head shadow", "Light your own head keeps from the stone."),
            (
                "Contrast",
                "How strongly neighboring spots differ in lightness, 0 to 100."
            ),
        ]
    );
}

/// Fails when Head shadow or Doubling reaches the card on the picture, or the card
/// without Contrast has not its five rows.
#[test]
fn the_picture_card_has_no_head_shadow_row() {
    for (contrast, count) in [(Some(27.0), 6), (None, 5)] {
        let rows = metric_rows(&MetricsReading {
            contrast,
            ..full_reading()
        });
        assert!(rows.iter().any(|row| row.label == "Head shadow"));
        let card = picture_card_rows(&rows);
        assert_eq!(card.len(), count);
        assert!(
            card.iter()
                .all(|row| row.label != "Head shadow" && row.label != "Doubling"),
            "{card:?}"
        );
    }
}

/// Measures the app as it stands and gives the Checks tab's view.
fn measured_view(state: &mut AppState) -> MetricsView {
    request_metrics(state).expect("queued");
    wait_idle(state);
    metrics_view(state)
}

/// Fails when the sentence under the rows names another light or head than the
/// measured reading's, under a preset with a head of 16 degrees and under a map.
#[test]
fn the_note_says_what_the_figures_were_scored_under() {
    let (mut state, _mock) = solved_state();
    crate::design_props::set_lighting(&mut state, LightingPreset::IsoHemisphere.label())
        .expect("an offered rig");
    let mut values = lighting_view(&state).values;
    values.head_shadow_deg = 16.0;
    set_light_values(&mut state, values);
    let view = measured_view(&mut state);
    assert_eq!(view.message, "Under the grading tray, head shadow 16\u{b0}");

    crate::hdr::import(&mut state, &radiance_file("loft.hdr", 0)).expect("the map imports");
    let view = measured_view(&mut state);
    assert_eq!(view.message, "Under loft.hdr, no head shadow");
    assert_eq!(view.lines.caption, view.message);
}

/// Fails when the copied text does not start with the line of what it was scored
/// under, loses the Head shadow row or copies Doubling.
#[test]
fn the_copied_text_starts_with_scored_under() {
    let (state, _mock) = solved_state();
    let job = asked(&state);
    deliver(
        &state,
        &job,
        Outcome::Metrics(MetricsReading {
            head_deg: Some(16.0),
            scored_under: ScoredUnder::Preset(LightingPreset::IsoHemisphere.index()),
            ..full_reading()
        }),
    );
    let copied = copy_figures_text(&metrics_view(&state)).expect("current numbers");
    assert_eq!(
        copied.lines().next(),
        Some("Scored under the grading tray, head shadow 16\u{b0}")
    );
    assert!(copied.contains("\nHead shadow\t3.4 %\n"), "{copied}");
    assert!(!copied.contains("Doubling"), "{copied}");
}

/// Whether `text` keeps the house rules: "color", none of the banned lamp words, no other
/// product, no telling of a change.
fn keeps_the_house_rules(text: &str) -> bool {
    let lower = text.to_lowercase();
    let banned = [
        "colour",
        concat!("fluor", "esc"),
        "ultraviolet",
        concat!("gem", "ray"),
        concat!("gem cut ", "studio"),
        concat!("strick", "land"),
        "no longer",
    ];
    !banned.iter().any(|word| lower.contains(word))
        && !lower
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| matches!(word, "uv" | "new" | "now" | "yet"))
}

/// Fails when a row meaning, the caption or a copied line breaks a house rule.
#[test]
fn the_changed_texts_follow_the_house_rules() {
    let (state, _mock) = solved_state();
    let job = asked(&state);
    deliver(&state, &job, Outcome::Metrics(full_reading()));
    let view = metrics_view(&state);
    let copied = copy_figures_text(&view).expect("current numbers");
    let mut texts: Vec<&str> = view.rows.iter().map(|row| row.meaning).collect();
    texts.extend([view.lines.caption.as_str(), &copied]);
    assert_eq!(texts.len(), 10, "eight meanings, the caption and the copy");
    for text in texts {
        assert!(keeps_the_house_rules(text), "{text}");
    }
    for bad in [
        "a colour",
        concat!("fluor", "escence"),
        concat!("a U", "V lamp"),
        concat!("as Gem", "Ray does"),
        "now measured",
    ] {
        assert!(!keeps_the_house_rules(bad), "{bad}");
    }
}

#[test]
fn tilt_points_map_to_degrees() {
    assert_eq!(tilt_at(0), -90.0);
    assert_eq!(tilt_at(90), 0.0);
    assert_eq!(tilt_at(180), 90.0);
}

#[test]
fn tilt_paths_and_names_cover_four_axes() {
    let reading = synthetic_tilt();
    assert_eq!(
        TiltReading::axis_names(),
        ["0\u{b0}", "45\u{b0}", "90\u{b0}", "135\u{b0}"]
    );
    for axis in 0..4 {
        let paths = reading.paths(axis).expect("well-formed curves");
        assert!(paths.iter().all(|path| path.starts_with('M')), "{paths:?}");
    }
    assert!(reading.paths(4).is_none());
    assert!(reading.axis(2).is_some());
}

#[test]
fn tilt_data_copies_as_a_tab_separated_table() {
    let reading = synthetic_tilt();
    let tsv = reading.to_tsv();
    let lines: Vec<&str> = tsv.lines().collect();
    assert_eq!(lines.len(), 1 + TILT_POINTS);
    let header: Vec<&str> = lines[0].split('\t').collect();
    assert_eq!(header.len(), 1 + 4 * 3);
    assert_eq!(header[0], "Tilt (deg)");
    assert_eq!(header[1], "Brilliance 0");
    assert_eq!(header[12], "Windowing 135");
    // The first body row is -90 degrees, the middle one is table-up.
    assert!(lines[1].starts_with("-90\t"), "{}", lines[1]);
    assert!(lines[91].starts_with("0\t"), "{}", lines[91]);
    assert_eq!(lines[1].split('\t').count(), 13);
}
