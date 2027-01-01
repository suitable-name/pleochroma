//! The rules test of `pleochroma-worker`: the whole crate (sources, tests, examples, the window's
//! `.slint` files, the docs and the packaging files) is held to the workspace hard rules by the
//! shared checker `pleochroma-rules`, and to a few rules that only the worker has:
//!
//! - test code outside `src/test_support/` calls no `std::env::temp_dir` and defines none of the
//!   shared test helpers again;
//! - a component of `ui/parts.slint` is defined in no second `.slint` file, and no `.slint` file
//!   holds a color literal or a literal font family (both come from the kit theme);
//! - no string of a `.slint` file and no Rust string or doc comment holds a forbidden word: the
//!   shared `WORDING` rule covers them (the window has no physics-color text), and a sample
//!   test pins it;
//! - one way to start a thread (`rules/threads.rs`: no `std::thread::Builder` outside
//!   `blocks/thread_start.rs`, no `spawn` imported from `std::thread`; the shared rule
//!   `THREAD_SPAWN` covers `src`, `tests`, `examples` and `build.rs`). A scoped thread of the
//!   shipped code starts through `blocks::thread_start` or `pleochroma::share_out`; both report
//!   a refusal;
//! - one lock helper for the window (`rules/locks.rs`: no function below `src/gui/` but
//!   `util::lock` returns a `MutexGuard`);
//! - private key text of the CA code lives in a wiping wrapper (`rules/key_wipe.rs`: every
//!   `serialize_pem()` and key `read_to_string` in `src/pki/` is inside `Zeroizing::new(`);
//! - only first setup may replace a whole directory (`rules/folders.rs`);
//! - every accept loop goes through its wrapper, and a worker-gated test in `src/control/`
//!   names a worker-only item (`rules/accept_loop.rs`, `rules/control_cfg.rs`);
//! - no leftover file (`.new`, `.tmp`, `.bak`, ...) and no setting that lets a long function
//!   pass (`rules/lints.rs`);
//! - no `cfg(feature = "worker")` inside a module tree that is worker-only already
//!   (`rules/worker_cfg.rs`);
//! - one wait bound and bounded client sockets in the networked tests (`rules/test_bounds.rs`:
//!   no local `const WAIT`, no bare `TcpStream::connect(` in `src/serve/tests/`);
//! - no protocol number in a test's doc comment, no history sentence in a `.slint` file
//!   (`rules/texts.rs`).
//!
//! The test reads the source tree, so it fails on every breach and names each as `path:line`.
//! Each worker-only rule has samples (lines that must be reported, lines that must not).

use std::path::Path;

use pleochroma_rules::{
    Allow, AllowFile, Breach, Scan, SourceFile, WORDING, assert_breaches_allowed,
    assert_breaches_allowed_in_files, check_file, code_identifiers,
};

mod accept_loop;
mod clipboard;
mod comments;
mod control_cfg;
mod folders;
mod key_wipe;
mod lints;
mod locks;
mod reply_writes;
mod samples;
mod slint_sources;
mod slint_strips;
mod slint_theme;
mod test_bounds;
mod texts;
mod threads;
mod worker_cfg;

const PHYSICS_DOC: &str = "A doc comment or a field path in a test that names the physics-color inputs (the glow of a material, the lamp presets) the worker refuses or routes to the CPU; no text shown to a user.";
const FIXTURE_NAME: &str =
    "The middle entry of a test list of three names; a fixture label, not a release status.";

const fn wording(path: &'static str, term: &'static str, reason: &'static str) -> AllowFile {
    AllowFile {
        path,
        rule: WORDING,
        term,
        reason,
    }
}

/// The files that carry a wording-rule term on purpose.
const PHYSICS_FILES: &[AllowFile] = &[
    wording(
        "src/render_core/mod.rs",
        concat!("fluor", "esc"),
        PHYSICS_DOC,
    ),
    wording(
        "src/serve/connection/batch.rs",
        concat!("fluor", "esc"),
        PHYSICS_DOC,
    ),
    wording("src/serve/zoning.rs", concat!("fluor", "esc"), PHYSICS_DOC),
    wording("src/validate/mod.rs", concat!("fluor", "esc"), PHYSICS_DOC),
    wording(
        "src/validate/tests.rs",
        concat!("fluor", "esc"),
        PHYSICS_DOC,
    ),
    wording(
        "src/serve/library/tests/search.rs",
        concat!("be", "ta"),
        FIXTURE_NAME,
    ),
];

