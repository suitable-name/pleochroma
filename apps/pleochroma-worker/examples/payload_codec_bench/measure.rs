//! Codec candidates and the per-candidate measurement (production codecs only).
//!
//! Radiance payloads go through `pleochroma_net::radiance::{PayloadEncoder, PayloadDecoder}`
//! exactly as the emitter and an accumulating client use them; 8-bit display frames go
//! through `pleochroma_net::display`. The encoder reuses its compression context across
//! calls (as an emitter does), and the timed decode is `decode_and_add`, the path that
//! sums a delta into the accumulator.
//!
//! The timing loop reads its clock through a [`Probe`], which also sees the payload codec
//! calls of a measurement: a run uses [`WallClock`], the tests script the time and record
//! the calls.

use pleochroma_net::{
    display::{decode_rgba8_cow, encode_rgba8},
    messages::{DisplayEncoding, PayloadEncoding},
    radiance::{EncodedPayload, PayloadDecoder, PayloadEncoder, as_bytes},
};
use std::{
    error::Error,
    hint::black_box,
    time::{Duration, Instant},
};

/// The clock of the timing loop and a view of what a measurement does.
///
/// [`Self::encoded`] and [`Self::added`] are called inside the timed section, so a probe
/// that is used for timing leaves every method but [`Self::now`] empty.
pub trait Probe {
    /// The time now, from any fixed origin.
    fn now(&mut self) -> Duration;

    /// A candidate is about to be measured on `frame`.
    fn measuring(&mut self, _candidate: Candidate, _frame: Frame<'_>) {}

    /// The encoder sent `_sent` in the warm-up or in a timed repetition.
    fn encoded(&mut self, _sent: EncodedPayload<'_>) {}

    /// The encoder sent `_sent` outside the timing loop, for the round-trip check.
    fn setup_encoded(&mut self, _sent: EncodedPayload<'_>) {}

    /// The round-trip check decoded these bytes.
    fn validated(&mut self, _decoded: &[u8]) {}

    /// The decoder added a payload in the warm-up or in a timed repetition; these are the
    /// accumulator's bytes afterwards.
    fn added(&mut self, _accumulator: &[u8]) {}
}

/// The monotonic clock of a benchmark run.
pub struct WallClock(Instant);

impl WallClock {
    /// A clock that counts from now.
    pub fn start() -> Self {
        Self(Instant::now())
    }
}

impl Probe for WallClock {
    fn now(&mut self) -> Duration {
        self.0.elapsed()
    }
}

/// Which wire message a candidate encodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A `FRAME`/`PREVIEW` radiance payload (`f32` x 3 per pixel).
    Payload,
    /// A `DISPLAY_FRAME` (8-bit RGBA).
    Display,
}

impl Kind {
    /// Short stable name used in the table and the CSV.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Payload => "frame",
            Self::Display => "display",
        }
    }
}

/// One codec setting to measure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Candidate {
    /// A radiance payload encoding.
    Payload(PayloadEncoding),
    /// A display-frame encoding.
    Display(DisplayEncoding),
}

impl Candidate {
    /// The radiance candidates for a sweep over `levels` of zstd, in report order.
    pub fn payload_sweep(levels: &[u8]) -> Vec<Self> {
        let mut out = vec![
            Self::Payload(PayloadEncoding::Raw),
            Self::Payload(PayloadEncoding::ShuffleLz4),
        ];
        out.extend(
            levels
                .iter()
                .map(|&level| Self::Payload(PayloadEncoding::ShuffleZstd { level })),
        );
        out
    }

    /// The display candidates (raw RGBA8 for scale, then PNG).
    pub const DISPLAY: [Self; 2] = [
        Self::Display(DisplayEncoding::Rgba8),
        Self::Display(DisplayEncoding::Png),
    ];

    /// The message kind.
    pub const fn kind(self) -> Kind {
        match self {
            Self::Payload(_) => Kind::Payload,
            Self::Display(_) => Kind::Display,
        }
    }

