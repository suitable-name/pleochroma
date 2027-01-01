//! The crash log, and where the program's log files lie.

use std::{
    fs::OpenOptions,
    io::Write as _,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use pleochroma_cut_core::rough_plan::saved::naming::civil_from_unix_seconds;

/// The file name of the crash log.
const FILE_NAME: &str = "pleochroma-cut-panic.log";

/// One entry: when, which version, what happened.
fn entry(at_unix_seconds: i64, what: &str) -> String {
    let (year, month, day, hour, minute, second) = civil_from_unix_seconds(at_unix_seconds);
    format!(
        "---\n{year}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC, \
         Pleochroma Cut {}\n{what}\n",
        env!("CARGO_PKG_VERSION")
    )
}

/// Appends an entry stamped now and returns the file that took it.
///
/// Runs inside the panic hook, so nothing here panics. A clock before 1970 counts as 0.
pub fn append(what: &str) -> Option<PathBuf> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(0));
    append_to(places(FILE_NAME), &entry(now, what))
}

/// Appends `text` to the first of `places` that takes it, and returns that file.
fn append_to(mut places: impl Iterator<Item = PathBuf>, text: &str) -> Option<PathBuf> {
    places.find(|path| {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut file| file.write_all(text.as_bytes()))
            .is_ok()
    })
}

/// Where a log file named `file_name` may lie: beside the program first, where a user finds
/// it, then the temp folder, for an install location that is not writable.
pub fn places(file_name: &str) -> impl Iterator<Item = PathBuf> {
    let beside_exe = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(file_name)));
    [beside_exe, Some(std::env::temp_dir().join(file_name))]
        .into_iter()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::{append_to, entry, places};

    #[test]
    fn an_entry_names_its_time_and_version() {
        assert_eq!(
            entry(1_709_618_828, "thread: x"),
            format!(
                "---\n2024-03-05 06:07:08 UTC, Pleochroma Cut {}\nthread: x\n",
                env!("CARGO_PKG_VERSION")
            )
        );
        assert!(entry(0, "y").starts_with("---\n1970-01-01 00:00:00 UTC, Pleochroma Cut "));
    }

    #[test]
    fn an_entry_goes_to_the_first_place_that_takes_it() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("missing").join("a.log");
        let good = dir.path().join("b.log");
        for text in ["one\n", "two\n"] {
            assert_eq!(
                append_to([bad.clone(), good.clone()].into_iter(), text),
                Some(good.clone())
            );
        }
        assert_eq!(std::fs::read_to_string(&good).unwrap(), "one\ntwo\n");
        assert_eq!(append_to([bad].into_iter(), "x"), None);
        assert_eq!(append_to(std::iter::empty(), "x"), None);
        assert!(!dir.path().join("missing").exists());
    }

    #[test]
    fn the_logs_lie_beside_the_program_or_in_the_temporary_folder() {
        let exe = std::env::current_exe().unwrap();
        assert_eq!(
            places("x.log").collect::<Vec<_>>(),
            vec![
                exe.parent().unwrap().join("x.log"),
                std::env::temp_dir().join("x.log"),
            ]
        );
    }
}
