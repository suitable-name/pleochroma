//! The shared host sequence on the phone's Checks tab, card and copied text.

use pleochroma::optics::LightingPreset;
use pleochroma_editor::host_readings::{DESIGN_MATERIAL, HOST_READINGS, HostReading};

use super::{
    fixtures::{AskedMetrics, answer_reading, ask_metrics},
    tests::solved_state,
    *,
};
use crate::design_props::{lighting_view, select_material, set_light_values, set_lighting};

/// What the phone shows of one answer, written by hand.
struct Shown {
    status: AnalysisStatus,
    /// The caption, or the failure sentence.
    message: &'static str,
    /// The Checks tab's rows, in order.
    rows: &'static [(&'static str, &'static str)],
    /// The copied text; `None` where nothing is copied.
    copy: Option<&'static str>,
}

const NO_FIGURES: &str = "Compute the metrics first.";

const SHOWN: [Shown; 5] = [
    Shown {
        status: AnalysisStatus::Current,
        message: "Under the grading tray, head shadow 16\u{b0}",
        rows: &[
            ("Brilliance", "0.0 %"),
            ("Fire", "1.5 %"),
            ("Scintillation", "40.0 %"),
            ("Windowing", "5.0 %"),
            ("Extinction", "29.0 %"),
            ("Contrast", "27"),
        ],
        copy: Some(
            "Scored under the grading tray, head shadow 16\u{b0}\nBrilliance\t0.0 %\n\
             Fire\t1.5 %\nScintillation\t40.0 %\nWindowing\t5.0 %\nExtinction\t29.0 %\n\
             Contrast\t27",
        ),
    },
    Shown {
        status: AnalysisStatus::Current,
        message: "Under the grading tray, head shadow 17\u{b0}",
        rows: &[
            ("Brilliance", "0.0 %"),
            ("Fire", ""),
            ("Scintillation", ""),
            ("Windowing", "5.0 %"),
            ("Extinction", "29.0 %"),
            ("Contrast", "27"),
        ],
        copy: Some(
            "Scored under the grading tray, head shadow 17\u{b0}\nBrilliance\t0.0 %\n\
             Windowing\t5.0 %\nExtinction\t29.0 %\nContrast\t27",
        ),
    },
    Shown {
        status: AnalysisStatus::Failed,
        message: "The measurement failed: this lighting gives white paper no light",
        rows: &[],
        copy: None,
    },
    Shown {
        status: AnalysisStatus::Failed,
        message: "The measurement failed: there is no usable stone to measure",
        rows: &[],
        copy: None,
    },
    Shown {
        status: AnalysisStatus::Current,
        message: "Under the grading tray, head shadow 22\u{b0}",
        rows: &[
            ("Brilliance", "62.0 %"),
            ("Fire", "2.5 %"),
            ("Scintillation", "35.0 %"),
            ("Windowing", "6.0 %"),
            ("Extinction", "18.0 %"),
            ("Contrast", "41"),
        ],
        copy: Some(
            "Scored under the grading tray, head shadow 22\u{b0}\nBrilliance\t62.0 %\n\
             Fire\t2.5 %\nScintillation\t35.0 %\nWindowing\t6.0 %\nExtinction\t18.0 %\n\
             Contrast\t41",
        ),
    },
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

/// Compares the rows, the card, the caption or failure words and the copied text.
fn check(state: &AppState, shown: &Shown) {
    let view = metrics_view(state);
    assert_eq!(view.status, shown.status);
    assert_eq!(view.message, shown.message);
    let rows: Vec<_> = view
        .rows
        .iter()
        .map(|row| (row.label, row.value.as_str()))
        .collect();
    assert_eq!(rows, shown.rows, "{}", shown.message);
    // The card lists the same six figures, with the same values, and none without rows.
    let card: Vec<_> = picture_card_rows(&view.rows)
        .into_iter()
        .map(|row| (row.label, row.value))
        .collect();
    let wanted: Vec<_> = shown
        .rows
        .iter()
        .map(|&(label, value)| (label, value.to_owned()))
        .collect();
    assert_eq!(card, wanted, "{}", shown.message);
    let caption = if shown.copy.is_some() {
        shown.message
    } else {
        ""
    };
    assert_eq!(view.lines.caption, caption);
    assert_eq!(
        copy_figures_text(&view),
        shown.copy.map(str::to_owned).ok_or(NO_FIGURES)
    );
}

/// Fails when a measured zero reads as a dash, a missing Fire or a view without
/// figures shows or copies a number, the recovery keeps the earlier caption, or a late
/// answer of an earlier request is taken (without the identity check of `worker::finish`).
#[test]
fn host_readings_keep_zero_absence_and_identity() {
    let (mut state, _mock) = solved_state();
    set_lighting(&mut state, LightingPreset::IsoHemisphere.label()).expect("an offered rig");
    select_material(&mut state, DESIGN_MATERIAL).expect("a built-in material");

    let mut asked = Vec::new();
    for (reading, shown) in HOST_READINGS.iter().zip(&SHOWN) {
        let job = ask(&mut state, reading);
        answer_reading(&state, &job, reading);
        check(&state, shown);
        asked.push(job);
    }
    assert_eq!(asked.len(), 5);

    // With a newer request in flight, the first answer and the failure arrive again.
    let next = ask(&mut state, &HOST_READINGS[4]);
    let recovered = state.analysis.latest_metrics();
    answer_reading(&state, &asked[0], &HOST_READINGS[0]);
    answer_reading(&state, &asked[3], &HOST_READINGS[3]);
    let busy = metrics_view(&state);
    assert_eq!(busy.status, AnalysisStatus::Busy);
    assert_eq!(state.analysis.latest_metrics(), recovered);
    assert!(
        copy_figures_text(&busy).is_err(),
        "a busy view copies nothing"
    );

    answer_reading(&state, &next, &HOST_READINGS[4]);
    check(&state, &SHOWN[4]);
}
