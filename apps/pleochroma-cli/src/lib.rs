//! `pleochroma-cli`: the Pleochroma engines from a script, without the editor.
//!
//! The binary is a thin shell around this library: [`run`] takes the command line (without the
//! program name), runs the command and writes the files it asks for, and hands back an
//! [`Outcome`] with the text for standard output and standard error and the exit code.
//! [`run_command_line`] is the same without writing those files, which is what the tests use.
//! The two render commands (`render`, `tilt-video`) are the exception: they write their pictures
//! themselves and stream progress while they run.
//!
//! # Commands
//!
//! | Command | What it does |
//! |---|---|
//! | `info` | name, gear, symmetry, tiers and material of a design, with the material's gem data |
//! | `materials` | the Material Reference table, or the optics, colors and gem data of one material |
//! | `solve` | solve the design, report closure and warnings, optionally save it |
//! | `metrics` | optical and geometric figures, as text, JSON or CSV |
//! | `validate` | manufacturability warnings and the overall verdict (exit 4 on Problem) |
//! | `optimize` | search the free tier angles, as the Optimize tab does |
//! | `explore` | Design Paths: different, cuttable ways to continue a design, as text, JSON or CSV |
//! | `retarget` | new angles for another material, through the dialog's engine and gate |
//! | `sweep` | one tier's angle over a range, every angle scored |
//! | `snap-meets` | snap floating tiers onto the stone (exit 4 on floats or cut-away facets) |
//! | `export` | `.asc`, `.psdd`, `.gcs` or the cutting sheet as HTML or PDF |
//! | `census` | read-only measurement of the meet-preserving gate over many designs |
//! | `render` | render a still picture from a render job file (`*.job.json`) |
//! | `tilt-video` | render a tilt performance video from a job file; resumes from its frames |
//! | `image-compare` | compare two `PLRAW1` renders as a viewer sees them (CIEDE2000, glints) |
//!
//! Designs open from `.psdd`, `.asc`, `.gem` and `.gcs` files.
//! Custom materials come from a design library given with `--db`, opened read-only. Render job
//! files are written by the desktop app's render queue. See each command's `--help`.
//!
//! # Several designs
//!
//! Every command that takes a design, but `explore`, takes several. Each runs as the command would alone, and
//! the results are put together as one [`Outcome`]: the reports under `==> FILE <==` lines, the
//! files of the designs that worked (`--out-dir DIR` names one for each design after its stem;
//! `--out FILE` is refused with several), and the exit code of the first design that failed.
//! One design is the plain command, byte for byte. `explore` takes one design.
//!
//! # Exit codes
//!
//! | Code | Meaning |
//! |---|---|
//! | 0 | success |
//! | 1 | the command line is wrong |
//! | 2 | the design cannot be used, or a result was refused |
//! | 3 | a file could not be read or written |
//! | 4 | `validate`: verdict Problem; `snap-meets`: a tier has no meet point or facets are cut |
//! | 5 | `render`, `tilt-video`: the render failed or was stopped |
//!
//! For `render` and `tilt-video`, code 2 means the job file cannot be used and code 3 that a
//! file cannot be read or written.
//!
//! # Determinism
//!
//! The same command on the same files prints the same bytes: numbers have a fixed number of
//! decimals, lists a fixed order, and nothing reads the clock or mints an id. Only the thread
//! count of a sweep depends on the machine: it sizes its worker pool from the processor count,
//! but each row is a pure function of its angle and the rows come back in angle order.
//!
//! `render` and `tilt-video` keep standard output deterministic (one line, the path written),
//! while they print progress and an estimated time left to standard error.

mod args;
mod commands;
mod format;
mod help;
mod licenses;
mod load;
mod materials;
mod outcome;
pub mod radv_workaround;
pub mod raw_image;
mod stone;
#[cfg(test)]
mod testing;
mod update;

pub use update::{NO_UPDATE_CHECK_ENV, NO_UPDATE_CHECK_FLAG, take_update_check};

pub use outcome::{
    EXIT_DESIGN, EXIT_IO, EXIT_OK, EXIT_PROBLEM, EXIT_RENDER, EXIT_USAGE, OutFile, Outcome,
};

use outcome::CliError;
use std::{fmt::Write as _, io::IsTerminal as _};

