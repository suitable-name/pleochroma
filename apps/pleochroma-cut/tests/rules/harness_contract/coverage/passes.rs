//! Source facts about how the coverage passes reach their states and wait in them.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{Breach, SourceText, flat, squeezed};

use super::{PRESSES, arguments, holders};
use crate::{
    hits, name_character,
    settle::{body, spoken_body},
};

const PASSES: &str = "tests/ui_harness/scenarios/coverage/overlays/passes.rs";
const REACH: &str = "tests/ui_harness/scenarios/coverage/windows_reach.rs";
const MORE: &str = "tests/ui_harness/scenarios/coverage/windows_more.rs";
const AXIS: &str = "tests/ui_harness/scenarios/coverage/planner_axis.rs";

/// The length of `code` up to the brace that closes its first `{`.
fn closing(code: &str) -> Option<usize> {
    let mut depth = 0_usize;
    for (at, ch) in code.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// Each function of `code` with its text from its name to the end of its body.
fn functions(code: &str) -> Vec<(String, &str)> {
    code.match_indices("fn ")
        .filter(|&(at, _)| !code[..at].ends_with(name_character))
        .filter_map(|(at, form)| {
            let rest = &code[at + form.len()..];
            let name: String = rest.chars().take_while(|&ch| name_character(ch)).collect();
            let end = closing(rest)?;
            (!name.is_empty()).then(|| (name, &rest[..end]))
        })
        .collect()
}

/// Whether the call name or qualifier starts at a Rust token boundary.
fn unqualified(before: &str) -> bool {
    let previous = before.trim_end();
    !before.ends_with(name_character)
        && !previous.ends_with('.')
        && !previous.ends_with("::")
        && previous.rsplit(|ch| !name_character(ch)).next() != Some("fn")
}

/// Call prefixes and argument text, with whitespace and comments allowed before the parenthesis.
fn call_sites<'a>(code: &'a str, name: &str) -> impl Iterator<Item = (&'a str, &'a str)> {
    code.match_indices(name).filter_map(move |(at, _)| {
        let before = &code[..at];
        let after = code[at + name.len()..].trim_start();
        (!before.ends_with(name_character) && after.starts_with('(')).then_some((before, after))
    })
}

/// Bare call names and the scope visible at each call.
fn bare_calls(code: &str) -> impl Iterator<Item = (&str, &str)> {
    code.match_indices('(').filter_map(|(at, _)| {
        let prefix = code[..at].trim_end();
        let start = prefix.trim_end_matches(name_character).len();
        let (before, name) = prefix.split_at(start);
        (!name.is_empty() && unqualified(before)).then_some((before, name))
    })
}

/// Whether the call has the expected module or app receiver.
fn qualified(before: &str, operator: &str, qualifier: &str) -> bool {
    before
        .trim_end()
        .strip_suffix(operator)
        .and_then(|prefix| prefix.trim_end().strip_suffix(qualifier))
        .is_some_and(unqualified)
}

/// Launch routes used by secondary-window preparation.
fn starts_app(body: &str) -> bool {
    call_sites(body, "launch_library")
        .any(|(before, _)| unqualified(before) || qualified(before, "::", "overlays"))
        || ["relaunch", "relaunch_with"].into_iter().any(|name| {
            call_sites(body, name).any(|(before, _)| {
                qualified(before, ".", "app") || qualified(before, "::", "HarnessApp")
            })
        })
}

/// Whether the selected preparation starts the app directly or through its own delegates.
fn reaches_a_launch<'a>(
    prepare: &Preparation<'a>,
    all: &[(String, &'a str)],
    seen: &mut Vec<&'a str>,
) -> bool {
    if seen.iter().any(|body| std::ptr::eq(*body, prepare.body)) {
        return false;
    }
    seen.push(prepare.body);
    starts_app(prepare.body)
        || bare_calls(prepare.body).any(|(before, name)| {
            let local = binding(before, name).or_else(|| binding(prepare.captured, name));
            let called = local.map_or_else(
                || named_prepare(name, all),
                |(earlier, value)| callback_body(value, earlier, all),
            );
            called.is_some_and(|called| reaches_a_launch(&called, all, seen))
        })
}

/// Delimiters outside parentheses, brackets and blocks in a source expression.
fn outer_marks(code: &str, delimiter: char) -> impl Iterator<Item = usize> + '_ {
    let mut depth = 0_usize;
    code.char_indices().filter_map(move |(at, ch)| match ch {
        '(' | '[' | '{' => {
            depth += 1;
            None
        }
        ')' | ']' | '}' => {
            depth = depth.saturating_sub(1);
            None
        }
        _ => (ch == delimiter && depth == 0).then_some(at),
    })
}

