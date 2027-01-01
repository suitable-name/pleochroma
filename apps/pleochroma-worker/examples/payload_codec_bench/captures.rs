//! Measures the production payload codecs on captured `FRAME` payloads.
//!
//! For every capture written by `capture_frame_payloads` this reports the compression
//! ratio and single-core encode/decode throughput (MB/s = 10^6 bytes of RAW payload per
//! second, on the calling thread only) for the candidates the synthetic sweep measures:
//!
//! - `Raw`: a plain copy (the emitter itself is zero-copy; shown for scale),
//! - `ShuffleLz4`: byte shuffle + `lz4_flex` block format,
//! - `ShuffleZstd/1` / `ShuffleZstd/3`: byte shuffle + zstd at level 1 / 3.
//!
//! Every candidate goes through `measure::measure`, the same function the synthetic sweep
//! uses: the production `PayloadEncoder` and `PayloadDecoder` (which keep their compression
//! context across calls, as an emitter does), one warm-up run and the median of the timed
//! runs. The decode path is the production bounded one: the decoder takes the frame size
//! and rejects a `raw_len` that is not `w * h * 12` and anything that does not decode to
//! exactly that length. Round trips are checked BIT-EXACT (byte equality) on every
//! capture, and synthetic checks cover NaN payloads, signed zeros, infinities and
//! subnormals plus crafted decompression bombs per encoding.
//!
//! Selected with `--captures <dir>`; see the parent example's help for the synthetic sweep.

use crate::{
    data::zero_fraction,
    measure::{Candidate, Frame, Probe, WallClock, measure},
};
use pleochroma_net::{
    messages::PayloadEncoding,
    radiance::{PayloadDecoder, PayloadEncoder},
};
use std::{error::Error, fmt::Write as _, path::Path};

/// Bytes per pixel on the wire (three f32 XYZ sums).
const BYTES_PER_PIXEL: usize = 12;

/// The zstd levels the capture report measures next to `Raw` and `ShuffleLz4`.
const LEVELS: [u8; 2] = [1, 3];

/// The data set name of every capture frame.
const SET: &str = "capture";

/// The candidates of the capture report, in table order.
fn candidates() -> Vec<Candidate> {
    Candidate::payload_sweep(&LEVELS)
}

/// Parses `<scene>-<material>-<w>x<h>-spp<n>.xyz` into its parts.
fn parse_name(name: &str) -> Option<(String, String, usize, usize, u32)> {
    let stem = name.strip_suffix(".xyz")?;
    let mut parts = stem.split('-');
    let scene = parts.next()?.to_string();
    let material = parts.next()?.to_string();
    let (w, h) = parts.next()?.split_once('x')?;
    let spp = parts.next()?.strip_prefix("spp")?.parse().ok()?;
    Some((scene, material, w.parse().ok()?, h.parse().ok()?, spp))
}

/// The table row of one capture named `name` whose bytes are `raw`; `None` when the name is
/// not a capture name.
///
/// # Errors
///
/// A capture whose size does not match its name, or a candidate whose round trip fails.
fn capture_row<P: Probe>(
    name: &str,
    raw: &[u8],
    candidates: &[Candidate],
    reps: usize,
    probe: &mut P,
) -> Result<Option<String>, Box<dyn Error>> {
    let Some((scene, material, w, h, spp)) = parse_name(name) else {
        return Ok(None);
    };
    let pixels = w * h;
    if raw.len() != pixels * BYTES_PER_PIXEL {
        return Err(format!(
            "{name}: {} bytes, expected {}",
            raw.len(),
            pixels * BYTES_PER_PIXEL
        )
        .into());
    }
    let frame = Frame {
        set: SET,
        width: w,
        height: h,
        raw,
    };
    let mut row = format!(
        "| {scene} | {material} | {h}p | {spp} | {:.1}% |",
        100.0 * zero_fraction(raw)
    );
    for &candidate in candidates {
        let m = measure(candidate, frame, reps, probe)?;
        write!(
            row,
            " {:.3} / {:.0} / {:.0} |",
            m.ratio(),
            m.compress_mbs(),
            m.decompress_mbs()
        )?;
    }
    Ok(Some(row))
}