/// Breaches of the general rules that stay on purpose. Empty; an entry needs a reason.
const ALLOW: &[Allow] = &[];
/// Breaches of the worker-only rules that stay on purpose. Empty; an entry needs a reason.
const WORKER_ALLOW: &[Allow] = &[];

/// Single files of other crates that were cleaned by the hard-rule leaves of the crates that
/// have no rules test of their own (paths relative to the workspace root, `/` as separator).
const CLEANED_FILES_IN_OTHER_CRATES: &[&str] = &[
    // lint attributes and spelling in other crates
    "crates/pleochroma/src/renderer/tonemap.rs",
    "crates/pleochroma-vault/src/db/sqlite/search/types.rs",
    slint_theme::KIT,
    "crates/pleochroma-ui-kit/ui/shared/palette.slint",
    "apps/pleochroma-cut/src/bridge/export_thread/remote/live_pass.rs",
    "apps/pleochroma-cut/src/bridge/export_thread/remote/dispatch/scene_state.rs",
    "apps/pleochroma-cut/src/gui/batch/pattern_score/remote_lane.rs",
    "apps/pleochroma-cut/src/gui/batch/catalogue_material.rs",
    // pleochroma-vault: frosting write in one transaction
    "crates/pleochroma-vault/src/db/sqlite/frosting.rs",
];

const TEST_HELPER: &str = "TEST_HELPER";
const SLINT_DUPLICATE: &str = "SLINT_DUPLICATE";
const SLINT_COLOR: &str = "SLINT_COLOR";
const SLINT_FONT: &str = "SLINT_FONT";

/// The helpers that live once, in `src/test_support/`.
const SHARED_HELPERS: &[&str] = &[
    "temp_dir",
    "unique_dir",
    "unique_temp_dir",
    "unique_suffix",
    "unique_db_path",
    "temp_cache_dir",
    "temp_cache",
    "temp_db",
    "test_db_file",
    "unique_hdr",
    "hdr_scene",
    "hdr_env",
    "tiny_scene",
    "heavier_scene",
    "scene",
    "insecure_args",
    "coordinator_args",
    "fan_out_config",
    "FAST_LIVENESS",
    "tls_client",
    "wait_for",
    "cpu_worker_setup",
    "pki_with_server",
    "zoned_material",
    "assert_radiance_close",
    "connect_client",
    "scene_with",
];

/// Files that the walk must hold, so a wrong root cannot pass by reading nothing.
const EXPECTED_FILES: &[&str] = &[
    "Cargo.toml",
    "README.md",
    "build.rs",
    "src/lib.rs",
    "src/blocks/thread_start.rs",
    "src/test_support/temp.rs",
    "tests/gui_screens/main.rs",
    "tests/rules/main.rs",
    "ui/parts.slint",
    "ui/pages/jobs.slint",
    "docs/architecture.md",
    "docs/security.md",
    "packaging/README.md",
    "packaging/systemd/pleochroma-worker.service",
    "packaging/openrc/pleochroma-worker",
    "packaging/openrc/pleochroma-worker.confd",
];

/// What the whole crate is checked with: the standard roots plus the window, the docs and the
/// packaging files (the extensions found there, and the `OpenRC` scripts, which have none).
fn worker_scan() -> Scan {
    Scan::standard(Path::new(env!("CARGO_MANIFEST_DIR")))
        .dir("ui")
        .dir("docs")
        .dir("packaging")
        .file("packaging/openrc/pleochroma-coordinator")
        .file("packaging/openrc/pleochroma-worker")
        .with_extensions(&["service", "confd"])
        .length_extensions(&["rs", "slint", "md", "toml", "service", "confd", ""])
        .forbid_thread_spawn_in("src")
        .forbid_thread_spawn_in("tests")
        .forbid_thread_spawn_in("examples")
        .forbid_thread_spawn_in("build.rs")
        .forbid_path_attribute()
}

fn walked() -> Vec<SourceFile> {
    worker_scan().walk().expect("the worker tree can be read")
}

#[test]
fn worker_follows_the_general_rules() {
    let breaches = worker_scan().check().expect("the worker tree can be read");
    assert_breaches_allowed_in_files(&breaches, ALLOW, PHYSICS_FILES);
}

#[test]
fn the_scan_sees_the_files_it_should() {
    let files = walked();
    let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    assert!(
        paths.len() > 100,
        "the walk found only {} files",
        paths.len()
    );
    for expected in EXPECTED_FILES {
        assert!(paths.contains(expected), "the walk misses {expected}");
    }
    let kinds = [
        ("src/", ".rs"),
        ("tests/", ".rs"),
        ("ui/", ".slint"),
        ("docs/", ".md"),
        ("packaging/", ".service"),
    ];
    for (root, ext) in kinds {
        assert!(
            paths
                .iter()
                .any(|p| p.starts_with(root) && p.ends_with(ext)),
            "the walk holds no {ext} file under {root}"
        );
    }
}

