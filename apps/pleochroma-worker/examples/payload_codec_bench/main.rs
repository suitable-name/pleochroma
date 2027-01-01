//! Codec x data x link benchmark for coordinator <-> worker <-> desktop traffic.
//!
//! Measures the production lossless payload codecs of `pleochroma-net`
//! (`PayloadEncoding::{Raw, ShuffleLz4, ShuffleZstd}` for `FRAME`/`PREVIEW` radiance, and the
//! PNG display codec for 8-bit `DISPLAY_FRAME`s) on deterministic synthetic frames, then
//! applies a link model to say which setting gives the best frame rate. Run with `--help`
//! for the flags. `--captures <dir>` reports on the frames written by
//! `capture_frame_payloads` instead of the synthetic sweep.
//!
//! ```text
//! cargo run -p pleochroma-worker --release --example payload_codec_bench -- --quick
//! ```

mod captures;
mod data;
mod link;
mod matrix_gen;
mod measure;
mod report;
mod simulate;

use data::{DataSet, generate, to_rgba8, zero_fraction};
use link::{Model, Rank};
use measure::{Candidate, Frame, Probe, Record, WallClock, measure};
use pleochroma_net::messages::adaptive::TIERS_MBPS;
use std::{error::Error, path::PathBuf};

/// The `--help` text.
const HELP: &str = "\
payload_codec_bench: lossless payload codec x data set x link model benchmark

USAGE:
    cargo run -p pleochroma-worker --release --example payload_codec_bench -- [FLAGS]

CODECS (production codecs of pleochroma-net, one thread):
    Raw, ShuffleLz4, ShuffleZstd at --levels, and the PNG display codec (plus raw RGBA8
    for scale) on a tone-mapped 8-bit copy of each frame.

DATA SETS (deterministic, fixed seeds, no files):
    sparse     gem-shaped blob with a smooth gradient on a mostly zero background
    dense      path-tracing noise everywhere (log-normal, rare fireflies)
    converged  smooth, high-sample-count, low noise
    delta      per-chunk FRAME delta: the sum of 8 samples per pixel, most missing
    Sizes: 256x256 and 1024x1024; --large adds 3840x2160 (about 100 MB raw per frame).

FLAGS:
    --quick                 smoke run: sizes 256x256 and 512x512, 2 reps (under a minute)
    --large                 also run 3840x2160
    --reps <N>              timed repetitions per cell after one warm-up; the median is
                            reported (default 5; 2 with --quick)
    --levels <a,b,..>       zstd levels to sweep (default 1,2,3,4,5,6,7,8,9,12,19; 1..=22)
    --link-mbps <M[,M..]>   link speed in Mbit/s; repeatable (default 1000,300,100: gigabit
                            LAN, good WLAN, bad WLAN)
    --min-compress-mbps <X> compress throughput floor in MB/s of raw input (default 0 = off).
                            Candidates slower than X are skipped for the 'with compress >='
                            pick and for the recommendation, so a coordinator that is also
                            tracing can bound the CPU the codec may use
    --cpu-share <F>         fraction of one core the codec gets, 0 < F <= 1 (default 1).
                            Measurements run on a dedicated thread; when the codec shares
                            cores with the tracer (cpu threads shared), set F below 1 and
                            every compress/decompress time is divided by F
    --csv <path>            write every measurement to a CSV file (fixed column order)
    --captures <dir>        report on capture_frame_payloads output instead, through the same
                            production encoder and decoder (--reps applies; default 5)
    --model <serial|pipelined>
                            ranking model for the recommendation block, --emit-matrix and
                            --simulate (default
                            serial: compress + transfer + decompress summed, because the
                            coordinator traces concurrently and cannot overlap
                            compression for free)
    --tiers <a,b,..>        bandwidth tier ladder in Mbit/s for --emit-matrix, ascending
                            (default 50,100,300,1000,2500,10000)
    --emit-matrix           print the generated Rust source of the adaptive encoding matrix
                            (crates/pleochroma-net/src/messages/encoding_matrix.rs) from
                            these measurements; adds sizes 128x128 and 512x512 so the small
                            and medium size classes both have data. Without --large the
                            large class is marked 'extrapolated from medium'
    --matrix-out <path>     with --emit-matrix: also write the source to this file
    --simulate              replay bandwidth traces over measured frames and compare fixed
                            zstd 1, fixed best-for-1000, the adaptive policy and an oracle
                            (simulated time only; reports totals, loss vs the oracle and the
                            adaptive policy's tier switches)
    --trace <m:n[,m:n..]>   with --simulate: replace the built-in traces (lan-dip,
                            wlan-wobble, staircase) with this one, bandwidth Mbit/s : frames,
                            e.g. 1000:20,100:20,300:20; repeatable
    -h, --help              this text

LINK MODEL (per frame, per link):
    t_transfer = encoded_bits / link;  pipelined = max(t_compress, t_transfer, t_decompress);
    serial = t_compress + t_transfer + t_decompress;  fps = 1 / time.
    The 'comp ms' column is the CPU cost per frame; compare it with the tracing time per frame.
";

/// What a run reports after the measurement table: the generated matrix source
/// (`--emit-matrix`), the trace replay (`--simulate`), both or neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Report {
    /// The table and the recommendations only.
    Table,
    /// Also the generated source of the adaptive encoding matrix.
    Matrix,
    /// Also the replay of bandwidth traces.
    Simulation,
    /// Both of the above, the matrix first.
    MatrixAndSimulation,
}