/// Benchmarks one capture file and prints its table row.
fn bench_file(path: &Path, reps: usize) -> Result<(), Box<dyn Error>> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if parse_name(name).is_none() {
        return Ok(());
    }
    let raw = std::fs::read(path)?;
    let mut clock = WallClock::start();
    if let Some(row) = capture_row(name, &raw, &candidates(), reps, &mut clock)? {
        println!("{row}");
    }
    Ok(())
}

/// The bytes of 997 pixels whose values include every special f32 the wire must keep.
fn special_values() -> (Vec<u32>, Vec<u8>) {
    let specials: [u32; 12] = [
        0x0000_0000, // +0
        0x8000_0000, // -0
        0x7fc0_0000, // canonical quiet NaN
        0x7fc0_1234, // quiet NaN with payload
        0xffc5_a5a5, // negative quiet NaN with payload
        0x7f80_0001, // signalling NaN
        0xff80_0001, // negative signalling NaN
        0x7f80_0000, // +inf
        0xff80_0000, // -inf
        0x0000_0001, // smallest subnormal
        0x807f_ffff, // largest negative subnormal
        0x3f80_0000, // 1.0
    ];
    let mut state = 0x9e37_79b9_u32;
    let values: Vec<u32> = (0..3 * 997)
        .map(|i| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            if i % 3 == 0 {
                specials[i % specials.len()]
            } else {
                state
            }
        })
        .collect();
    let raw = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    (values, raw)
}

/// Synthetic bit-exactness check over special f32 values, for every candidate.
fn synthetic_round_trip(reps: usize) -> Result<(), Box<dyn Error>> {
    let (values, raw) = special_values();
    let frame = Frame {
        set: SET,
        width: 997,
        height: 1,
        raw: &raw,
    };
    let candidates = candidates();
    let mut clock = WallClock::start();
    for &candidate in &candidates {
        // `measure` fails unless decode(encode(x)) == x bit for bit.
        measure(candidate, frame, reps, &mut clock)?;
    }
    println!(
        "synthetic: {} values incl. +-0, NaN payloads (quiet/signalling, both signs), +-inf, \
         subnormals: all {} candidates round-trip bit-exact",
        values.len(),
        candidates.len()
    );
    Ok(())
}

/// The payload encodings the capture report measures.
fn encodings() -> Vec<PayloadEncoding> {
    candidates()
        .into_iter()
        .filter_map(|c| match c {
            Candidate::Payload(enc) => Some(enc),
            Candidate::Display(_) => None,
        })
        .collect()
}

/// Crafted bombs: a tiny payload that expands to 64x `raw_len`, a short payload, and a
/// lying `raw_len`. Every one must be rejected by the production [`PayloadDecoder`].
fn bomb_checks() -> Result<(), Box<dyn Error>> {
    let (w, h) = (256_u32, 256_u32);
    let raw_len = w as usize * h as usize * BYTES_PER_PIXEL;
    let huge = vec![0_u8; raw_len * 64];
    let short = vec![0_u8; raw_len / 2];
    let mut decoder = PayloadDecoder::new();
    for enc in encodings() {
        let mut cases = Vec::new();
        for (what, input) in [("64x expansion", &huge), ("half-length", &short)] {
            let mut encoder = PayloadEncoder::new(enc);
            let sent = encoder.encode(input);
            let (sent_enc, sent_len, wire) = (sent.encoding, sent.raw_len, sent.bytes.to_vec());
            let Err(e) = decoder.decode_to_vec(sent_enc, sent_len, &wire, w, h) else {
                return Err(format!("{enc:?}: {what} bomb was ACCEPTED").into());
            };
            cases.push(format!("{what} ({} B wire) -> {e}", wire.len()));
        }
        let lying_len = u32::try_from(raw_len * 64)?;
        let Err(e) = decoder.decode_to_vec(enc, lying_len, &[], w, h) else {
            return Err(format!("{enc:?}: lying raw_len was ACCEPTED").into());
        };
        cases.push(format!("lying raw_len -> {e}"));
        println!("bomb {enc:?}: rejected: {}", cases.join("; "));
    }
    Ok(())
}