fn argument_tail(list: &str, index: usize) -> Option<&str> {
    if index == 0 {
        return Some(list.trim());
    }
    outer_marks(list, ',')
        .nth(index - 1)
        .map(|at| list[at + 1..].trim())
}

fn nth_argument(list: &str, index: usize) -> Option<&str> {
    let tail = argument_tail(list, index)?;
    let end = outer_marks(tail, ',').next().unwrap_or(tail.len());
    Some(tail[..end].trim())
}

fn strip_word<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let tail = text.strip_prefix(word)?;
    (!tail.starts_with(name_character)).then_some(tail.trim_start())
}

/// The opening braces that still surround the end of this prefix.
fn open_blocks(prefix: &str) -> Vec<usize> {
    let mut blocks = Vec::new();
    for (at, ch) in prefix.char_indices() {
        match ch {
            '{' => blocks.push(at),
            '}' => {
                blocks.pop();
            }
            _ => {}
        }
    }
    blocks
}

/// The nearest visible simple binding of the callback, with its earlier scope for aliases.
fn binding<'a>(before: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
    let scopes = open_blocks(before);
    for (at, _) in before.rmatch_indices("let") {
        let earlier = &before[..at];
        if earlier.ends_with(name_character) {
            continue;
        }
        let Some(declaration) = strip_word(&before[at..], "let") else {
            continue;
        };
        let declaration = strip_word(declaration, "mut").unwrap_or(declaration);
        let Some(tail) = strip_word(declaration, name) else {
            continue;
        };
        if !tail.starts_with(['=', ':', ';'])
            || !open_blocks(earlier)
                .last()
                .is_some_and(|scope| scopes.contains(scope))
        {
            continue;
        }
        let end = outer_marks(tail, ';').next().unwrap_or(tail.len());
        let value = tail[..end]
            .split_once('=')
            .map_or("", |(_, value)| value.trim());
        return Some((earlier, value));
    }
    None
}

struct Preparation<'a> {
    body: &'a str,
    captured: &'a str,
}

fn named_prepare<'a>(name: &str, all: &[(String, &'a str)]) -> Option<Preparation<'a>> {
    let mut matches = all.iter().filter(|(function, _)| function == name);
    let (_, definition) = matches.next()?;
    let body = &definition[definition.find('{')?..];
    matches
        .next()
        .is_none()
        .then_some(Preparation { body, captured: "" })
}

fn callback_body<'a>(
    prepare: &'a str,
    before: &'a str,
    all: &[(String, &'a str)],
) -> Option<Preparation<'a>> {
    let prepare = prepare.trim().trim_end_matches(',').trim_end();
    let borrowed = prepare.strip_prefix('&').map_or(prepare, str::trim_start);
    let callable = strip_word(borrowed, "mut").unwrap_or(borrowed);
    let callable = strip_word(callable, "move").unwrap_or(callable);
    if let Some(closure) = callable.strip_prefix('|') {
        return closure.split_once('|').map(|(_, body)| Preparation {
            body: body.trim_start(),
            captured: before,
        });
    }
    if let Some(inner) = arguments(callable, "(")
        && callable.starts_with('(')
        && callable.len() == inner.len() + 2
    {
        return callback_body(inner, before, all);
    }
    if callable.is_empty() || !callable.chars().all(name_character) {
        return None;
    }
    if let Some((earlier, value)) = binding(before, callable) {
        return callback_body(value, earlier, all);
    }
    named_prepare(callable, all)
}

