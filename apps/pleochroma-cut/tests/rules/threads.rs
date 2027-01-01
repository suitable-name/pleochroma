//! Thread starts go through the desktop app's helper. Every named helper call has a refusal test.

use std::collections::{BTreeMap, BTreeSet};

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::{Breach, SourceText, flat, thread_starts};

use super::hits;

mod solve;
mod tables;

use tables::{UNIT_TESTS, WINDOW_ROWS};

const START_CALLS: &[&str] = &[
    "start_thread(", "start_thread_sized(", "start_or_tell(", "start_scoped(",
    "start_scoped_sized(", "run_in_background(", "LatestWorker::new(", "OrderedWorker::new(",
    "PolledJob::start(", "run_parts(", "run_parts_reporting(",
    "start_view_worker(", "PolledJob::start_for_view(", "LatestWorker::new_for_view(",
    "OrderedWorker::new_for_view(",
];

/// Files that pass a thread name on from a caller.
const NAME_PASSED_ON: &[&str] = &[
    "src/gui/thread_start.rs", "src/gui/latest_worker.rs", "src/gui/background/",
];

const ROWS: &str = "tests/ui_harness/scenarios";

/// All starts in shipped Rust modules outside the dedicated helper.
fn starts() -> Vec<Breach> {
    production_sources().iter()
        .filter(|file| file.path() != "src/gui/thread_start.rs"
            && !file.path().starts_with("src/gui/thread_start/"))
        .flat_map(thread_starts)
        .collect()
}

#[test]
fn no_batch_lane_sleeps_between_two_looks_into_the_queue() {
    const RULE: &str = "batch-lane-sleep";
    const SLEEP: &[&str] = &["thread::sleep("];
    for path in [
        "src/gui/batch/ri_range/engine.rs",
        "src/gui/batch/tilt/engine.rs",
        "src/gui/batch/preview/engine/local_lane.rs",
    ] {
        assert!(hits(RULE, &source(path), SLEEP).is_empty(), "{path} sleeps in a lane");
    }
    let sample = SourceText::new("a.rs", "fn a() { thread::sleep(LOCAL_IDLE_POLL); }")
        .unwrap_or_else(|| panic!("read sample"));
    assert_eq!(hits(RULE, &sample, SLEEP).len(), 1);
    // The router of a stream batch looks for the graphics card until it is there.
    let stream = source("src/gui/batch/preview/engine/stream_lanes.rs");
    assert_eq!(hits(RULE, &stream, SLEEP).len(), 1);
    let open = crate::settle::body(&stream, "fn open_stream(").expect("open_stream is there");
    assert!(open.contains("thread::sleep("), "the one sleep is in open_stream");
}

/// Nothing polls in Help: its colors and its closing come by events.
#[test]
fn the_help_module_has_no_timer() {
    const RULE: &str = "help_timer";
    const TIMERS: &[&str] = &["Timer::", "TimerMode::"];
    let files = sources("src/gui/help", "rs");
    assert!(files.len() > 5, "read only {} help sources", files.len());
    let found: Vec<_> = files
        .iter()
        .flat_map(|file| hits(RULE, file, TIMERS))
        .collect();
    assert_eq!(found.len(), 0, "{found:?}");
    let sample = SourceText::new(
        "a.rs",
        "fn a() { let t = Timer::default(); } // TimerMode::Repeated",
    )
    .unwrap_or_else(|| panic!("read sample"));
    assert_eq!(hits(RULE, &sample, TIMERS).len(), 1);
}

