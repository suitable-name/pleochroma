//! The list behind File > Open Recent: which entries are one file, and how long it gets.
//!
//! The identity of a path is worked out from its text. The disk is not asked: the list is
//! changed on the window thread, and a listed file may be on a drive that is not connected.

use std::collections::HashSet;

/// The most entries the list holds.
pub const MAX_RECENT_NATIVE_FILES: usize = 10;

/// How the paths of a system are compared.
#[derive(Clone, Copy)]
struct PathRules {
    backslash: bool,
    ignore_case: bool,
}

/// The rules of the system the program runs on.
const HERE: PathRules = PathRules {
    backslash: cfg!(windows),
    ignore_case: cfg!(any(windows, target_os = "macos")),
};

/// The text that is equal for two spellings of one file.
///
/// `..` stays as it is: behind a link it does not mean the folder above.
fn path_key(path: &str, rules: PathRules) -> String {
    let mut text = path.to_owned();
    if rules.backslash {
        text = text.replace('/', "\\");
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            text = format!(r"\\{rest}");
        } else if let Some(rest) = text.strip_prefix(r"\\?\") {
            text = rest.to_owned();
        }
    }
    let separator = if rules.backslash { '\\' } else { '/' };
    let leading = text.chars().take_while(|&c| c == separator).count();
    // A network share begins with two separators, every other rooted path with one.
    let root = leading.min(if rules.backslash { 2 } else { 1 });
    let parts: Vec<&str> = text
        .split(separator)
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let mut key = separator.to_string().repeat(root);
    key.push_str(&parts.join(&separator.to_string()));
    if rules.ignore_case {
        key.to_lowercase()
    } else {
        key
    }
}

/// Puts `path` in front of `list`, in place of every other spelling of it.
pub(super) fn record(list: &mut Vec<String>, path: String) {
    record_with(list, path, HERE);
}

/// Removes every spelling of `path` from `list`.
pub(super) fn forget(list: &mut Vec<String>, path: &str) {
    forget_with(list, path, HERE);
}

/// `list` without blank entries and second spellings, cut to the most it holds.
#[must_use]
pub(in crate::settings) fn tidied(list: &[String]) -> Vec<String> {
    tidied_with(list, HERE)
}

fn record_with(list: &mut Vec<String>, path: String, rules: PathRules) {
    forget_with(list, &path, rules);
    list.insert(0, path);
    list.truncate(MAX_RECENT_NATIVE_FILES);
}

fn forget_with(list: &mut Vec<String>, path: &str, rules: PathRules) {
    let key = path_key(path, rules);
    list.retain(|existing| path_key(existing, rules) != key);
}