#[test]
fn worker_follows_its_own_rules() {
    let files = walked();
    let parts = parts_names(&files);
    let worker_names = control_cfg::worker_names(&files);
    let mut breaches = Vec::new();
    for file in &files {
        let Some(text) = file.text() else { continue };
        breaches.extend(helper_breaches(&file.path, text));
        breaches.extend(threads::thread_breaches(&file.path, text));
        breaches.extend(folders::folder_breaches(&file.path, text));
        breaches.extend(locks::lock_helper_breaches(&file.path, text));
        breaches.extend(locks::lock_copy_breaches(&file.path, text));
        breaches.extend(locks::inline_poison_breaches(&file.path, text));
        breaches.extend(key_wipe::key_wipe_breaches(&file.path, text));
        breaches.extend(accept_loop::accept_loop_breaches(&file.path, text));
        breaches.extend(control_cfg::gated_test_breaches(
            &file.path,
            text,
            &worker_names,
        ));
        breaches.extend(test_bounds::local_wait_breaches(&file.path, text));
        breaches.extend(test_bounds::bare_connect_breaches(&file.path, text));
        breaches.extend(texts::protocol_doc_breaches(&file.path, text));
        breaches.extend(texts::harness_path_breaches(&file.path, text));
        breaches.extend(reply_writes::reply_write_breaches(&file.path, text));
        if Path::new(&file.path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("slint"))
        {
            breaches.extend(duplicate_breaches(&parts, &file.path, text));
            breaches.extend(color_breaches(&file.path, text));
            breaches.extend(font_breaches(&file.path, text));
            breaches.extend(slint_theme::surface_breaches(&file.path, text));
            breaches.extend(texts::history_breaches(&file.path, text));
        }
    }
    breaches.extend(worker_cfg::redundant_worker_cfg_breaches(&files));
    breaches.extend(lints::stray_file_breaches());
    breaches.extend(lints::lint_guard_breaches());
    assert_breaches_allowed(&breaches, WORKER_ALLOW);
}

#[test]
fn cleaned_files_in_other_crates_follow_the_rules() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut breaches = Vec::new();
    for rel in CLEANED_FILES_IN_OTHER_CRATES {
        let found = check_file(&root.join(rel)).unwrap_or_else(|err| panic!("{rel}: {err}"));
        if *rel == slint_theme::KIT {
            let theme = std::fs::read_to_string(root.join(rel))
                .unwrap_or_else(|err| panic!("{rel}: {err}"));
            breaches.extend(font_breaches(rel, &theme));
        }
        breaches.extend(found.into_iter().map(|mut breach| {
            breach.path = (*rel).to_owned();
            breach
        }));
    }
    assert_breaches_allowed(&breaches, &[]);
}

// ---- Rule: test code uses the shared helpers ----

fn breach(path: &str, line: usize, rule: &'static str, text: &str) -> Breach {
    Breach {
        path: path.to_owned(),
        line,
        rule,
        text: text.trim().to_owned(),
        words: Vec::new(),
    }
}

/// A file that is test code as a whole: a `tests` folder, `tests.rs` or `*_tests.rs`.
fn is_test_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    path.starts_with("tests/")
        || path.contains("/tests/")
        || name == "tests.rs"
        || name.ends_with("_tests.rs")
}

/// The first line of an inline `#[cfg(test)] mod name { .. }` (a test module runs to the end of
/// its file by convention); an out-of-line `mod name;` opens no region.
fn test_region_start(ids: &[(usize, String)], lines: &[&str]) -> Option<usize> {
    for (at, (line, word)) in ids.iter().enumerate() {
        let same_line = |index: usize| ids.get(index).is_some_and(|(l, _)| l == line);
        let is_attribute = word.as_str() == "cfg" && same_line(at + 1) && ids[at + 1].1 == "test";
        if !is_attribute || same_line(at + 2) {
            continue;
        }
        let mut next = at + 2;
        while ids
            .get(next)
            .is_some_and(|(_, w)| matches!(w.as_str(), "pub" | "crate" | "super" | "self" | "in"))
        {
            next += 1;
        }
        if let Some((mod_line, word)) = ids.get(next)
            && word.as_str() == "mod"
            && lines.get(mod_line - 1).is_some_and(|raw| raw.contains('{'))
        {
            return Some(*line);
        }
    }
    None
}