impl Report {
    /// Whether the matrix source is printed.
    const fn emits_matrix(self) -> bool {
        matches!(self, Self::Matrix | Self::MatrixAndSimulation)
    }

    /// Whether the traces are replayed.
    const fn simulates(self) -> bool {
        matches!(self, Self::Simulation | Self::MatrixAndSimulation)
    }

    /// This report with the matrix added.
    const fn with_matrix(self) -> Self {
        if self.simulates() {
            Self::MatrixAndSimulation
        } else {
            Self::Matrix
        }
    }

    /// This report with the trace replay added.
    const fn with_simulation(self) -> Self {
        if self.emits_matrix() {
            Self::MatrixAndSimulation
        } else {
            Self::Simulation
        }
    }
}

/// Parsed command line.
struct Args {
    quick: bool,
    large: bool,
    reps: Option<usize>,
    levels: Vec<u8>,
    links: Vec<f64>,
    min_compress_mbs: f64,
    cpu_share: f64,
    csv: Option<PathBuf>,
    captures: Option<String>,
    rank: Rank,
    tiers: Vec<f64>,
    report: Report,
    matrix_out: Option<PathBuf>,
    traces: Vec<String>,
}

impl Args {
    /// The link and CPU assumptions of the flags.
    fn model(&self) -> Model {
        Model {
            links: self.links.clone(),
            min_compress_mbs: self.min_compress_mbs,
            cpu_share: self.cpu_share,
        }
    }
}

/// Writes the recommendation block of `records`, under the link, CPU and `--model` flags of
/// `args`.
fn write_recommendations(
    args: &Args,
    records: &[Record],
    out: &mut dyn std::io::Write,
) -> std::io::Result<()> {
    report::print_recommendations(out, records, &args.model(), args.rank)
}

/// Parses a comma-separated list with `parse`.
fn list<T: std::str::FromStr>(text: &str, what: &str) -> Result<Vec<T>, Box<dyn Error>> {
    text.split(',')
        .map(|p| {
            p.trim()
                .parse()
                .map_err(|_| format!("bad {what}: '{p}'").into())
        })
        .collect()
}

/// Parses the command line; `Ok(None)` after printing help.
fn parse_args() -> Result<Option<Args>, Box<dyn Error>> {
    parse_from(std::env::args().skip(1))
}

