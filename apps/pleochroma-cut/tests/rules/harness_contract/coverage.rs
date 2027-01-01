//! Source facts about the evidence of the coverage pass.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{Breach, SourceText, flat};

use super::{contract_breaches, harness_sources};
use crate::{hits, known::assert_known, name_character, settle::body};

mod effects;
mod leftovers;
mod passes;
mod ranges;
mod states_rules;

const HOST: &str = "tests/ui_harness/scenarios/coverage.rs";
const PRESSES: &str = "tests/ui_harness/scenarios/coverage/reach_presses.rs";

#[test]
fn one_function_steps_a_slider() {
    const STEPPER: &str = "src/harness_kit/driving/fields.rs";
    const RULE: &str = "harness_field-step";
    let mut files = sources("src/harness_kit", "rs");
    files.push(source(HOST));
    files.extend(sources("tests/ui_harness/scenarios/coverage", "rs"));

    let mut stepping: Vec<_> = files
        .iter()
        .flat_map(|file| {
            hits(
                RULE,
                file,
                &[
                    "invoke_accessible_increment_action(",
                    "invoke_accessible_decrement_action(",
                ],
            )
        })
        .map(|breach| breach.path)
        .collect();
    stepping.dedup();
    assert_eq!(stepping, [STEPPER]);

    let own: Vec<_> = files
        .iter()
        .flat_map(|file| hits(RULE, file, &["fn touch_in("]))
        .collect();
    assert_eq!(own, [] as [Breach; 0]);
}

/// What is wrong with the way the step strip asks for its published design.
fn strip_problems(body: &str) -> Vec<&'static str> {
    let mut problems = Vec::new();
    match body.find("Skip::for_missing(") {
        None => problems.extend(["no question for the design", "the skip is not told"]),
        Some(asked) => {
            if body.find("launch(").is_some_and(|started| started < asked) {
                problems.push("the question comes too late");
            }
            if !body[asked..].contains("ctx.skip(") {
                problems.push("the skip is not told");
            }
        }
    }
    if body.contains("let _ = wait_until") {
        problems.push("a wait is thrown away");
    }
    problems
}

#[test]
fn the_step_strip_asks_for_its_design_before_it_starts() {
    for (sample, expected) in [
        (
            "{ launch(ctx, b, w); }",
            &["no question for the design", "the skip is not told"][..],
        ),
        (
            "{ launch(ctx, b, w); if let Some(s) = Skip::for_missing(&d) { ctx.skip(s); return; } }",
            &["the question comes too late"][..],
        ),
        (
            "{ if let Some(s) = Skip::for_missing(&d) { ctx.skip(s); return; } launch(ctx, b, w); \
             let _ = wait_until(t, c); }",
            &["a wait is thrown away"][..],
        ),
        (
            "{ if let Some(s) = Skip::for_missing(&d) { ctx.skip(s); return; } launch(ctx, b, w); }",
            &[][..],
        ),
    ] {
        assert_eq!(strip_problems(sample), expected, "{sample}");
    }

    let code = body(&source(PRESSES), "fn cutting_strip(").expect("the piece of the step strip");
    assert_eq!(strip_problems(&flat(&code)), [] as [&str; 0]);
}

#[test]
fn an_inclusion_of_the_planner_states_is_a_real_one() {
    const RULE: &str = "harness_made-inclusion";
    const WRITE: &str = "set_inclusion_rows(";
    for (code, expected) in [
        ("model.set_inclusion_rows(rows);", 1),
        ("// model.set_inclusion_rows(rows);", 0),
    ] {
        let sample = SourceText::new("tests/ui_harness/a.rs", code).expect("a Rust source sample");
        assert_eq!(hits(RULE, &sample, &[WRITE]).len(), expected, "{code}");
    }
    let written: Vec<_> = sources("tests/ui_harness", "rs")
        .iter()
        .flat_map(|file| hits(RULE, file, &[WRITE]))
        .collect();
    assert_eq!(written, [] as [Breach; 0]);

    for (path, item) in [
        (
            "tests/ui_harness/scenarios/coverage/overlays/passes.rs",
            "fn prepare_planner(",
        ),
        (
            "tests/ui_harness/scenarios/coverage/reach_presses/jobs.rs",
            "fn planner_unit(",
        ),
        (
            "tests/ui_harness/scenarios/coverage/windows_more.rs",
            "fn planner_block_inclusions(",
        ),
    ] {
        let code = body(&source(path), item).expect("a state with an inclusion");
        assert!(calls(&code, "add_sphere("), "{path}: {item}");
    }

    let excused: Vec<_> = source("tests/ui_harness/coverage_allow.rs")
        .literals()
        .into_iter()
        .filter(|literal| literal.text.contains("InclusionSection|\"Remove\""))
        .map(|literal| literal.text)
        .collect();
    assert_eq!(excused, [] as [String; 0]);

    let reasons: Vec<_> = sources("tests/ui_harness/scenarios", "rs")
        .iter()
        .filter(|file| file.code_and_strings().contains("needs an imported mesh"))
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(reasons, [] as [String; 0]);
}

