//! The run every driver makes: read the embedded record, measure its six stones from its own
//! inputs, compare, and report.

use pleochroma::color::metrics::{FACE_GRID, FIGURE_MODEL_VERSION};
use std::fmt::Write as _;

use crate::{
    compare::compare,
    measure::measure,
    schema::{CASE_IDS, Design, FORMAT, Golden, require_cases, validate},
};

/// The record embedded when this crate was built; empty when there was no file.
pub const RECORDED: &str = include_str!(concat!(env!("OUT_DIR"), "/figure_golden.json"));

/// The target triple of this build.
pub const RUN_TARGET: &str = env!("FIGURE_GOLDEN_TARGET");

/// The optimization level of this build.
pub const RUN_OPT_LEVEL: &str = env!("FIGURE_GOLDEN_OPT_LEVEL");

/// How to write the record.
pub const HOW_TO_RECORD: &str = "PLEOCHROMA_WRITE_FIGURE_GOLDEN=1 cargo test -p pleochroma \
     --profile quick-release --test figure_golden -- --ignored --exact write_figure_golden \
     --nocapture";

/// The record in `text`.
///
/// # Errors
///
/// An empty text, with the sentence that says how to write the file, or a text that is no
/// record.
pub fn parse(text: &str) -> Result<Golden, String> {
    if text.trim().is_empty() {
        return Err(format!(
            "no figure golden is recorded (crates/pleochroma/tests/data/figure_golden.json is \
             missing or empty); write it once with: {HOW_TO_RECORD}"
        ));
    }
    serde_json::from_str(text).map_err(|error| format!("the figure golden does not read: {error}"))
}

/// Compares this build's figures with the record in `text` and returns the report.
///
/// The run also changes one figure of its own reading by a point and requires the comparator
/// to find exactly that field, so that a pass of the run is a pass of a comparator that can
/// fail on this target.
///
/// # Errors
///
/// The record is missing or broken, a stone cannot be measured, a field is beyond its bound,
/// or the changed figure passed.
pub fn verify(text: &str) -> Result<String, String> {
    let recorded = reference(text)?;
    let mut actual = run_record();
    for design in &recorded.designs {
        actual.designs.push(Design {
            inputs: design.inputs.clone(),
            reading: measure(&design.inputs)?,
        });
    }
    let comparison = compare(&recorded, &actual);

    let mut report = format!(
        "figure golden: file target {}, run target {RUN_TARGET}, opt level {RUN_OPT_LEVEL}, \
         model {FIGURE_MODEL_VERSION}\n",
        recorded.target
    );
    for design in &actual.designs {
        let reading = &design.reading;
        // Writing to a String cannot fail.
        let _ = writeln!(
            report,
            "executed {}: {} cells, {} figures, {} tilt points",
            design.inputs.id,
            reading.on_stone,
            reading.figures.len(),
            reading.tilt.len()
        );
    }
    let _ = writeln!(
        report,
        "executed {} of {} stones, {} fields compared",
        actual.designs.len(),
        CASE_IDS.len(),
        comparison.deviations.len()
    );
    for (figure, deviation) in comparison.largest() {
        let _ = writeln!(report, "largest {figure}: {}", deviation.line());
    }
    if !comparison.passes() {
        let failures: Vec<String> = comparison.failures().iter().map(|d| d.line()).collect();
        return Err(format!(
            "{report}{}\n{}",
            comparison.problems.join("\n"),
            failures.join("\n")
        ));
    }
    negative_control(&recorded, &actual)?;
    report.push_str("control: a brilliance changed by one point fails\n");
    Ok(report)
}

pub(crate) fn reference(text: &str) -> Result<Golden, String> {
    let recorded = parse(text)?;
    let mut problems = validate("golden", &recorded);
    problems.extend(require_cases(&recorded));
    if problems.is_empty() {
        Ok(recorded)
    } else {
        Err(problems.join("\n"))
    }
}

pub(crate) fn run_record() -> Golden {
    Golden {
        format: FORMAT,
        model: FIGURE_MODEL_VERSION,
        target: RUN_TARGET.to_owned(),
        grid: FACE_GRID,
        designs: Vec::new(),
    }
}

/// Requires that `actual` with one brilliance raised by a point fails on that field alone.
fn negative_control(recorded: &Golden, actual: &Golden) -> Result<(), String> {
    let mut changed = actual.clone();
    let design = changed
        .designs
        .first_mut()
        .ok_or_else(|| "control: no stone".to_owned())?;
    let id = design.inputs.id.clone();
    design
        .reading
        .figures
        .iter_mut()
        .filter(|f| f.name == "brilliance_pct")
        .for_each(|f| f.value += 1.0);
    let found = compare(recorded, &changed);
    if !found.problems.is_empty() {
        return Err(format!("control: {}", found.problems.join("\n")));
    }
    match found.failures().as_slice() {
        [only] if only.design == id && only.field == "brilliance_pct" => Ok(()),
        other => Err(format!(
            "control: a brilliance changed by one point gave {} failures",
            other.len()
        )),
    }
}