/// Parses `flags` (the command line without the program name); `Ok(None)` after printing help.
fn parse_from(flags: impl Iterator<Item = String>) -> Result<Option<Args>, Box<dyn Error>> {
    let mut a = Args {
        quick: false,
        large: false,
        reps: None,
        levels: vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 12, 19],
        links: Vec::new(),
        min_compress_mbs: 0.0,
        cpu_share: 1.0,
        csv: None,
        captures: None,
        rank: Rank::Serial,
        tiers: TIERS_MBPS.to_vec(),
        report: Report::Table,
        matrix_out: None,
        traces: Vec::new(),
    };
    let mut it = flags;
    while let Some(flag) = it.next() {
        if flag == "-h" || flag == "--help" {
            print!("{HELP}");
            return Ok(None);
        }
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match flag.as_str() {
            "--quick" => a.quick = true,
            "--large" => a.large = true,
            "--reps" => a.reps = Some(value("--reps")?.parse()?),
            "--levels" => a.levels = list(&value("--levels")?, "level")?,
            "--link-mbps" => a.links.extend(list::<f64>(&value("--link-mbps")?, "link")?),
            "--min-compress-mbps" => a.min_compress_mbs = value("--min-compress-mbps")?.parse()?,
            "--cpu-share" => a.cpu_share = value("--cpu-share")?.parse()?,
            "--csv" => a.csv = Some(PathBuf::from(value("--csv")?)),
            "--captures" => a.captures = Some(value("--captures")?),
            "--model" => a.rank = parse_model(&value("--model")?)?,
            "--tiers" => a.tiers = list(&value("--tiers")?, "tier")?,
            "--emit-matrix" => a.report = a.report.with_matrix(),
            "--matrix-out" => a.matrix_out = Some(PathBuf::from(value("--matrix-out")?)),
            "--simulate" => a.report = a.report.with_simulation(),
            "--trace" => a.traces.push(value("--trace")?),
            other => return Err(format!("unknown flag '{other}' (see --help)").into()),
        }
    }
    if a.links.is_empty() {
        a.links = vec![1000.0, 300.0, 100.0];
    }
    validate(&a)?;
    Ok(Some(a))
}

/// Parses the `--model` value.
fn parse_model(text: &str) -> Result<Rank, Box<dyn Error>> {
    match text {
        "serial" => Ok(Rank::Serial),
        "pipelined" => Ok(Rank::Pipelined),
        other => Err(format!("--model must be serial or pipelined, got '{other}'").into()),
    }
}

/// Rejects a tier ladder or flag combination the matrix generator cannot use.
fn validate_matrix_flags(a: &Args) -> Result<(), Box<dyn Error>> {
    let ascending = a.tiers.windows(2).all(|w| w[0] < w[1]);
    if a.tiers.is_empty() || !ascending || a.tiers.iter().any(|t| !t.is_finite() || *t <= 0.0) {
        return Err("--tiers must be a non-empty ascending list of positive Mbit/s".into());
    }
    if a.matrix_out.is_some() && !a.report.emits_matrix() {
        return Err("--matrix-out needs --emit-matrix".into());
    }
    if !a.traces.is_empty() && !a.report.simulates() {
        return Err("--trace needs --simulate".into());
    }
    Ok(())
}

/// Rejects values the model cannot use.
fn validate(a: &Args) -> Result<(), Box<dyn Error>> {
    validate_matrix_flags(a)?;
    if a.levels.is_empty() || a.levels.iter().any(|l| !(1..=22).contains(l)) {
        return Err("--levels must be a non-empty list within 1..=22".into());
    }
    if a.links.iter().any(|l| !l.is_finite() || *l <= 0.0) {
        return Err("--link-mbps values must be positive".into());
    }
    if !(a.cpu_share > 0.0 && a.cpu_share <= 1.0) {
        return Err("--cpu-share must satisfy 0 < F <= 1".into());
    }
    if a.reps == Some(0) || !a.min_compress_mbs.is_finite() || a.min_compress_mbs < 0.0 {
        return Err("--reps must be >= 1 and --min-compress-mbps >= 0".into());
    }
    Ok(())
}