/// Texts that let a reach press count without its effect, or write the state it needs.
const THROWN_AWAY: [&str; 8] = [
    "fn quiet(",
    "fn drop_captures(",
    "fn activate(",
    "set_can_undo(",
    "set_solve_running(",
    "set_rows(",
    "record_activation(",
    "let _ = wait_until",
];

#[test]
fn no_reach_press_is_thrown_away() {
    const RULE: &str = "harness_reach-press";
    for form in THROWN_AWAY {
        for (code, expected) in [
            (format!("{form};"), 1),
            (format!("// {form}"), 0),
            (format!("let a = {form:?};"), 0),
        ] {
            let sample =
                SourceText::new("tests/ui_harness/a.rs", &code).expect("a Rust source sample");
            assert_eq!(hits(RULE, &sample, &[form]).len(), expected, "{code}");
        }
    }

    let mut files = vec![source(PRESSES)];
    files.extend(sources(
        "tests/ui_harness/scenarios/coverage/reach_presses",
        "rs",
    ));
    let thrown: Vec<_> = files
        .iter()
        .flat_map(|file| hits(RULE, file, &THROWN_AWAY))
        .collect();
    assert_eq!(thrown, [] as [Breach; 0]);

    let mut pressing: Vec<_> = files
        .iter()
        .flat_map(|file| holders(&file.code(), "driving::press("))
        .collect();
    pressing.sort_unstable();
    pressing.dedup();
    assert_eq!(
        pressing,
        [
            "asks_for_file_within",
            "cancel_locate_hdr",
            "header_states",
            "opens_within",
            "press_for",
            "press_in_banner",
            "press_refused",
        ]
    );
    let helpers = source("tests/ui_harness/scenarios/coverage/reach_presses/helpers.rs");
    let copy = compact(&body(&helpers, "fn copies_within(").expect("the clipboard route"));
    assert!(
        copy.ends_with("{copied_by(ctx,what,control,text,limit,driving::press)}"),
        "{copy}"
    );
    let copied = compact(&body(&helpers, "fn copied_by(").expect("the clipboard verdict"));
    let copy_effect = [
        "letcredit=matchpress(ctx.app,control)",
        "copies.extend(harness_support::take_clipboard_writes());",
        "letmatching=matches!(copies.as_slice(),[copy]ifcopy.contains(text));",
        "letaccepted=ctx.expect(matching,",
        "credit.judge(accepted);",
    ];
    assert!(in_order(&copied, &copy_effect), "{copied}");
    assert!(!in_order(
        &copied.replace("ctx.expect(matching,", "ctx.expect(true,"),
        &copy_effect
    ));

    let jobs = source("tests/ui_harness/scenarios/coverage/reach_presses/jobs.rs");
    let hdr = compact(&body(&jobs, "fn cancel_locate_hdr(").expect("Locate HDR Map cancellation"));
    let hdr_effect = [
        "harness_support::queue_picker_cancel();",
        "letcredit=matchdriving::press(ctx.app,control)",
        "letparked=ctx.wait_for(",
        "letfinished=ctx.wait_for(",
        "letdrained=ctx.expect(",
        "letunchanged=ctx.expect(",
        "letaccepted=parked&&finished&&drained&&unchanged;credit.judge(accepted);accepted}",
    ];
    assert!(in_order(&hdr, &hdr_effect), "{hdr}");
    assert!(!in_order(
        &hdr.replace("credit.judge(accepted);", "credit.judge(true);"),
        &hdr_effect
    ));
}

