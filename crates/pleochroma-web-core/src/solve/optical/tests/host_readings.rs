//! The shared host sequence through the wire the Worker's answer takes.

use pleochroma_editor::host_readings::HOST_READINGS;

use super::*;
use crate::solve::host_readings::host_result;

/// What is said of each answer of the sequence, by hand: its caption, or why there are no
/// figures.
const SAID: [Result<&str, &str>; 5] = [
    Ok("Under the grading tray, head shadow 16\u{b0}"),
    Ok("Under the grading tray, head shadow 17\u{b0}"),
    Err("this lighting gives white paper no light"),
    Err("there is no usable stone to measure"),
    Ok("Under the grading tray, head shadow 22\u{b0}"),
];

/// Fails when the wire loses a measured zero, an unmeasured Fire or the reason of an absent
/// result, when a group of figures comes through without figures, when the caption is not
/// that of the decoded result, or when a map that did not light it is named.
#[test]
fn host_readings_keep_zero_absence_and_identity() {
    let tray = ScoredUnder::Preset(LightingPreset::IsoHemisphere.index());
    let mut executed = Vec::new();
    for (reading, said) in HOST_READINGS.iter().zip(SAID) {
        let data = host_result(reading, tray);
        let bytes = postcard::to_allocvec(&data).expect("encodes");
        let back: MetricsResultData = postcard::from_bytes(&bytes).expect("decodes");
        assert_eq!(back, data, "request {}", reading.request);
        match said {
            Ok(caption) => {
                assert_eq!(back.measurement.absence_text(), None);
                assert_eq!(back.read_out_caption(false, None), caption);
                assert!(back.aset.is_some());
            }
            Err(words) => {
                assert_eq!(back.measurement.absence_text(), Some(words));
                assert_eq!(back.aset, None);
            }
        }
        executed.push(reading.request);
    }
    assert_eq!(executed, [11, 12, 13, 14, 15]);

    let [zero, without_fire, .., recovered] = HOST_READINGS.map(|reading| {
        let bytes = postcard::to_allocvec(&host_result(&reading, tray)).expect("encodes");
        postcard::from_bytes::<MetricsResultData>(&bytes).expect("decodes")
    });
    assert!(zero.fire_measured && zero.measurement.has_figures());
    assert_eq!(zero.brilliance_pct.to_bits(), 0.0_f32.to_bits());
    assert!(!without_fire.fire_measured && !without_fire.scintillation_measured);

    // Scintillation cannot be complete where Fire is missing: such an answer is refused.
    let broken = MetricsResultData {
        scintillation_measured: true,
        ..without_fire
    };
    let bytes = postcard::to_allocvec(&broken).expect("encodes");
    assert!(postcard::from_bytes::<MetricsResultData>(&bytes).is_err());

    // The request named a map: a result under the preset says the map was not loaded, one
    // under the map names it.
    assert_eq!(
        recovered.read_out_caption(true, Some("studio.hdr")),
        "Under the grading tray, head shadow 22\u{b0}, map not loaded"
    );
    let under_map = MetricsResultData {
        scored_under: ScoredUnder::HdrMap(7),
        ..recovered
    };
    assert_eq!(
        under_map.read_out_caption(true, Some("studio.hdr")),
        "Under studio.hdr, head shadow 22\u{b0}"
    );
}
