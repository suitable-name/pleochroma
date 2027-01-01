//! `calibrate-precision`: how far every figure of every design of a library moves on the grid
//! shifted by half a cell. Hidden: no list of commands names it.
//!
//! # What it reads and writes
//!
//! The library is opened read-only. Every design is prepared as it is rated, and compared as `metrics --precision` compares one design
//! file (`calibration_pairs` of the precision report). `--out` gets one CSV line per comparison,
//! the designs in ascending entry id; a design that cannot be measured gets one line that says
//! why. `apps/pleochroma-cli/docs/calibration-inputs.md` says which figure feeds which band.
//!
//! # A long run
//!
//! The lines are written as the designs finish, into `<PATH>.<process id>.partial` beside the
//! target, and the file takes the target's name only when every design is done. A run that ends
//! early leaves nothing at the target; a killed one leaves the partial file.

mod target;
#[cfg(test)]
mod tests;

use super::{
    calibration::{Record, Source, check_out_path, in_id_order, limit_note, open_listing, prepare},
    metrics::precision::{
        COMPARED, NOT_MEASURED, PRECISION_COLUMNS, Pair, calibration_pairs, cells,
    },
};
use crate::{
    args::CalibratePrecisionArgs,
    format::csv_line,
    materials::Catalogue,
    outcome::{CliError, CommandResult, Outcome},
};
use pleochroma::color::metrics::FIGURE_MODEL_VERSION;
use pleochroma_editor::ri_range;
use pleochroma_vault::model::material::CustomMaterialRow;
use std::{collections::BTreeMap, io::Write, num::NonZeroUsize};
use target::Target;

/// The columns before those of the comparison.
const DESIGN_COLUMNS: [&str; 7] = [
    "entry_id",
    "title",
    "stone_key",
    "refractive_index",
    "figure_model",
    "tilt_range_deg",
    "reason",
];

/// The cores one design is given: its traces spread over the cores on their own, so fewer
/// designs than cores are measured at once.
const CORES_PER_DESIGN: usize = 4;

/// What one design gave.
struct Measurement {
    id: i64,
    title: String,
    /// The stone and its comparisons, or why there are none.
    result: Result<Measured, String>,
}

/// The comparisons of one stone.
struct Measured {
    stone_key: u64,
    n_d: f64,
    pairs: Vec<(Option<u8>, Pair)>,
}

/// The counts of a run.
#[derive(Default)]
struct Tally {
    listed: usize,
    measured: usize,
    /// Comparisons by their status.
    statuses: BTreeMap<&'static str, usize>,
    first_reason: Option<String>,
}

impl Tally {
    fn add(&mut self, measurement: &Measurement) {
        self.listed += 1;
        match &measurement.result {
            Ok(measured) => {
                self.measured += 1;
                for (_, pair) in &measured.pairs {
                    *self.statuses.entry(pair.status).or_default() += 1;
                }
            }
            Err(why) => {
                self.first_reason
                    .get_or_insert_with(|| format!("entry {}: {why}", measurement.id));
            }
        }
    }

    /// The closing line.
    fn summary(&self) -> String {
        let statuses: Vec<String> = self
            .statuses
            .iter()
            .map(|(status, count)| format!("{status} {count}"))
            .collect();
        format!(
            "calibrate-precision: {} designs listed, {} measured, {} left out; comparisons: {}",
            self.listed,
            self.measured,
            self.listed - self.measured,
            statuses.join(", ")
        )
    }
}

/// Runs `calibrate-precision`, printing no progress.
///
/// # Errors
///
/// As [`run_streaming`].
pub fn run(args: &CalibratePrecisionArgs) -> CommandResult {
    run_streaming(args, &mut std::io::sink())
}

/// Runs `calibrate-precision`, writing one progress line per design to `progress`.
///
/// # Errors
///
/// [`CliError::io`] for a library that cannot be opened or listed and for an `--out` that cannot
/// be used or written;
/// [`CliError::design`] when no design could be measured.
pub fn run_streaming(args: &CalibratePrecisionArgs, progress: &mut dyn Write) -> CommandResult {
    let cores = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    run_on(args, cores / CORES_PER_DESIGN, progress)
}

