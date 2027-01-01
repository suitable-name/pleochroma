//! Whether Load Selected and Save of the File menu changed what they say, and how a check reads
//! a file the app writes.

use std::path::Path;

/// The text of the file at `path`, empty when no file exists there.
///
/// # Errors
///
/// The text of the error when the path exists but cannot be read as UTF-8 text, so that an
/// unreadable file does not count as an empty one.
pub fn read_text(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error.to_string()),
    }
}

/// The open design at one moment: unsaved, its dump, its title and the selected library entry.
#[derive(Clone, Copy, Debug)]
pub struct OpenDesign<'a> {
    /// Whether it has unsaved changes.
    pub dirty: bool,
    /// Its whole content as text.
    pub dump: Option<&'a str>,
    /// Its title.
    pub title: &'a str,
    /// The selected library entry.
    pub selected: i32,
}

/// Why `now` is not the stored design again; `None` when it is.
#[must_use]
pub fn load_problem(now: &OpenDesign<'_>, stored: &OpenDesign<'_>) -> Option<String> {
    if now.dirty {
        Some("the design still has unsaved changes".to_owned())
    } else if now.dump.is_none() || now.dump != stored.dump {
        Some("the design is not the stored one".to_owned())
    } else if now.title != stored.title {
        Some(format!(
            "the open design is {:?}, not {:?}",
            now.title, stored.title
        ))
    } else if now.selected != stored.selected {
        Some(format!(
            "entry {} is selected, not {}",
            now.selected, stored.selected
        ))
    } else {
        None
    }
}

/// What Save left behind.
#[derive(Clone, Copy, Debug)]
pub struct SavedNow<'a> {
    /// The last saved path the app shows.
    pub path: &'a str,
    /// The length of the file at the wanted path, 0 when it is missing.
    pub bytes: u64,
    /// Whether the design still has unsaved changes.
    pub dirty: bool,
}

/// Why Save did not write the design to `wanted`; `None` when it did.
#[must_use]
pub fn save_problem(now: &SavedNow<'_>, wanted: &str) -> Option<String> {
    if now.path != wanted {
        Some(format!(
            "the last saved path is {:?}, not {wanted:?}",
            now.path
        ))
    } else if now.bytes == 0 {
        Some("the saved file is empty or missing".to_owned())
    } else if now.dirty {
        Some("the design still has unsaved changes".to_owned())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unreadable_settings_file_is_not_an_empty_one() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let written = folder.path().join("settings.toml");
        std::fs::write(&written, "key = \"on\"").expect("a written file");
        assert_eq!(read_text(&written), Ok("key = \"on\"".to_owned()));
        assert_eq!(
            read_text(&folder.path().join("missing.toml")),
            Ok(String::new())
        );
        let of_folder = read_text(folder.path());
        assert!(
            of_folder.as_ref().is_err_and(|why| !why.is_empty()),
            "{of_folder:?}"
        );
        let binary = folder.path().join("binary.toml");
        std::fs::write(&binary, [0xff_u8, 0xfe]).expect("a written file");
        let of_binary = read_text(&binary);
        assert!(of_binary.is_err(), "{of_binary:?}");
    }

    #[test]
    fn a_load_that_did_nothing_is_told() {
        let stored = OpenDesign {
            dirty: false,
            dump: Some("a"),
            title: "Oval",
            selected: 7,
        };
        for (now, expected) in [
            (stored, None),
            (
                OpenDesign {
                    dirty: true,
                    dump: Some("b"),
                    ..stored
                },
                Some("the design still has unsaved changes"),
            ),
            (
                OpenDesign {
                    dump: Some("b"),
                    ..stored
                },
                Some("the design is not the stored one"),
            ),
            (
                OpenDesign {
                    dump: None,
                    ..stored
                },
                Some("the design is not the stored one"),
            ),
            (
                OpenDesign {
                    title: "Round",
                    ..stored
                },
                Some("the open design is \"Round\", not \"Oval\""),
            ),
            (
                OpenDesign {
                    selected: 3,
                    ..stored
                },
                Some("entry 3 is selected, not 7"),
            ),
        ] {
            assert_eq!(load_problem(&now, &stored).as_deref(), expected, "{now:?}");
        }
    }

    #[test]
    fn a_save_that_wrote_nothing_is_told() {
        const WANTED: &str = "/p/harness_file_menu.psdd";
        for (path, bytes, dirty, expected) in [
            (WANTED, 900, false, None),
            (
                "",
                0,
                true,
                Some("the last saved path is \"\", not \"/p/harness_file_menu.psdd\""),
            ),
            (WANTED, 0, false, Some("the saved file is empty or missing")),
            (WANTED, 1, true, Some("the design still has unsaved changes")),
        ] {
            let now = SavedNow { path, bytes, dirty };
            assert_eq!(save_problem(&now, WANTED).as_deref(), expected, "{now:?}");
        }
    }
}
