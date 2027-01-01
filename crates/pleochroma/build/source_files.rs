//! The files behind `PLEOCHROMA_SOURCE_HASH`: every module file a crate root loads and every
//! file its literal `include_str!`, `include_bytes!` and `include!` calls name.
//!
//! `build.rs` and the tests of `pleochroma` use it through the `pleochroma-build` crate.
//!
//! Only files the build reads count. A file that merely lies in the tree changes nothing: a
//! deleted module's stale copy, an editor backup, a test table read at run time. Two machines
//! that build the same source therefore get the same hash, whatever else their checkouts hold.
//! Because `cfg` is ignored, a literal include in unit test code counts as well: such code reads
//! a doc, a run record, a script or a manifest at run time instead.
//!
//! The walk follows rustc's module rules: `foo.rs` or `foo/mod.rs`; the submodules of a file
//! that is not a `mod.rs` (`foo.rs`) live under `foo/`; an inline `mod x { .. }` adds `x/`.
//! The module tree matches the folder tree: a `#[path]` attribute is not followed (the rules
//! test forbids it). The scan is lexical: comments and string contents never count, and `cfg`
//! is ignored, so a module behind a disabled `cfg` counts too. Not followed: an include whose
//! argument is not one string literal (the `concat!(env!("OUT_DIR"), ..)` units, whose inputs
//! are listed in `build/shader_inputs.rs`).

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use super::shader_inputs;

#[cfg(test)]
mod inventory_tests;

/// A token of Rust source, as far as the module walk needs one.
#[derive(Debug, PartialEq, Eq)]
enum Token {
    /// An identifier, keyword or number.
    Ident(String),
    /// The contents of a string literal, escapes kept as written.
    Str(String),
    /// Any other character outside comments and literals.
    Punct(u8),
}

/// Where the `mod` declarations of a file or an inline module resolve.
///
/// `dir` is the directory that holds the file (or the inline module's directory); `stem` is
/// set for a file that is not a `mod.rs` (`foo.rs`), whose submodules live under `dir/foo/`.
struct Scope {
    dir: String,
    stem: Option<String>,
}

impl Scope {
    /// The directory of this scope's submodule files.
    fn submodule_dir(&self) -> String {
        self.stem
            .as_ref()
            .map_or_else(|| self.dir.clone(), |stem| join(&self.dir, stem))
    }
}

/// A file that a source file names.
#[derive(Debug, PartialEq, Eq)]
enum Reference {
    /// A `mod name;`: its candidate files in rustc's order, each with whether it is treated
    /// like a `mod.rs` (its own submodules live beside it).
    Module(Vec<(String, bool)>),
    /// The literal path of an include macro, relative to the including file's directory.
    Include(String),
}

/// The folder of this crate. The published `pleochroma` has no `build/`; its build script reads
/// the files of this crate from here.
const OWN_DIR: &str = env!("CARGO_MANIFEST_DIR");

/// The file behind `rel`, an input of [`hash_inputs`] or a path [`crate_files`] returns.
///
/// A path under `build/` names a file of this crate. In a checkout that is
/// `manifest_dir/build/`. The published `pleochroma` has no such folder, so there the file is
/// read from this crate's own folder and keeps its name: both builds hash the same files under
/// the same paths.
#[must_use]
pub fn input_path(manifest_dir: &Path, rel: &str) -> PathBuf {
    match rel.strip_prefix("build/") {
        Some(own) if !manifest_dir.join("build").is_dir() => Path::new(OWN_DIR).join(own),
        _ => manifest_dir.join(rel),
    }
}

/// Every input of `PLEOCHROMA_SOURCE_HASH`, in hash order.
///
/// The files of the library, the build script and the build crate, and every shader input of
/// every feature set. [`input_path`] gives the file of each.
///
/// # Panics
///
/// As [`crate_files`].
#[must_use]
pub fn hash_inputs(manifest_dir: &Path) -> BTreeSet<String> {
    let mut inputs = crate_files(manifest_dir, "src/lib.rs");
    inputs.extend(crate_files(manifest_dir, "build.rs"));
    inputs.extend(crate_files(manifest_dir, "build/lib.rs"));
    inputs.extend(shader_inputs::paths().map(|name| format!("src/renderer/shaders/{name}")));
    inputs
}

