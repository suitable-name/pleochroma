//! Rules about how scenarios and states of the UI harness are written.
//!
//! Each rule reads the code with comments and literals blank, and with white space kept only
//! between two name characters, so a line break or a space never changes what it finds.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{Breach, SourceText};

use super::{hits, known::assert_known, name_character};

mod allow_list;
mod answers;
mod click_pass;
mod hidden;
mod joined;
mod named;
mod old_words;
mod openers;
mod picture_header;
mod replacements;
mod screen_names;
mod stone_menu;

/// A guard that is made and thrown away in one statement.
const THROWN: &str = "harness_thrown-guard";
/// A setup error that is printed and then forgotten.
const PRINTED: &str = "harness_printed-error";
/// A state step that says nothing when what it needs is missing.
const SILENT: &str = "harness_silent-step";
/// A wait for a word of a status line to go away.
const STATUS_WORD: &str = "harness_status-word";
/// A one-time fault whose scenario never asks whether the app met it.
const UNASKED: &str = "harness_unasked-fault";

/// The starts of the names of the calls that arm a one-time fault.
const FAULT_CALLS: [&str; 3] = ["refuse_next_", "fail_next_", "panic_next_"];

/// The scenario files whose faults must all be asked about.
const ASKED: [&str; 3] = [
    "tests/ui_harness/scenarios/retarget_races.rs",
    "tests/ui_harness/scenarios/retarget_refusals.rs",
    "tests/ui_harness/scenarios/save_refusals.rs",
];

/// The calls that return a hold or a fault. A name that ends in `_` is a prefix.
const GUARD_CALLS: &[&str] = &[
    "refuse_next_",
    "fail_next_",
    "panic_next_",
    "set_next_",
    "hold_auto_solve_off(",
    "hold_physics_section(",
    "hold_render_jobs(",
    "hold_cutting_design_busy(",
    "force_color_setup_failure(",
    "hold_design_library(",
    ".hold_next(",
    ".block(",
    ".block_only(",
];

/// The code of a file packed together, with the line of each byte.
struct Packed {
    text: String,
    lines: Vec<usize>,
}

/// One function: where its signature starts and where its body opens and closes.
struct Function {
    start: usize,
    open: usize,
    end: usize,
}

/// One `if`: the text of its condition, and where its block opens and closes.
struct Branch {
    at: usize,
    condition_start: usize,
    open: usize,
    end: usize,
}

impl Packed {
    fn new(source: &SourceText) -> Self {
        Self::pack(&source.code())
    }

    /// Packs `code`, which keeps the lines of its file.
    fn pack(code: &str) -> Self {
        let mut text = String::new();
        let mut lines = Vec::new();
        let mut line = 1;
        let mut gap = false;
        for ch in code.chars() {
            if ch == '\n' {
                line += 1;
            }
            if ch.is_whitespace() {
                gap = true;
                continue;
            }
            if gap && name_character(ch) && text.ends_with(name_character) {
                text.push(' ');
                lines.push(line);
            }
            gap = false;
            text.push(ch);
            lines.extend(std::iter::repeat_n(line, ch.len_utf8()));
        }
        Self { text, lines }
    }

    /// The places where the word `word` starts, not inside a longer name.
    fn words<'a>(&'a self, word: &'a str) -> impl Iterator<Item = usize> + 'a {
        self.text.match_indices(word).filter_map(move |(at, _)| {
            let before = self.text[..at].ends_with(name_character);
            let after = self.text[at + word.len()..].starts_with(name_character);
            (!before && !after).then_some(at)
        })
    }

    /// The `{` that opens the block that follows `from`, outside of brackets.
    fn block_open(&self, from: usize) -> Option<usize> {
        let mut depth = 0_usize;
        let mut previous = '\0';
        for (offset, ch) in self.text[from..].char_indices() {
            match ch {
                '(' | '[' => depth += 1,
                ')' | ']' => depth = depth.checked_sub(1)?,
                '{' if depth == 0 => return Some(from + offset),
                ';' if depth == 0 => return None,
                '>' if depth == 0 && previous == '=' => return None,
                _ => {}
            }
            previous = ch;
        }
        None
    }