#[test]
fn the_check_of_the_intervals_makes_no_credit() {
    let code = flat(&source(HOST).code());
    let made: Vec<_> = code.match_indices("Credit::callback(").collect();
    assert_eq!(made.len(), 1, "the host makes its credit in one place");
    assert!(
        code[..made[0].0].ends_with("self.ledger.then(|| effects::"),
        "the credit is made without asking the ledger",
    );
    for gone in [
        "effects::discover(",
        "effects::Outcome::Synthetic",
        "record_callback(",
    ] {
        assert!(!code.contains(gone), "the host records by itself: {gone}");
    }

    let samples: Vec<_> = [
        (HOST, "credit.reached();"),
        ("tests/ui_harness/scenarios/library.rs", "credit.reached();"),
        (
            "tests/ui_harness/scenarios/library.rs",
            "fault.reached(); // credit.reached()",
        ),
    ]
    .into_iter()
    .map(|(path, code)| SourceText::new(path, code).expect("a Rust source sample"))
    .collect();
    let breaches = contract_breaches(&samples);
    assert!(
        matches!(
            breaches.as_slice(),
            [breach] if breach.rule == "harness_reached"
                && breach.path == "tests/ui_harness/scenarios/library.rs"
        ),
        "{} breach(es) among the samples",
        breaches.len()
    );
}

/// Whether `text` is the name of a callback: `SomeModel.some_name`.
pub(super) fn names_a_callback(text: &str) -> bool {
    text.split_once('.').is_some_and(|(model, callback)| {
        model.ends_with("Model")
            && model.chars().all(|ch| ch.is_ascii_alphanumeric())
            && !callback.is_empty()
            && callback
                .chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
    })
}

#[test]
fn the_host_of_the_rows_names_no_callback() {
    for (sample, expected) in [
        ("LibraryModel.copy_text", true),
        ("coverage pass: {key}", false),
        ("Model.name of a row", false),
    ] {
        assert_eq!(names_a_callback(sample), expected, "{sample}");
    }

    let named: Vec<_> = source(HOST)
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .filter(|text| names_a_callback(text))
        .collect();
    assert_eq!(named, [] as [String; 0]);
}

/// The rule name of a minus asked of the unsigned angle text of the tier table.
const ANGLE_SIGN: &str = "harness_angle-sign";

/// Each place that asks the angle text of the tier table whether it starts with a minus.
fn sign_tests(source: &SourceText) -> Vec<Breach> {
    const ASKED: &str = ".starts_with('-')";
    let (compact, lines) = compacted(&source.code_and_strings());
    let text: Vec<_> = source.text().lines().map(str::trim).collect();
    compact
        .match_indices(ASKED)
        .filter(|&(at, _)| is_table_angle(&compact[..at]))
        .map(|(at, _)| {
            let line = lines[at];
            Breach {
                path: source.path().to_owned(),
                line,
                rule: ANGLE_SIGN,
                text: text.get(line - 1).copied().unwrap_or_default().to_owned(),
                words: Vec::new(),
            }
        })
        .collect()
}

/// `code` without its white space, and for each of its bytes the line it stands on.
fn compacted(code: &str) -> (String, Vec<usize>) {
    let mut compact = String::new();
    let mut lines = Vec::new();
    for (index, line) in code.lines().enumerate() {
        for ch in line.chars().filter(|ch| !ch.is_whitespace()) {
            compact.push(ch);
            lines.extend(std::iter::repeat_n(index + 1, ch.len_utf8()));
        }
    }
    (compact, lines)
}

/// Whether the expression that ends `before` is the angle text of a tier row.
fn is_table_angle(before: &str) -> bool {
    const CALL: &str = "tier_angle(";
    let receiver = before.trim_end_matches(".as_str()");
    receiver.ends_with("angle_full")
        || receiver
            .rfind(CALL)
            .is_some_and(|at| closes_at_end(&receiver[at + CALL.len()..]))
}

/// Whether the parenthesis opened just before `arguments` closes with its last character.
fn closes_at_end(arguments: &str) -> bool {
    let mut depth = 1_usize;
    for (at, ch) in arguments.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return at + 1 == arguments.len();
                }
            }
            _ => {}
        }
    }
    false
}