fn returns_scene(lines: &[&str], line: usize) -> bool {
    lines
        .iter()
        .skip(line - 1)
        .take(4)
        .any(|raw| raw.contains("SceneState"))
}

/// Test code outside `src/test_support/`: no `env::temp_dir`, no shared helper defined again.
/// Production code of a file is not looked at (a production `wait_for` is none of this rule).
fn helper_breaches(path: &str, text: &str) -> Vec<Breach> {
    let is_rust = Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"));
    if !is_rust || path.starts_with("src/test_support/") {
        return Vec::new();
    }
    let ids = code_identifiers(path, text);
    let lines: Vec<&str> = text.lines().collect();
    let from = if is_test_file(path) {
        1
    } else if let Some(start) = test_region_start(&ids, &lines) {
        start
    } else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (at, (line, word)) in ids.iter().enumerate() {
        if *line < from {
            continue;
        }
        let raw = lines.get(line - 1).copied().unwrap_or("");
        if word.as_str() == "temp_dir" && ids.iter().any(|(l, w)| l == line && w.as_str() == "env")
        {
            out.push(breach(path, *line, TEST_HELPER, raw));
        }
        if !matches!(word.as_str(), "fn" | "const" | "static") {
            continue;
        }
        if let Some((next_line, name)) = ids.get(at + 1)
            && next_line == line
            && SHARED_HELPERS.contains(&name.as_str())
            && (name.as_str() != "scene" || returns_scene(&lines, *line))
        {
            out.push(breach(path, *line, TEST_HELPER, raw));
        }
    }
    out
}

// ---- Rules: the window's .slint files ----

/// The text of a `.slint` file in three views of the same shape (same lines, blanked parts are
/// spaces): `code` (no comments, no string contents), `strings` (only string contents) and
/// `plain` (no comments, strings kept).
struct Views {
    code: String,
    strings: String,
    plain: String,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Code,
    Line,
    Block,
    Text,
}

impl Views {
    fn push(&mut self, code: char, strings: char, plain: char) {
        self.code.push(code);
        self.strings.push(strings);
        self.plain.push(plain);
    }

    fn blank(&mut self, count: usize) {
        for _ in 0..count {
            self.push(' ', ' ', ' ');
        }
    }
}

fn slint_views(text: &str) -> Views {
    let chars: Vec<char> = text.chars().collect();
    let mut views = Views {
        code: String::new(),
        strings: String::new(),
        plain: String::new(),
    };
    let mut state = State::Code;
    let mut at = 0;
    while at < chars.len() {
        let (c, next) = (chars[at], chars.get(at + 1).copied());
        at += 1;
        if c == '\n' {
            views.push('\n', '\n', '\n');
            if state == State::Line {
                state = State::Code;
            }
            continue;
        }
        match state {
            State::Code if c == '/' && next == Some('/') => {
                state = State::Line;
                at += 1;
                views.blank(2);
            }
            State::Code if c == '/' && next == Some('*') => {
                state = State::Block;
                at += 1;
                views.blank(2);
            }
            State::Code if c == '"' => {
                state = State::Text;
                views.push(' ', ' ', '"');
            }
            State::Code => views.push(c, ' ', c),
            State::Block if c == '*' && next == Some('/') => {
                state = State::Code;
                at += 1;
                views.blank(2);
            }
            State::Line | State::Block => views.blank(1),
            State::Text if c == '\\' && next.is_some_and(|n| n != '\n') => {
                let escaped = next.unwrap_or(' ');
                at += 1;
                views.push(' ', c, c);
                views.push(' ', escaped, escaped);
            }
            State::Text if c == '"' => {
                state = State::Code;
                views.push(' ', ' ', '"');
            }
            State::Text => views.push(' ', c, c),
        }
    }
    views
}

