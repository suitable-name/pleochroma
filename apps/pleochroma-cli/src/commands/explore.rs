//! `explore`: Design Paths from a script. It looks for different, cuttable ways to continue a
//! design and prints what it found, as the editor's Paths mode does.
//!
//! The run is the mode's own: `explore_design_with` senses the design, tries the structural moves,
//! gates every candidate, scores the rest and returns up to ten paths chosen to differ. The CLI
//! formats that result itself (the editor's view module is not used) and always scores on this
//! computer, under the grading tray; it renders no pictures and takes no `--lighting`.
//!
//! The report names what the run rated on: the tilt rows sit under the heading "Rated tilt, to
//! ±30°" (or ±90° with `--rate-tilt 90`), and the JSON and CSV carry `tilt_rating_range_deg`, the
//! model versions of the run and of the pattern, so a golden file can pin them. There is no
//! `--tilt-range`: the displayed tilt average of a path is `metrics --tilt-range` on the design
//! `--write-designs` wrote.
//!
//! `--out FILE` is the report file. `--write-designs DIR` writes each path as a `.psdd` file named
//! `<design>_path<NN>_<move>.psdd`, never over the input. The progress of the run (the stage
//! lines of the editor's progress bar) goes to standard error unless `--quiet` is given.

mod facts;
mod figures;
mod json;
mod labels;
#[cfg(test)]
mod tests;
mod text;

use super::{deliver, open};
use crate::{
    args::{ExploreArgs, ReportFormat, family_word},
    load::Loaded,
    materials::{Catalogue, resolve_scoring},
    outcome::{CliError, CommandResult},
    stone::analyze,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Design,
    explore::{
        ExploreConfig, ExploreHooks, ExploreOptions, ExploreProgress, ExploreResult, ExploreStage,
        MoveFamily, explore_design_with,
    },
};
use pleochroma_editor::solve_policy::design_to_gpu_planes_from_solved;
use pleochroma_formats::native::design::DESIGN_EXTENSION;
use std::{io::Write, path::PathBuf, sync::mpsc};

/// Everything the three report formats print.
struct Run<'a> {
    /// The design's display name.
    name: &'a str,
    /// The design file's own name.
    file: &'a str,
    /// The material as a report says it.
    material: &'a str,
    /// The command line.
    args: &'a ExploreArgs,
    /// The request the run was made with.
    config: ExploreConfig,
    /// What the run returned.
    result: &'a ExploreResult,
    /// What the reader noted, and the assumptions of the run.
    notes: Vec<String>,
    /// The design files `--write-designs` wrote, as text.
    written: Vec<String>,
}

/// The request `args` asks for: the run size and its depth, the seed, the path count and the rating
/// range, under the grading tray.
const fn config_for(args: &ExploreArgs) -> ExploreConfig {
    let budget = match args.steps {
        Some(steps) => args.budget.budget().with_steps(steps),
        None => args.budget.budget(),
    };
    ExploreConfig::new(args.seed, budget)
        .with_max_paths(args.paths)
        .with_tilt_rating_range(args.rate_tilt_deg)
}

/// What the last progress line said: the step, the stage, the move type (refining only) and whether
/// the stage was done.
type LineKey = (usize, ExploreStage, Option<MoveFamily>, bool);

/// The progress lines of a run: one when a stage (or, while refining, a move type) starts and one
/// when it is done, never one per step. A run of several steps prefixes each line with its step.
#[derive(Debug, Default)]
struct ProgressLines {
    /// The last line's key.
    last: Option<LineKey>,
}

impl ProgressLines {
    /// The line for `step`, or `None` when the last line said the same.
    fn line(&mut self, step: ExploreProgress) -> Option<String> {
        let family = if step.stage == ExploreStage::Refining {
            step.family
        } else {
            None
        };
        let key = (step.step, step.stage, family, step.done >= step.total);
        if self.last == Some(key) {
            return None;
        }
        self.last = Some(key);
        let (done, total) = (step.done, step.total);
        let text = match step.stage {
            ExploreStage::Sensing => "Looking at your design".to_string(),
            ExploreStage::Trying => format!("Trying moves: {done} of {total}"),
            ExploreStage::Refining => family.map_or_else(
                || format!("Refining {done} of {total}"),
                |known| {
                    format!(
                        "Refining {done} of {total}: {}",
                        labels::family_label(known)
                    )
                },
            ),
            ExploreStage::Scoring => format!("Scoring {done} of {total}"),
            ExploreStage::Choosing => "Choosing paths".to_string(),
        };
        if step.steps > 1 {
            Some(format!(
                "explore: step {}/{}: {text}",
                step.step, step.steps
            ))
        } else {
            Some(format!("explore: {text}"))
        }
    }
}