#[test]
fn a_harness_test_never_asks_a_table_angle_for_its_sign() {
    for (code, expected) in [
        ("tier.angle_full.starts_with('-')", 1),
        ("tier.angle_full\n    .starts_with('-')", 1),
        ("tier_angle(&ui, row).starts_with('-')", 1),
        (r#"name.starts_with("-")"#, 0),
        ("name.starts_with('-')", 0),
        ("// x.starts_with('-')", 0),
        ("// tier.angle_full.starts_with('-')", 0),
    ] {
        let sample = SourceText::new("tests/ui_harness/a.rs", code).expect("a Rust source sample");
        assert_eq!(sign_tests(&sample).len(), expected, "{code}");
    }

    let breaches: Vec<_> = sources("tests/ui_harness", "rs")
        .iter()
        .flat_map(sign_tests)
        .collect();
    assert_eq!(breaches, [] as [Breach; 0]);
}

const SETUPS: &str = "tests/ui_harness/scenarios/coverage/setups.rs";
const SHEETS: &str = "tests/ui_harness/scenarios/coverage/reach_presses/editor_sheets.rs";
const STATES_REACH: &str = "tests/ui_harness/scenarios/coverage/states_reach.rs";
const CHECKED_STATE: &str = "tests/ui_harness/scenarios/coverage/rows_checked_state.rs";

/// The names of the functions of `code` in which `call` stands.
fn holders(code: &str, call: &str) -> Vec<String> {
    code.match_indices(call)
        .filter_map(|(at, _)| {
            let before = &code[..at];
            let name = &before[before.rfind("fn ")? + 3..];
            Some(name.chars().take_while(|&ch| name_character(ch)).collect())
        })
        .collect()
}

/// Whether `code` calls `name`, which ends with `(`, and not a longer name that ends like it.
fn calls(code: &str, name: &str) -> bool {
    code.match_indices(name)
        .any(|(at, _)| !code[..at].ends_with(name_character))
}

/// The text between the parentheses of the first `call`, which ends with `(`.
fn arguments<'a>(code: &'a str, call: &str) -> Option<&'a str> {
    let start = code.find(call)? + call.len();
    let mut depth = 1_usize;
    for (at, ch) in code[start..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&code[start..start + at]);
                }
            }
            _ => {}
        }
    }
    None
}

#[test]
fn set_baseline_is_judged_by_its_own_label() {
    let mut files = sources("tests/ui_harness/scenarios/coverage/reach_presses", "rs");
    files.extend([SETUPS, STATES_REACH].map(source));
    let codes: Vec<_> = files.iter().map(SourceText::code).collect();

    let waiting: Vec<_> = codes
        .iter()
        .flat_map(|code| holders(code, "get_has_snapshot("))
        .collect();
    assert_eq!(waiting, ["set_baseline"]);
    assert!(
        codes
            .iter()
            .all(|code| !code.contains("invoke_snapshot_design(")),
        "Set Baseline is pressed beside the helper"
    );
    let presses: usize = codes
        .iter()
        .map(|code| code.matches("invoke_set_baseline(").count())
        .sum();
    assert_eq!(presses, 1);

    let helper = body(&source(SETUPS), "fn set_baseline(").expect("the helper of Set Baseline");
    let helper = flat(&helper);
    assert!(
        arguments(&helper, "baseline_was_set(")
            .is_some_and(|inside| inside.contains("get_has_snapshot(")),
        "the held flag is judged without the label: {helper}"
    );

    for (path, item) in [
        (SETUPS, "fn snapshot_and_open_compare("),
        (SHEETS, "fn compare_with_baseline("),
        (STATES_REACH, "fn compare_to_baseline("),
    ] {
        let code = body(&source(path), item).expect("a function that sets a Baseline");
        assert!(calls(&code, "set_baseline("), "{path}: {item}");
    }
}