/// The planner window follows its own values and the library's calls; nothing polls it, and every
/// value its step lines are read from wakes them.
#[test]
fn the_planner_window_has_no_timer() {
    for path in [
        "src/gui/rough_plan/host.rs",
        "src/gui/rough_plan/steps.rs",
        "src/gui/rough_plan/legend.rs",
    ] {
        let code = source(path).code();
        for word in ["Timer", "FILTER_POLL", "legend::sync"] {
            assert!(!code.contains(word), "{path}: {word}");
        }
    }

    let window = source("ui/rough_planner_window.slint");
    let text = window.text();
    let between = |from: &str, to: &str| {
        text.split_once(from)
            .and_then(|(_, rest)| rest.split_once(to))
            .map_or_else(|| panic!("no {from}"), |(part, _)| part)
    };
    let fields = between("struct StepInputs {", "}");
    for field in [
        "material", "model_error", "reading", "scan_file", "scan_notes", "axis_available",
        "axis_set", "axis_sentence", "axis_error", "cut_error", "max_designs", "max_stones",
        "use_filter", "candidates",
    ] {
        assert!(fields.contains(&format!("{field}:")), "StepInputs has no {field}");
    }

    let binding = between("property <StepInputs> step_inputs:", "changed step_inputs");
    let collect = crate::settle::body(&source("src/gui/rough_plan/steps.rs"), "fn collect(")
        .expect("collect is there");
    let in_name = |c: char| c.is_alphanumeric() || c == '_';
    let getters: BTreeSet<String> = collect
        .match_indices(".get_")
        .map(|(at, found)| {
            collect[at + found.len()..].chars().take_while(|&c| in_name(c)).collect::<String>()
        })
        .filter(|name| !name.starts_with("step_"))
        .collect();
    assert!(getters.len() > 10, "{getters:?}");
    for name in getters {
        let wanted = format!("RoughPlanModel.{name}");
        assert!(
            binding.match_indices(&wanted).any(|(at, _)| {
                !binding[at + wanted.len()..].starts_with(in_name)
            }),
            "step_inputs does not read {name}"
        );
    }
}

/// The folder of the Color Pattern window.
const PATTERN_FOLDER: &str = "src/gui/color_pattern/";

#[test]
fn no_raster_is_drawn_on_the_window_thread() {
    const DRAWINGS: &[&str] = &[
        "render_rod(",
        "render_slice_styled(",
        "picker_plane(",
        "hue_strip(",
        "pattern_thumbnail(",
    ];
    let workers = ["stage_painter.rs", "pictures.rs"];
    let mut drawn = Vec::new();
    for file in production_sources() {
        let Some(name) = file.path().strip_prefix(PATTERN_FOLDER) else {
            continue;
        };
        if workers.contains(&name) {
            continue;
        }
        let shipped = file.without_test_items(&[]);
        drawn.extend(
            hits("raster-on-window-thread", &shipped, DRAWINGS)
                .into_iter()
                .map(|hit| format!("{}:{}", hit.path, hit.line)),
        );
    }
    assert!(drawn.is_empty(), "drawn outside the workers: {drawn:?}");
}

#[test]
fn nothing_in_the_pattern_folder_polls_or_sleeps() {
    const RULE: &str = "pattern-window-poll";
    const POLLS: &[&str] = &["TimerMode::Repeated", "thread::sleep("];
    for text in [
        "fn a() { t.start(TimerMode::Repeated, D, f); }",
        "fn a() { std::thread::sleep(DEBOUNCE); }",
    ] {
        let sample = SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(hits(RULE, &sample, POLLS).len(), 1, "{text}");
    }
    for file in production_sources() {
        if file.path().starts_with(PATTERN_FOLDER) {
            let shipped = file.without_test_items(&[]);
            assert!(hits(RULE, &shipped, POLLS).is_empty(), "{} polls", file.path());
        }
    }
}

#[test]
fn the_update_check_has_no_clock_of_its_own() {
    let code = source("src/gui/update_check.rs").code();
    assert!(!code.contains("SystemTime"));
}

#[test]
fn the_panic_text_is_decoded_in_one_place() {
    const RULE: &str = "panic-text";
    const DECODING: &[&str] = &["downcast_ref::<&str>"];
    const OLD_GUARD: &[&str] = &[concat!("catch_file_", "panic")];
    let shipped = production_sources();
    let found: Vec<_> = shipped
        .iter()
        .flat_map(|file| hits(RULE, file, DECODING))
        .map(|hit| hit.path)
        .collect();
    assert_eq!(found, ["src/gui/background/guard.rs"]);
    let old: Vec<_> = shipped
        .iter()
        .flat_map(|file| hits(RULE, file, OLD_GUARD))
        .map(|hit| format!("{}:{}", hit.path, hit.line))
        .collect();
    assert!(old.is_empty(), "{old:?}");
    let sample = SourceText::new(
        "a.rs",
        "fn a() { p\n    .downcast_ref::<\n        &str>(); }\n// p.downcast_ref::<&str>()\n",
    )
    .unwrap_or_else(|| panic!("read sample"));
    assert_eq!(hits(RULE, &sample, DECODING).len(), 1);
}

