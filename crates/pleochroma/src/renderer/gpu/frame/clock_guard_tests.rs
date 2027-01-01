//! Text guard of the frame code's clock reads.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

/// The clock reads the guard forbids, built so this file never holds them verbatim.
const INSTANT_NOW: &str = concat!("Instant", "::now");
const SYSTEM_TIME_NOW: &str = concat!("SystemTime", "::now");

/// `line` with string and char literals blanked and its `//` tail cut off, so neither a brace in
/// a literal nor a comment changes what the scanner sees.
fn code_of(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            break;
        }
        if c == '"' {
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                i += if chars[i] == '\\' { 2 } else { 1 };
            }
            out.push_str("\"\"");
            i += 1;
            continue;
        }
        if c == '\'' {
            let escaped = chars.get(i + 1) == Some(&'\\');
            if escaped || chars.get(i + 2) == Some(&'\'') {
                let mut end = i + if escaped { 3 } else { 2 };
                while escaped && end < chars.len() && chars[end] != '\'' {
                    end += 1;
                }
                out.push_str("' '");
                i = end + 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Whether `line` is a `cfg` attribute that holds for test builds: it names the predicate `test`
/// somewhere outside a `not(..)`. `cfg(not(test))` and `cfg(not(any(test, ..)))` are production
/// code, and so is a feature whose name holds the word (`feature = "gpu-self-test"`): a string
/// literal is a value, not a predicate.
fn is_test_cfg(line: &str) -> bool {
    if !line.starts_with("#[cfg(") {
        return false;
    }
    // One entry per open parenthesis: whether it opens a `not(`.
    let mut open: Vec<bool> = Vec::new();
    let mut word = String::new();
    let mut found = false;
    let mut in_literal = false;
    for c in line.chars().chain(std::iter::once(' ')) {
        if c == '"' {
            in_literal = !in_literal;
            word.clear();
            continue;
        }
        if in_literal {
            continue;
        }
        if c.is_alphanumeric() || c == '_' {
            word.push(c);
            continue;
        }
        let last = std::mem::take(&mut word);
        found |= last == "test" && !open.contains(&true);
        match c {
            '(' => open.push(last == "not"),
            ')' => {
                open.pop();
            }
            _ => {}
        }
    }
    found
}

/// `text` as production code: literals blanked, comments cut, and every test-only item removed.
/// A test-only item runs from its `cfg` attribute to the `}` that closes its body, to the `;` of
/// a `use`, `mod` or statement line, or to the `,` of a field line.
fn production_text(text: &str) -> String {
    let mut kept = String::new();
    let mut skipping = false;
    let mut depth = 0_i32;
    let mut opened = false;
    let mut item_lines = 0_usize;
    for line in text.lines() {
        let code = code_of(line);
        let trimmed = code.trim();
        if !skipping && is_test_cfg(trimmed) {
            skipping = true;
            depth = 0;
            opened = false;
            item_lines = 0;
        }
        if skipping {
            let opens = i32::try_from(trimmed.matches('{').count()).unwrap_or(0);
            let closes = i32::try_from(trimmed.matches('}').count()).unwrap_or(0);
            depth += opens - closes;
            opened |= opens > 0;
            let item_line = !trimmed.starts_with("#[") && !trimmed.is_empty();
            item_lines += usize::from(item_line);
            // A field ends at its `,` only on its first line: a signature spans lines.
            let ends = trimmed.ends_with(';') || (item_lines == 1 && trimmed.ends_with(','));
            if item_line && depth <= 0 && (opened || ends) {
                skipping = false;
            }
            continue;
        }
        kept.push_str(&code);
        kept.push('\n');
    }
    kept
}

/// The module a `mod name;` line mounts (any visibility), if `line` is one.
fn mounted_module(line: &str) -> Option<&str> {
    let mut rest = line.trim();
    if let Some(after) = rest.strip_prefix("pub") {
        rest = after.trim_start();
        if rest.starts_with('(') {
            rest = rest[rest.find(')')? + 1..].trim_start();
        }
    }
    let name = rest.strip_prefix("mod ")?.strip_suffix(';')?.trim();
    (!name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')).then_some(name)
}

/// The value of a `#[path = "..."]` attribute line.
fn path_attribute(line: &str) -> Option<&str> {
    let value = line
        .trim()
        .strip_prefix("#[path")?
        .trim_start()
        .strip_prefix('=')?;
    value.trim_start().strip_prefix('"')?.split('"').next()
}

/// The files `file` mounts with `mod x;` lines: `(path, test_only)`, where a mount is test-only
/// when a `cfg` attribute above it mentions `test`.
fn mounts_of(file: &Path) -> Vec<(PathBuf, bool)> {
    let text = std::fs::read_to_string(file).expect("a UTF-8 source file");
    let dir = file.parent().expect("a source file has a directory");
    let stem = file
        .file_stem()
        .and_then(|s| s.to_str())
        .expect("a file name");
    mounts_in(&text, dir, stem)
}

/// [`mounts_of`] on the `text` of a file `stem`.rs in `dir`; no file system is touched.
fn mounts_in(text: &str, dir: &Path, stem: &str) -> Vec<(PathBuf, bool)> {
    let children = if stem == "mod" {
        dir.to_path_buf()
    } else {
        dir.join(stem)
    };
    let (mut explicit, mut test_only) = (None, false);
    let mut mounts = Vec::new();
    for line in text.lines() {
        let code = code_of(line);
        let trimmed = code.trim();
        if let Some(target) = path_attribute(line) {
            explicit = Some(target.to_owned());
        } else if is_test_cfg(trimmed) {
            test_only = true;
        } else if let Some(name) = mounted_module(trimmed) {
            let path = explicit.take().map_or_else(
                || children.join(format!("{name}.rs")),
                |target| dir.join(target),
            );
            mounts.push((path, test_only));
            test_only = false;
        } else if !trimmed.starts_with("#[") && !trimmed.starts_with("//") && !trimmed.is_empty() {
            (explicit, test_only) = (None, false);
        }
    }
    mounts
}

/// Walks the mounts from `file`: every file reached, and those reached through no test-only
/// mount.
fn walk_mounts(
    file: &Path,
    test_only: bool,
    all: &mut BTreeSet<PathBuf>,
    prod: &mut BTreeSet<PathBuf>,
) {
    let file = std::fs::canonicalize(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    all.insert(file.clone());
    if !test_only {
        prod.insert(file.clone());
    }
    for (child, child_test_only) in mounts_of(&file) {
        walk_mounts(&child, test_only || child_test_only, all, prod);
    }
}

/// Every `.rs` file under `dir`, recursively.
fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("the frame source directory is readable") {
        let path = entry.expect("a readable directory entry").path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(std::fs::canonicalize(path).expect("a file that exists"));
        }
    }
}

/// The frame code never reads the clock directly. A browser has no `Instant` (reading it
/// panics), so the one read is `dispatch::sync_clock`, which declines there; the wall clock is no
/// better. Test-only files are told from the `mod` mounts (a `cfg` mentioning `test`, followed
/// down the mount tree), not by name; every `.rs` file of `renderer/gpu/frame/` must be reached
/// by some mount, so a new file cannot hide. The cached slab pass (`frame/cached_pass.rs`) is
/// scanned too.
#[test]
fn the_frame_code_reads_the_clock_only_through_the_wasm_guarded_sync_clock() {
    let gpu = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/renderer/gpu");
    let (mut all, mut prod) = (BTreeSet::new(), BTreeSet::new());
    walk_mounts(&gpu.join("frame/mod.rs"), false, &mut all, &mut prod);
    let mut on_disk = Vec::new();
    rust_files(&gpu.join("frame"), &mut on_disk);
    assert!(
        on_disk.len() >= 45,
        "the scan saw only {} files",
        on_disk.len()
    );
    for path in &on_disk {
        assert!(
            all.contains(path),
            "{} is mounted by no `mod` line",
            path.display()
        );
    }
    let pass =
        std::fs::canonicalize(gpu.join("frame/cached_pass.rs")).expect("cached_pass.rs exists");
    assert!(
        prod.contains(&pass),
        "the cached slab pass is part of the scan"
    );
    assert!(
        prod.len() >= 20,
        "only {} production files were scanned",
        prod.len()
    );
    let mut sync_clock_reads = 0;
    for path in &prod {
        let production = production_text(&std::fs::read_to_string(path).expect("a source file"));
        let name = path.display();
        assert_eq!(
            production.matches(SYSTEM_TIME_NOW).count(),
            0,
            "{name} reads the wall clock"
        );
        let reads = production.matches(INSTANT_NOW).count();
        if path.ends_with("frame/dispatch.rs") {
            sync_clock_reads = reads;
        } else {
            assert_eq!(reads, 0, "{name} reads the clock outside `sync_clock`");
        }
    }
    assert_eq!(
        sync_clock_reads, 1,
        "dispatch.rs holds exactly the `sync_clock` read"
    );
    let dispatch = std::fs::read_to_string(gpu.join("frame/dispatch.rs")).expect("dispatch.rs");
    assert!(
        dispatch.contains("cfg!(target_arch = \"wasm32\")"),
        "sync_clock must decline on wasm32"
    );
}

/// The scanner skips test-only items (block, `use`, `mod`, field and statement lines),
/// is not fooled by braces in literals or comments, and keeps production code.
#[test]
fn the_scanner_skips_test_items_and_keeps_production_code() {
    let now = INSTANT_NOW;
    let text = format!(
        "use a::b;\n#[cfg(test)]\nuse c::{{d, e}};\nfn live() {{ {now}(); }}\n\
         #[cfg(test)]\nmod tests {{\n    fn t() {{\n        {now}();\n    }}\n}}\n\
         // {now} in a comment\n#[cfg(all(test, feature = \"gpu\"))]\nmod g;\n\
         #[cfg(test)]\nfn lit() {{\n    let s = \"}}\"; let c = '}}'; // }}\n    {now}();\n}}\n\
         struct S {{\n    a: u32,\n    #[cfg(test)]\n    b: u32,\n    c: u32,\n}}\n\
         fn run() {{\n    #[cfg(test)]\n    let x = 1;\n    {now}();\n}}\n\
         let text = \"{now}\";\nfn tail() {{}}\n"
    );
    let production = production_text(&text);
    assert_eq!(production.matches(INSTANT_NOW).count(), 2, "{production}");
    assert!(production.contains("fn tail"));
    assert!(production.contains("c: u32") && !production.contains("b: u32"));
    assert!(!production.contains("let x") && !production.contains("mod tests"));
    assert!(!production.contains("fn lit"));
}

/// Mounts are read with their `path` targets and test-only `cfg` attributes.
#[test]
fn the_mount_reader_finds_path_targets_and_test_only_mounts() {
    let text = "mod plain;\n#[cfg(test)]\nmod only_test;\n#[path = \"../x/y.rs\"]\n\
                pub(crate) mod moved;\n#[cfg(any(test, feature = \"f\"))]\n\
                #[path = \"z.rs\"]\nmod both;\nfn f() {}\n#[cfg(test)]\nfn g() {}\n\
                mod after;\n#[cfg(not(test))]\nmod prod;\n\
                #[cfg(not(any(test, feature = \"f\")))]\nmod prod_too;\n";
    let mounts = mounts_in(text, Path::new("d"), "mod");
    let flags: Vec<bool> = mounts.iter().map(|(_, test_only)| *test_only).collect();
    assert_eq!(flags, [false, true, false, true, false, false, false]);
    assert!(mounts[0].0.ends_with("plain.rs") && mounts[4].0.ends_with("after.rs"));
    assert!(mounts[2].0.ends_with("y.rs") && mounts[3].0.ends_with("z.rs"));
    let nested = mounts_in("mod child;\n", Path::new("d"), "parent");
    assert!(nested[0].0.ends_with("parent/child.rs"));
}

/// A cfg under `not(..)` is production code, one that holds for tests is not.
#[test]
fn a_cfg_under_not_is_production_code() {
    assert!(is_test_cfg("#[cfg(test)]"));
    assert!(is_test_cfg("#[cfg(all(test, feature = \"gpu\"))]"));
    assert!(is_test_cfg("#[cfg(any(not(unix), test))]"));
    assert!(!is_test_cfg("#[cfg(not(test))]"));
    assert!(!is_test_cfg("#[cfg(not(any(test, feature = \"gpu\")))]"));
    assert!(!is_test_cfg("#[cfg(feature = \"gpu-self-test\")]"));
    assert!(is_test_cfg(
        "#[cfg(any(test, feature = \"gpu-self-test\"))]"
    ));
    let now = INSTANT_NOW;
    let text = format!(
        "#[cfg(not(test))]\nfn a() {{ {now}(); }}\n\
         #[cfg(not(any(test, feature = \"f\")))]\nfn b() {{ {now}(); }}\n"
    );
    assert_eq!(production_text(&text).matches(INSTANT_NOW).count(), 2);
}
