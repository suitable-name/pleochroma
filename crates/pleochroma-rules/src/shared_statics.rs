//! Process-wide statics whose declared type contains a lock or an atomic.
//!
//! A lock or an atomic inside a struct of our own is not seen; the scan reads the
//! type at the `static` and no other.

use std::{collections::BTreeSet, fs, io, ops::Range, path::Path};

use crate::{
    lexer::is_word_byte,
    production_part,
    thread_locals::{
        ThreadLocalRow, invocation_ranges, list_problems, static_head, unclosed_invocation_body,
        walk,
    },
};

/// Ranges of a file where a declaration belongs to one of the local macros.
fn local_bodies(code: &str) -> Vec<Range<usize>> {
    let mut bodies = Vec::new();
    for name in ["thread_local", "window_local"] {
        let ranges = invocation_ranges(code, name);
        if ranges.iter().any(Option::is_none) {
            bodies.extend(unclosed_invocation_body(code, name));
        }
        bodies.extend(ranges.into_iter().flatten());
    }
    bodies
}

/// Whether a word of the declared type names a lock or an atomic.
fn shared_type(type_text: &str) -> bool {
    type_text
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .any(|word| {
            matches!(word, "Mutex" | "RwLock" | "OnceLock" | "LazyLock")
                || word.starts_with("Atomic")
        })
}

/// Every process-wide static whose declared type names a lock or an atomic.
#[must_use]
pub fn scan_shared_statics_text(rel: &str, text: &str) -> Vec<(String, String)> {
    let code = production_part(text);
    let bodies = local_bodies(&code);
    let bytes = code.as_bytes();
    code.match_indices("static")
        .filter_map(|(at, _)| {
            if at > 0 && (bytes[at - 1] == b'\'' || is_word_byte(bytes[at - 1])) {
                return None;
            }
            if bodies.iter().any(|body| body.contains(&at)) {
                return None;
            }
            let (name, start) = static_head(&code, at)?;
            let end = start + code[start..].find(['=', ';'])?;
            (bytes[end] == b'=' && shared_type(&code[start..end]))
                .then(|| (rel.to_owned(), name.to_owned()))
        })
        .collect()
}

/// Reads Rust files below `roots`, skipping the relative path prefixes in `skip`.
///
/// Returns the number of files read and their (relative path, static name) sites.
///
/// # Errors
///
/// Fails when a root or a file cannot be read, or a file is not UTF-8.
pub fn scan_shared_statics(
    crate_dir: &Path,
    roots: &[&str],
    skip: &[&str],
) -> io::Result<(usize, BTreeSet<(String, String)>)> {
    let mut files = Vec::new();
    for root in roots {
        walk(&crate_dir.join(root), &mut files)?;
    }
    let mut file_count = 0;
    let mut sites = BTreeSet::new();
    for path in files {
        let rel = path.strip_prefix(crate_dir).unwrap_or(&path);
        let rel = rel.to_string_lossy().replace('\\', "/");
        if skip.iter().any(|&prefix| rel.starts_with(prefix)) {
            continue;
        }
        let text = fs::read_to_string(path)?;
        file_count += 1;
        sites.extend(scan_shared_statics_text(&rel, &text));
    }
    Ok((file_count, sites))
}

/// Checks that every shared static has one reason and every listed static exists.
///
/// # Panics
///
/// Panics if the scan cannot read its inputs, falls below a floor, or differs from
/// the allow list.
pub fn assert_shared_statics_listed(
    crate_dir: &Path,
    roots: &[&str],
    skip: &[&str],
    allowed: &[ThreadLocalRow],
    min_files: usize,
    min_sites: usize,
) {
    let (files, sites) = scan_shared_statics(crate_dir, roots, skip)
        .unwrap_or_else(|error| panic!("shared-static scan cannot read {}: {error}", crate_dir.display()));
    let unlisted = "shared statics without a row (the state of a window is a `window_local!`; \
                    a counter, a setting or a table of the process needs its reason):";
    if let Some(problem) = list_problems(unlisted, files, &sites, allowed, min_files, min_sites) {
        panic!("{problem}");
    }
}