/// Parses and runs the command line, streaming the progress of `render` and `tilt-video`
/// to `progress`. Every other command writes nothing to it.
///
/// The flag is `true` for a command line with several designs: its files are written even when
/// the exit code is not a success, because one design that failed leaves the files of the
/// others standing.
fn execute(args: &[String], progress: &mut dyn std::io::Write, terminal: bool) -> (Outcome, bool) {
    let command = match args::parse(args) {
        Ok(command) => command,
        Err(message) => {
            let mut outcome = Outcome::failure(&CliError::usage(message));
            outcome.stderr.push_str("try: pleochroma-cli --help\n");
            return (outcome, false);
        }
    };
    let several = matches!(command, args::Command::Batch(_));
    let outcome = commands::dispatch_streaming(&command, progress, terminal)
        .unwrap_or_else(|error| Outcome::failure(&error));
    (outcome, several)
}

/// Runs the command line `args` (the words after the program name) without writing any file
/// of its own, except for `render` and `tilt-video`, which write their pictures and frames
/// themselves.
///
/// The files the command wants written are in [`Outcome::files`]; [`run`] writes them and
/// emits any [`OutFile::write_note`] after the write succeeds.
/// The progress of `render` and `tilt-video` (never a terminal here) is put in front of
/// [`Outcome::stderr`], so a caller sees everything the command printed.
#[must_use]
pub fn run_command_line(args: &[String]) -> Outcome {
    let mut buffer: Vec<u8> = Vec::new();
    let (mut outcome, _) = execute(args, &mut buffer, false);
    if !buffer.is_empty() {
        outcome
            .stderr
            .insert_str(0, &String::from_utf8_lossy(&buffer));
    }
    outcome
}