    /// Codec family name (levels excluded).
    pub const fn family(self) -> &'static str {
        match self {
            Self::Payload(PayloadEncoding::Raw) => "Raw",
            Self::Payload(PayloadEncoding::ShuffleLz4) => "ShuffleLz4",
            Self::Payload(PayloadEncoding::ShuffleZstd { .. }) => "ShuffleZstd",
            Self::Display(DisplayEncoding::Rgba8) => "Rgba8",
            Self::Display(DisplayEncoding::Png) => "Png",
        }
    }

    /// Column label such as `ShuffleZstd/9` (the same text [`Record::label`] gives).
    pub fn label(self) -> String {
        match self {
            Self::Payload(PayloadEncoding::ShuffleZstd { level }) => {
                format!("{}/{level}", self.family())
            }
            _ => self.family().to_string(),
        }
    }

    /// The zstd level, or 0 for codecs without one.
    pub const fn level(self) -> u32 {
        match self {
            Self::Payload(PayloadEncoding::ShuffleZstd { level }) => level as u32,
            _ => 0,
        }
    }
}

/// One measured (data set, size, codec, level) cell.
#[derive(Clone, Debug)]
pub struct Record {
    /// Data set name.
    pub set: &'static str,
    /// Frame width in pixels.
    pub width: usize,
    /// Frame height in pixels.
    pub height: usize,
    /// The message kind.
    pub kind: Kind,
    /// Codec family.
    pub family: &'static str,
    /// zstd level, 0 when not applicable.
    pub level: u32,
    /// What the encoder actually sent (it falls back to `Raw` when compressing does not
    /// shrink a payload).
    pub sent_as: String,
    /// Uncompressed input size in bytes.
    pub raw_bytes: usize,
    /// Encoded size in bytes.
    pub wire_bytes: usize,
    /// Median compress seconds per frame (single thread).
    pub compress_s: f64,
    /// Median decompress seconds per frame (single thread).
    pub decompress_s: f64,
    /// Repetitions behind the medians.
    pub reps: usize,
}

impl Record {
    /// Raw bytes over encoded bytes.
    pub fn ratio(&self) -> f64 {
        self.raw_bytes as f64 / self.wire_bytes.max(1) as f64
    }

    /// Compress throughput in MB/s (10^6 bytes) of raw input.
    pub fn compress_mbs(&self) -> f64 {
        self.raw_bytes as f64 / 1e6 / self.compress_s
    }

    /// Decompress throughput in MB/s (10^6 bytes) of raw output.
    pub fn decompress_mbs(&self) -> f64 {
        self.raw_bytes as f64 / 1e6 / self.decompress_s
    }

    /// Label such as `ShuffleZstd/9`.
    pub fn label(&self) -> String {
        if self.family == "ShuffleZstd" {
            format!("{}/{}", self.family, self.level)
        } else {
            self.family.to_string()
        }
    }
}

/// Smallest time reported, so a zero-copy path never divides by zero.
const MIN_SECS: f64 = 1.0e-9;

/// The median of `times` (sorted in place): the middle value for an odd count, the mean of the
/// two middle values for an even one.
///
/// # Panics
///
/// Panics when `times` is empty.
pub fn median(times: &mut [f64]) -> f64 {
    times.sort_by(f64::total_cmp);
    let mid = times.len() / 2;
    if times.len() % 2 == 1 {
        times[mid]
    } else {
        f64::midpoint(times[mid - 1], times[mid])
    }
}

/// Runs `f` once as a warm-up, then `reps` times, and returns the median seconds.
fn median_secs<P: Probe>(
    reps: usize,
    probe: &mut P,
    mut f: impl FnMut(&mut P) -> Result<(), Box<dyn Error>>,
) -> Result<f64, Box<dyn Error>> {
    f(probe)?;
    let mut times = Vec::with_capacity(reps);
    for _ in 0..reps.max(1) {
        let start = probe.now();
        f(probe)?;
        times.push(probe.now().saturating_sub(start).as_secs_f64());
    }
    Ok(median(&mut times).max(MIN_SECS))
}