#[cfg(test)]
mod tests {
    use super::{scan_shared_statics, scan_shared_statics_text};
    use std::{collections::BTreeSet, fs};

    #[test]
    fn a_static_with_a_lock_or_an_atomic_is_a_site_and_a_constant_is_not() {
        let cases: &[(&str, &[&str])] = &[
            ("static A: Mutex<u8> = Mutex::new(0);", &["A"]),
            (
                "pub(crate) static B:\n    LazyLock<Vec<u8>> = LazyLock::new(Vec::new);",
                &["B"],
            ),
            ("fn f() { static C: AtomicU64 = AtomicU64::new(0); }", &["C"]),
            (
                "static D: OnceLock<u8> = OnceLock::new(); static E: RwLock<u8> = RwLock::new(0);",
                &["D", "E"],
            ),
            ("static F: &str = \"Mutex\";", &[]),
            ("static G: MyMutexed = X;", &[]),
            ("const H: AtomicU8 = AtomicU8::new(0);", &[]),
            (
                "unsafe extern \"C\" { static EXT: Mutex<u8>; } static Q: Mutex<u8> = Mutex::new(0);",
                &["Q"],
            ),
            ("fn f(x: &'static Mutex<u8>) {}", &[]),
            ("#[cfg(test)]\nstatic I: Mutex<u8> = Mutex::new(0);", &[]),
            (
                "#[cfg(test)]\nmod tests { static I: Mutex<u8> = Mutex::new(0); }\n\
                 static P: Mutex<u8> = Mutex::new(0);",
                &["P"],
            ),
            ("thread_local! { static J: Arc<AtomicU64> = Arc::default(); }", &[]),
            (
                "crate::gui::window_local ! { static K: Arc<AtomicBool>, holds: |k| k.load(Relaxed) == true; }\n\
                 static L: Mutex<u8> = Mutex::new(0);",
                &["L"],
            ),
            ("// static M: Mutex<u8> = x;", &[]),
            ("static TEXT: &str = \"static M: Mutex<u8> = x;\";", &[]),
            (
                "static N: Mutex<u8> = Mutex::new(0);\n\
                 thread_local! { static O: Mutex<u8> = Mutex::new(0);",
                &["N"],
            ),
            (
                "window_local! { static K: Arc<AtomicU64>, holds: |_| false;\n\
                 static P: Mutex<u8> = Mutex::new(0);",
                &[],
            ),
        ];
        for &(text, names) in cases {
            let expected: Vec<_> = names
                .iter()
                .map(|&name| ("src/a.rs".to_owned(), name.to_owned()))
                .collect();
            assert_eq!(scan_shared_statics_text("src/a.rs", text), expected, "{text}");
        }
    }

    #[test]
    fn a_listed_scan_names_every_kind_of_mistake() {
        let dir = std::env::temp_dir().join(format!(
            "pleochroma-rules-statics-{}",
            std::process::id()
        ));
        let harness = dir.join("src/harness_x");
        fs::create_dir_all(&harness).expect("a temporary fixture folder");
        fs::write(dir.join("src/a.rs"), "static A: Mutex<u8> = Mutex::new(0);")
            .expect("the production fixture");
        fs::write(harness.join("b.rs"), "static B: Mutex<u8> = Mutex::new(0);")
            .expect("the skipped fixture");

        let filtered = scan_shared_statics(&dir, &["src"], &["src/harness_"]);
        let everything = scan_shared_statics(&dir, &["src"], &[]);
        let missing = scan_shared_statics(&dir, &["missing"], &[]);
        fs::remove_dir_all(&dir).expect("remove the fixture folder");

        let a = ("src/a.rs".to_owned(), "A".to_owned());
        let b = ("src/harness_x/b.rs".to_owned(), "B".to_owned());
        assert_eq!(filtered.expect("a filtered scan"), (1, BTreeSet::from([a.clone()])));
        assert_eq!(everything.expect("an unfiltered scan"), (2, BTreeSet::from([a, b])));
        assert!(missing.is_err());
    }
}
