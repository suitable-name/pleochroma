//! The environment variable that once showed the figures of a second figure model is retired:
//! the program reads it no more, in a process of its own for each value.

use std::{path::PathBuf, process::Command, time::SystemTime};

use pleochroma_cli::{EXIT_USAGE, NO_UPDATE_CHECK_ENV};
use pleochroma_vault::db::sqlite::Database;
use serde_json::Value;

const VARIABLE: &str = "PLEOCHROMA_FIGURES_V1";

/// A small stone of our own: a four-fold pavilion, girdle and crown under a table.
const STONE: &str = "GemCad 5.0\n\
    g 96 0\n\
    y 4 y\n\
    I 1.76\n\
    a -43 0.65 0 n P1 24 48 72\n\
    a 90 1 0 n G1 24 48 72\n\
    a 35 0.65 0 n C1 24 48 72\n\
    a 0 0.35 n T\n";

/// The stone written to a file of this test.
struct StoneFile(PathBuf);

impl StoneFile {
    fn new(test: &str) -> Self {
        let name = format!("pleochroma-{}-{test}.asc", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, STONE).expect("the stone file can be written");
        Self(path)
    }
}

impl Drop for StoneFile {
    fn drop(&mut self) {
        // A file left behind in the temporary folder harms no later run.
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The report of `metrics` on `stone` with `flags`, in a process with the variable at `value`.
fn report(stone: &StoneFile, flags: &[&str], value: Option<&str>) -> Vec<u8> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pleochroma-cli"));
    command
        .arg("metrics")
        .arg(&stone.0)
        .args(["--ri", "1.76"])
        .args(flags)
        .env("PLEOCHROMA_NO_UPDATE_CHECK", "1");
    match value {
        Some(value) => command.env(VARIABLE, value),
        None => command.env_remove(VARIABLE),
    };
    let output = command.output().expect("the program starts");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    output.stdout
}

/// Fails when the program reads the retired variable again: with it set to `1` the report has
/// other bytes, is refused, or names another figure model.
#[test]
fn the_retired_variable_changes_nothing() {
    let stone = StoneFile::new("retired");
    for flags in [
        &["--json", "--tilt"][..],
        &["--json", "--pattern"],
        // The grid is printed into the text report only.
        &["--tilt", "--aset-grid"],
    ] {
        assert_eq!(
            report(&stone, flags, Some("1")),
            report(&stone, flags, None),
            "{flags:?}"
        );
    }
    let json: Value = serde_json::from_slice(&report(&stone, &["--json"], Some("1")))
        .expect("the report is JSON");
    assert_eq!(json["figure_model"], 2);
}

/// A process-local working directory for the retired commands' inputs and possible outputs.
struct ScratchDirectory(PathBuf);

impl ScratchDirectory {
    fn new() -> Self {
        let unique = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)
            .expect("clock is after the epoch").as_nanos();
        let name = format!("pleochroma-retired-commands-{}-{unique}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).expect("a new, isolated command directory");
        Self(path)
    }
}

impl Drop for ScratchDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_binary_rejects_both_retired_commands_before_running_them() {
    let scratch = ScratchDirectory::new();
    let library = scratch.0.join("library.sqlite");
    let path = library.to_str().expect("the scratch library path is UTF-8");
    drop(Database::new(Some(path)).expect("a valid empty test library"));

    for (word, args, artifact) in [
        ("calibrate-figures",
         &["library.sqlite", "--limits-out", "limits.csv", "--limit", "1"][..], "limits.csv"),
        ("calibrate-times",
         &["--out", "times.csv", "--repeats", "1", "--threads", "1", "--quick"][..], "times.csv"),
    ] {
        for value in [None, Some("1")] {
            let artifact = scratch.0.join(artifact);
            assert!(!artifact.try_exists().expect("read the output path"));
            let mut command = Command::new(env!("CARGO_BIN_EXE_pleochroma-cli"));
            command.current_dir(&scratch.0).arg(word).args(args).env(NO_UPDATE_CHECK_ENV, "1");
            if let Some(value) = value {
                command.env(VARIABLE, value);
            } else {
                command.env_remove(VARIABLE);
            }
            let output = command.output().expect("the CLI process starts");
            let errors = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(EXIT_USAGE), "{word}: {errors}");
            assert!(errors.starts_with(&format!("error: unknown command {word:?} (")),
                    "{word} must be rejected by the parser: {errors}");
            assert!(output.stdout.is_empty(), "{word} wrote a report");
            assert!(!artifact.try_exists().expect("read the output path"),
                    "{word} created an artifact");
        }
    }
}