/// The window adapter forwards both values from its own parameters to the scoped runner.
fn forwards_window_parameters(body: &str, relaunch: &str, prepare: &str) -> bool {
    let Some(parameters) = arguments(body, "(") else {
        return false;
    };
    let name = |index| {
        nth_argument(parameters, index)
            .and_then(|param| param.split_once(':'))
            .map(|(name, _)| name.trim())
    };
    name(3) == Some(relaunch) && name(5) == Some(prepare)
}

fn launch_problem(
    name: &str,
    body: &str,
    call: &str,
    before: &str,
    list: &str,
    all: &[(String, &str)],
) -> Option<&'static str> {
    let index = if call == "run_window" { 5 } else { 6 };
    let Some(prepare) = argument_tail(list, index).filter(|tail| !tail.is_empty()) else {
        return Some("has no prepare callback");
    };
    let relaunch = nth_argument(list, 3)?;
    if name == "run_window"
        && call == "run_window_scoped"
        && forwards_window_parameters(body, relaunch, prepare.trim_end_matches(',').trim_end())
    {
        return None;
    }
    let Some(preparation) = callback_body(prepare, before, all) else {
        return Some("has an unrecognized prepare callback");
    };
    let launches = reaches_a_launch(&preparation, all, &mut Vec::new());
    match (relaunch, launches) {
        ("true", true) => Some("launches twice"),
        ("false", false) => Some("never launches"),
        ("true" | "false", _) => None,
        _ => Some("has an unrecognized relaunch switch"),
    }
}

/// The window passes of the source whose relaunch switch does not fit their preparation.
fn double_launches(source: &SourceText) -> Vec<String> {
    let code = source.code();
    let all = functions(&code);
    let mut found = Vec::new();
    for (name, definition) in &all {
        let Some(open) = definition.find('{') else {
            continue;
        };
        let body = &definition[open..];
        for call in ["run_window", "run_window_scoped"] {
            for (before, after) in call_sites(body, call) {
                if !unqualified(before) {
                    continue;
                }
                if let Some(list) = arguments(after, "(")
                    && let Some(problem) =
                        launch_problem(name, definition, call, before, list, &all)
                {
                    found.push(format!("{name} {problem}"));
                }
            }
        }
    }
    found
}

#[test]
fn a_pass_that_starts_the_app_itself_is_not_started_twice() {
    for (code, expected) in [
        (
            "fn a(ctx) { let mut p = |app| { launch_library(app, x, y)?; Ok(()) }; \
             run_window(ctx, w, \"a\", true, &[], &mut p); }",
            &["a launches twice"][..],
        ),
        (
            "fn a(ctx) { let mut p = |app| { launch_library(app, x, y)?; Ok(()) }; \
             run_window(ctx, w, \"a\", false, &[], &mut p); }",
            &[][..],
        ),
        (
            "fn b(ctx) { run_window(ctx, w, \"b\", false, &[], &mut |_| Ok(())); }",
            &["b never launches"][..],
        ),
        (
            "fn b(ctx) { run_window(ctx, w, \"b\", true, &[], &mut |_| Ok(())); }",
            &[][..],
        ),
        (
            "fn c(ctx) { let mut p = |app| { launch_library(app, x, y)?; Ok(()) }; \
             run_window_scoped(ctx, w, \"c\", true, &[], WindowScope::Menu(\"C\"), &mut p); }",
            &["c launches twice"][..],
        ),
        (
            "fn d(ctx) { run_window_scoped(ctx, w, \"d\", false, &[], \
             WindowScope::Menu(\"D\"), &mut |_| Ok(())); }",
            &["d never launches"][..],
        ),
        (
            "fn e(ctx) { let mut p = |app| { launch_library(app, x, y)?; Ok(()) }; \
             run_window_scoped(ctx, w, \"e\", false, &[], WindowScope::Menu(\"E\"), &mut p); }",
            &[][..],
        ),
    ] {
        let sample = SourceText::new("tests/ui_harness/a.rs", code).expect("a Rust source sample");
        assert_eq!(double_launches(&sample), expected, "{code}");
    }

    for path in [PASSES, REACH, MORE] {
        assert_eq!(double_launches(&source(path)), [] as [&str; 0], "{path}");
    }
    let code = source(PASSES).code();
    assert!(!code.contains("smoke_secondary("));
    assert!(!code.contains("println!("));
    assert_eq!(code.matches("run_window(").count(), 7);
}

