//! The layout of the appended figures and what decoding refuses.
//!
//! postcard writes a struct as its fields in order, an `Option` as `00` or `01` and the value,
//! an enum as its variant index, an integer beyond a byte as a LEB128 varint, an `f32` as four
//! little-endian bytes (1.0 = `00 00 80 3F`, 2.0 = `00 00 00 40`, 4.0 = `00 00 80 40`, 8.0 =
//! `00 00 00 41`, 16.0 = `00 00 80 41`, 32.0 = `00 00 00 42`), a `Vec` as its length and
//! items, and a fixed array without a length.

use pleochroma::color::metrics::NO_EXTRA_READING;
use serde::{Serialize, de::DeserializeOwned};

use super::*;
use crate::{
    solve::{
        ActiveEnergyData, AxisExtrasData, FaceAppearanceData, HeadLadderData, LightBudgetData,
        RowMetricsData,
    },
    worker::WorkerHandler,
};

/// Whether `value` is written and then refused when read.
fn refused<T: Serialize + DeserializeOwned>(value: &T) -> bool {
    let bytes = postcard::to_allocvec(value).expect("encodes");
    postcard::from_bytes::<T>(&bytes).is_err()
}

/// `value` through its bytes.
fn crossed<T: Serialize + DeserializeOwned>(value: &T) -> T {
    let bytes = postcard::to_allocvec(value).expect("encodes");
    postcard::from_bytes(&bytes).expect("decodes")
}

/// Sixteen curves; curve `c` of axis `a` holds `10000 a + 1000 c + point`, except a
/// measured zero at point 1 and a point without a value at point 2.
fn extras(axis: u16) -> AxisExtrasData {
    let curve = |number: u16| -> Vec<f32> {
        (0..181_u16)
            .map(|point| match point {
                1 => 0.0,
                2 => NO_EXTRA_READING,
                _ => f32::from(axis * 10_000 + number * 1000 + point),
            })
            .collect()
    };
    AxisExtrasData {
        glare_pct: curve(0),
        head_shadow_pct: curve(1),
        leak_pct: curve(2),
        dark_sky_pct: curve(3),
        unresolved_pct: curve(4),
        open_brilliance_pct: curve(5),
        other_brilliance_pct: curve(6),
        other_windowing_pct: curve(7),
        other_extinction_pct: curve(8),
        even_brightness_pct: curve(9),
        fading_brightness_pct: curve(10),
        table_brilliance_pct: curve(11),
        table_windowing_pct: curve(12),
        table_head_shadow_pct: curve(13),
        even_table_brightness_pct: curve(14),
        fading_table_brightness_pct: curve(15),
    }
}

fn axis(number: u16) -> TiltAxisData {
    TiltAxisData {
        azimuth_deg: f32::from(number) * 45.0,
        brilliance: vec![1.0; 181],
        extinction: vec![2.0; 181],
        windowing: vec![4.0; 181],
        extras: Some(Box::new(extras(number))),
    }
}

fn tilt(state: TiltToWindowStateData, degrees: Option<f32>) -> TiltResultData {
    TiltResultData {
        axes: (0..4).map(axis).collect(),
        tilt_to_window_state: state,
        tilt_to_window_deg: degrees,
    }
}

/// A measured view with every appended field present.
fn full_metrics() -> MetricsResultData {
    MetricsResultData {
        brilliance_pct: 1.0,
        fire_index: 2.0,
        scintillation_pct: 4.0,
        windowing_pct: 8.0,
        extinction_pct: 16.0,
        scored_under: ScoredUnder::Preset(1),
        doubling_arcmin: 32.0,
        aset: None,
        measurement: MeasurementData::Measured,
        fire_measured: true,
        scintillation_measured: true,
        active_energy: Some(ActiveEnergyData {
            brilliance_pct: 1.0,
            glare_pct: 2.0,
            brightness_pct: 4.0,
            head_shadow_pct: 8.0,
            unresolved_pct: 16.0,
            samples: 300,
            unresolved_bounds_error: true,
        }),
        budget: Some(LightBudgetData {
            brilliance_pct: 1.0,
            glare_pct: 2.0,
            head_shadow_pct: 4.0,
            leak_pct: 8.0,
            dark_sky_pct: 16.0,
            unresolved_pct: 32.0,
            samples: 5,
        }),
        appearance: Some(FaceAppearanceData {
            lit_pct: 1.0,
            window_pct: 2.0,
            extinct_pct: 4.0,
            extinct_by_head_pct: 8.0,
        }),
        ladder: Some(HeadLadderData {
            brilliance: [1.0, 2.0, 4.0, 8.0, 16.0],
            glare: [16.0, 8.0, 4.0, 2.0, 1.0],
            sky_brightness: [1.0, 2.0, 4.0],
        }),
        head_deg: Some(16.0),
        table_up: true,
    }
}