    /// The `}` that closes the block opened at `open`.
    fn block_end(&self, open: usize) -> Option<usize> {
        let mut depth = 0_usize;
        for (offset, ch) in self.text[open..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(open + offset);
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn functions(&self) -> Vec<Function> {
        self.words("fn")
            .filter(|&start| {
                self.text[start + "fn".len()..]
                    .strip_prefix(' ')
                    .is_some_and(|rest| rest.starts_with(name_character))
            })
            .filter_map(|start| {
                let open = self.block_open(start)?;
                let end = self.block_end(open)?;
                Some(Function { start, open, end })
            })
            .collect()
    }

    fn branches(&self) -> Vec<Branch> {
        self.words("if")
            .filter_map(|at| {
                let condition_start = at + "if".len();
                let open = self.block_open(condition_start)?;
                let end = self.block_end(open)?;
                Some(Branch {
                    at,
                    condition_start,
                    open,
                    end,
                })
            })
            .collect()
    }

    /// Whether the condition of `branch` binds with `pattern`, alone or behind `&&`.
    fn binds(&self, branch: &Branch, pattern: &str) -> bool {
        let condition = self.text[branch.condition_start..branch.open].trim_start();
        condition.starts_with(pattern) || condition.contains(&format!("&&{pattern}"))
    }

    fn breach(&self, source: &SourceText, rule: &'static str, at: usize) -> Breach {
        let line = self.lines.get(at).copied().unwrap_or(1);
        let text = source.text().lines().nth(line - 1).map(str::trim);
        Breach {
            path: source.path().to_owned(),
            line,
            rule,
            text: text.unwrap_or_default().to_owned(),
            words: Vec::new(),
        }
    }

    /// The statements of the file with the byte each starts at and whether a `;` ends it.
    fn statements(&self) -> Vec<(usize, &str, bool)> {
        let mut found = Vec::new();
        let mut start = 0;
        for (at, ch) in self.text.char_indices() {
            if matches!(ch, ';' | '{' | '}') {
                found.push((start, &self.text[start..at], ch == ';'));
                start = at + 1;
            }
        }
        found
    }
}

/// Where the first call of a guard stands in `statement`.
fn guard_call(statement: &str) -> Option<usize> {
    GUARD_CALLS
        .iter()
        .flat_map(|&name| {
            statement.match_indices(name).filter_map(move |(at, _)| {
                if !name.starts_with('.') && statement[..at].ends_with(name_character) {
                    return None;
                }
                let called = !name.ends_with('_')
                    || statement[at + name.len()..]
                        .trim_start_matches(name_character)
                        .starts_with('(');
                called.then_some(at)
            })
        })
        .min()
}

/// The places where a hold or a fault loses its guard in the statement that makes it.
///
/// A call that is the last expression of a block has no `;` and is returned to the caller.
fn thrown_guards(source: &SourceText) -> Vec<Breach> {
    let packed = Packed::new(source);
    packed
        .statements()
        .into_iter()
        .filter(|&(_, statement, ended)| ended && !statement.contains(".for_scenario()"))
        .filter_map(|(start, statement, _)| {
            let at = guard_call(statement)?;
            let bare = statement[..at]
                .chars()
                .all(|ch| name_character(ch) || ch == ':' || ch == '.');
            (bare || statement.starts_with("let _="))
                .then(|| packed.breach(source, THROWN, start + at))
        })
        .collect()
}

/// One `let` that binds a one-time fault: where it starts, where it ends and the name.
struct FaultBinding<'a> {
    at: usize,
    after: usize,
    name: &'a str,
}

/// Whether `value` calls a function whose name begins with `prefix`.
fn calls(value: &str, prefix: &str) -> bool {
    value.match_indices(prefix).any(|(at, _)| {
        !value[..at].ends_with(name_character)
            && value[at + prefix.len()..]
                .trim_start_matches(name_character)
                .starts_with('(')
    })
}

/// The `let` statements whose right side arms a one-time fault.
///
/// A binding to `_` is a thrown guard, which [`thrown_guards`] refuses.
fn fault_bindings(packed: &Packed) -> Vec<FaultBinding<'_>> {
    packed
        .statements()
        .into_iter()
        .filter_map(|(at, statement, _)| {
            let (pattern, value) = statement.strip_prefix("let ")?.split_once('=')?;
            let name = pattern.split(':').next()?;
            let name = name.strip_prefix("mut ").unwrap_or(name);
            let arms = FAULT_CALLS.iter().any(|&prefix| calls(value, prefix));
            (arms && name != "_").then_some(FaultBinding {
                at,
                after: at + statement.len(),
                name,
            })
        })
        .collect()
}