/// Identity of the frame being measured.
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    /// Data set name.
    pub set: &'static str,
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// The bytes to encode (radiance `f32` bytes, or RGBA8 for display candidates).
    pub raw: &'a [u8],
}

/// Measures one candidate on one frame; fails loudly unless decode(encode(x)) == x bit for bit.
///
/// # Errors
///
/// Any codec error, or a round trip that is not bit-identical.
pub fn measure<P: Probe>(
    candidate: Candidate,
    frame: Frame<'_>,
    reps: usize,
    probe: &mut P,
) -> Result<Record, Box<dyn Error>> {
    probe.measuring(candidate, frame);
    let (wire_bytes, sent_as, compress_s, decompress_s) = match candidate {
        Candidate::Payload(enc) => measure_payload(enc, frame, reps, probe)?,
        Candidate::Display(enc) => measure_display(enc, frame, reps, probe)?,
    };
    Ok(Record {
        set: frame.set,
        width: frame.width,
        height: frame.height,
        kind: candidate.kind(),
        family: candidate.family(),
        level: candidate.level(),
        sent_as,
        raw_bytes: frame.raw.len(),
        wire_bytes,
        compress_s,
        decompress_s,
        reps,
    })
}

/// `(wire bytes, sent-as label, compress s, decompress s)`.
type Timings = (usize, String, f64, f64);

/// Measures a radiance payload encoding with the production encoder and decoder.
fn measure_payload<P: Probe>(
    enc: PayloadEncoding,
    frame: Frame<'_>,
    reps: usize,
    probe: &mut P,
) -> Result<Timings, Box<dyn Error>> {
    let (w, h) = (u32::try_from(frame.width)?, u32::try_from(frame.height)?);
    let raw = frame.raw;
    let mut encoder = PayloadEncoder::new(enc);
    let compress_s = median_secs(reps, probe, |probe| {
        let sent = encoder.encode(black_box(raw));
        black_box(sent.bytes.len());
        probe.encoded(sent);
        Ok(())
    })?;
    let sent = encoder.encode(raw);
    probe.setup_encoded(sent);
    let (sent_enc, raw_len, wire) = (sent.encoding, sent.raw_len, sent.bytes.to_vec());

    let mut decoder = PayloadDecoder::new();
    let round_trip = decoder
        .decode_to_vec(sent_enc, raw_len, &wire, w, h)
        .map_err(|e| e.to_string())?;
    if as_bytes(&round_trip) != raw {
        return Err(format!(
            "{enc:?} on {}x{} {}: round trip is NOT bit-identical",
            frame.width, frame.height, frame.set
        )
        .into());
    }
    probe.validated(as_bytes(&round_trip));
    let mut acc = round_trip;
    let decompress_s = median_secs(reps, probe, |probe| {
        let dropped = decoder
            .decode_and_add(sent_enc, raw_len, black_box(&wire), w, h, &mut acc)
            .map_err(|e| e.to_string())?;
        black_box(dropped);
        probe.added(as_bytes(&acc));
        Ok(())
    })?;
    Ok((
        wire.len(),
        format!("{sent_enc:?}"),
        compress_s,
        decompress_s,
    ))
}