/// How often `source` turns a panic payload into text itself.
fn payload_reads(source: &SourceText) -> usize {
    const RULE: &str = "planner-panic-text";
    hits(RULE, source, &["fn panic_message(", ".downcast_ref::<&str>()"]).len()
}

#[test]
fn the_planner_reads_no_panic_payload_itself() {
    for (text, count) in [
        ("fn panic_message(p: &X) {}", 1),
        ("fn a() { p.downcast_ref::<&str>(); }", 1),
        ("fn a() { p\n    .downcast_ref::<&str>(); }", 1),
        ("// fn panic_message(", 0),
        ("fn a() { panic_text(&p); }", 0),
    ] {
        let sample = SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(payload_reads(&sample), count, "{text}");
    }
    for file in sources("src/gui/rough_plan", "rs") {
        assert_eq!(payload_reads(&file), 0, "{}", file.path());
    }
}

#[test]
fn every_thread_starts_through_the_helper() {
    let shipped = production_sources();
    for path in ["src/bridge/render_thread/scanline.rs", "src/bridge/export_thread/batch.rs"] {
        assert!(shipped.iter().any(|file| file.path() == path), "missing shipped source {path}");
    }
    assert!(shipped.iter().all(|file| {
        !file.path().starts_with("src/harness_support") && !file.path().ends_with("/tests.rs")
    }));
    let problems: Vec<String> = starts()
        .iter()
        .map(|hit| format!("{}:{}: {}", hit.path, hit.line, hit.text))
        .collect();
    assert_eq!(
        problems,
        [] as [String; 0],
        "start it through gui::thread_start, which returns a refusal as an error:\n{}",
        problems.join("\n")
    );
}

/// The thread rules read the row loop of the export worker, which stands behind a test seam.
#[test]
fn the_export_worker_is_read_past_its_test_seam() {
    let code: String = production_sources()
        .iter()
        .filter(|file| {
            file.path() == "src/bridge/export_thread/batch.rs"
                || file.path().starts_with("src/bridge/export_thread/batch/")
        })
        .map(SourceText::code)
        .collect();
    for kept in ["trace.trace_row(", "merge_report(&solve_report, mine)"] {
        assert!(code.contains(kept), "{kept} is not read");
    }
    assert!(!code.contains("InjectedFieldSolveFailure"), "the test seam is read");
}

fn argument_at<'a>(view: &'a str, code: &str, at: usize) -> (&'a str, usize) {
    let char_index = code[..at].chars().count();
    let start = view.char_indices().nth(char_index).map_or(view.len(), |(at, _)| at);
    let tail = &view[start..];
    let argument = tail.trim_start();
    let spaces = tail[..tail.len() - argument.len()].chars().count();
    (argument, char_index + spaces)
}

fn name_character(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn constant_name<'a>(
    constant: &str, view: &str, code: &str, literals: &BTreeMap<usize, &'a str>,
) -> Option<&'a str> {
    let declaration = format!("const {constant}: &str =");
    let (at, _) = code.match_indices(&declaration)
        .find(|&(at, _)| !code[..at].chars().next_back().is_some_and(name_character))?;
    let (_, value_at) = argument_at(view, code, at + declaration.len());
    literals.get(&value_at).copied()
}