#[test]
fn the_pass_guard_follows_app_relaunches_without_counting_lookalikes() {
    for (setup, launches) in [
        ("app.relaunch(profile, &seed)?;", true),
        ("app . relaunch_with (profile, &seed, |_| Ok(()))?;", true),
        ("HarnessApp::relaunch(app, profile, &seed)?;", true),
        ("overlays :: launch_library (app, profile, &seed)?;", true),
        ("open(app)?;", true),
        ("other.relaunch_with(profile, &seed, |_| Ok(()))?;", false),
        ("owner.app.relaunch(profile, &seed)?;", false),
        ("app.relaunch_with_offer(profile, &seed)?;", false),
        ("app.relaunch_with;", false),
        ("fake::launch_library(app, profile, &seed)?;", false),
        ("not_launch_library(app, profile, &seed)?;", false),
        ("not_open(app)?;", false),
        (
            "/* app.relaunch(profile, &seed)?; */ let _ = \"app.relaunch_with(x)\";",
            false,
        ),
    ] {
        for restore in [false, true] {
            let code = format!(
                "fn open(app) {{ app.relaunch(profile, &seed) }} \
                 fn a(ctx) {{ let mut prepare = |app| {{ {setup} Ok(()) }}; \
                 run_window(ctx, w, \"a\", {restore}, &[], &mut prepare); }}"
            );
            let sample =
                SourceText::new("tests/ui_harness/a.rs", &code).expect("a Rust source sample");
            let expected = match (restore, launches) {
                (true, true) => &["a launches twice"][..],
                (false, false) => &["a never launches"][..],
                _ => &[][..],
            };
            assert_eq!(double_launches(&sample), expected, "{code}");
        }
    }

    let code = r#"fn a(ctx) {
        other.run_window(ctx, w, "a", false, &[], &mut |_| Ok(()));
        not_run_window(ctx, w, "a", false, &[], &mut |_| Ok(()));
        fake::run_window_scoped(ctx, w, "a", false, &[], scope, &mut |_| Ok(()));
    }"#;
    let sample = SourceText::new("tests/ui_harness/a.rs", code).expect("a Rust source sample");
    assert_eq!(double_launches(&sample), [] as [&str; 0]);
}

#[test]
fn the_pass_guard_follows_only_the_prepare_given_to_each_call() {
    let code = r#"
        fn open(app) { app.relaunch(profile, &seed); }
        fn prepared(ctx) {
            let mut action = |app| open(app);
            run_window(ctx, w, "early", false, &[], &mut action);
        }
        fn a(ctx) {
            if needs_preparation(ctx) {
                prepared(ctx);
                return;
            }
            let mut launch = |app| open(app);
            let mut quiet = |_| Ok(());
            run_window(ctx, w, "quiet", true, &[], &mut quiet);
            run_window_scoped(ctx, w, "opened", false, &[], scope, &mut launch);
            run_window(ctx, w, "wrong quiet", false, &[], &mut quiet);
        }
    "#;
    let sample = SourceText::new("tests/ui_harness/a.rs", code).expect("a Rust source sample");
    assert_eq!(double_launches(&sample), ["a never launches"]);

    let changed = code.replace(
        r#""opened", false, &[], scope, &mut launch"#,
        r#""opened", true, &[], scope, &mut launch"#,
    );
    let sample = SourceText::new("tests/ui_harness/a.rs", &changed).expect("a Rust source sample");
    assert_eq!(
        double_launches(&sample),
        ["a never launches", "a launches twice"]
    );
}