/// Runs the command line `args` (the words after the program name) and writes the files the
/// command asks for.
///
/// Files are written only when the command succeeded (exit code 0), or when it succeeded in
/// finding something left to do (exit code 4: a `validate` Problem, or `snap-meets` leaving a
/// tier with no meet point or cutting facets away): a command that refuses its result never
/// leaves a file behind. With several designs each design is its own command: the files of the
/// ones that worked are written even when another failed, and the run ends with the failure's
/// exit code. A file that cannot be written ends the run with exit code 3 (the other files are
/// still written). Each file that was written is noted on standard error.
///
/// `render` and `tilt-video` write their pictures themselves and stream their progress to
/// standard error while they run (one rewritten line when it is a terminal): that part is
/// already out when this returns, and [`Outcome::stderr`] holds only the rest (notes, the
/// error line), which the caller prints.
#[must_use]
pub fn run(args: &[String]) -> Outcome {
    let mut stderr = std::io::stderr();
    let terminal = stderr.is_terminal();
    let (mut outcome, several) = execute(args, &mut stderr, terminal);
    if !several && outcome.exit != EXIT_OK && outcome.exit != EXIT_PROBLEM {
        return outcome;
    }
    let mut unwritten = false;
    for file in &outcome.files {
        match std::fs::write(&file.path, file.contents()) {
            Ok(()) => {
                let _ = writeln!(outcome.stderr, "wrote {}", file.path.display());
                if let Some(note) = &file.write_note {
                    let _ = writeln!(outcome.stderr, "{note}");
                }
            }
            Err(error) => {
                let _ = writeln!(
                    outcome.stderr,
                    "error: cannot write {}: {error}",
                    file.path.display()
                );
                unwritten = true;
            }
        }
    }
    if unwritten {
        outcome.exit = EXIT_IO;
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(ToString::to_string).collect()
    }

    #[test]
    fn no_arguments_print_the_command_list() {
        let outcome = run_command_line(&[]);
        assert_eq!(outcome.exit, EXIT_OK);
        assert!(outcome.stdout.contains("info"), "{}", outcome.stdout);
        assert_eq!(outcome.stderr, "");
    }

    #[test]
    fn a_command_line_mistake_is_exit_1_with_a_hint() {
        let outcome = run_command_line(&words("frobnicate x.asc"));
        assert_eq!(outcome.exit, EXIT_USAGE);
        assert_eq!(outcome.stdout, "");
        assert!(
            outcome.stderr.starts_with("error: unknown command"),
            "{}",
            outcome.stderr
        );
        assert!(
            outcome.stderr.ends_with("try: pleochroma-cli --help\n"),
            "{}",
            outcome.stderr
        );
    }

    #[test]
    fn help_and_version_are_exit_0() {
        for line in ["--help", "info --help", "help retarget", "--version"] {
            let outcome = run_command_line(&words(line));
            assert_eq!(outcome.exit, EXIT_OK, "{line}");
            assert!(!outcome.stdout.is_empty(), "{line}");
        }
    }

    /// `--licenses` prints the program's license and the font license, exits 0 and is on the
    /// help page.
    #[test]
    fn licenses_prints_the_program_and_the_font_license() {
        let outcome = run_command_line(&words("--licenses"));
        assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
        assert!(outcome.stdout.contains("MIT License"), "{}", outcome.stdout);
        assert!(outcome.stdout.contains("Noto Sans"), "{}", outcome.stdout);
        assert!(
            outcome.stdout.contains("SIL OPEN FONT LICENSE Version 1.1"),
            "{}",
            outcome.stdout
        );
        assert_eq!(outcome.stderr, "");
        let help = run_command_line(&words("--help"));
        assert!(help.stdout.contains("--licenses"), "{}", help.stdout);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_exit_3() {
        let outcome = run_command_line(&words("info no-such-folder/no-such-file.psdd"));
        assert_eq!(outcome.exit, EXIT_IO, "{}", outcome.stderr);
        assert!(
            outcome.stderr.starts_with("error: cannot read"),
            "{}",
            outcome.stderr
        );
    }

    #[test]
    fn run_writes_the_files_and_says_so() {
        let input = testing::write_design("lib-run.psdd", &testing::template());
        let target = testing::temp_path("lib-run-out.psdd");
        let _ = std::fs::remove_file(&target);
        let outcome = run(&[
            "solve".to_string(),
            input,
            "--out".to_string(),
            target.to_string_lossy().into_owned(),
        ]);
        assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
        assert!(target.is_file(), "the file is on disk");
        assert!(outcome.stderr.contains("wrote "), "{}", outcome.stderr);
        let text = std::fs::read_to_string(&target).expect("readable");
        assert_ne!(text, "");
    }

    #[test]
    fn run_ends_with_exit_3_when_a_file_cannot_be_written() {
        let input = testing::write_design("lib-run-bad.psdd", &testing::template());
        let target = testing::temp_path("no-such-folder").join("out.psdd");
        let outcome = run(&[
            "solve".to_string(),
            input,
            "--out".to_string(),
            target.to_string_lossy().into_owned(),
        ]);
        assert_eq!(outcome.exit, EXIT_IO, "{}", outcome.stderr);
        assert!(
            outcome.stderr.contains("error: cannot write"),
            "{}",
            outcome.stderr
        );
    }

    /// With several designs one that fails does not take the others' files with it, and the
    /// run still ends with the failure's exit code.
    #[test]
    fn run_with_several_designs_writes_the_ones_that_worked() {
        let good = testing::write_design("lib-many-good.psdd", &testing::template());
        let missing = testing::temp_path("lib-many-missing.psdd");
        let folder = testing::temp_path("lib-many-out");
        let _ = std::fs::create_dir_all(&folder);
        let written = folder.join("lib-many-good.psdd");
        let _ = std::fs::remove_file(&written);
        let outcome = run(&[
            "solve".to_string(),
            good,
            missing.to_string_lossy().into_owned(),
            "--out-dir".to_string(),
            folder.to_string_lossy().into_owned(),
        ]);
        assert_eq!(outcome.exit, EXIT_IO, "{}", outcome.stderr);
        assert!(written.is_file(), "the good design is saved");
        assert!(outcome.stderr.contains("wrote "), "{}", outcome.stderr);
        assert!(
            outcome
                .stderr
                .contains("error: 1 of 2 design files failed\n"),
            "{}",
            outcome.stderr
        );
    }

    /// One failing write does not stop the other files, and ends the run with exit code 3.
    #[test]
    fn run_keeps_writing_after_one_file_cannot_be_written() {
        let a = testing::write_design("lib-many-a.psdd", &testing::template());
        let b = testing::write_design("lib-many-b.psdd", &testing::template());
        let folder = testing::temp_path("lib-many-out-two");
        let _ = std::fs::create_dir_all(&folder);
        // A folder where the first file should go: it cannot be written, the second can.
        let _ = std::fs::create_dir_all(folder.join("lib-many-a.psdd"));
        let second = folder.join("lib-many-b.psdd");
        let _ = std::fs::remove_file(&second);
        let outcome = run(&[
            "solve".to_string(),
            a,
            b,
            "--out-dir".to_string(),
            folder.to_string_lossy().into_owned(),
        ]);
        assert_eq!(outcome.exit, EXIT_IO, "{}", outcome.stderr);
        assert!(
            outcome.stderr.contains("error: cannot write"),
            "{}",
            outcome.stderr
        );
        assert!(second.is_file(), "the second file is still written");
    }

    #[test]
    fn a_refused_command_leaves_no_file_behind() {
        let target = testing::temp_path("lib-refused.psdd");
        let _ = std::fs::remove_file(&target);
        let outcome = run(&[
            "solve".to_string(),
            "no-such-file.psdd".to_string(),
            "--out".to_string(),
            target.to_string_lossy().into_owned(),
        ]);
        assert_eq!(outcome.exit, EXIT_IO);
        assert!(!target.exists());
    }
}