/// Reads the first argument of each helper call, in helper order and then file order.
fn thread_names(source: &SourceText) -> Vec<String> {
    let code = source.code();
    let view = source.code_and_strings();
    let strings = source.literals();
    let literals: BTreeMap<usize, &str> = strings.iter().map(|literal| {
        (source.text()[..literal.span.start].chars().count(), literal.text.as_str())
    }).collect();
    let mut names = Vec::new();
    for &call in START_CALLS {
        for (at, _) in code.match_indices(call) {
            let before = &code[..at];
            if before.chars().next_back().is_some_and(name_character)
                || before.trim_end().ends_with('.')
                || before.split_whitespace().next_back() == Some("fn")
            {
                continue;
            }
            let (argument, index) = argument_at(&view, &code, at + call.len());
            let name = literals.get(&index).copied().or_else(|| {
                let name = argument.split([',', ')']).next()?.trim();
                constant_name(name, &view, &code, &literals)
            });
            names.push(name.map_or_else(
                || format!("<no name: {}>", argument.lines().next().unwrap_or_default()),
                str::to_owned,
            ));
        }
    }
    names
}

fn refusal_problems(started: &BTreeSet<String>, covered: &BTreeSet<String>) -> Vec<String> {
    started.difference(covered).map(|name| format!("{name} is started and has no test"))
        .chain(covered.difference(started).map(|name| format!("{name} is listed and no longer started")))
        .collect()
}

/// Whether one of the string literals of `scenario` is `name`.
fn has_row(scenario: &SourceText, name: &str) -> bool {
    scenario.literals().iter().any(|literal| literal.text == name)
}

/// The names that the shipped files start a thread with, without the files that pass one on.
fn started_names(shipped: &[SourceText]) -> BTreeSet<String> {
    shipped
        .iter()
        .filter(|file| {
            !NAME_PASSED_ON.iter().any(|path| {
                file.path() == *path || (path.ends_with('/') && file.path().starts_with(*path))
            })
        })
        .flat_map(thread_names)
        .collect()
}

/// Why the row of `test` in `source` does not count, `None` when it is compiled as a test.
fn unit_row_problem(source: &SourceText, test: &str) -> Option<String> {
    let code = source.code();
    let Some(at) = code.find(&format!("fn {test}(")) else {
        return Some(format!("{} has no test {test}", source.path()));
    };
    let before = &code[..at];
    let from = before.rfind([';', '{', '}']).map_or(0, |end| end + 1);
    (!before[from..].contains("#[test]"))
        .then(|| format!("{}: {test} is no #[test]", source.path()))
}

fn examples() {
    let sample = r#"const N: &str = "b";
// start_thread("c", ..)
start_thread(
    "a",
);
start_or_tell(N, x);
start_thread_sized("d", 1, f);
start_scoped("e", s, f);
start_scoped_sized("f", 1, s, f);
run_in_background("g", &w, f, d);
LatestWorker::new("h", k, f, e);
OrderedWorker::new("i");
PolledJob::start("j", 1, f);
run_parts("k", 1, f);
run_parts_reporting("l", 1, 1, f, r);
start_thread(name, f);
let s = "start_thread(\"z\")";
restart_thread("y", f);
"#;
    let sample = SourceText::new("a.rs", sample).unwrap_or_else(|| panic!("read sample"));
    assert_eq!(thread_names(&sample), ["a", "<no name: name, f);>", "d", "b", "e", "f", "g", "h", "i", "j", "k", "l"]);
    let set = |names: [&str; 2]| names.into_iter().map(str::to_owned).collect();
    assert_eq!(refusal_problems(&set(["a", "b"]), &set(["b", "c"])),
        ["a is started and has no test", "c is listed and no longer started"]);
    let scenario = SourceText::new("sample.rs", "// \"comment\"\nrow(\"real\");")
        .unwrap_or_else(|| panic!("read sample"));
    assert!(has_row(&scenario, "real") && !has_row(&scenario, "comment"));
}