/// The whole layout of a full result, written out from the schema.
#[test]
fn a_full_metrics_result_is_pinned() {
    let one = "00 00 80 3F";
    let two = "00 00 00 40";
    let four = "00 00 80 40";
    let eight = "00 00 00 41";
    let sixteen = "00 00 80 41";
    let thirty_two = "00 00 00 42";
    let expected = [
        // The five figures, `Preset` (variant 0) 1 as the zigzag varint 2, Doubling, no
        // Zones shares.
        one, two, four, eight, sixteen, "00 02", thirty_two, "00",
        // `Measured` = variant 0; Fire and Scintillation measured.
        "00", "01 01", // Active energy: five f32, 300 samples (AC 02), the bound flag.
        "01", one, two, four, eight, sixteen, "AC 02 01", // Budget: six f32, 5 samples.
        "01", one, two, four, eight, sixteen, thirty_two, "05", // Appearance: four f32.
        "01", one, two, four, eight, // Ladder: three fixed arrays of 5, 5 and 3.
        "01", one, two, four, eight, sixteen, sixteen, eight, four, two, one, one, two, four,
        // Head 16.0, table-up.
        "01", sixteen, "01",
    ]
    .join(" ");
    let data = full_metrics();
    assert_eq!(
        hex(&postcard::to_allocvec(&data).expect("encodes")),
        expected
    );
    assert_eq!(crossed(&data), data);
}

/// The structs that only grew at their end keep their old bytes as a prefix.
///
/// Fails when an appended field is written before an older one.
#[test]
fn isolated_append_only_fields_keep_the_old_prefix() {
    let row = RowMetricsData {
        brilliance_pct: 1.0,
        windowing_pct: 2.0,
        extinction_pct: 4.0,
        fire_index: 8.0,
        scintillation_pct: 16.0,
        yield_pct: None,
        warning_count: 3,
        has_girdle: true,
        tilt: None,
        aset: None,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
    };
    // The old row: five f32, no yield, 3 warnings, a girdle, no tilt, no Zones shares.
    let old = "00 00 80 3F 00 00 00 40 00 00 80 40 00 00 00 41 00 00 80 41 00 03 01 00 00";
    assert_eq!(
        hex(&postcard::to_allocvec(&row).expect("encodes")),
        format!("{old} 00 00 00 00")
    );

    // The old sweep result was the axis list alone: its length 0, then the state
    // (`Unavailable` = 0) and no degrees.
    let sweep = TiltResultData {
        axes: Vec::new(),
        tilt_to_window_state: TiltToWindowStateData::Unavailable,
        tilt_to_window_deg: None,
    };
    assert_eq!(
        hex(&postcard::to_allocvec(&sweep).expect("encodes")),
        "00 00 00"
    );
}

/// The pixel's bytes from the schema, and its swing and energies on the far side.
#[test]
fn an_overlay_pixel_crosses_the_wire_with_its_swing_and_its_energies() {
    // hits 4; classes; 0.25 (00 00 80 3E); 2 and 1 Fire pairs; entry 3, exit 7, 5 bounces,
    // `BounceBudget` = 5; mixed; swing 0.5 (00 00 00 3F) from 5 poses; energies 2.0 and 0.5.
    let expected = "04 01 02 00 01 00 00 80 3E 02 01 01 03 01 07 05 05 01 \
                    00 00 00 3F 05 00 00 00 40 00 00 00 3F";
    let pixel = wire_pixel();
    assert_eq!(
        hex(&postcard::to_allocvec(&pixel).expect("encodes")),
        expected
    );
    let image = crossed(&wire_image());
    let native = pleochroma::color::metrics::OpticalImage::from(&image);
    assert!(native.scint_computed && native.energy_computed);
    let back = &native.pixels[3];
    assert_eq!(back.scint_swing.to_bits(), 0.5_f32.to_bits());
    assert_eq!(back.scint_poses, 5);
    assert_eq!(back.energy_brilliance.to_bits(), 2.0_f32.to_bits());
    assert_eq!(back.energy_glare.to_bits(), 0.5_f32.to_bits());
    let text = pleochroma_editor::optical_view::text::summary_text(&native, false);
    assert!(!text.contains("Energies\u{a0}Not\u{a0}Available"), "{text}");
}

/// An outdated peer is refused before a reply is used, and nothing invalid or absent is
/// read as a measurement.
#[test]
fn incompatible_or_unavailable_data_cannot_be_measured() {
    a_page_of_the_version_before_is_refused();
    the_sweep_keeps_its_states_and_refuses_bad_curves();
    bad_pixels_and_images_are_refused();
    bad_view_results_are_refused();
}

/// A page of the version before is refused at `Init`, and its job afterwards too.
fn a_page_of_the_version_before_is_refused() {
    let mut handler = WorkerHandler::new();
    let old = ToWorker::Init {
        protocol_version: 34,
        role: WorkerRole::Solve,
        worker_index: 0,
    };
    assert!(matches!(
        handler.handle(old, &|| 0.0),
        Some(FromWorker::Error { .. })
    ));
    assert_eq!(handler.role(), None);
    let job = ToWorker::Solve {
        job_id: 1,
        design_toml: String::new(),
        request: SolveRequest::Solve,
    };
    assert!(!matches!(
        handler.handle(job, &|| 0.0),
        Some(FromWorker::SolveResult { .. })
    ));
}