#[test]
fn the_pass_guard_resolves_inline_callbacks_and_local_delegates() {
    let code = r#"
        fn open(app) { app.relaunch(profile, &seed); }
        fn dispatch(app) { open(app); }
        fn a(ctx) {
            let callback = dispatch;
            let mut prepare = callback;
            {
                let mut prepare = |_| Ok(());
                run_window(ctx, w, "quiet inner", true, &[], &mut prepare);
            }
            run_window(ctx, w, "bound outer", false, &[], &mut prepare);
            run_window(ctx, w, "captured delegate", false, &[], &mut |app| callback(app));
            run_window_scoped(ctx, w, "inline", false, &[], scope,
                &mut |app: &mut HarnessApp| -> Result<(), String> {
                    dispatch(app)?;
                    Ok(())
                });
            run_window(ctx, w, "direct", false, &[], &mut dispatch);
        }
    "#;
    let sample = SourceText::new("tests/ui_harness/a.rs", code).expect("a Rust source sample");
    assert_eq!(double_launches(&sample), [] as [String; 0]);

    let changed = code.replace(
        "fn dispatch(app) { open(app); }",
        "fn dispatch(app) { Ok(()); }",
    );
    let sample = SourceText::new("tests/ui_harness/a.rs", &changed).expect("a Rust source sample");
    assert_eq!(
        double_launches(&sample),
        [
            "a never launches",
            "a never launches",
            "a never launches",
            "a never launches",
        ]
    );
}

#[test]
fn a_pass_with_an_unknown_or_unbound_prepare_is_reported() {
    for (tail, expected) in [
        ("", "a has no prepare callback"),
        ("&mut unknown", "a has an unrecognized prepare callback"),
        (
            "&mut choose_prepare()",
            "a has an unrecognized prepare callback",
        ),
        ("&mut fake::open", "a has an unrecognized prepare callback"),
    ] {
        let code = format!(
            "fn open(app) {{ app.relaunch(profile, &seed); }} \
             fn a(ctx) {{ {{ let unknown = open; }} \
             run_window(ctx, w, \"a\", true, &[], {tail}); }}"
        );
        let sample = SourceText::new("tests/ui_harness/a.rs", &code).expect("a Rust source sample");
        assert_eq!(double_launches(&sample), [expected], "{code}");
    }
}

#[test]
fn the_prepared_wizard_pass_requires_its_own_real_relaunch() {
    let reach = source(REACH);
    let relaunch = "app.relaunch_with(";
    let changed = reach.text().replacen(relaunch, "other.relaunch_with(", 1);
    let sample =
        SourceText::new(REACH, &changed).expect("the wizard source with a changed receiver");
    assert_eq!(
        double_launches(&sample),
        ["prepared_step_pass never launches"]
    );
}

/// What is wrong with the way a state with a locked stone looks at its lock.
fn lock_problems(body: &str) -> Vec<&'static str> {
    let mut problems = Vec::new();
    let action = body.find("invoke_stone_action(");
    if action.is_none() {
        problems.push("locks nothing");
    }
    let after = action.unwrap_or(0);
    let read = body[after..].find("row.locked").map(|at| after + at);
    if read.is_none() {
        problems.push("does not read the lock");
    }
    if !body[read.unwrap_or(after)..].contains("\"Unlock\"") {
        problems.push("does not open the stones");
    }
    if body.contains("let _ = wait_until") {
        problems.push("throws a wait away");
    }
    problems
}

#[test]
fn a_planned_state_is_waited_for_in_one_place_and_its_lock_is_read() {
    let reach = source(REACH);
    let waits: Vec<Breach> = [&source(AXIS), &reach]
        .into_iter()
        .flat_map(|file| hits("harness_plan-wait", file, &["invoke_plan("]))
        .collect();
    assert_eq!(waits.len(), 1, "{waits:?}");
    assert_eq!(holders(&reach.code(), "invoke_plan("), ["run_plan"]);

    for (sample, expected) in [
        (
            "{ model.invoke_stone_action(0, 3, x); let _ = wait_until(t, c); }",
            &[
                "does not read the lock",
                "does not open the stones",
                "throws a wait away",
            ][..],
        ),
        (
            "{ model.invoke_stone_action(s, 3, x); reach(t, || row.locked)?; \
             press_to_show(a, \"Unlock\") }",
            &[][..],
        ),
        (
            "{ reach(t, || row.locked)?; model.invoke_stone_action(0, 3, x); \
             press_to_show(a, \"Unlock\") }",
            &["does not read the lock"][..],
        ),
    ] {
        assert_eq!(lock_problems(sample), expected, "{sample}");
    }
    let locked = spoken_body(&source(AXIS), "fn stone_locked(").expect("the state with a lock");
    assert_eq!(lock_problems(&flat(&locked)), [] as [&str; 0]);
    assert!(!source(AXIS).code().contains("const LOCK_ACTION"));
}

