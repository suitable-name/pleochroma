//! Collects the user's private text and removes their paths from written reports.

use crate::harness_privacy::{owner_words_from, scrubbed};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

/// The private name fragments and the isolated profile prefix used by this harness.
#[must_use]
pub fn owner_words(own_prefix: &str) -> Vec<String> {
    let names = ["USERNAME", "USER", "LOGNAME"].map(|variable| env::var(variable).ok());
    owner_words_from(&names, own_prefix)
}

/// Reads the owner's home and temporary folders before the harness installs its profile.
#[must_use]
pub fn owner_homes() -> Vec<PathBuf> {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let home = env::var_os(variable).filter(|path| !path.is_empty()).map(PathBuf::from);
    home.into_iter().chain([env::temp_dir()]).collect()
}

/// Rewrites the reports on disk with the owner's folder names removed.
///
/// # Errors
///
/// Lists reports that exist but could not be read or written.
pub fn scrub_report(dir: &Path, homes: &[PathBuf]) -> Result<(), String> {
    let problems: Vec<_> = ["report.md", "report.json"].into_iter()
        .filter_map(|name| scrub_report_file(dir, name, homes).err())
        .collect();
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join(" | "))
    }
}

fn scrub_report_file(dir: &Path, name: &str, homes: &[PathBuf]) -> Result<(), String> {
    let path = dir.join(name);
    let source = match fs::read_to_string(&path) {
        Ok(source) => source,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("cannot read {name}: {error}")),
    };
    fs::write(&path, scrubbed(&source, homes)).map_err(|error| format!("cannot write {name}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_cleaned_on_disk_or_the_run_fails() {
        let home = PathBuf::from(r"C:\Users\Name");
        let markdown = r"Saved to C:\Users\Name\a.png";
        let json = serde_json::to_string(markdown).expect("encode a report");
        for (make_md, make_json, broken) in [
            (true, true, false), (true, false, false), (false, false, false), (false, true, true),
        ] {
            let dir = tempfile::tempdir().expect("create a report folder");
            let md = dir.path().join("report.md");
            let json_path = dir.path().join("report.json");
            if make_md {
                fs::write(&md, markdown).expect("write fixture report.md");
            }
            if make_json {
                fs::write(&json_path, &json).expect("write fixture report.json");
            }
            if broken {
                fs::create_dir(&md).expect("put a directory in place of report.md");
            }
            let cleaned = scrub_report(dir.path(), std::slice::from_ref(&home));
            if broken {
                assert!(cleaned.is_err_and(|why| why.contains("report.md")));
            } else {
                assert_eq!(cleaned, Ok(()));
            }
            if make_md {
                assert_eq!(fs::read_to_string(&md).expect("read cleaned markdown"), r"Saved to <home>\a.png");
            } else if !broken {
                assert!(!md.exists());
            }
            if make_json {
                let text = fs::read_to_string(&json_path).expect("read cleaned JSON");
                assert!(!text.contains("Name"));
                assert_eq!(serde_json::from_str::<String>(&text).expect("parse cleaned JSON"), r"Saved to <home>\a.png");
            } else {
                assert!(!json_path.exists());
            }
        }
    }
}
