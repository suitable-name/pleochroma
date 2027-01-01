//! Hand-rolled argument parsing: [`parse`] turns the words after the program name into a
//! [`Command`] with one typed argument struct per command.
//!
//! # Why `Result<_, String>`, not a typed error
//!
//! Every error here is terminal, user-facing text: `main` prints it after `error: ` with exit
//! code 1, and no caller matches on the kind of a parse failure. A typed enum would add a
//! variant per malformed flag for no caller that needs one.
//!
//! Nothing here reads a file or runs a solve. Numbers are checked for being numbers, and for
//! the ranges that need no design to judge (a refractive index above 1, a candidate count of
//! 1 to 5); what only a design can judge (a tier name, a sweep range) is judged by the
//! command.
//!
//! # Several designs
//!
//! Every command that takes a design file takes several. A line with one design is the plain
//! command; a line with several is a [`Command::Batch`] holding the plain command of each, with
//! the naming rule for their output files in `batch`.
//!
//! # Layout
//!
//! `types` holds the parsed shapes and the flag words, `values` the cursor along the words and
//! the check of one flag's value, `parsers` one parser per command, and `batch` the step that
//! turns several design files into one command each.

mod batch;
mod calibrate;
pub mod engine_refusals;
mod explore;
mod image_compare;
mod materials;
mod parsers;
mod sapphire;
mod sky;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_batch;
#[cfg(test)]
mod tests_explore;
#[cfg(test)]
mod tests_image_compare;
#[cfg(test)]
mod tests_materials;
#[cfg(test)]
mod tests_optics_tables;
#[cfg(test)]
mod tests_path_cache;
#[cfg(test)]
mod tests_render_accel;
#[cfg(test)]
mod tests_sapphire;
#[cfg(test)]
mod tests_sky;
#[cfg(test)]
mod tests_snap_meets;
mod types;
mod values;

use calibrate::parse_calibrate_precision;
use explore::parse_explore;
use image_compare::parse_image_compare;
use materials::parse_materials;
use parsers::{
    parse_census, parse_export, parse_info, parse_metrics, parse_optimize, parse_render_job,
    parse_retarget, parse_snap_meets, parse_solve, parse_sweep, parse_validate,
};
use sapphire::parse_sapphire;
#[cfg(test)]
pub use sky::SkyName;
pub use sky::SkyOptions;
#[cfg(test)]
#[cfg(feature = "adaptive-sampling")]
pub use types::AdaptiveArgs;
pub use types::{
    Anneal, Batch, CalibratePrecisionArgs, CensusArgs, Command, ExploreArgs, ExportArgs,
    ExportFormat, Exposure, ImageCompareArgs, InfoArgs, JobCommandKind, MarkdownTable, MaterialArg,
    MaterialColumn, MaterialFilter, MaterialScale, MaterialsArgs, MaterialsFormat, MetricsArgs,
    Mode, OptimizeArgs, RenderJobArgs, ReportFormat, ReportStyle, RetargetArgs, SapphireArgs,
    SnapLimit, SnapMeetsArgs, SolveArgs, SweepArgs, Topic, ValidateArgs, budget_word, family_word,
    lighting_name, preset_name,
};
#[cfg(test)]
pub use types::{CensusBuiltins, CensusOutput, FAMILY_NAMES, PathCacheArgs};

/// Parses `argv` (without the program name).
///
/// `-h` or `--help` anywhere short-circuits to the help page of the first word, even when other
/// required flags are missing.
///
/// # Errors
///
/// A sentence naming the first thing wrong with `argv`.
pub fn parse(argv: &[String]) -> Result<Command, String> {
    let Some(first) = argv.first().map(String::as_str) else {
        return Ok(Command::Help(Topic::Root));
    };
    if argv.iter().any(|a| a == "-h" || a == "--help") {
        return Ok(Command::Help(Topic::of(first)));
    }
    let rest = &argv[1..];
    match first {
        "-V" | "--version" | "version" => Ok(Command::Version),
        "--licenses" => Ok(Command::Licenses),
        "help" => Ok(Command::Help(
            rest.first().map_or(Topic::Root, |w| Topic::of(w)),
        )),
        "info" => parse_info(rest),
        "materials" => parse_materials(rest),
        "solve" => parse_solve(rest),
        "metrics" => parse_metrics(rest),
        "validate" => parse_validate(rest),
        "optimize" => parse_optimize(rest),
        "explore" => parse_explore(rest),
        "retarget" => parse_retarget(rest),
        "sweep" => parse_sweep(rest),
        "snap-meets" => parse_snap_meets(rest),
        "export" => parse_export(rest),
        "census" => parse_census(rest),
        "render" => parse_render_job(JobCommandKind::Render, rest).map(Command::Render),
        "tilt-video" => parse_render_job(JobCommandKind::TiltVideo, rest).map(Command::TiltVideo),
        "image-compare" => parse_image_compare(rest),
        "sapphire" => parse_sapphire(rest),
        // Hidden: no list of commands names it.
        "calibrate-precision" => parse_calibrate_precision(rest),
        other => Err(format!(
            "unknown command {other:?} (expected info, materials, solve, metrics, validate, \
             optimize, explore, retarget, sweep, snap-meets, export, census, render, \
             tilt-video, image-compare or sapphire; see --help)"
        )),
    }
}
