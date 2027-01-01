//! Small, intentionally broken inputs exercise the same checks as the editor.

use std::{fs, panic::catch_unwind, path::PathBuf};

use pleochroma_rules::{Breach, FILE_LENGTH, LINT_ATTRIBUTE, Scan};

use super::{
    MODEL, SNAP, STRICT_LINT_FILES, VALIDITY, VERDICT,
    baseline::{self, CPU, HASH, PERMITTED, Site, WORKER},
    check_layout, check_validity,
    contract::{self, CLOCK, ENVIRONMENT, FILES},
    production::code,
    refresh_tree,
};

/// `Scan::standard` reads from disk. Give it only this synthetic crate, owned
/// by a single test and created exclusively before any files are written.
struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("editor-{name}-{}", std::process::id()));
        fs::create_dir(&dir).expect("exclusive fixture directory");
        Self(dir)
    }

    fn write(&self, relative: &str, source: &str) {
        let path = self.0.join(relative);
        fs::create_dir_all(path.parent().expect("fixture file parent"))
            .unwrap_or_else(|error| panic!("create the fixture directory for {relative}: {error}"));
        fs::write(path, source)
            .unwrap_or_else(|error| panic!("write the fixture file {relative}: {error}"));
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("remove the synthetic crate");
    }
}

#[test]
fn standard_scan_rejects_lints_nested_attributes_and_overlong_files() {
    let fixture = Fixture::new("source-rules");
    let root = &fixture.0;
    let src = root.join("src");
    fs::create_dir(&src).expect("synthetic sources");
    fs::write(src.join("lib.rs"), "mod rows;\n").expect("synthetic root");
    let path = src.join("rows.rs");
    fs::write(&path, "fn ordinary() {}\n").expect("ordinary source");
    crate::check_standard(root, &[]);
    for (text, rule) in [
        (
            concat!("#[", "allow(dead_code)]\nfn old() {}\n").to_owned(),
            LINT_ATTRIBUTE,
        ),
        (
            concat!(
                "#[",
                "cfg_attr(test, cfg_attr(unix, expect(dead_code)))]\nfn old() {}\n"
            )
            .to_owned(),
            LINT_ATTRIBUTE,
        ),
        ("const _: usize = 0;\n".repeat(801), FILE_LENGTH),
    ] {
        fs::write(&path, text).expect("mutated source");
        let breaches = Scan::standard(root).check().expect("scan the fixture");
        assert!(
            breaches
                .iter()
                .any(|b| b.path == "src/rows.rs" && b.rule == rule),
            "{rule}"
        );
        assert!(
            catch_unwind(|| crate::check_standard(root, &[])).is_err(),
            "{rule}"
        );
    }
    fs::write(path, "fn ordinary() {}\n").expect("restored source");
    crate::check_standard(root, &[]);
}

#[test]
fn standard_scan_counts_physical_lines_in_flat_and_nested_rust_files() {
    let fixture = Fixture::new("source-line-boundary");
    for (path, source) in [
        ("src/lib.rs", "mod rows;\nmod manipulate;\n"),
        ("src/manipulate.rs", "#[cfg(test)]\nmod gesture_tests;\n"),
        ("tests/nested/main.rs", "mod cases;\nfn main() {}\n"),
        ("benches/nested/main.rs", "mod cases;\nfn main() {}\n"),
    ] {
        fixture.write(path, source);
    }
    let files = [
        ("src/rows.rs", "mod detail;"),
        ("src/rows/detail.rs", "const _: usize = 0;"),
        ("src/manipulate/gesture_tests.rs", "mod cases;"),
        (
            "src/manipulate/gesture_tests/cases.rs",
            "const _: usize = 0;",
        ),
        ("tests/rows.rs", "const _: usize = 0;"),
        ("tests/nested/cases.rs", "const _: usize = 0;"),
        ("benches/rows.rs", "const _: usize = 0;"),
        ("benches/nested/cases.rs", "const _: usize = 0;"),
    ];
    for (path, first_line) in files {
        fixture.write(path, &format!("{first_line}\n"));
    }
    for (path, first_line) in files {
        for newline in ["\n", "\r\n"] {
            for trailing_newline in [true, false] {
                check_line_boundary(&fixture, path, first_line, newline, trailing_newline);
            }
        }
        fixture.write(path, &format!("{first_line}\n"));
    }
}