/// Whether `rest` asks the guard `name` about its fault or keeps it for the scenario.
fn asked(rest: &str, name: &str) -> bool {
    [".reached()", ".for_scenario()"].iter().any(|question| {
        let call = format!("{name}{question}");
        rest.match_indices(&call)
            .any(|(at, _)| !rest[..at].ends_with(name_character))
    })
}

/// The faults that nothing in the rest of their function asks about.
fn unasked_faults(source: &SourceText) -> Vec<Breach> {
    let packed = Packed::new(source);
    let functions = packed.functions();
    fault_bindings(&packed)
        .into_iter()
        .filter(|binding| {
            let end = functions
                .iter()
                .filter(|function| function.open < binding.at && binding.at < function.end)
                .map(|function| function.end)
                .min()
                .unwrap_or(packed.text.len());
            !asked(&packed.text[binding.after..end], binding.name)
        })
        .map(|binding| packed.breach(source, UNASKED, binding.at))
        .collect()
}

/// The `if let Err` blocks that only print the error.
fn printed_errors(source: &SourceText) -> Vec<Breach> {
    const TOLD: [&str; 5] = ["return Err", "expect(", ".add(", ".add_simple(", "fail("];
    let packed = Packed::new(source);
    packed
        .branches()
        .into_iter()
        .filter(|branch| packed.binds(branch, "let Err("))
        .filter(|branch| {
            let block = &packed.text[branch.open..=branch.end];
            (block.contains("println!(") || block.contains("eprintln!("))
                && !TOLD.iter().any(|told| block.contains(told))
        })
        .map(|branch| packed.breach(source, PRINTED, branch.at))
        .collect()
}

/// The `if let Some` blocks of a state step that have no answer for `None`.
fn silent_steps(source: &SourceText) -> Vec<Breach> {
    let packed = Packed::new(source);
    let branches = packed.branches();
    let mut found = Vec::new();
    for function in packed.functions() {
        if !packed.text[function.start..function.open].ends_with("->Result<(),String>") {
            continue;
        }
        let body = function.open + 1..function.end;
        found.extend(
            branches
                .iter()
                .filter(|branch| body.contains(&branch.at) && body.contains(&branch.end))
                .filter(|branch| packed.binds(branch, "let Some("))
                .filter(|branch| {
                    let answered = packed.text[branch.end + 1..].starts_with("else")
                        || packed.text[branch.open..=branch.end].contains("return Err");
                    !answered
                })
                .map(|branch| packed.breach(source, SILENT, branch.at)),
        );
    }
    found
}

/// The places where a scenario asks whether the status line has lost the word "Solving". A
/// text that says a comparison failed has lost it too.
fn waits_for_a_word_to_go(source: &SourceText) -> Vec<Breach> {
    let packed = Packed::pack(&source.code_and_strings());
    packed
        .text
        .match_indices(".get_status().contains(\"Solving\")")
        .map(|(at, _)| packed.breach(source, STATUS_WORD, at))
        .collect()
}

/// The programs that run scenarios.
const MAINS: [&str; 3] = [
    "tests/ui_harness/main.rs",
    "tests/ui_screens/main.rs",
    "tests/tutorial_videos/main.rs",
];

/// Where `name` is called: the word followed by its bracket.
fn calls_of<'a>(packed: &'a Packed, name: &'a str) -> impl Iterator<Item = usize> + 'a {
    packed
        .words(name)
        .filter(move |&at| packed.text[at + name.len()..].starts_with('('))
}