#[test]
fn view_worker_calls_require_a_refusal_test_and_lookalikes_do_not() {
    let source = SourceText::new(
        "src/a.rs",
        r#"
const PATTERN: &str = "pattern";
fn f() {
    crate::gui::thread_start::start_view_worker(PATTERN, work);
    PolledJob::start_for_view(
        "baseline", 1, work,
    );
    LatestWorker::new_for_view("preview", key, work, failed);
    OrderedWorker::new_for_view("vault-read");
    // start_view_worker("comment", work);
    let sample = "PolledJob::start_for_view(\"string\", 1, work)";
    restart_view_worker("different-free-function", work);
    worker . start_view_worker("method", work);
    OtherPolledJob::start_for_view("different-type", 1, work);
    OtherLatestWorker::new_for_view("unrelated-latest", key, work, failed);
    LatestWorker::new_for_view_later("unrelated-constructor", key, work, failed);
    OtherOrderedWorker::new_for_view("unrelated-ordered");
    OrderedWorker::new_for_view_later("unrelated-ordered-constructor");
    PolledJob::start_for_view_later("different-associated-function", 1, work);
}
fn start_view_worker(name: &str, work: Work) {}
"#,
    )
    .expect("read sample");
    let started = started_names(&[source]);
    let names = |names: &[&str]| names.iter().copied().map(str::to_owned).collect();
    assert_eq!(started, names(&["baseline", "pattern", "preview", "vault-read"]));
    for (covered, missing) in [
        (["baseline", "preview", "vault-read"], "pattern"),
        (["pattern", "preview", "vault-read"], "baseline"),
        (["baseline", "pattern", "vault-read"], "preview"),
        (["baseline", "pattern", "preview"], "vault-read"),
    ] {
        assert_eq!(
            refusal_problems(&started, &names(&covered)),
            [format!("{missing} is started and has no test")]
        );
    }
}

#[test]
fn a_thread_that_only_a_test_starts_keeps_no_row_alive() {
    const TEXT: &str = r#"
fn f() { start_thread("kept", g); }
#[cfg(test)]
mod tests {
    fn t() {
        start_thread("gone", g);
        start_view_worker("test-view", g);
        PolledJob::start_for_view("test-poll", 1, g);
    }
}
"#;
    let covered = ["gone", "kept", "test-poll", "test-view"]
        .map(str::to_owned)
        .into();
    for (path, expected) in [
        (
            "src/a.rs",
            &[
                "gone is listed and no longer started",
                "test-poll is listed and no longer started",
                "test-view is listed and no longer started",
            ][..],
        ),
        (
            "src/gui/thread_start.rs",
            &[
                "gone is listed and no longer started",
                "kept is listed and no longer started",
                "test-poll is listed and no longer started",
                "test-view is listed and no longer started",
            ][..],
        ),
    ] {
        let shipped = SourceText::new(path, TEXT)
            .unwrap_or_else(|| panic!("read sample"))
            .without_test_items(&["ui-harness"]);
        assert_eq!(
            refusal_problems(&started_names(&[shipped]), &covered),
            expected,
            "{path}"
        );
    }
    let scenario = SourceText::new("sample.rs", "row(\"a\"); // \"x\"")
        .unwrap_or_else(|| panic!("read sample"));
    assert!(has_row(&scenario, "a"));
    assert!(!has_row(&scenario, "x"));
}

#[test]
fn a_row_needs_a_test_that_runs() {
    for (text, expected) in [
        ("#[test]\nfn t() {}", None),
        ("/// Doc.\n#[test]\n#[cfg(unix)]\nfn t() {}", None),
        ("// #[test]\n// fn t() {}", Some("a.rs has no test t")),
        ("#[test]\nfn a() {}\nfn t() {}", Some("a.rs: t is no #[test]")),
        ("fn t() {}", Some("a.rs: t is no #[test]")),
        ("#[test]\nfn at() {}", Some("a.rs has no test t")),
        ("", Some("a.rs has no test t")),
    ] {
        let sample = SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(unit_row_problem(&sample, "t").as_deref(), expected, "{text}");
    }
    for &(name, file, test) in UNIT_TESTS {
        assert_eq!(unit_row_problem(&source(file), test), None, "{name}");
    }
}