const JOB_PRESSES: &str = "tests/ui_harness/scenarios/coverage/reach_presses/jobs.rs";
const INTERVAL_CHECK: &str = "tests/ui_harness/scenarios/coverage/interval_check.rs";
const DIRECT_INVOCATION: &str =
    "tests/ui_harness/scenarios/coverage/interval_check/direct_invocation.rs";

const PLAIN_PICKER: &[&str] = &[
    "harness_support::clear_picker_answers();",
    "let cleanup = ClearPickerAnswers;",
    "harness_support::queue_picker_cancel();",
    "driving::press(ctx.app, control)",
    "Err(why) => return ctx.expect(false,",
    "let asked = reach(",
    "|| { harness_support::pending_picker_answers() == 0 }",
    "credit.judge(asked.is_ok());",
    "drop(cleanup);",
];

const HELD_PICKER: &[&str] = &[
    "let cleanup = ClearPickerAnswers;",
    "harness_support::pending_picker_answers() == 0,",
    "harness_support::FILE_DIALOGS.block();",
    "harness_support::queue_picker_cancel();",
    "driving::press(ctx.app, control)",
    "Ok(credit) => credit.drives(",
    "Err(why) => return ctx.expect(false,",
    "let parked = ctx.wait_for(",
    "|| { gate.waiting() == 1 && harness_support::pending_picker_answers() == 0 }",
    "gate.release();",
    "let finished = ctx.wait_for(",
    "|| { gate.waiting() == 0 }",
    "let drained = ctx.expect( harness_support::pending_picker_answers() == 0,",
    "drop(cleanup);",
    "let unchanged = ctx.expect( edit.get_open() && edit.get_title() == title",
    "&& edit.get_hdr_missing() && edit.get_hdr_text() == missing && edit.get_message().is_empty(),",
    "let accepted = parked && finished && drained && unchanged;",
    "credit.judge(accepted);",
];