fn tidied_with(list: &[String], rules: PathRules) -> Vec<String> {
    let mut seen = HashSet::new();
    list.iter()
        .filter(|entry| !entry.trim().is_empty())
        .filter(|entry| seen.insert(path_key(entry, rules)))
        .take(MAX_RECENT_NATIVE_FILES)
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS: PathRules = PathRules {
        backslash: true,
        ignore_case: true,
    };
    const LINUX: PathRules = PathRules {
        backslash: false,
        ignore_case: false,
    };
    const MAC: PathRules = PathRules {
        backslash: false,
        ignore_case: true,
    };

    fn texts(entries: &[&str]) -> Vec<String> {
        entries.iter().map(|&entry| entry.to_owned()).collect()
    }

    fn assert_keys(rows: &[(&str, &str, bool)], rules: PathRules) {
        for &(first, second, equal) in rows {
            let same = path_key(first, rules) == path_key(second, rules);
            assert_eq!(same, equal, "{first} and {second}");
        }
    }

    #[test]
    fn one_windows_file_in_every_spelling_has_one_key() {
        assert_keys(
            &[
                (r"C:\Designs\ring.psdd", "c:/designs/RING.psdd", true),
                (r"C:\Designs\ring.psdd", r"C:\Designs\.\ring.psdd", true),
                (r"C:\Designs\ring.psdd", r"C:\Designs\\ring.psdd", true),
                (r"C:\Designs\ring.psdd", r"\\?\C:\Designs\ring.psdd", true),
                (r"\\shop\a.psdd", r"\\?\UNC\shop\a.psdd", true),
                (r"\\shop\a.psdd", "//shop/a.psdd", true),
                (r"C:\Designs\ring.psdd", r"C:\Designs\ring2.psdd", false),
                (r"C:\Designs\ring.psdd", r"D:\Designs\ring.psdd", false),
                (r"C:\Designs\ring.psdd", r"C:\Designs\x\..\ring.psdd", false),
                (r"\\shop\a.psdd", r"\shop\a.psdd", false),
                (r"C:\ÄSC.psdd", r"c:\äsc.psdd", true),
            ],
            WINDOWS,
        );
    }

    #[test]
    fn linux_paths_keep_their_case() {
        assert_keys(
            &[
                ("/a/Ring.psdd", "/a/ring.psdd", false),
                ("/a//ring.psdd", "/a/ring.psdd", true),
                ("/a/./ring.psdd", "/a/ring.psdd", true),
                (r"a\ring.psdd", "a/ring.psdd", false),
                ("/a/ring.psdd", "a/ring.psdd", false),
                ("/a/../ring.psdd", "/ring.psdd", false),
            ],
            LINUX,
        );
        assert_keys(&[("/a/Ring.psdd", "/a/ring.psdd", true)], MAC);
    }

    #[test]
    fn the_newest_spelling_replaces_the_old_one() {
        let mut list = texts(&[r"C:\a.psdd", r"C:\b.psdd"]);
        record_with(&mut list, "c:/b.psdd".to_owned(), WINDOWS);
        assert_eq!(list, ["c:/b.psdd", r"C:\a.psdd"]);

        let mut list = Vec::new();
        record_with(&mut list, r"C:\new.psdd".to_owned(), WINDOWS);
        assert_eq!(list, [r"C:\new.psdd"]);

        let mut list: Vec<String> = (0..10).map(|n| format!(r"C:\{n}.psdd")).collect();
        record_with(&mut list, r"C:\eleventh.psdd".to_owned(), WINDOWS);
        assert_eq!(list.len(), 10);
        assert_eq!(list[0], r"C:\eleventh.psdd");
        assert!(!list.contains(&r"C:\9.psdd".to_owned()));

        let mut list = texts(&[r"C:\a.psdd", r"C:\A.psdd", r"C:\b.psdd"]);
        record_with(&mut list, "c:/a.psdd".to_owned(), WINDOWS);
        assert_eq!(list, ["c:/a.psdd", r"C:\b.psdd"]);
    }

    #[test]
    fn forgetting_a_file_takes_every_spelling() {
        let mut list = texts(&[r"C:\a.psdd", "c:/A.psdd", r"C:\b.psdd"]);
        forget_with(&mut list, "C:/a.psdd", WINDOWS);
        assert_eq!(list, [r"C:\b.psdd"]);
        forget_with(&mut list, r"C:\z.psdd", WINDOWS);
        assert_eq!(list, [r"C:\b.psdd"]);
    }

    #[test]
    fn a_stored_list_is_tidied() {
        let messy = texts(&["", r"C:\a.psdd", "  ", "c:/a.psdd", r"C:\b.psdd"]);
        assert_eq!(tidied_with(&messy, WINDOWS), [r"C:\a.psdd", r"C:\b.psdd"]);
        let twelve: Vec<String> = (0..12).map(|n| format!(r"C:\{n}.psdd")).collect();
        assert_eq!(tidied_with(&twelve, WINDOWS), twelve[..10]);
        assert_eq!(tidied_with(&twelve[..10], WINDOWS), twelve[..10]);
        assert_eq!(tidied_with(&[], WINDOWS), [] as [String; 0]);
    }

    #[test]
    fn the_rules_of_this_system_are_used() {
        let folded = cfg!(any(windows, target_os = "macos"));
        let mut list = texts(&["/a/ring.psdd"]);
        record(&mut list, "/a/RING.psdd".to_owned());
        assert_eq!(list.len(), if folded { 1 } else { 2 });
        forget(&mut list, "/A/ring.psdd");
        assert_eq!(list.len(), if folded { 0 } else { 2 });
        let spelled = texts(&["/a/x", "/A/X"]);
        assert_eq!(tidied(&spelled).len(), if folded { 1 } else { 2 });
    }
}