/// The names of the functions of `text` with the signature of a step of a refusal scenario.
fn step_functions(text: &str) -> Vec<String> {
    const SIGNATURE: &str = "(ctx:&mutCtx<'_>,ui:&MainWindow)->bool";
    text.match_indices("fn ")
        .filter_map(|(at, word)| {
            let rest = &text[at + word.len()..];
            let end = rest.find(|ch| !name_character(ch))?;
            let (name, tail) = rest.split_at(end);
            let signature: String = tail.chars().filter(|ch| *ch != ' ').take(60).collect();
            signature
                .replace(",)", ")")
                .starts_with(SIGNATURE)
                .then(|| name.to_owned())
        })
        .collect()
}

/// The step functions of `source` that no table names.
fn steps_without_a_piece(source: &SourceText) -> Vec<String> {
    let text = flat(&source.code_and_strings());
    let compact = text.replace(' ', "").replace(",)", ")");
    step_functions(&text)
        .into_iter()
        .filter(|name| !compact.contains(&format!("(\"{name}\",{name})")))
        .collect()
}

#[test]
fn every_step_function_stands_in_a_table() {
    const LOAD: &str = "fn load(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool { true }";
    for (file, steps) in [
        ("thread_refusals.rs", 7),
        ("thread_refusals/library.rs", 5),
        ("thread_refusals/design.rs", 13),
    ] {
        let read = source(&format!("{ROWS}/{file}"));
        assert_eq!(steps_without_a_piece(&read), [] as [String; 0], "{file}");
        let found = step_functions(&flat(&read.code_and_strings()));
        assert!(found.len() >= steps, "{file}: only {found:?}");
    }
    // Each action on the design is a scenario of its own.
    let design = source(&format!("{ROWS}/thread_refusals/design.rs"));
    let design = flat(&design.code_and_strings());
    for name in [
        "text_compare",
        "sweep_exports",
        "merge_probe",
        "optimize",
        "pattern_of_candidate",
        "deep_solve",
        "after_an_edit",
        "planned_fix",
        "typical_zoning",
        "tilt_video",
        "job_curves",
    ] {
        let entry = format!("(\"{name}\", {name})");
        assert!(design.contains(&entry), "{name} stands in no table");
    }

    for (code, expected) in [
        (LOAD.to_owned(), &["load"][..]),
        (
            format!("{LOAD} const T: [(&str, Step); 1] = [(\"load\", load)];"),
            &[][..],
        ),
        (
            format!("{LOAD} const T: [(&str, Step); 1] = [(\"lod\", load)];"),
            &["load"][..],
        ),
        ("fn helper(ui: &MainWindow) -> bool { true }".to_owned(), &[][..]),
    ] {
        let sample = SourceText::new("a.rs", &code).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(steps_without_a_piece(&sample), expected, "{code}");
    }
}

/// The quoted thread name of the text of a row, empty for the short form.
fn row_thread(row: &str) -> String {
    row.split_once("thread:")
        .and_then(|(_, rest)| rest.split('"').nth(1))
        .unwrap_or_default()
        .to_owned()
}

/// Whether the condition of a next try is a missing refusal or a flag alone.
fn loose_condition(again: &str) -> bool {
    if again.contains("contains(CAUSE)") {
        return true;
    }
    let expression = again
        .trim()
        .trim_start_matches("&||")
        .trim()
        .trim_end_matches([',', ' ', '}']);
    !["&&", "||", "==", ">", "!"]
        .iter()
        .any(|operator| expression.contains(operator))
        && ["running()", "busy()", "exporting()"]
            .iter()
            .any(|flag| expression.ends_with(flag))
}

/// The threads of the rows of `source` whose next try is judged loosely.
fn loose_retries(source: &SourceText) -> Vec<String> {
    flat(&source.code_and_strings())
        .split("Row {")
        .skip(1)
        .filter_map(|part| {
            let row = part.split("};").next().unwrap_or_default();
            let (_, again) = row.rsplit_once("again:")?;
            loose_condition(again).then(|| row_thread(row))
        })
        .collect()
}