/// Runs the capture-directory report for `dir`, `reps` timed runs per cell.
pub fn run(dir: &str, reps: usize) -> Result<(), Box<dyn Error>> {
    synthetic_round_trip(reps)?;
    bomb_checks()?;

    let mut files: Vec<_> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "xyz"))
        .collect();
    files.sort();

    let header: Vec<String> = candidates().into_iter().map(Candidate::label).collect();
    println!(
        "cells: ratio / encode MB/s / decode MB/s (single core, MB = 1e6 B of raw payload, \
         median of {reps} reps after a warm-up)"
    );
    println!(
        "| scene | material | size | spp | zero f32 | {} |",
        header.join(" | ")
    );
    println!("|---|---|---|---|---|{}", "---|".repeat(header.len()));
    for path in &files {
        bench_file(path, reps)?;
    }
    println!(
        "all {} captures round-tripped bit-exact under every candidate",
        files.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::scripted::Scripted;

    /// The capture report measures the candidates of the synthetic sweep, nothing
    /// that is not a production encoding.
    #[test]
    fn the_capture_candidates_are_production_encodings() {
        assert_eq!(
            encodings(),
            [
                PayloadEncoding::Raw,
                PayloadEncoding::ShuffleLz4,
                PayloadEncoding::ShuffleZstd { level: 1 },
                PayloadEncoding::ShuffleZstd { level: 3 },
            ]
        );
        assert_eq!(candidates().len(), encodings().len());
    }

    /// Special f32 values (NaN payloads, signed zeros, infinities, subnormals)
    /// survive every candidate bit for bit, through the production codec.
    #[test]
    fn special_values_round_trip_through_the_production_codec() {
        synthetic_round_trip(1).expect("every candidate keeps the special values");
    }

    /// The production decoder rejects every crafted bomb.
    #[test]
    fn the_production_decoder_rejects_the_crafted_bombs() {
        bomb_checks().expect("every bomb is rejected");
    }

    /// A capture's row has a cell per candidate, measured by the shared path.
    #[test]
    fn a_capture_row_has_one_cell_per_candidate() {
        let (_, raw) = special_values();
        let mut clock = WallClock::start();
        let row = capture_row(
            "gem-glass-997x1-spp8.xyz",
            &raw,
            &candidates(),
            1,
            &mut clock,
        )
        .expect("the capture round-trips")
        .expect("the name is a capture name");
        assert!(row.starts_with("| gem | glass | 1p | 8 |"), "{row}");
        assert_eq!(row.matches(" / ").count(), 2 * candidates().len(), "{row}");
    }

    /// A name that is not a capture name is skipped, a size that does not match
    /// the name is an error.
    #[test]
    fn a_capture_must_match_its_name() {
        let (_, raw) = special_values();
        let mut clock = WallClock::start();
        assert!(matches!(
            capture_row("notes.txt", &raw, &candidates(), 1, &mut clock),
            Ok(None)
        ));
        let wrong_size = "gem-glass-10x10-spp8.xyz";
        assert!(capture_row(wrong_size, &raw, &candidates(), 1, &mut clock).is_err());
    }

    /// A capture's cells come from the shared measurement of the production
    /// encoder and decoder, and the warm-up run is not timed.
    #[test]
    fn a_capture_row_times_two_runs_after_an_untimed_warm_up() {
        let raw: Vec<u8> = (1..=30_000_u16)
            .flat_map(|v| f32::from(v).to_le_bytes())
            .collect();
        let target = Candidate::Payload(PayloadEncoding::ShuffleLz4);
        let mut probe = Scripted::new(target);
        let row = capture_row("gem-glass-100x100-spp8.xyz", &raw, &[target], 2, &mut probe)
            .expect("the capture round-trips")
            .expect("the name is a capture name");

        probe.assert_one_warm_up_and_two_timed_runs(100, 100, &raw);
        assert_eq!(probe.wires[0].0, PayloadEncoding::ShuffleLz4);
        // 120000 bytes in the 4 ms median are 30 MB/s, for both directions.
        let ratio = 120_000.0 / probe.wires[0].2.len() as f64;
        assert_eq!(
            row,
            format!("| gem | glass | 100p | 8 | 0.0% | {ratio:.3} / 30 / 30 |")
        );
    }
}