/// [`run_streaming`] with `workers` designs measured at once.
fn run_on(
    args: &CalibratePrecisionArgs,
    workers: usize,
    progress: &mut dyn Write,
) -> CommandResult {
    check_out_path(&args.library, &args.out)?;
    let listing = open_listing(&args.library, args.limit)?;
    let mut target = Target::create(&args.out)?;
    target.write(&header())?;
    let mut tally = Tally::default();
    let (source, total) = (&listing.source, listing.ids.len());
    in_id_order(
        &listing.ids,
        workers,
        |id| measure(source, id),
        |id, measurement| {
            target.write(&lines(&measurement))?;
            tally.add(&measurement);
            let _ = writeln!(
                progress,
                "calibrate-precision: {}/{total} library {id}",
                tally.listed
            );
            Ok(())
        },
    )?;
    if tally.measured == 0 {
        let first = tally.first_reason.as_deref().unwrap_or("none listed");
        return Err(CliError::design(format!(
            "no design could be measured, so no file is written ({} listed; {first})",
            tally.listed
        )));
    }
    target.finish()?;
    Ok(Outcome::default()
        .with_note(&format!("wrote {}", args.out.display()))
        .with_note(&format!(
            "{}{}",
            tally.summary(),
            limit_note(args.limit, listing.designs_in_library)
        )))
}

/// The design `id` of `source`, measured.
fn measure(source: &Source, id: i64) -> Measurement {
    source.measure(
        id,
        |record, materials, catalogue| measure_record(id, record, materials, catalogue),
        || left_out(id, String::new(), "measuring the design ended in an error"),
    )
}

/// A design without comparisons.
fn left_out(id: i64, title: String, why: impl Into<String>) -> Measurement {
    Measurement {
        id,
        title,
        result: Err(why.into()),
    }
}

fn measure_record(
    id: i64,
    record: Record,
    materials: &[CustomMaterialRow],
    catalogue: &Catalogue,
) -> Measurement {
    let full = match record {
        Ok(Some(full)) => full,
        Ok(None) => return left_out(id, String::new(), "no such library entry"),
        Err(error) => {
            return left_out(id, String::new(), format!("cannot read the entry: {error}"));
        }
    };
    let result = prepare(&full, materials, catalogue).and_then(|prepared| {
        let stone = prepared.stone()?;
        let pairs = calibration_pairs(&stone).map_err(|error| error.message)?;
        if pairs.iter().all(|(_, pair)| pair.status != COMPARED) {
            return Err("no figure of the stone could be compared".to_string());
        }
        Ok(Measured {
            stone_key: ri_range::stored_key(stone.finished()),
            n_d: prepared.material.n_d(),
            pairs,
        })
    });
    Measurement {
        id,
        title: full.title,
        result,
    }
}

/// The header line.
fn header() -> String {
    let columns: Vec<&str> = DESIGN_COLUMNS
        .iter()
        .chain(&PRECISION_COLUMNS)
        .copied()
        .collect();
    csv_line(&columns)
}

/// The lines of one design: one per comparison, or one that says why there is none.
fn lines(measurement: &Measurement) -> String {
    let design = |stone_key: String, n_d: String, range: String, reason: String| {
        vec![
            measurement.id.to_string(),
            measurement.title.clone(),
            stone_key,
            n_d,
            FIGURE_MODEL_VERSION.to_string(),
            range,
            reason,
        ]
    };
    match &measurement.result {
        Ok(measured) => measured
            .pairs
            .iter()
            .map(|(range, pair)| {
                let mut line = design(
                    format!("{:016x}", measured.stone_key),
                    measured.n_d.to_string(),
                    range.map_or_else(String::new, |range| range.to_string()),
                    String::new(),
                );
                line.extend(cells(pair));
                csv_line(&line)
            })
            .collect(),
        Err(why) => {
            let mut line = design(String::new(), String::new(), String::new(), why.clone());
            let mut empty = [const { String::new() }; PRECISION_COLUMNS.len()];
            NOT_MEASURED.clone_into(&mut empty[PRECISION_COLUMNS.len() - 1]);
            line.extend(empty);
            csv_line(&line)
        }
    }
}