/// Measures every candidate on one generated frame and prints its table.
fn run_case<P: Probe>(
    set: DataSet,
    (width, height): (usize, usize),
    candidates: &[Candidate],
    reps: usize,
    model: &Model,
    probe: &mut P,
) -> Result<Vec<Record>, Box<dyn Error>> {
    eprintln!("measuring {} {width}x{height} ...", set.name());
    let raw = generate(set, width, height);
    let mut records = Vec::new();
    let frame = Frame {
        set: set.name(),
        width,
        height,
        raw: &raw,
    };
    for &c in candidates {
        records.push(measure(c, frame, reps, probe)?);
    }
    let rgba = to_rgba8(&raw);
    let display = Frame {
        raw: &rgba,
        ..frame
    };
    for c in Candidate::DISPLAY {
        records.push(measure(c, display, reps, probe)?);
    }
    report::print_case(
        set.name(),
        width,
        height,
        zero_fraction(&raw),
        &records,
        model,
    );
    Ok(records)
}

/// Entry point.
fn main() -> Result<(), Box<dyn Error>> {
    let Some(args) = parse_args()? else {
        return Ok(());
    };
    let reps = args.reps.unwrap_or(if args.quick { 2 } else { 5 });
    if let Some(dir) = &args.captures {
        return captures::run(dir, reps);
    }
    let mut sizes = match (args.quick, args.report.emits_matrix()) {
        (true, false) => vec![(256, 256), (512, 512)],
        (false, false) => vec![(256, 256), (1024, 1024)],
        (true, true) => vec![(128, 128), (256, 256), (512, 512)],
        (false, true) => vec![(128, 128), (256, 256), (512, 512), (1024, 1024)],
    };
    if args.large {
        sizes.push((3840, 2160));
    }
    let model = args.model();
    println!(
        "MB = 10^6 bytes of raw input, one thread, median of {reps} reps after a warm-up; \
         links {:?} Mbit/s; cpu share {}; min compress {} MB/s",
        model.links, model.cpu_share, model.min_compress_mbs
    );
    let candidates = Candidate::payload_sweep(&args.levels);
    let mut all = Vec::new();
    let mut clock = WallClock::start();
    for size in sizes {
        for set in DataSet::ALL {
            let case = run_case(set, size, &candidates, reps, &model, &mut clock)?;
            all.extend(case);
        }
    }
    write_recommendations(&args, &all, &mut std::io::stdout().lock())?;
    if let Some(path) = &args.csv {
        report::write_csv(path, &all, &model)?;
        println!("\nwrote {} measurements to {}", all.len(), path.display());
    }
    println!("all round trips were bit-identical");
    if args.report.emits_matrix() {
        let spec = matrix_gen::Spec {
            tiers: &args.tiers,
            rank: args.rank,
            cpu_share: args.cpu_share,
            command: command_line(),
        };
        matrix_gen::emit(&all, &spec, args.matrix_out.as_deref())?;
    }
    if args.report.simulates() {
        simulate::run(&all, &model, args.rank, &args.traces)?;
    }
    Ok(())
}