fn the_sweep_keeps_its_states_and_refuses_bad_curves() {
    // All sixteen curves of all four axes, each value distinct, zero and absent apart.
    let sweep = crossed(&tilt(TiltToWindowStateData::Crossed, Some(90.0)));
    assert_eq!(sweep, tilt(TiltToWindowStateData::Crossed, Some(90.0)));
    let last = sweep.axes[3].to_profile().expect("181 points");
    let last = last.extras.expect("the further curves");
    assert_eq!(last.glare_pct[180].to_bits(), 30_180.0_f32.to_bits());
    assert_eq!(
        last.fading_table_brightness_pct[0].to_bits(),
        45_000.0_f32.to_bits()
    );
    assert_eq!(last.leak_pct[1].to_bits(), 0.0_f32.to_bits());
    assert_eq!(last.leak_pct[2].to_bits(), NO_EXTRA_READING.to_bits());

    // A crossing at 90 degrees, "never" and "unavailable" are three results; the last
    // bytes are the state's index and the degrees.
    let tail = |data: &TiltResultData, count: usize| {
        let bytes = postcard::to_allocvec(data).expect("encodes");
        bytes[bytes.len() - count..].to_vec()
    };
    assert_eq!(
        tail(&sweep, 6),
        [0x02, 0x01, 0x00, 0x00, 0xB4, 0x42],
        "Crossed, 90.0"
    );
    assert_eq!(
        tail(&tilt(TiltToWindowStateData::Never, None), 2),
        [0x01, 0x00]
    );
    assert_eq!(
        tail(&tilt(TiltToWindowStateData::Unavailable, None), 2),
        [0x00, 0x00]
    );

    // Refused: a ragged curve, a number that is none, a state and value that disagree.
    let mut ragged = tilt(TiltToWindowStateData::Never, None);
    ragged.axes[1].windowing.pop();
    assert!(refused(&ragged));
    let mut short_extra = tilt(TiltToWindowStateData::Never, None);
    short_extra.axes[0].extras = Some(Box::new(AxisExtrasData {
        leak_pct: vec![0.0; 180],
        ..extras(0)
    }));
    assert!(refused(&short_extra));
    let mut negative = extras(0);
    negative.glare_pct[0] = -2.0;
    assert!(refused(&negative));
    let mut nan = axis(0);
    nan.brilliance[9] = f32::NAN;
    assert!(refused(&nan));
    assert!(refused(&tilt(TiltToWindowStateData::Crossed, None)));
    assert!(refused(&tilt(TiltToWindowStateData::Never, Some(12.0))));
    assert!(refused(&tilt(TiltToWindowStateData::Crossed, Some(91.0))));
}

fn bad_pixels_and_images_are_refused() {
    let pixel = wire_pixel();
    for bad in [
        OpticalPixelData {
            scint_poses: 4,
            ..pixel
        },
        OpticalPixelData {
            scint_swing: f32::NAN,
            ..pixel
        },
        OpticalPixelData {
            scint_swing: 1.5,
            ..pixel
        },
        OpticalPixelData {
            energy_glare: f32::INFINITY,
            ..pixel
        },
        OpticalPixelData { hits: 9, ..pixel },
    ] {
        assert!(refused(&bad), "{bad:?}");
    }
    let mut missing = wire_image();
    missing.pixels.pop();
    assert!(refused(&missing));
    let mut undeclared = wire_image();
    undeclared.scint_computed = false;
    assert!(refused(&undeclared));
    // A computed pixel without a swing and a measured swing of zero both cross.
    for poses in [0, 5] {
        let calm = OpticalPixelData {
            scint_swing: 0.0,
            scint_poses: poses,
            ..pixel
        };
        assert_eq!(crossed(&calm), calm);
    }
}

/// No sample, a number that is none, groups without figures.
fn bad_view_results_are_refused() {
    let full = full_metrics();
    // A partial result crosses as what it is.
    let partial = MetricsResultData {
        measurement: MeasurementData::Estimated(ObservationReason::PartialCoverage),
        scintillation_measured: false,
        ..full
    };
    assert_eq!(crossed(&partial), partial);
    let mut empty_budget = full;
    empty_budget.budget = full.budget.map(|budget| LightBudgetData {
        samples: 0,
        ..budget
    });
    assert!(refused(&empty_budget));
    let mut nan_ladder = full;
    nan_ladder.ladder = full.ladder.map(|ladder| HeadLadderData {
        sky_brightness: [1.0, f32::NAN, 4.0],
        ..ladder
    });
    assert!(refused(&nan_ladder));
    assert!(refused(&MetricsResultData {
        measurement: MeasurementData::Unavailable(ObservationReason::MissingReference),
        ..full
    }));
    assert!(refused(&MetricsResultData {
        head_deg: Some(0.0),
        ..full
    }));
    assert!(refused(&MetricsResultData {
        fire_measured: false,
        ..full
    }));
}