/// Whether the `Ctx` at `at` names a type and builds no value.
fn names_a_type(text: &str, at: usize) -> bool {
    let mut before = &text[..at];
    while let Some(path) = before.strip_suffix("::") {
        before = path.trim_end_matches(name_character);
    }
    let before = before.strip_suffix("mut ").unwrap_or(before);
    let before = before.strip_suffix('&').unwrap_or(before);
    ["->", "impl ", "struct ", "for "]
        .iter()
        .any(|lead| before.ends_with(lead))
}

/// What a file does with the runner that only `run_scenario` may do.
fn runner_problems(path: &str, source: &SourceText) -> Vec<String> {
    let packed = Packed::new(source);
    let line = |at: usize| packed.lines.get(at).copied().unwrap_or(1);
    let mut found = Vec::new();
    if MAINS.contains(&path) {
        if calls_of(&packed, "run_scenario").next().is_none() {
            found.push(format!("{path}: runs no scenario through run_scenario"));
        }
        found.extend(calls_of(&packed, "check_health").map(|at| {
            format!("{path}:{}: checks the health beside the runner", line(at))
        }));
    }
    found.extend(
        packed
            .words("Ctx")
            .filter(|&at| packed.text[at + "Ctx".len()..].starts_with('{'))
            .filter(|&at| !names_a_type(&packed.text, at))
            .map(|at| format!("{path}:{}: builds its own Ctx", line(at))),
    );
    found
}

fn sample(text: &str) -> SourceText {
    SourceText::new("tests/ui_harness/a.rs", text).expect("a Rust source sample")
}

/// The files of `folder`, read once per test.
fn breaches_in(folder: &str, rule: fn(&SourceText) -> Vec<Breach>) -> Vec<Breach> {
    sources(folder, "rs").iter().flat_map(rule).collect()
}

#[test]
fn every_scenario_goes_through_the_runner() {
    const MAIN: &str = "tests/ui_harness/main.rs";
    const SCENARIO: &str = "tests/ui_harness/scenarios/a.rs";
    let cases: &[(&str, &str, &[&str])] = &[
        (MAIN, "fn main() { run_scenario(a); }", &[]),
        (
            MAIN,
            "fn main() {}",
            &["tests/ui_harness/main.rs: runs no scenario through run_scenario"],
        ),
        (
            MAIN,
            "fn main() {\nrun_scenario(a);\nctx.check_health(\"x\"); }",
            &[concat!("tests/ui_harness/main.rs:", "3: checks the health beside the runner")],
        ),
        (SCENARIO, "fn f() { ctx.check_health(\"x\"); }", &[]),
        (
            SCENARIO,
            "fn f() { let c = Ctx { app }; }",
            &[concat!("tests/ui_harness/scenarios/a.rs:", "1: builds its own Ctx")],
        ),
        (SCENARIO, "fn f() -> Ctx { g() }", &[]),
        (SCENARIO, "impl Ctx { }", &[]),
        (SCENARIO, "struct Ctx { }", &[]),
        (SCENARIO, "fn f() { let c = MyCtx { a }; }", &[]),
        (SCENARIO, "// Ctx { a }", &[]),
    ];
    for &(path, text, expected) in cases {
        assert_eq!(runner_problems(path, &sample(text)), expected, "{text}");
    }

    let mut mains = 0;
    let mut problems = Vec::new();
    for folder in [
        "tests/ui_harness",
        "tests/ui_screens",
        "tests/tutorial_videos",
    ] {
        for file in sources(folder, "rs") {
            mains += usize::from(MAINS.contains(&file.path()));
            problems.extend(runner_problems(file.path(), &file));
        }
    }
    assert_eq!(problems, [] as [String; 0]);
    assert_eq!(mains, MAINS.len());
}

/// The one function that hands a scenario a template design with no solve in flight.
#[test]
fn one_function_hands_out_a_solved_template() {
    const RULE: &str = "one_solved_template";
    const FORMS: &[&str] = &["fn solved_template("];
    let copy = sample("fn solved_template(ctx: u8) {}");
    assert_eq!(hits(RULE, &copy, FORMS).len(), 1);
    let bounded = sample("fn solved_template_within(ctx: u8) {}");
    assert_eq!(hits(RULE, &bounded, FORMS), [] as [Breach; 0]);

    let homes: Vec<String> = sources("tests/ui_harness", "rs")
        .iter()
        .flat_map(|file| hits(RULE, file, FORMS))
        .map(|hit| hit.path)
        .collect();
    assert_eq!(homes, ["tests/ui_harness/scenarios/editor/setup.rs"]);
}