/// The words (`[A-Za-z0-9_]` runs) of a line, as byte ranges.
fn words(line: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (index, c) in line.char_indices() {
        let word = c.is_alphanumeric() || c == '_';
        match (word, start) {
            (true, None) => start = Some(index),
            (false, Some(from)) => {
                out.push((from, index));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(from) = start {
        out.push((from, line.len()));
    }
    out
}

/// The names that a `.slint` text defines (components, globals, structs, enums) with their line.
fn defined_names(text: &str) -> Vec<(usize, String)> {
    let code = slint_views(text).code;
    let mut tokens = Vec::new();
    for (index, line) in code.lines().enumerate() {
        for (from, to) in words(line) {
            tokens.push((index + 1, line[from..to].to_owned()));
        }
    }
    let mut out = Vec::new();
    for pair in tokens.windows(2) {
        if matches!(
            pair[0].1.as_str(),
            "component" | "global" | "struct" | "enum"
        ) {
            out.push((pair[0].0, pair[1].1.clone()));
        }
    }
    out
}

fn parts_names(files: &[SourceFile]) -> Vec<String> {
    let parts = files
        .iter()
        .find(|file| file.path == "ui/parts.slint")
        .and_then(SourceFile::text)
        .expect("ui/parts.slint is walked and valid UTF-8");
    defined_names(parts)
        .into_iter()
        .map(|(_, name)| name)
        .collect()
}

/// A name of `ui/parts.slint` defined in another `.slint` file.
fn duplicate_breaches(names: &[String], path: &str, text: &str) -> Vec<Breach> {
    if path == "ui/parts.slint" {
        return Vec::new();
    }
    let lines: Vec<&str> = text.lines().collect();
    defined_names(text)
        .into_iter()
        .filter(|(_, name)| names.contains(name))
        .map(|(line, _)| breach(path, line, SLINT_DUPLICATE, lines[line - 1]))
        .collect()
}

/// One breach per line of `view` that `hit` accepts; the text is the line of the file.
fn line_breaches(
    path: &str,
    text: &str,
    view: &str,
    rule: &'static str,
    hit: impl Fn(&str) -> bool,
) -> Vec<Breach> {
    text.lines()
        .zip(view.lines())
        .enumerate()
        .filter(|(_, (_, seen))| hit(seen))
        .map(|(index, (line, _))| breach(path, index + 1, rule, line))
        .collect()
}

fn has_hex_color(line: &str) -> bool {
    let chars: Vec<char> = line.chars().collect();
    chars.iter().enumerate().any(|(at, c)| {
        let digits = chars[at + 1..]
            .iter()
            .take_while(|d| d.is_ascii_hexdigit())
            .count();
        let glued = chars
            .get(at + 1 + digits)
            .is_some_and(|d| d.is_alphanumeric() || *d == '_');
        *c == '#' && matches!(digits, 3 | 4 | 6 | 8) && !glued
    })
}

fn has_color_word(line: &str) -> bool {
    words(line).into_iter().any(|(from, to)| {
        let rest = &line[to..];
        match &line[from..to] {
            "rgb" | "rgba" | "hsl" | "hsla" => rest.trim_start().starts_with('('),
            "Colors" => rest.starts_with('.'),
            _ => false,
        }
    })
}

/// A color literal (`#hex`, `rgb(..)`, `rgba(..)`, `hsl(..)`, `Colors.*`) in the code of a
/// `.slint` file: colors come from the kit theme.
fn color_breaches(path: &str, text: &str) -> Vec<Breach> {
    let code = slint_views(text).code;
    line_breaches(path, text, &code, SLINT_COLOR, |line| {
        has_hex_color(line) || has_color_word(line)
    })
}

/// Whether a line sets a `font-family` property to something with a string literal in it: the
/// family comes from the kit theme.
fn has_font_literal(line: &str) -> bool {
    line.match_indices("font-family").any(|(at, name)| {
        let rest = line[at + name.len()..].trim_start();
        rest.strip_prefix(':')
            .is_some_and(|value| value.split(';').next().unwrap_or("").contains('"'))
    })
}

fn font_breaches(path: &str, text: &str) -> Vec<Breach> {
    let plain = slint_views(text).plain;
    let mut found = line_breaches(path, text, &plain, SLINT_FONT, has_font_literal);
    found.extend(slint_theme::kit_font(path, &plain));
    found
}

// ---- Self-checks: every worker-only rule reports its positives and none of its negatives ----

type Sample<'a> = (&'a str, &'a str);

fn assert_samples(
    name: &str,
    rule: impl Fn(&str, &str) -> Vec<Breach>,
    positives: &[Sample<'_>],
    negatives: &[Sample<'_>],
) {
    for (path, text) in positives {
        assert!(
            !rule(path, text).is_empty(),
            "{name} misses: {path}: {text}"
        );
    }
    for (path, text) in negatives {
        let found = rule(path, text);
        assert!(
            found.is_empty(),
            "{name} reports {found:?} for: {path}: {text}"
        );
    }
}

pleochroma_rules::path_attribute_test!(no_module_names_its_file_with_a_path_attribute);

/// A `FocusScope` over a `TouchArea` takes the first click for the keyboard focus, so that the
/// control needs two.
#[test]
fn no_focus_scope_takes_the_first_click_from_a_touch_area() {
    pleochroma_rules::assert_no_press_thief(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        &["ui"],
        10,
        &[],
    );
}