/// Runs the search on its own thread and writes its stage lines to `progress` as they come (none
/// when `quiet`).
///
/// # Errors
///
/// [`CliError::design`] when the search thread stopped by a panic.
fn search(
    design: &Design,
    material: &GemMaterial,
    config: &ExploreConfig,
    options: &ExploreOptions,
    progress: &mut dyn Write,
    quiet: bool,
) -> Result<ExploreResult, CliError> {
    let (sender, receiver) = mpsc::channel::<ExploreProgress>();
    let finished = std::thread::scope(|scope| {
        let worker = scope.spawn(move || {
            let report = move |step: ExploreProgress| {
                let _ = sender.send(step);
            };
            let silent = ExploreHooks::none();
            let hooks = ExploreHooks {
                cancel: silent.cancel,
                on_progress: &report,
                on_base: silent.on_base,
            };
            explore_design_with(design, material, config, options, &[], &hooks)
        });
        let mut lines = ProgressLines::default();
        for step in &receiver {
            if let Some(line) = lines.line(step).filter(|_| !quiet) {
                let _ = writeln!(progress, "{line}");
            }
        }
        worker.join()
    });
    finished.map_err(|_| CliError::design("the exploration stopped unexpectedly"))
}

/// The design files `--write-designs` asks for: one per path, named after the input design, the
/// path's number and its move type, with the text of the file. The name always differs from the
/// input's, so the input is never written over.
///
/// # Errors
///
/// [`CliError::design`] when a path cannot be written as a design file.
fn path_files(
    loaded: &Loaded,
    catalogue: &Catalogue,
    args: &ExploreArgs,
    result: &ExploreResult,
) -> Result<Vec<(PathBuf, String)>, CliError> {
    let Some(folder) = &args.write_designs else {
        return Ok(Vec::new());
    };
    let stem = args.design.file_stem().map_or_else(
        || "design".to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let mut files = Vec::new();
    for (position, path) in result.paths.iter().enumerate() {
        let name = format!(
            "{stem}_path{:02}_{}.{DESIGN_EXTENSION}",
            position + 1,
            family_word(path.family)
        );
        files.push((
            folder.join(name),
            loaded.design_text(&path.design, catalogue)?,
        ));
    }
    Ok(files)
}

/// Runs `explore` on an opened design.
///
/// # Errors
///
/// [`CliError`] when the material cannot be found, the design is not a usable stone, the search
/// stops by a panic or a path cannot be written as a design file.
fn execute(
    loaded: &Loaded,
    catalogue: &Catalogue,
    args: &ExploreArgs,
    progress: &mut dyn Write,
) -> CommandResult {
    let design = &loaded.design;
    let scoring = resolve_scoring(design, catalogue, args.material.as_ref())?;
    let analysis = analyze(design);
    let solved = analysis.require_stone(design)?;
    // The material is sized by the girdle diameter as Optimize sizes it, so the figures match the
    // live render.
    let planes = design_to_gpu_planes_from_solved(design, solved);
    let material = scoring.sized_gem(design, &planes);
    let config = config_for(args);
    let result = search(
        design,
        &material,
        &config,
        &args.options,
        progress,
        args.quiet,
    )?;
    let files = path_files(loaded, catalogue, args, &result)?;
    let mut notes = loaded.notes.clone();
    notes.extend(scoring.note.clone());
    if args.material.is_some() && !files.is_empty() {
        notes.push("the written designs keep the design's own material".to_string());
    }
    let run = Run {
        name: &loaded.name,
        file: &loaded.file_name,
        material: &scoring.label,
        args,
        config,
        result: &result,
        notes,
        written: files
            .iter()
            .map(|(path, _)| path.to_string_lossy().into_owned())
            .collect(),
    };
    let report = match args.format {
        ReportFormat::Text => text::report(&run),
        ReportFormat::Json => json::report(&run),
        ReportFormat::Csv => json::csv(&run),
    };
    let mut outcome = deliver(report, args.out.as_deref());
    for (path, file_text) in files {
        outcome = outcome.with_file(path, file_text);
    }
    if matches!(args.format, ReportFormat::Csv) {
        for note in &run.notes {
            outcome = outcome.with_note(&format!("note: {note}"));
        }
    }
    Ok(outcome)
}

/// Runs `explore`, writing one line per stage of the run to `progress` unless it is quiet.
///
/// # Errors
///
/// [`CliError`] when the design cannot be opened, the material is unknown, the design is not a
/// usable stone, the `--write-designs` folder does not exist, or a path cannot be written.
pub fn run_streaming(args: &ExploreArgs, progress: &mut dyn Write) -> CommandResult {
    let (loaded, catalogue) = open(&args.design, args.db.as_deref())?;
    if let Some(folder) = &args.write_designs
        && !folder.is_dir()
    {
        return Err(CliError::io(format!(
            "--write-designs {} is not an existing folder",
            folder.display()
        )));
    }
    execute(&loaded, &catalogue, args, progress)
}

/// Runs `explore`, printing no progress.
///
/// # Errors
///
/// As [`run_streaming`].
pub fn run(args: &ExploreArgs) -> CommandResult {
    run_streaming(args, &mut std::io::sink())
}