fn check_line_boundary(
    fixture: &Fixture,
    path: &str,
    first_line: &str,
    newline: &str,
    trailing_newline: bool,
) {
    let root = &fixture.0;
    let case = format!("{path} with {newline:?} and trailing newline {trailing_newline}");
    let at_limit = crate::FILE_LINE_LIMIT;
    for lines in [at_limit, at_limit + 1] {
        let source = padded_rust_source(first_line, lines, newline, trailing_newline);
        assert_eq!(
            crate::physical_line_count(source.as_bytes()),
            lines,
            "{case}"
        );
        fixture.write(path, &source);
        let over_limit = crate::editor_rust_files_over_the_limit(root);
        let breaches = Scan::standard(root).check().expect("scan the fixture");
        if lines == at_limit {
            assert!(over_limit.is_empty(), "{case}: {over_limit:#?}");
            assert!(breaches.is_empty(), "{case}: {breaches:#?}");
            crate::check_standard(root, &[]);
        } else {
            assert_eq!(over_limit, [(PathBuf::from(path), lines)], "{case}");
            let findings: Vec<_> = breaches
                .iter()
                .map(|breach| (breach.path.as_str(), breach.rule, breach.line))
                .collect();
            assert_eq!(findings, [(path, FILE_LENGTH, lines)], "{case}");
            assert!(
                catch_unwind(|| crate::check_standard(root, &[])).is_err(),
                "{case} passed with {lines} physical lines"
            );
        }
    }
}

fn padded_rust_source(
    first_line: &str,
    lines: usize,
    newline: &str,
    trailing_newline: bool,
) -> String {
    let mut source = first_line.to_owned();
    source.push_str(newline);
    for line in ["// Fixture padding", ""]
        .into_iter()
        .cycle()
        .take(lines - 2)
    {
        source.push_str(line);
        source.push_str(newline);
    }
    source.push_str("const _: usize = 0;");
    if trailing_newline {
        source.push_str(newline);
    }
    source
}

fn finding(site: &Site) -> Breach {
    Breach {
        path: site.path.to_owned(),
        rule: site.rule,
        line: 12,
        text: site.text.to_owned(),
        words: Vec::new(),
    }
}

#[test]
fn no_standard_exception_can_cover_a_strict_file_or_directory() {
    let reject = |path, rule| {
        let site = Site {
            path,
            rule,
            ..PERMITTED[0]
        };
        assert!(catch_unwind(|| baseline::check(&[finding(&site)], &[site])).is_err());
    };
    for &path in STRICT_LINT_FILES {
        reject(path, LINT_ATTRIBUTE);
    }
    reject("src/cut_sheet/sub/layout.rs", LINT_ATTRIBUTE);
    reject("src/cut_sheet/sub/layout.rs", FILE_LENGTH);
    reject("src/session/tests.rs", FILE_LENGTH);
}

#[test]
fn counts_reject_new_duplicate_changed_and_stale_sites() {
    let site = PERMITTED[0];
    let twice = Site { count: 2, ..site };
    let pair = [finding(&site), finding(&site)];
    baseline::check(&pair, &[twice]);
    assert!(catch_unwind(|| baseline::check(&pair, &[site])).is_err());
    assert!(catch_unwind(|| baseline::check(&pair[..1], &[site, site])).is_err());
    assert!(catch_unwind(|| baseline::check(&pair[..1], &[twice])).is_err());
    assert!(catch_unwind(|| baseline::check(&[], &[site])).is_err());
    for changed in [
        Site {
            path: "src/unknown.rs",
            ..site
        },
        Site { rule: CPU, ..site },
        Site {
            text: "different",
            ..site
        },
        Site { count: 0, ..site },
        Site { reason: "", ..site },
    ] {
        assert!(catch_unwind(|| baseline::check(&pair[..1], &[changed])).is_err());
    }
}