/// Every file the crate root `root` (`src/lib.rs` or `build.rs`) loads.
///
/// Returns its module files and the targets of its literal includes, as `/`-separated paths
/// relative to `manifest_dir`; [`input_path`] gives the file of each. A `mod` or include whose
/// file does not exist is skipped: it sits behind a disabled `cfg`, or the build fails anyway.
///
/// # Panics
///
/// Panics when a module file exists but cannot be read.
#[must_use]
pub fn crate_files(manifest_dir: &Path, root: &str) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    let mut modules = BTreeSet::new();
    let mut pending = vec![(root.to_owned(), true)];
    while let Some((rel, like_mod_rs)) = pending.pop() {
        if !modules.insert(rel.clone()) {
            continue;
        }
        let path = input_path(manifest_dir, &rel);
        let src = fs::read(&path)
            .unwrap_or_else(|e| panic!("cannot read {} for the source hash: {e}", path.display()));
        let dir = parent(&rel).to_owned();
        let scope = Scope {
            dir: dir.clone(),
            stem: (!like_mod_rs).then(|| file_stem(&rel).to_owned()),
        };
        for reference in references(&tokenize(&src), &scope) {
            match reference {
                Reference::Module(candidates) => pending.extend(
                    candidates
                        .into_iter()
                        .find(|(candidate, _)| input_path(manifest_dir, candidate).is_file()),
                ),
                Reference::Include(target) => {
                    let target = join(&dir, &target);
                    if input_path(manifest_dir, &target).is_file() {
                        files.insert(target);
                    }
                }
            }
        }
        files.insert(rel);
    }
    files
}