#[test]
fn no_scenario_throws_a_guard_away() {
    let cases: &[(&str, &[usize])] = &[
        ("fn f() { harness_support::refuse_next_thread(\"x\"); }", &[1]),
        ("fn f() { let _ = harness_support::fail_next_color_solve(); }", &[1]),
        ("fn f() { plans.hold_next(); }", &[1]),
        ("fn f() { harness_support::NATIVE_WRITERS\n.block(); }", &[2]),
        ("fn f() { let fault = harness_support::fail_next_color_solve(); }", &[]),
        ("fn f() { let _fault = harness_support::refuse_next_thread(\"x\"); }", &[]),
        ("fn f() { harness_support::hold_physics_section().for_scenario(); }", &[]),
        ("fn f() { plans.hold_next() }", &[]),
        ("fn f() { // plans.hold_next();\n }", &[]),
        ("fn f() { let text = \"plans.hold_next();\"; }", &[]),
        ("", &[]),
    ];
    for &(text, lines) in cases {
        let found = thrown_guards(&sample(text));
        assert_eq!(found.iter().map(|hit| hit.line).collect::<Vec<_>>(), lines, "{text}");
        assert!(found.iter().all(|hit| hit.rule == THROWN), "{text}");
    }
    for &name in GUARD_CALLS {
        let thrown = if name.ends_with('_') {
            format!("fn f() {{ harness_support::{name}x(); }}")
        } else if name.starts_with('.') {
            format!("fn f() {{ gate{name}); }}")
        } else {
            format!("fn f() {{ harness_support::{name}); }}")
        };
        assert_eq!(thrown_guards(&sample(&thrown)).len(), 1, "{thrown}");
    }
    assert_eq!(breaches_in("tests/ui_harness", thrown_guards), [] as [Breach; 0]);
}

#[test]
fn every_fault_of_these_scenarios_is_asked_whether_it_was_reached() {
    let cases = [
        (
            "fn a() { let fault = harness_support::panic_next_optimize(); start(); \
             check(fault.reached()); }",
            0,
        ),
        (
            "fn a() { let fault = harness_support::fail_next_prevalidation(); \
             fault.for_scenario(); }",
            0,
        ),
        (
            "fn a() { let fault = harness_support::refuse_next_thread(\"x\"); start(); }",
            1,
        ),
        (
            "fn a() { let fault = harness_support::refuse_next_thread(\"x\"); } \
             fn b() { fault.reached(); }",
            1,
        ),
        (
            "fn a() { let fault = harness_support::refuse_next_thread(\"x\"); \
             // fault.reached()\n }",
            1,
        ),
        ("fn a() { let hold = GATE.hold_next(); }", 0),
    ];
    for (text, expected) in cases {
        let found = unasked_faults(&sample(text));
        assert_eq!(found.len(), expected, "{text}");
        assert!(found.iter().all(|hit| hit.rule == UNASKED), "{text}");
    }
    let hold_only = sample("fn a() { let hold = GATE.hold_next(); }");
    assert_eq!(fault_bindings(&Packed::new(&hold_only)).len(), 0);

    for path in ASKED {
        let file = source(path);
        // Without a fault in the file the rule would say nothing about it.
        assert!(
            !fault_bindings(&Packed::new(&file)).is_empty(),
            "{path}: no fault is bound"
        );
        assert_eq!(unasked_faults(&file), [] as [Breach; 0], "{path}");
    }
}

#[test]
fn every_click_pass_is_judged() {
    click_pass::check();
}