fn hits(text: &str) -> Vec<(usize, &'static str)> {
    contract::findings("src/ordinary.rs", &code(text))
        .iter()
        .map(|hit| (hit.line, hit.rule))
        .collect()
}

#[test]
fn contract_keeps_both_sides_of_test_items_and_ignores_literals() {
    let text = r##"fn before() { std::time::Instant::now(); }
#[cfg(test)] mod checks { fn ignored() { std::fs::read(path); } }
#[cfg(test)] #[path = "elsewhere.rs"] mod external;
#[cfg(test)] fn test_helper() { std::thread::spawn(job); }
// std::fs::read(path)
fn strings() { let _ = "escaped \" Instant::now()"; let _ = r#"scope.spawn(job)"#; }
#[cfg(not(test))] fn after() { std::env::var(name); }
#[cfg(any(test, feature = "desktop"))] fn shared() { SystemTime::now(); }
fn conditional() { if cfg!(test) { std::thread::available_parallelism(); } }
"##;
    assert_eq!(
        hits(text),
        [(1, CLOCK), (7, ENVIRONMENT), (8, CLOCK), (9, CPU)]
    );
}

#[test]
fn imported_paths_aliases_methods_and_repeated_calls_are_visible() {
    let text = r#"use std::{time::Instant as Clock, fs::{read as load, File}, env::var_os};
use std::thread::{spawn, available_parallelism as cpus};
fn query() {
    Clock::now(); std::time::SystemTime::now();
    load(path); File::open(path); std::fs::read(path); path.exists();
    var_os(key); std::env::args(); option_env!("HOME");
    cpus(); std::thread::available_parallelism();
    spawn(job); std::thread::spawn(job); handle.spawn(job);
    std::thread::Builder::new().spawn_scoped(scope, job);
}"#;
    assert_eq!(
        hits(text),
        [
            (4, CLOCK),
            (4, CLOCK),
            (5, FILES),
            (5, FILES),
            (5, FILES),
            (5, FILES),
            (6, ENVIRONMENT),
            (6, ENVIRONMENT),
            (6, ENVIRONMENT),
            (7, CPU),
            (7, CPU),
            (8, WORKER),
            (8, WORKER),
            (8, WORKER),
            (9, WORKER),
        ]
    );
    assert_eq!(
        hits("fn pass() { std::thread::current().id(); Duration::from_secs(2); }"),
        [] as [(usize, &str); 0]
    );
}

#[test]
fn the_contract_rejects_process_wide_mutexes_outside_sweep_workers() {
    let source = r"use std::sync::{Mutex, Mutex as Lock, OnceLock};
fn first_report_of() {
    static SEEN: Mutex<Vec<u64>> = Mutex::new(Vec::new());
}
pub(crate) static REPORTS:
    OnceLock<
        std::sync::Mutex<Vec<u64>>
    > = OnceLock::new();
mod nested {
    use std::sync::Mutex as Guard;
    static mut LOCK: Guard<u64> = Guard::new(0);
}
static HISTORY: OnceLock<Lock<Vec<u32>>> = OnceLock::new();";
    let masked = code(source);
    for path in [
        "src/material_lookup.rs",
        "src/sweep.rs",
        "src/sweep/plan.rs",
    ] {
        let findings = contract::findings(path, &masked);
        let lines: Vec<_> = findings.iter().map(|hit| (hit.line, hit.rule)).collect();
        assert_eq!(
            lines,
            [3, 5, 11, 13].map(|line| (line, contract::STATIC_MUTEX))
        );
        assert_eq!(findings[0].text, "static SEEN: Mutex");
        assert!(catch_unwind(|| baseline::check(&findings, &[])).is_err());
    }
    assert_eq!(
        contract::findings("src/sweep/workers.rs", &masked),
        [] as [Breach; 0]
    );
}

#[test]
fn the_contract_accepts_local_mutexes_and_ignores_test_statics() {
    let source = r#"use std::sync::Mutex;
static LABEL: &str = "static BAD: Mutex<()> = Mutex::new(());";
// static COMMENT: Mutex<()> = Mutex::new(());
#[cfg(test)] static TEST: Mutex<()> = Mutex::new(());
#[cfg(test)] mod tests { static MORE: Mutex<()> = Mutex::new(()); }
thread_local! { static LOCAL: Mutex<u8> = Mutex::new(0); }
fn work(input: &'static Mutex<u8>) { let other = Mutex::new(0); }
static NEXT: u8 = 0;
static MAKE: fn(u8) -> Mutex<u8> = Mutex::new;
struct State { shared: std::sync::Arc<Mutex<u8>> }"#;
    assert_eq!(hits(source), [] as [(usize, &str); 0]);
}

#[test]
fn stored_hash_uses_and_the_optimizer_cpu_query_are_separate_findings() {
    let hashes = contract::findings(
        "src/ri_range.rs",
        &code(
            "use std::hash::DefaultHasher as H;\n\
         fn planes_hash() { H::new(); }\n\
         fn key_for_version() { std::collections::hash_map::DefaultHasher::new(); }",
        ),
    );
    assert_eq!(hashes.len(), 2);
    assert_eq!((hashes[0].line, hashes[0].rule), (2, HASH));
    assert!(hashes[0].text.starts_with("planes_hash:"));
    assert_eq!((hashes[1].line, hashes[1].rule), (3, HASH));
    assert!(hashes[1].text.starts_with("key_for_version:"));
    let cpu = contract::findings(
        "src/optimize_view/plan.rs",
        &code("fn estimate_lanes() { std::thread::available_parallelism(); }"),
    );
    assert_eq!(cpu.len(), 1);
    assert_eq!(cpu[0].rule, CPU);
    assert!(cpu[0].text.starts_with("estimate_lanes:"));
    for finding in hashes.iter().chain(&cpu) {
        assert!(!PERMITTED.iter().any(|site| site.path == finding.path));
    }
}

#[test]
fn function_values_generic_calls_and_local_renames_keep_their_origin() {
    let source = r"use std::{time::Duration, fs::{self as disk, read as unused}};
fn first() {
    use std::env::var as read;
    let f = read; f(key);
    let load = std::fs::read_to_string; load(path);
    disk::read::<&str>(path);
    std::thread::spawn::<_, _>(job);
}
fn second() { use crate::parser::read; read(input); }
fn duration() { Duration::from_secs(1); }";
    assert_eq!(
        hits(source),
        [(4, ENVIRONMENT), (5, FILES), (6, FILES), (7, WORKER)]
    );
    let globs = "use std::{env::*, fs::*};\nfn f() { var(key); read(p); read(q); }";
    assert_eq!(hits(globs), [(2, ENVIRONMENT), (2, FILES), (2, FILES)]);
}

const WORKERS: &str = r#"
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn default_worker_count() -> usize { std::thread::available_parallelism().unwrap().get() }
#[cfg(not(target_arch = "wasm32"))]
fn run_scoped() { std::thread::scope(|scope| { work(); }); }
#[cfg(not(target_arch = "wasm32"))]
fn launch() {
    let builder = std::thread::Builder::new();
    let _ = builder.spawn_scoped(scope, work);
}
"#;

fn permitted(path: &str, source: &str) {
    let expected: Vec<_> = PERMITTED
        .iter()
        .filter(|site| site.path == path)
        .copied()
        .collect();
    assert!(!expected.is_empty());
    baseline::check(&contract::findings(path, &code(source)), &expected);
}

#[test]
fn each_native_worker_and_local_hash_allows_only_the_expected_uses() {
    for (path, source) in [
        ("src/sweep/workers.rs", WORKERS),
        (
            "src/session/nudge.rs",
            "fn angle_nudge_coalesce_key() { std::collections::hash_map::DefaultHasher::new(); }",
        ),
    ] {
        permitted(path, source);
        for violation in [
            "fn extra() { std::fs::read(file); }",
            "fn extra() { DefaultHasher::new(); }",
            "fn extra() { std::thread::available_parallelism(); }",
            "fn extra() { scope.spawn(job); }",
        ] {
            let changed = format!("{source}\n{violation}");
            assert!(
                catch_unwind(|| permitted(path, &changed)).is_err(),
                "{path} {violation}"
            );
        }
    }
}

#[test]
fn moving_a_worker_to_wasm_or_adding_a_second_spawn_fails() {
    for (changed, path) in [
        (
            WORKERS.replace("not(target_arch = \"wasm32\")", "target_arch = \"wasm32\""),
            "src/sweep/workers.rs",
        ),
        (
            WORKERS.replace("fn default_worker_count", "fn different_count"),
            "src/sweep/workers.rs",
        ),
        (
            WORKERS.replace("available_parallelism", "different_parallelism"),
            "src/sweep/workers.rs",
        ),
        (
            WORKERS.replace("fn run_scoped", "fn different_scoped"),
            "src/sweep/workers.rs",
        ),
        (
            WORKERS.replace(
                "builder.spawn_scoped",
                "builder.spawn_scoped(scope, work); builder.spawn_scoped",
            ),
            "src/sweep/workers.rs",
        ),
    ] {
        assert!(
            catch_unwind(|| permitted(path, &changed)).is_err(),
            "{changed}"
        );
    }
}

const REFRESH_PATHS: &[&str] = &[
    VERDICT,
    MODEL,
    SNAP,
    "src/view_model/rows.rs",
    "src/verdict/meets.rs",
    "src/verdict/gather.rs",
    "src/view_model/sub/extra.rs",
    "src/view_model/meet_pick_row.rs",
];

fn refresh_sources() -> Vec<(String, String)> {
    REFRESH_PATHS
        .iter()
        .map(|&path| (path.to_owned(), code("fn refresh() { walk.cut_meets(); }")))
        .collect()
}

#[test]
fn refresh_roots_and_submodules_reject_any_nonempty_arguments() {
    let mut sources = refresh_sources();
    super::check_refresh(&sources);
    for (index, path) in REFRESH_PATHS.iter().enumerate() {
        let changed = code(
            "fn refresh() {\n\
                d.cut_meets(&solved);\n\
                d.meet_pick_states(other);\n\
                d.cut_meets(\n &masts,\n );\n\
                d.meet_pick_states(\n value\n );\n\
                d.r#cut_meets(masts);\n\
                d.cut_meets(\"literal argument\");\n\
             }",
        );
        let ordinary = std::mem::replace(&mut sources[index].1, changed);
        let breaches = refresh_tree(&sources);
        let lines: Vec<_> = breaches.iter().map(|b| b.line).collect();
        assert_eq!(lines, [2, 3, 4, 7, 10, 11], "{path}");
        assert!(breaches.iter().all(|breach| breach.path == *path));
        sources[index].1 = ordinary;
    }
}

#[test]
fn both_refresh_roots_check_each_side_of_a_test_declaration() {
    let legal = r##"fn before() {
    walk.cut_meets( /* empty */ );
    let _ = "d.cut_meets(&solved)";
}
#[cfg(test)] mod checks { fn test_only() { d.cut_meets(&solved); } }
fn after() {
    walk.meet_pick_states();
    let _ = r#"d.meet_pick_states(other)"#;
}"##;
    let mut sources = refresh_sources();
    for (index, root) in [VERDICT, MODEL].into_iter().enumerate() {
        sources[index].1 = code(legal);
        super::check_refresh(&sources);
        for (legal_call, rebuild, line) in [
            ("walk.cut_meets( /* empty */ )", "d.cut_meets(&solved)", 2),
            ("walk.meet_pick_states()", "d.meet_pick_states(other)", 7),
        ] {
            sources[index].1 = code(&legal.replace(legal_call, rebuild));
            let breaches = refresh_tree(&sources);
            assert_eq!(breaches.len(), 1, "{root}: {breaches:?}");
            assert_eq!(breaches[0].path, root);
            assert_eq!(breaches[0].line, line);
        }
        sources[index].1 = code(legal);
    }
}

#[test]
fn qualified_design_method_values_cannot_hide_a_refresh_walk() {
    let source = code(
        "fn refresh() {\n\
            let get = Design::cut_meets; get(design, &solved);\n\
            (Design::meet_pick_states)(&design, &solved);\n\
            let _ = StoneWalk::meet_pick_states;\n\
            walk.cut_meets();\n\
         }",
    );
    let breaches = super::refresh_calls(VERDICT, &source);
    let lines: Vec<_> = breaches.iter().map(|breach| breach.line).collect();
    assert_eq!(lines, [2, 3]);
}

#[test]
fn missing_or_test_only_refresh_roots_fail_the_guard() {
    for index in 0..3 {
        let mut sources = refresh_sources();
        let original = sources.remove(index);
        assert!(catch_unwind(|| super::check_refresh(&sources)).is_err());
        sources.insert(
            index,
            (
                original.0,
                code("#[cfg(test)] fn fixture() { walk.cut_meets(); }"),
            ),
        );
        assert!(catch_unwind(|| super::check_refresh(&sources)).is_err());
    }
}

#[test]
fn snap_exception_ends_at_the_function_boundary() {
    let source = "fn snap_to_meets() { let meets = design.cut_meets(&solved); }";
    assert_eq!(super::refresh_calls(SNAP, &code(source)), [] as [Breach; 0]);
    assert_eq!(super::refresh_calls(VERDICT, &code(source)).len(), 1);
    let sibling = format!("{source}\nfn refresh() {{ design.cut_meets(other); }}");
    let breaches = super::refresh_calls(SNAP, &code(&sibling));
    assert_eq!(breaches.len(), 1);
    assert_eq!(breaches[0].line, 2);

    for mutation in [
        source.replace("&solved", "cached_masts"),
        source.replace("cut_meets", "meet_pick_states"),
        source.replace(" }", " let meets = design.cut_meets(&solved); }"),
        format!("mod another {{ {source} }}"),
    ] {
        assert_eq!(
            super::refresh_calls(SNAP, &code(&mutation)).len(),
            1,
            "{mutation}"
        );
    }
}

#[test]
fn validity_requires_a_real_call_and_rejects_a_threshold_after_tests() {
    let top = "mod analysis;\n#[cfg(test)] fn check() { is_girdle_angle(a); }\n";
    let checked = |root: &str, analysis: &str| {
        check_validity(&[
            (VALIDITY.to_owned(), code(root)),
            (
                "src/retarget/validity/analysis.rs".to_owned(),
                code(analysis),
            ),
        ]);
    };
    let valid = "fn evaluate() { is_girdle_angle(angle); }";
    checked(top, valid);
    assert!(catch_unwind(|| checked(top, "// is_girdle_angle(angle)")).is_err());
    let forbidden = format!("{top}const GIRDLE_COS_EPS: f64 = 0.1;");
    assert!(catch_unwind(|| checked(&forbidden, valid)).is_err());
    assert!(catch_unwind(|| checked(valid, &forbidden)).is_err());
}

#[test]
fn layout_requires_a_real_narrow_call_and_rejects_both_reports_after_tests() {
    let top = "#[cfg(test)] fn check() { d.prepare_cutting_sheet(m); }\n";
    let comment = format!("{top}// d.prepare_cutting_sheet(m)");
    assert!(catch_unwind(|| check_layout(&code(&comment))).is_err());
    let valid = format!("{top}fn measure() {{ d.prepare_cutting_sheet(m); }}");
    check_layout(&code(&valid));
    for name in ["yield_report", "yield_report_with"] {
        let wrong = format!("{valid}\nfn expensive() {{ d.{name}(x); }}");
        assert!(catch_unwind(|| check_layout(&code(&wrong))).is_err());
    }
}