/// The module declarations and literal includes in `tokens`, the tokens of a file whose own
/// declarations resolve in `file_scope`.
fn references(tokens: &[Token], file_scope: &Scope) -> Vec<Reference> {
    let mut out = Vec::new();
    // One entry per open brace: the scope of the inline module it opens, if it opens one.
    let mut braces: Vec<Option<Scope>> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let scope = braces
            .iter()
            .rev()
            .find_map(Option::as_ref)
            .unwrap_or(file_scope);
        match &tokens[i] {
            Token::Punct(b'#') => {
                let open = if tokens.get(i + 1) == Some(&Token::Punct(b'!')) {
                    i + 2
                } else {
                    i + 1
                };
                if tokens.get(open) == Some(&Token::Punct(b'[')) {
                    i = skip_brackets(tokens, open);
                    continue;
                }
            }
            Token::Ident(word)
                if matches!(word.as_str(), "include_str" | "include_bytes" | "include") =>
            {
                if let [
                    Token::Punct(b'!'),
                    Token::Punct(b'('),
                    Token::Str(target),
                    ..,
                ] = &tokens[i + 1..]
                {
                    out.push(Reference::Include(target.clone()));
                    i += 4;
                    continue;
                }
            }
            Token::Ident(word) if word == "mod" => match &tokens[i + 1..] {
                [Token::Ident(name), Token::Punct(b';'), ..] => {
                    out.push(Reference::Module(module_candidates(scope, name)));
                    i += 3;
                    continue;
                }
                [Token::Ident(name), Token::Punct(b'{'), ..] => {
                    let dir = join(&scope.submodule_dir(), name);
                    braces.push(Some(Scope { dir, stem: None }));
                    i += 3;
                    continue;
                }
                _ => {}
            },
            Token::Punct(b'{') => braces.push(None),
            Token::Punct(b'}') => {
                braces.pop();
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// The candidate files of `mod name;` declared in `scope`, each with whether it is treated
/// like a `mod.rs`.
fn module_candidates(scope: &Scope, name: &str) -> Vec<(String, bool)> {
    let dir = scope.submodule_dir();
    vec![
        (join(&dir, &format!("{name}.rs")), false),
        (join(&dir, &format!("{name}/mod.rs")), true),
    ]
}

/// The index just past the `]` that closes the `[` at `open`.
fn skip_brackets(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0_usize;
    for (offset, token) in tokens[open..].iter().enumerate() {
        match token {
            Token::Punct(b'[') => depth += 1,
            Token::Punct(b']') => {
                depth -= 1;
                if depth == 0 {
                    return open + offset + 1;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

/// The directory part of a `/`-separated relative path (empty for a file at the top).
fn parent(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// The file name of a `/`-separated relative path, without its extension.
fn file_stem(rel: &str) -> &str {
    let name = rel.rsplit_once('/').map_or(rel, |(_, name)| name);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// Joins `rel` onto the directory `dir` and resolves `.` and `..`; the result uses `/`.
fn join(dir: &str, rel: &str) -> String {
    let mut parts: Vec<&str> = dir.split('/').filter(|part| !part.is_empty()).collect();
    for part in rel.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// Splits Rust source into [`Token`]s, dropping whitespace, comments, character literals and
/// lifetimes.
fn tokenize(src: &[u8]) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < src.len() {
        let rest = &src[i..];
        let byte = src[i];
        if byte.is_ascii_whitespace() {
            i += 1;
        } else if rest.starts_with(b"//") {
            i += rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
        } else if rest.starts_with(b"/*") {
            i += block_comment_len(rest);
        } else if byte == b'"' {
            let (text, len) = quoted(&rest[1..]);
            tokens.push(Token::Str(text));
            i += 1 + len;
        } else if byte == b'\'' {
            i += quote_len(rest);
        } else if is_ident_byte(byte) {
            let len = rest.iter().take_while(|&&b| is_ident_byte(b)).count();
            let word = &rest[..len];
            i += len;
            if matches!(word, b"r" | b"br" | b"cr")
                && let Some((text, raw_len)) = raw_string(&src[i..])
            {
                tokens.push(Token::Str(text));
                i += raw_len;
            } else {
                tokens.push(Token::Ident(String::from_utf8_lossy(word).into_owned()));
            }
        } else {
            tokens.push(Token::Punct(byte));
            i += 1;
        }
    }
    tokens
}

/// Whether `byte` continues an identifier (any non-ASCII byte counts, for Unicode names).
const fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

/// The byte length of the UTF-8 character whose first byte is `lead`.
const fn utf8_len(lead: u8) -> usize {
    match lead {
        0xF0..=0xFF => 4,
        0xE0..=0xEF => 3,
        0xC0..=0xDF => 2,
        _ => 1,
    }
}

/// The length of the (possibly nested) block comment at the start of `rest`.
fn block_comment_len(rest: &[u8]) -> usize {
    let mut depth = 0_usize;
    let mut i = 0;
    while i < rest.len() {
        if rest[i..].starts_with(b"/*") {
            depth += 1;
            i += 2;
        } else if rest[i..].starts_with(b"*/") {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    rest.len()
}

/// The contents of the string literal whose body starts `body` (just past the opening quote),
/// escapes kept as written, and the body's length including the closing quote.
fn quoted(body: &[u8]) -> (String, usize) {
    let mut i = 0;
    while i < body.len() && body[i] != b'"' {
        i += if body[i] == b'\\' { 2 } else { 1 };
    }
    let end = i.min(body.len());
    (
        String::from_utf8_lossy(&body[..end]).into_owned(),
        (i + 1).min(body.len()),
    )
}

/// The length of the character literal at the start of `rest`, or 1 for the quote of a
/// lifetime or a label.
fn quote_len(rest: &[u8]) -> usize {
    match rest.get(1) {
        Some(b'\\') => rest
            .iter()
            .skip(3)
            .position(|&b| b == b'\'')
            .map_or(rest.len(), |n| n + 4),
        Some(&lead) => {
            let close = 1 + utf8_len(lead);
            if rest.get(close) == Some(&b'\'') {
                close + 1
            } else {
                1
            }
        }
        None => 1,
    }
}

/// The contents and length of the raw string literal whose `#`s or opening quote start `after`
/// (just past its `r`, `br` or `cr`); `None` when none starts there (a raw identifier).
fn raw_string(after: &[u8]) -> Option<(String, usize)> {
    let hashes = after.iter().take_while(|&&b| b == b'#').count();
    if after.get(hashes) != Some(&b'"') {
        return None;
    }
    let body = &after[hashes + 1..];
    let closing: Vec<u8> = std::iter::once(b'"')
        .chain(std::iter::repeat_n(b'#', hashes))
        .collect();
    let len = body
        .windows(closing.len())
        .position(|window| window == closing.as_slice())
        .unwrap_or(body.len());
    let total = (hashes + 1 + len + closing.len()).min(after.len());
    Some((String::from_utf8_lossy(&body[..len]).into_owned(), total))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        Reference, Scope, crate_files, file_stem, input_path, parent, references, tokenize,
    };

    /// The directory of the `pleochroma` crate whose files the walk covers: this crate sits in its
    /// `build/` directory.
    fn pleochroma_dir() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("the build crate sits in the pleochroma crate directory")
    }

    /// The references of `src`, the text of the file `rel` (treated like a `mod.rs` when
    /// `like_mod_rs`).
    fn refs(src: &str, rel: &str, like_mod_rs: bool) -> Vec<Reference> {
        let scope = Scope {
            dir: parent(rel).to_owned(),
            stem: (!like_mod_rs).then(|| file_stem(rel).to_owned()),
        };
        references(&tokenize(src.as_bytes()), &scope)
    }

    /// A [`Reference::Module`] with these candidates.
    fn module(candidates: &[(&str, bool)]) -> Reference {
        Reference::Module(
            candidates
                .iter()
                .map(|&(path, like_mod_rs)| (path.to_owned(), like_mod_rs))
                .collect(),
        )
    }

    #[test]
    fn comments_strings_and_char_literals_never_declare_modules() {
        let src = r##"
            // mod a;
            /* mod b; /* nested */ mod c; */
            const S: &str = "mod d; \" mod e;";
            const R: &str = r#"mod f; "quoted" mod g;"#;
            const Q: char = '"';
            const P: char = '\'';
            fn f<'a>(x: &'a u8) -> &'a u8 { x }
            mod h;
        "##;
        assert_eq!(
            refs(src, "src/lib.rs", true),
            vec![module(&[("src/h.rs", false), ("src/h/mod.rs", true)])]
        );
    }

    #[test]
    fn submodules_of_a_file_that_is_not_mod_rs_live_under_its_stem() {
        let src = r"
            mod c;
            mod inline {
                mod z;
            }
            mod after;
        ";
        assert_eq!(
            refs(src, "src/a/b.rs", false),
            vec![
                module(&[("src/a/b/c.rs", false), ("src/a/b/c/mod.rs", true)]),
                module(&[
                    ("src/a/b/inline/z.rs", false),
                    ("src/a/b/inline/z/mod.rs", true)
                ]),
                module(&[("src/a/b/after.rs", false), ("src/a/b/after/mod.rs", true)]),
            ]
        );
    }

    /// The walk follows the folder tree only; a `#[path]` attribute
    /// does not move the module, and attributes in between do not hide the declaration.
    #[test]
    fn a_path_attribute_does_not_move_a_module() {
        let src = r#"
            #[cfg(test)]
            #[path = "../c/d.rs"]
            #[expect(dead_code, reason = "x")]
            pub(crate) mod e;
            #[path = "unused.rs"]
            const X: u8 = 1;
            mod f;
        "#;
        assert_eq!(
            refs(src, "src/a/b/mod.rs", true),
            vec![
                module(&[("src/a/b/e.rs", false), ("src/a/b/e/mod.rs", true)]),
                module(&[("src/a/b/f.rs", false), ("src/a/b/f/mod.rs", true)]),
            ]
        );
    }

    #[test]
    fn literal_includes_count_and_generated_ones_do_not() {
        let src = r#"
            const A: &str = include_str!("../../data/a.csv");
            const B: &[u8] = include_bytes!("b.bin");
            include!(concat!(env!("OUT_DIR"), "/generated.rs"));
        "#;
        assert_eq!(
            refs(src, "src/x/y.rs", false),
            vec![
                Reference::Include("../../data/a.csv".to_owned()),
                Reference::Include("b.bin".to_owned()),
            ]
        );
    }

    /// A path under `build/` is read from the `build/` folder of a checkout, and from this
    /// crate's own folder where the crate directory has no such folder, as in a published
    /// package. Every other path stays in the crate directory.
    #[test]
    fn a_build_file_is_read_from_this_crate_where_the_package_has_no_build_folder() {
        let checkout = pleochroma_dir();
        assert_eq!(
            input_path(checkout, "build/lib.rs"),
            checkout.join("build/lib.rs")
        );
        assert_eq!(
            input_path(checkout, "src/lib.rs"),
            checkout.join("src/lib.rs")
        );

        // A folder without a `build/` below it stands in for an unpacked package.
        let own = Path::new(env!("CARGO_MANIFEST_DIR"));
        let unpacked = own.join("source_files");
        assert!(!unpacked.join("build").exists());
        assert_eq!(input_path(&unpacked, "build/lib.rs"), own.join("lib.rs"));
        assert_eq!(
            input_path(&unpacked, "build/lock_file/tests.rs"),
            own.join("lock_file/tests.rs")
        );
        assert_eq!(
            input_path(&unpacked, "build.rs"),
            unpacked.join("build.rs")
        );
        assert_eq!(
            input_path(&unpacked, "buildings.rs"),
            unpacked.join("buildings.rs")
        );
    }

    /// The walk of the build crate gives the same `build/` paths from a crate directory without
    /// a `build/` folder: the published `pleochroma` hashes the build files the checkout hashes.
    #[test]
    fn the_build_crate_walk_is_the_same_without_a_build_folder() {
        let own = |files: std::collections::BTreeSet<String>| -> Vec<String> {
            files
                .into_iter()
                .filter(|rel| rel.starts_with("build/"))
                .collect()
        };
        let checkout = own(crate_files(pleochroma_dir(), "build/lib.rs"));
        let unpacked = Path::new(env!("CARGO_MANIFEST_DIR")).join("source_files");
        assert!(checkout.iter().any(|rel| rel == "build/source_files.rs"));
        assert_eq!(own(crate_files(&unpacked, "build/lib.rs")), checkout);
    }

    /// A source file the walk cannot read fails the build with its path instead of
    /// dropping out of the hash. A directory in the place of the root cannot be read.
    #[test]
    #[should_panic(expected = "cannot read")]
    fn an_unreadable_source_file_fails_the_walk_with_its_path() {
        let _ = crate_files(pleochroma_dir(), "src");
    }

    /// The hash inputs include `build.rs` (it rewrites shader text) and the `data/` files
    /// compiled in with `include_str!`. The manifest text is no input; the locked glam version
    /// enters through `lock_file` (see `the_source_hash_follows_the_locked_glam_version`).
    #[test]
    fn the_crate_walk_reaches_modules_and_includes_but_not_loose_files() {
        let manifest_dir = pleochroma_dir();
        let library = crate_files(manifest_dir, "src/lib.rs");
        for expected in [
            "src/lib.rs",
            "src/shader_fixtures.rs",
            "src/shader_fixtures/tests.rs",
            "src/renderer/env_map.rs",
            "src/renderer/gpu/frame/cached_pass.rs",
            "src/renderer/gpu/frame/cached_pass/submit.rs",
            "src/optics/raytracer/transport/mod.rs",
            "data/chromophores.toml",
            "data/color_variants.toml",
            "data/cie_illum_leds_5nm.csv",
        ] {
            assert!(
                library.contains(expected),
                "{expected} is not a source hash input"
            );
        }
        // Kept for reference or read by a test at run time, never compiled in.
        assert!(!library.contains("data/CIE_illum_LEDs_1nm.csv"));
        assert!(!library.contains("Cargo.toml"));
        assert!(library.iter().all(|rel| manifest_dir.join(rel).is_file()));

        let build_script = crate_files(manifest_dir, "build.rs");
        assert!(build_script.contains("build.rs"));
        // The build code lives in the `pleochroma-build` crate, whose root the hash walks too.
        let build_crate = crate_files(manifest_dir, "build/lib.rs");
        for expected in [
            "build/lib.rs",
            "build/bisect.rs",
            "build/cie_tables.rs",
            "build/echo.rs",
            "build/lock_file.rs",
            "build/lock_file/tests.rs",
            "build/private_spectra.rs",
            "build/shader_emit.rs",
            "build/shader_inputs.rs",
            "build/shader_output.rs",
            "build/source_files.rs",
            "build/source_hash.rs",
            "build/zoning.rs",
        ] {
            assert!(
                build_crate.contains(expected),
                "{expected} is not a source hash input"
            );
        }
        // The build crate compiles in no file of the library: it is packaged without `src/`. The
        // table files it reads at build time are inputs as modules of the library.
        for table in [
            "src/color/cie1931/table.rs",
            "src/optics/raytracer/environment/spectral/d65_table.rs",
        ] {
            assert!(library.contains(table), "{table} is not a source hash input");
            assert!(
                !build_crate.contains(table),
                "{table} is compiled into the build crate"
            );
        }
    }
}