/// Measures a display-frame encoding with the production display codec.
fn measure_display<P: Probe>(
    enc: DisplayEncoding,
    frame: Frame<'_>,
    reps: usize,
    probe: &mut P,
) -> Result<Timings, Box<dyn Error>> {
    let (w, h) = (u32::try_from(frame.width)?, u32::try_from(frame.height)?);
    let rgba = frame.raw;
    let mut wire = Vec::new();
    let compress_s = median_secs(reps, probe, |_| {
        wire = encode_rgba8(enc, w, h, black_box(rgba)).map_err(|e| e.to_string())?;
        Ok(())
    })?;
    let back = decode_rgba8_cow(enc, w, h, &wire).map_err(|e| e.to_string())?;
    if back != rgba {
        return Err(format!(
            "{enc:?} on {}x{} {}: display round trip is NOT bit-identical",
            frame.width, frame.height, frame.set
        )
        .into());
    }
    let decompress_s = median_secs(reps, probe, |_| {
        black_box(decode_rgba8_cow(enc, w, h, black_box(&wire)).map_err(|e| e.to_string())?);
        Ok(())
    })?;
    Ok((wire.len(), format!("{enc:?}"), compress_s, decompress_s))
}

/// The probe of the tests: scripted costs for one payload candidate and a record of every
/// call of its measurement.
#[cfg(test)]
pub mod scripted {
    use super::*;