/// The command that reproduces this run, for the generated file's header.
fn command_line() -> String {
    let flags: Vec<String> = std::env::args().skip(1).collect();
    format!(
        "cargo run -p pleochroma-worker --release --example payload_codec_bench -- {}",
        flags.join(" ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::{Kind, scripted::Scripted};
    use pleochroma_net::messages::PayloadEncoding;

    fn parse(flags: &[&str]) -> Result<Option<Args>, Box<dyn Error>> {
        parse_from(flags.iter().map(|flag| (*flag).to_owned()))
    }

    fn report_of(flags: &[&str]) -> Report {
        parse(flags)
            .expect("the flags parse")
            .expect("not a help request")
            .report
    }

    /// The run mode comes from the two flags, each alone, both in either order, and
    /// neither.
    #[test]
    fn the_report_follows_the_emit_matrix_and_simulate_flags() {
        assert_eq!(report_of(&[]), Report::Table);
        assert_eq!(report_of(&["--emit-matrix"]), Report::Matrix);
        assert_eq!(report_of(&["--simulate"]), Report::Simulation);
        let both = Report::MatrixAndSimulation;
        assert_eq!(report_of(&["--emit-matrix", "--simulate"]), both);
        assert_eq!(report_of(&["--simulate", "--emit-matrix"]), both);
        assert!(both.emits_matrix() && both.simulates());
        assert!(!Report::Matrix.simulates() && !Report::Simulation.emits_matrix());
    }

    /// The flags that only make sense with a mode are refused without it.
    #[test]
    fn matrix_out_needs_emit_matrix_and_trace_needs_simulate() {
        assert!(parse(&["--matrix-out", "m.rs"]).is_err());
        assert!(parse(&["--emit-matrix", "--matrix-out", "m.rs"]).is_ok());
        assert!(parse(&["--trace", "1000:20"]).is_err());
        assert!(parse(&["--simulate", "--trace", "1000:20"]).is_ok());
    }

    /// A generated case is measured through the shared path, with the production
    /// encoder and decoder, and the warm-up run is not timed.
    #[test]
    fn a_generated_case_times_two_runs_after_an_untimed_warm_up() {
        let target = Candidate::Payload(PayloadEncoding::ShuffleLz4);
        let mut probe = Scripted::new(target);
        let model = parse(&[]).expect("no flags").expect("no help").model();
        let records = run_case(DataSet::Dense, (40, 25), &[target], 2, &model, &mut probe)
            .expect("the case round-trips");

        let raw = generate(DataSet::Dense, 40, 25);
        probe.assert_one_warm_up_and_two_timed_runs(40, 25, &raw);
        let record = &records[0];
        assert_eq!(record.kind, Kind::Payload);
        assert!((record.compress_s - 0.004).abs() < 1e-12, "{record:?}");
        assert!((record.decompress_s - 0.004).abs() < 1e-12, "{record:?}");
        assert_eq!(record.raw_bytes, 12_000);
        assert_eq!(record.wire_bytes, probe.wires[0].2.len());
        assert_eq!(record.sent_as, format!("{:?}", probe.wires[0].0));
    }

    /// A measured 1 MB frame of one 256x256 case.
    fn record(family: &'static str, wire_bytes: usize, compress_s: f64) -> Record {
        Record {
            set: "case",
            width: 256,
            height: 256,
            kind: Kind::Payload,
            family,
            level: 0,
            sent_as: family.to_owned(),
            raw_bytes: 1_000_000,
            wire_bytes,
            compress_s,
            decompress_s: 0.0001,
            reps: 1,
        }
    }

    /// The `--model` flag decides both the header and the order of the
    /// recommendation block. At 1000 Mbit/s `Raw` takes 8 ms on the wire and 0.2 ms in the
    /// codec, `ShuffleLz4` 2 ms and 7.6 ms: summed 8.2 against 9.6 ms, overlapped 8 against
    /// 7.5 ms.
    #[test]
    fn the_model_flag_reaches_the_recommendation_block() {
        let records = [
            record("Raw", 1_000_000, 0.0001),
            record("ShuffleLz4", 250_000, 0.0075),
        ];
        let cases: [(&[&str], &str, &str, &str); 3] = [
            (&[], "serial", "Raw", "ShuffleLz4"),
            (&["--model", "serial"], "serial", "Raw", "ShuffleLz4"),
            (&["--model", "pipelined"], "pipelined", "ShuffleLz4", "Raw"),
        ];
        for (model_flags, name, first, second) in cases {
            let mut flags = vec!["--link-mbps", "1000"];
            flags.extend_from_slice(model_flags);
            let args = parse(&flags).expect("the flags parse").expect("no help");
            let mut out = Vec::new();
            write_recommendations(&args, &records, &mut out).expect("writing to a buffer");
            let text = String::from_utf8(out).expect("UTF-8 output");

            let headers: Vec<&str> = text
                .lines()
                .filter(|l| l.starts_with("=== recommendation"))
                .collect();
            assert_eq!(headers.len(), 1, "{text}");
            let ranked_by = format!("geometric mean of {name} frame time");
            assert!(headers[0].contains(&ranked_by), "{flags:?}: {text}");
            let links: Vec<&str> = text.lines().filter(|l| l.starts_with("link ")).collect();
            let expected =
                format!("link 1000 Mbit/s: [PayloadEncoding::{first}, PayloadEncoding::{second}]");
            assert_eq!(links, [expected], "{flags:?}");
        }
    }
}