fn picker_order(code: &str, steps: &[&'static str]) -> Result<(), &'static str> {
    let code = squeezed(code);
    for marker in [
        "queue_picker_cancel(",
        "driving::press(",
        ".judge(",
        "drop(cleanup);",
    ] {
        if code.matches(marker).count() != 1 {
            return Err(marker);
        }
    }
    if steps.contains(&"gate.release();") && code.matches("gate.release();").count() != 1 {
        return Err("gate.release();");
    }
    let mut remaining = code.as_str();
    for &step in steps {
        let marker = squeezed(step);
        let Some((_, tail)) = remaining.split_once(marker.as_str()) else {
            return Err(step);
        };
        remaining = tail;
    }
    Ok(())
}

fn picker_calls(code: &str, call: &str) -> Vec<String> {
    holders(code, call)
        .into_iter()
        .filter(|name| !name.is_empty())
        .collect()
}

#[test]
fn every_button_that_asks_for_a_file_is_waited_for() {
    let mut files = vec![source(PRESSES)];
    files.extend(sources(
        "tests/ui_harness/scenarios/coverage/reach_presses",
        "rs",
    ));
    let codes: Vec<_> = files.iter().map(SourceText::code).collect();
    let queued: Vec<_> = codes
        .iter()
        .flat_map(|code| holders(code, "queue_picker_cancel("))
        .collect();
    assert_eq!(queued, ["asks_for_file_within", "cancel_locate_hdr"]);

    let cleanup =
        body(&source(PRESSES), "impl Drop for ClearPickerAnswers").expect("picker cleanup");
    assert!(
        squeezed(&cleanup)
            .ends_with("{fndrop(&mutself){harness_support::clear_picker_answers();}}")
    );
    for (path, item, steps) in [
        (PRESSES, "fn asks_for_file_within(", PLAIN_PICKER),
        (JOB_PRESSES, "fn cancel_locate_hdr(", HELD_PICKER),
    ] {
        let helper = body(&source(path), item).expect("the checked picker helper");
        assert_eq!(picker_order(&helper, steps), Ok(()), "{item}");
    }
    let held = spoken_body(&source(JOB_PRESSES), "fn cancel_locate_hdr(").expect("the held helper");
    let held = squeezed(&held);
    for marker in [
        r#"let control = Control::named("Locate HDR Map...").inside_component("JobEditDialog");"#,
        r#"Ok(credit) => credit.drives("JobEditModel.locate_hdr"),"#,
    ] {
        assert!(held.contains(&squeezed(marker)), "{marker}");
    }

    let plain: Vec<_> = codes
        .iter()
        .flat_map(|code| picker_calls(code, "press_asks_for_file("))
        .collect();
    assert_eq!(plain, ["files_tab", "cutting_table", "cutting_table"]);
    let held: Vec<_> = codes
        .iter()
        .flat_map(|code| picker_calls(code, "cancel_locate_hdr("))
        .collect();
    assert_eq!(held, ["edit_job_dialog"]);
    let dialog = body(&source(JOB_PRESSES), "fn edit_job_dialog(").expect("the job dialog");
    assert!(squeezed(&dialog).contains("if!cancel_locate_hdr(ctx,what,&edit)"));

    assert_eq!(
        picker_calls(&codes[0], "asks_for_file_within("),
        ["press_asks_for_file"]
    );
    assert_eq!(
        picker_calls(&source(INTERVAL_CHECK).code(), "asks_for_file_within("),
        ["a_press_that_asks_for_no_file_is_a_finding"]
    );
    assert_eq!(
        picker_calls(&source(DIRECT_INVOCATION).code(), "asks_for_file_within("),
        [] as [String; 0]
    );

    for gone in [
        "fn wait_picker_asked(",
        "fn cancel_pickers(",
        "fn press_print(",
    ] {
        assert!(codes.iter().all(|code| !code.contains(gone)), "{gone}");
    }
}

#[test]
fn the_picker_rule_refuses_absent_late_and_unclaimed_picker_proof() {
    let source = source(JOB_PRESSES);
    let held = body(&source, "fn cancel_locate_hdr(").expect("the held picker helper");
    let queue = "harness_support::queue_picker_cancel();";
    let judge = "credit.judge(accepted);";
    for (original, changed, expected) in [
        (queue, "", "queue_picker_cancel("),
        (queue, &format!("/* {queue} */"), "queue_picker_cancel("),
        (
            "let parked =",
            &format!("{queue} let parked ="),
            "driving::press(ctx.app, control)",
        ),
        ("gate.release();", "", "gate.release();"),
        (
            "gate.release();",
            &format!("{judge} gate.release();"),
            "credit.judge(accepted);",
        ),
        (
            "gate.waiting() == 1 && harness_support::pending_picker_answers() == 0",
            "gate.waiting() == 1",
            HELD_PICKER[8],
        ),
        ("drop(cleanup);", "", "drop(cleanup);"),
    ] {
        let mut edited = held.replacen(original, changed, 1);
        assert_ne!(edited, held, "{original}");
        if original == "let parked =" {
            edited = edited.replacen(queue, "", 1);
        }
        if changed.starts_with(judge) {
            edited = edited.replace("credit.judge(accepted);\n", "");
        }
        let text = SourceText::new(JOB_PRESSES, &edited).expect("a changed picker helper");
        assert_eq!(
            picker_order(&text.code(), HELD_PICKER),
            Err(expected),
            "{original}"
        );
    }
}

#[test]
fn a_plain_picker_helper_cannot_stand_in_for_the_held_job_path() {
    let jobs = source(JOB_PRESSES);
    let changed = jobs.text().replace(
        "cancel_locate_hdr(ctx, what, &edit)",
        "press_asks_for_file(ctx, what, control)",
    );
    let sample = SourceText::new(JOB_PRESSES, &changed).expect("a job route with a wrong helper");
    assert_eq!(
        picker_calls(&sample.code(), "cancel_locate_hdr("),
        [] as [String; 0]
    );
    assert_eq!(
        picker_calls(&sample.code(), "press_asks_for_file("),
        ["edit_job_dialog"]
    );
}
