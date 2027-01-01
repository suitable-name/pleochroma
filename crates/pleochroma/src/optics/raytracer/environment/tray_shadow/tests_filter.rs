use super::{
    TRAY_SHADOW_BANDS, TrayShadowOff,
    filter::{blur_with_poll, gaussian_kernel, scratch_len},
};
use std::{
    io::{self, Write},
    time::{Duration, Instant},
};

fn full_buffer(input: &[f32], side: usize) -> (Vec<f32>, usize) {
    let kernel = gaussian_kernel();
    let mut source = input.to_vec();
    let mut peak_extra = source.capacity();
    for horizontal in [true, false] {
        let mut target = vec![0.0; input.len()];
        peak_extra = peak_extra.max(source.capacity() + target.capacity());
        for y in 0..side {
            for x in 0..side {
                for band in 0..TRAY_SHADOW_BANDS {
                    let mut value = 0.0;
                    for (tap, weight) in kernel.iter().enumerate() {
                        let shift = |i: usize| (i + tap).saturating_sub(2).min(side - 1);
                        let (u, v) = if horizontal {
                            (shift(x), y)
                        } else {
                            (x, shift(y))
                        };
                        let from = (v * side + u) * TRAY_SHADOW_BANDS + band;
                        value += source[from] * weight;
                    }
                    target[(y * side + x) * TRAY_SHADOW_BANDS + band] = value;
                }
            }
        }
        source = target;
    }
    (source, peak_extra)
}

fn fixture(side: usize, distributed: bool) -> Vec<f32> {
    let mut input = vec![0.0; side * side * TRAY_SHADOW_BANDS];
    if distributed {
        for (i, value) in input.iter_mut().enumerate() {
            *value = ((i * 193) % 529) as f32 * (1.0 / 529.0);
        }
    }
    input[0] = 4.0;
    input
}

#[test]
fn streaming_caustic_filter_preserves_border_bits_and_polls_each_row() {
    for side in [1, 2, 5, 37] {
        for distributed in [false, true] {
            let input = fixture(side, distributed);
            let (expected, _) = full_buffer(&input, side);
            let mut actual = input.clone();
            let mut checks = 0;
            let (len, cap) = blur_with_poll(&mut actual, side, || {
                checks += 1;
                false
            })
            .unwrap();
            assert_eq!(len, scratch_len(side));
            assert_eq!(cap, len);
            assert_eq!(checks, 2 * side, "one poll per horizontal and vertical row");
            assert!(
                actual
                    .iter()
                    .zip(&expected)
                    .all(|(a, b)| a.to_bits() == b.to_bits())
            );
            assert!(actual[0] > 0.0);
            let expected_energy: f64 = expected.iter().map(|&x| f64::from(x)).sum();
            assert!(expected_energy.is_finite() && expected_energy > 0.0);
            for interrupt in 1..=2 * side {
                let mut partial = input.clone();
                let mut polls = 0;
                let failure = blur_with_poll(&mut partial, side, || {
                    polls += 1;
                    polls == interrupt
                });
                assert_eq!(failure, Err(TrayShadowOff::Cancelled));
                assert_eq!(polls, interrupt);
            }
        }
    }
}

fn describe(values: &mut [Duration]) -> (f64, f64, f64, f64) {
    values.sort_unstable();
    let millis = |d: Duration| d.as_secs_f64() * 1_000.0;
    let median = values[values.len() / 2];
    let mut deviations: Vec<_> = values.iter().map(|&value| value.abs_diff(median)).collect();
    deviations.sort_unstable();
    (
        millis(median),
        millis(values[0]),
        millis(values[values.len() - 1]),
        millis(deviations[deviations.len() / 2]),
    )
}

/// Expensive base and expanded Final-size fixture. Run with an external deadline.
#[test]
#[ignore = "Final-size filter comparison measures paired timings and live storage"]
fn final_size_caustic_filter_storage_work_and_timings() {
    for side in [512, 1024] {
        let input = fixture(side, true);
        let mut stream = Vec::new();
        let mut reference = Vec::new();
        let mut stream_peak = 0;
        let mut reference_peak = 0;
        for trial in 0..=7 {
            let mut actual = input.clone();
            let stream_once = |input: &mut [f32]| {
                let start = Instant::now();
                let mut polls = 0;
                let (len, capacity) = blur_with_poll(input, side, || {
                    polls += 1;
                    false
                })
                .unwrap();
                assert_eq!(len, scratch_len(side));
                (start.elapsed(), polls, capacity)
            };
            let reference_once = || {
                let start = Instant::now();
                let (reference, peak) = full_buffer(&input, side);
                (start.elapsed(), reference, peak)
            };
            let ((stream_time, polls, scratch), (reference_time, expected, peak_extra)) =
                if trial % 2 == 0 {
                    let new = stream_once(&mut actual);
                    (new, reference_once())
                } else {
                    let old = reference_once();
                    (stream_once(&mut actual), old)
                };
            assert_eq!(polls, 2 * side);
            stream_peak = stream_peak.max(actual.capacity() + scratch);
            reference_peak = reference_peak.max(input.capacity() + peak_extra);
            assert!(
                actual
                    .iter()
                    .zip(&expected)
                    .all(|(a, b)| a.to_bits() == b.to_bits())
            );
            let mut stdout = io::stdout().lock();
            writeln!(
                stdout,
                "side={side} trial={trial} stream_ms={} reference_ms={}",
                stream_time.as_secs_f64() * 1_000.0,
                reference_time.as_secs_f64() * 1_000.0
            )
            .unwrap();
            if trial != 0 {
                stream.push(stream_time);
                reference.push(reference_time);
            }
        }
        assert_eq!(scratch_len(side), 5 * side * TRAY_SHADOW_BANDS);
        let mut stdout = io::stdout().lock();
        writeln!(stdout, "side={side} timings_ms=(median,min,max,MAD) stream={:?} reference={:?} live_filter_bytes={} reference_live_filter_bytes={} filter_taps={} row_polls={}",
            describe(&mut stream), describe(&mut reference), stream_peak * size_of::<f32>(),
            reference_peak * size_of::<f32>(), 10 * input.len(), 2 * side).unwrap();
    }
}