#[test]
fn a_setup_error_is_returned_and_never_only_printed() {
    let cases = [
        ("if let Err(e) = seed() { println!(\"{e}\"); }", 1),
        ("if let Err(e) = seed() { eprintln!(\"{e}\"); return; }", 1),
        ("if library && let Err(e) = seed() { println!(\"{e}\"); }", 1),
        ("if let Err(e) = seed() { println!(\"{e}\"); return Err(e); }", 0),
        ("if let Err(e) = seed() { println!(\"{e}\"); ctx.expect(false, \"x\", e); }", 0),
        ("if let Err(e) = seed() { println!(\"{e}\"); report.add(e); }", 0),
        ("if let Err(e) = seed() { println!(\"{e}\"); report.add_simple(\"-\", \"x\", e); }", 0),
        ("if let Err(e) = seed() { println!(\"{e}\"); credit.fail(e); }", 0),
        ("if let Err(e) = seed() { count += 1; }", 0),
        ("if let Ok(e) = seed() { println!(\"{e}\"); }", 0),
    ];
    for (body, expected) in cases {
        let text = format!("fn f() {{ {body} }}");
        assert_eq!(printed_errors(&sample(&text)).len(), expected, "{text}");
    }
    assert_known(PRINTED, &breaches_in("tests/ui_harness/scenarios", printed_errors));
}

#[test]
fn no_scenario_waits_for_a_word_to_go() {
    let cases = [
        ("!w.global::<CompareModel>().get_status().contains(\"Solving\")", 1),
        ("!w.global::<CompareModel>().get_status()\n    .contains(\"Solving\")", 1),
        ("model.get_status().contains(\"Solving\")", 1),
        ("model.get_status().starts_with(\"Traced (\")", 0),
        ("// !w.get_status().contains(\"Solving\")", 0),
        ("", 0),
    ];
    for (text, expected) in cases {
        let found = waits_for_a_word_to_go(&sample(text));
        assert_eq!(found.len(), expected, "{text}");
        assert!(found.iter().all(|hit| hit.rule == STATUS_WORD), "{text}");
    }
    assert_eq!(
        breaches_in("tests/ui_harness", waits_for_a_word_to_go),
        [] as [Breach; 0]
    );
}

#[test]
fn no_state_step_ends_silently() {
    const HEAD: &str = "fn p() -> Result<(), String> {";
    let cases = [
        (format!("{HEAD} if let Some(a) = b() {{ c(a); }} Ok(()) }}"), 1),
        (format!("{HEAD} if ready && let Some(a) = b() {{ c(a); }} Ok(()) }}"), 1),
        (
            format!("{HEAD} if let Some(a) = b() {{ c(a); }} else {{ return Err(e()); }} Ok(()) }}"),
            0,
        ),
        (format!("{HEAD} if let Some(a) = b() {{ return Err(a); }} Ok(()) }}"), 0),
        (format!("{HEAD} let a = b().ok_or(\"x\")?; Ok(()) }}"), 0),
        ("fn p() { if let Some(a) = b() { c(a); } }".to_owned(), 0),
        (
            "fn p() -> Result<u8, String> { if let Some(a) = b() { c(a); } Ok(1) }".to_owned(),
            0,
        ),
    ];
    for (text, expected) in &cases {
        let found = silent_steps(&sample(text));
        assert_eq!(found.len(), *expected, "{text}");
        assert!(found.iter().all(|hit| hit.line == 1 && hit.rule == SILENT), "{text}");
    }
    assert_eq!(
        breaches_in("tests/ui_harness/scenarios", silent_steps),
        [] as [Breach; 0]
    );

    let wizard = source("tests/ui_harness/scenarios/coverage/windows_reach.rs");
    let ready = crate::settle::body(&wizard, "fn rough_color_prepare(")
        .expect("the wizard's state setup");
    let ready = Packed::pack(&ready);
    assert!(ready.text.contains(concat!(
        "if state.step==0&&!state.busy{let name=put_two_camera_rigs(&planner)?;",
        "let wizard=open_rough_color(&planner)?;select_required_rig(&wizard,name)?;",
        "wizard}else{open_rough_color(&planner)?}",
    )), "only the ready checklist requires and verifies a saved camera rig");
    let selects = crate::settle::body(&wizard, "fn select_required_rig(")
        .expect("the checklist's required rig selection");
    let selects = Packed::pack(&selects);
    assert!(selects.text.contains("ok_or()?;wizard.invoke_rig_selected(index);"));
    assert!(selects.text.contains("wizard.get_rig_index()==index"));
}