fn retry_sources() -> Vec<SourceText> {
    let mut files = vec![source(&format!("{ROWS}/thread_refusals.rs"))];
    files.extend(sources(&format!("{ROWS}/thread_refusals"), "rs"));
    for &(path, _) in WINDOW_ROWS {
        if path != "thread_refusals.rs" && !path.starts_with("thread_refusals/") {
            let path = format!("{ROWS}/{path}");
            if !files.iter().any(|file| file.path() == path) {
                files.push(source(&path));
            }
        }
    }
    files
}

fn missing_retry_sources<'a>(
    files: &[SourceText],
    paths: impl IntoIterator<Item = &'a str>,
) -> Vec<&'a str> {
    paths
        .into_iter()
        .filter(|path| {
            let full = format!("{ROWS}/{path}");
            files.iter().all(|file| file.path() != full)
        })
        .collect()
}

#[test]
fn no_retry_is_judged_by_a_flag_or_a_missing_refusal() {
    const FLAG_IS_THE_RESULT: [(&str, &str); 1] = [(
        "retarget-search",
        "a refused start takes the flag back in the same call",
    )];
    let files = retry_sources();
    let missing = missing_retry_sources(&files, WINDOW_ROWS.iter().map(|&(path, _)| path));
    assert!(missing.is_empty(), "retry rows in sources that were skipped: {missing:?}");
    assert_eq!(
        missing_retry_sources(
            &files,
            [
                "thread_refusals.rs",
                "thread_refusals/folder.rs",
                "thread_refusals/design/tune.rs",
                "thread_refusals/design/missing.rs",
            ]
        ),
        ["thread_refusals/design/missing.rs"]
    );
    let mut named: Vec<_> = files.iter().flat_map(loose_retries).collect();
    for (thread, why) in FLAG_IS_THE_RESULT {
        assert!(
            named.iter().any(|name| name == thread),
            "{thread} no longer needs its exception: {why}"
        );
    }
    named.retain(|name| FLAG_IS_THE_RESULT.iter().all(|(thread, _)| name != thread));
    assert_eq!(named, [] as [String; 0]);

    for (code, expected) in [
        (
            r#"let r = Row { thread: "a", again: &|| m.get_running(), };"#,
            &["a"][..],
        ),
        (
            r#"let r = Row { thread: "b", again: &|| !m.get_text().contains(CAUSE), };"#,
            &["b"][..],
        ),
        (
            r#"let r = Row { thread: "c", told: &|| m.get_text().contains(CAUSE), again: &|| m.get_open(), };"#,
            &[][..],
        ),
        (
            r#"let r = Row { thread: "d", again: &|| !m.get_running() && m.get_done(), };"#,
            &[][..],
        ),
    ] {
        let sample = SourceText::new("a.rs", code).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(loose_retries(&sample), expected, "{code}");
    }
}

#[test]
fn every_refused_start_is_a_row() {
    let file = source(&format!("{ROWS}/thread_refusals.rs"));
    let calls: Vec<_> = hits("refused-start-outside-a-row", &file, &["refused("])
        .into_iter()
        .filter(|hit| !hit.text.contains("fn refused("))
        .collect();
    assert_eq!(calls.len(), 1, "{calls:?}");
}

/// Every thread of the shipped app has a harness row or a named unit test.
///
/// The starts all go through the helpers of `START_CALLS`
/// (`every_thread_starts_through_the_helper`), and the names of `run_parts` are listed like
/// the others, so that a refused helper is shown to leave a complete result.
#[test]
fn every_started_thread_has_a_refusal_test() {
    examples();
    let mut missing = Vec::new();
    let mut covered = BTreeSet::new();
    for &(file, names) in WINDOW_ROWS {
        let scenario = source(&format!("{ROWS}/{file}"));
        for name in names {
            if !has_row(&scenario, name) {
                missing.push(format!("{file} has no row for {name}"));
            }
            covered.insert((*name).to_owned());
        }
    }
    for &(name, file, test) in UNIT_TESTS {
        if let Some(problem) = unit_row_problem(&source(file), test) {
            missing.push(format!("{problem} for {name}"));
        }
        covered.insert(name.to_owned());
    }
    let started = started_names(&production_sources());
    assert!(started.contains("rough-plan"), "{started:?}");
    missing.extend(refusal_problems(&started, &covered));
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}