#[test]
fn no_checked_row_answers_the_unsaved_question() {
    let file = source(CHECKED_STATE);
    let discards = hits(
        "harness_unsaved-discard",
        &file,
        &["invoke_unsaved_dialog_discard("],
    );
    assert_eq!(discards, [] as [Breach; 0]);

    let helper = body(&file, "fn save_and_reopen(").expect("the helper of Save As and Open");
    let helper = flat(&helper);
    let save = helper.find("invoke_save_native_as()").expect("Save As");
    let open = helper.find("invoke_open_native()").expect("File > Open");
    assert!(
        helper[save..open].contains("unclean_after_save("),
        "the save is not judged: {helper}"
    );
    let opened = &helper[open..];
    let judged = opened
        .find("unclean_after_save(")
        .expect("the question of File > Open is judged");
    assert!(
        opened[judged..].contains("invoke_unsaved_dialog_cancel()"),
        "the question is left open: {helper}"
    );
}

/// Match the live calls in one body, in execution order.
fn in_order(mut rest: &str, calls: &[&str]) -> bool {
    calls.iter().all(|call| {
        let Some((_, tail)) = rest.split_once(*call) else {
            return false;
        };
        rest = tail;
        true
    })
}

fn compact(body: &str) -> String {
    body.chars().filter(|ch| !ch.is_whitespace()).collect()
}

#[test]
fn no_click_pass_hides_a_message_itself() {
    leftovers::check();
}

#[test]
fn the_engine_never_claims_a_combo_box() {
    const OVERLAYS: &str = "tests/ui_harness/scenarios/coverage/overlays.rs";
    const FIELDS: &str = "src/harness_kit/driving/fields.rs";
    let flat_body = |path: &str, item: &str| {
        let code = body(&source(path), item);
        flat(&code.unwrap_or_else(|| panic!("{path}: no {item}")))
    };
    for path in [
        "src/harness_kit/ctx.rs",
        "src/harness_kit/secondary.rs",
        OVERLAYS,
        "tests/ui_harness/scenarios/coverage/windows_reach.rs",
    ] {
        let admits = flat_body(path, "fn admits(");
        assert!(admits.contains("engine_presses("), "{path}: {admits}");
    }
    let presses = flat_body("src/harness_kit/smoke.rs", "fn engine_presses(");
    assert!(presses.contains("AccessibleRole::Combobox"), "{presses}");

    let visit = flat_body(OVERLAYS, "fn touch_fields(");
    assert!(
        visit.contains("touch_fields_with_deferred(scope, whole, window, deny, admit,"),
        "{visit}"
    );
    let scoped = flat_body(OVERLAYS, "fn touch_fields_with_deferred(");
    assert!(scoped_combo_visit(&scoped), "{scoped}");
    assert!(!scoped_combo_visit(&scoped.replace(", scope,", ", whole,")));
    assert!(!scoped_combo_visit(
        &scoped.replace("!left_alone(deny, control)", "true")
    ));

    let fields = flat_body(FIELDS, "fn touch_scoped_fields(");
    assert!(
        fields.contains("let Some(initial) = scope() else"),
        "{fields}"
    );
    assert!(fields.contains("&& admits(control)"), "{fields}");
    assert!(
        fields.contains("touch_current(whole, window, scope, field)"),
        "{fields}"
    );
    let driver = flat_body(FIELDS, "fn touch_current(");
    assert!(
        driver.contains("field.site.role == AccessibleRole::Combobox { pick_and_put_back("),
        "{driver}"
    );

    let comments: Vec<_> = source(OVERLAYS)
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    let told = flat(&comments.join(" "));
    assert!(
        !told.contains("check box and combo box inside the overlay is pressed once"),
        "{told}"
    );
}

fn scoped_combo_visit(visit: &str) -> bool {
    let code = pleochroma_rules::squeezed(visit);
    code.contains("driving::touch_scoped_fields(whole,window,scope,")
        && code.contains(
            "admit(control)&&(control.role!=AccessibleRole::Combobox||!left_alone(deny,control))",
        )
}

/// The rule name of a text of a harness whose line ends were lost.
const SPACES: &str = "harness_spaces";

/// Whether three or more spaces stand between two characters that are not white space.
fn has_space_run(text: &str) -> bool {
    let mut spaces = 0_usize;
    let mut after_text = false;
    for ch in text.chars() {
        if ch == ' ' {
            spaces += 1;
            continue;
        }
        if spaces >= 3 && after_text && !ch.is_whitespace() {
            return true;
        }
        spaces = 0;
        after_text = !ch.is_whitespace();
    }
    false
}