    /// One observed step of the measured candidate.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Call {
        Clock,
        Encode,
        SetupEncode,
        Validate,
        Decode,
    }

    /// Milliseconds of the warm-up and of the two timed runs. The median of the timed runs
    /// is 4 ms; counting the warm-up gives 6 ms, dropping it 46 ms.
    const COSTS_MS: [u64; 3] = [90, 2, 6];

    /// A clock that only the codec calls of `target` advance.
    pub struct Scripted {
        target: Candidate,
        on_target: bool,
        now: Duration,
        encode_ms: std::array::IntoIter<u64, 3>,
        decode_ms: std::array::IntoIter<u64, 3>,
        calls: Vec<Call>,
        /// Every measurement: candidate, width, height and bytes.
        measured: Vec<(Candidate, usize, usize, Vec<u8>)>,
        /// What the encoder sent for the target: encoding, decoded size and bytes.
        pub wires: Vec<(PayloadEncoding, u32, Vec<u8>)>,
        validated: Vec<Vec<u8>>,
        added: Vec<Vec<u8>>,
    }

    impl Scripted {
        pub fn new(target: Candidate) -> Self {
            Self {
                target,
                on_target: false,
                now: Duration::ZERO,
                encode_ms: COSTS_MS.into_iter(),
                decode_ms: COSTS_MS.into_iter(),
                calls: Vec::new(),
                measured: Vec::new(),
                wires: Vec::new(),
                validated: Vec::new(),
                added: Vec::new(),
            }
        }

        fn keep(&mut self, sent: EncodedPayload<'_>) {
            self.wires
                .push((sent.encoding, sent.raw_len, sent.bytes.to_vec()));
        }

        /// Checks a measurement of the target with two reps on `input`, finite and not
        /// negative `f32` values: one untimed warm-up and two timed calls of the encoder and
        /// of the decoder, on these bytes.
        pub fn assert_one_warm_up_and_two_timed_runs(
            &self,
            width: usize,
            height: usize,
            input: &[u8],
        ) {
            use Call::{Clock, Decode, Encode, SetupEncode, Validate};
            assert_eq!(
                self.calls,
                [
                    Encode,
                    Clock,
                    Encode,
                    Clock,
                    Clock,
                    Encode,
                    Clock,
                    SetupEncode,
                    Validate,
                    Decode,
                    Clock,
                    Decode,
                    Clock,
                    Clock,
                    Decode,
                    Clock,
                ]
            );
            let of_target: Vec<_> = self
                .measured
                .iter()
                .filter(|m| m.0 == self.target)
                .collect();
            assert_eq!(of_target.len(), 1, "the target is measured once");
            assert_eq!((of_target[0].1, of_target[0].2), (width, height));
            assert!(
                of_target[0].3 == input,
                "other bytes reached the measurement"
            );

            let w = u32::try_from(width).expect("a small width");
            let h = u32::try_from(height).expect("a small height");
            assert_eq!(self.wires.len(), 4, "warm-up, two timed runs, one setup");
            for (encoding, raw_len, wire) in &self.wires {
                let decoded = PayloadDecoder::new()
                    .decode_to_vec(*encoding, *raw_len, wire, w, h)
                    .expect("what the encoder sent decodes");
                assert!(
                    as_bytes(&decoded) == input,
                    "the sent bytes are not the input"
                );
            }
            assert!(
                self.validated.len() == 1 && self.validated[0] == input,
                "the round-trip check did not decode the input"
            );

            // The accumulator starts as the decoded frame; every run adds the frame once.
            let values = |bytes: &[u8]| -> Vec<f32> {
                let chunks = bytes.as_chunks::<4>().0;
                chunks.iter().map(|&b| f32::from_le_bytes(b)).collect()
            };
            let delta = values(input);
            let mut sum = delta.clone();
            assert_eq!(self.added.len(), 3, "warm-up and two timed runs");
            for (run, after) in self.added.iter().enumerate() {
                for (s, d) in sum.iter_mut().zip(&delta) {
                    *s += d;
                }
                let expected: Vec<u8> = sum.iter().flat_map(|v| v.to_le_bytes()).collect();
                assert!(*after == expected, "decode {run} did not add the frame");
            }
        }
    }

    impl Probe for Scripted {
        fn now(&mut self) -> Duration {
            if self.on_target {
                self.calls.push(Call::Clock);
            }
            self.now
        }

        fn measuring(&mut self, candidate: Candidate, frame: Frame<'_>) {
            self.on_target = candidate == self.target;
            self.measured
                .push((candidate, frame.width, frame.height, frame.raw.to_vec()));
        }

        fn encoded(&mut self, sent: EncodedPayload<'_>) {
            if self.on_target {
                self.calls.push(Call::Encode);
                self.keep(sent);
                let cost = self
                    .encode_ms
                    .next()
                    .expect("at most three timed-loop encodes");
                self.now += Duration::from_millis(cost);
            }
        }

        fn setup_encoded(&mut self, sent: EncodedPayload<'_>) {
            if self.on_target {
                self.calls.push(Call::SetupEncode);
                self.keep(sent);
            }
        }

        fn validated(&mut self, decoded: &[u8]) {
            if self.on_target {
                self.calls.push(Call::Validate);
                self.validated.push(decoded.to_vec());
            }
        }

        fn added(&mut self, accumulator: &[u8]) {
            if self.on_target {
                self.calls.push(Call::Decode);
                self.added.push(accumulator.to_vec());
                let cost = self
                    .decode_ms
                    .next()
                    .expect("at most three timed-loop decodes");
                self.now += Duration::from_millis(cost);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An even count reports the mean of the two middle values (with `--quick`'s two
    /// reps that is the mean of both runs, not the slower one).
    #[test]
    fn the_median_of_an_even_count_averages_the_two_middle_values() {
        assert!((median(&mut [4.0, 1.0]) - 2.5).abs() < 1e-12);
        assert!((median(&mut [4.0, 1.0, 2.0, 3.0]) - 2.5).abs() < 1e-12);
    }

    /// An odd count reports the middle value, whatever the order.
    #[test]
    fn the_median_of_an_odd_count_is_the_middle_value() {
        assert!((median(&mut [9.0, 1.0, 5.0]) - 5.0).abs() < 1e-12);
        assert!((median(&mut [7.0]) - 7.0).abs() < 1e-12);
    }

    /// A candidate's label is the label of the record it measures.
    #[test]
    fn a_candidate_label_matches_its_record_label() {
        let raw = vec![0_u8; 4 * 4 * 12];
        let frame = Frame {
            set: "label",
            width: 4,
            height: 4,
            raw: &raw,
        };
        for candidate in Candidate::payload_sweep(&[1, 3]) {
            let record = measure(candidate, frame, 1, &mut WallClock::start())
                .expect("a zero frame round-trips");
            assert_eq!(candidate.label(), record.label());
        }
    }
}