/// Each string of `source` with such a run, but for the console lines laid out in columns.
fn space_runs(source: &SourceText) -> Vec<Breach> {
    source
        .literals()
        .into_iter()
        .filter(|literal| {
            !literal.text.starts_with("ui-harness:")
                && !literal.text.starts_with("uiprobe:")
                && has_space_run(&literal.text)
        })
        .map(|literal| Breach {
            path: source.path().to_owned(),
            line: literal.line,
            rule: SPACES,
            text: literal.text,
            words: Vec::new(),
        })
        .collect()
}

#[test]
fn a_harness_text_has_no_run_of_spaces() {
    for (code, expected) in [
        ("let a = \"a {},          b\";", 1),
        ("let a = \"a {}, \\\n          b\";", 0),
        ("let a = \"a  b\";", 0),
        ("let a = \"ui-harness:   smoke {}\";", 0),
        ("let a = \"   lead and trail   \";", 0),
        ("// \"a {},          b\"", 0),
    ] {
        let sample = SourceText::new("tests/ui_harness/a.rs", code).expect("a Rust source sample");
        assert_eq!(space_runs(&sample).len(), expected, "{code}");
    }

    let breaches: Vec<_> = harness_sources().iter().flat_map(space_runs).collect();
    assert!(
        breaches
            .iter()
            .all(|breach| !breach.path.ends_with("coverage/reach_presses/panels.rs")),
        "the note of the Material Menu lost a line end"
    );
    assert_known(SPACES, &breaches);
}

/// The lines of the comments of `source` that tell of a run or name an old task.
fn run_stories(source: &SourceText) -> Vec<usize> {
    const FORMS: [&str; 3] = [
        concat!("run of ", "20"),
        concat!("runs up ", "to"),
        concat!("K1", "."),
    ];
    source
        .comments()
        .into_iter()
        .filter(|comment| FORMS.iter().any(|form| comment.text.contains(form)))
        .map(|comment| comment.line)
        .collect()
}

#[test]
fn no_comment_of_the_coverage_pass_tells_of_a_run() {
    for (code, expected) in [
        (concat!("// (the run of ", "2026-12-01: no"), &[1][..]),
        (concat!("/// runs up ", "to 2026-11-18"), &[1][..]),
        ("// a run of the plan", &[][..]),
        (concat!("let a = \"run of ", "2026\";"), &[][..]),
    ] {
        let sample = SourceText::new("tests/ui_harness/a.rs", code).expect("a Rust source sample");
        assert_eq!(run_stories(&sample), expected, "{code}");
    }

    for name in [
        "coverage.rs",
        "coverage/interval_check.rs",
        "coverage/interval_check/direct_invocation.rs",
        "coverage/overlay_states.rs",
        "coverage/overlays.rs",
        "coverage/rows_cancel.rs",
        "coverage/rows_checked.rs",
        "coverage/rows_checked_state.rs",
        "coverage/reach_presses/panels.rs",
        "coverage/reach_presses/editor_sheets.rs",
    ] {
        let file = source(&format!("tests/ui_harness/scenarios/{name}"));
        assert_eq!(run_stories(&file), [] as [usize; 0], "{name}");
    }
}

/// The paths of the files that hold a string literal equal to `literal`.
fn files_with_literal(literal: &str, sources: &[SourceText]) -> Vec<String> {
    sources
        .iter()
        .filter(|file| file.literals().iter().any(|found| found.text == literal))
        .map(|file| file.path().to_owned())
        .collect()
}

#[test]
fn every_long_button_of_the_wizard_is_denied() {
    let samples: Vec<SourceText> = [
        ("a.rs", "const A: &str = \"prepare photos\";"),
        ("b.rs", "fn f() { g(\"prepare photos\"); }"),
        ("c.rs", "// \"prepare photos\"\nfn f() {}"),
    ]
    .into_iter()
    .filter_map(|(path, text)| SourceText::new(path, text))
    .collect();
    assert_eq!(
        files_with_literal("prepare photos", &samples),
        ["a.rs", "b.rs"]
    );

    let harness = sources("tests/ui_harness", "rs");
    for label in [
        "prepare photos",
        "start fit",
        "refine geometry",
        "fit zone",
        "suggest from the photos",
        "export report",
    ] {
        assert_eq!(
            files_with_literal(label, &harness),
            ["tests/ui_harness/scenarios/coverage/windows_reach.rs"],
            "{label}"
        );
    }
}
