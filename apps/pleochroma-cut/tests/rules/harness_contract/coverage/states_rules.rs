//! Source facts about the states of the coverage pass.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{Breach, SourceText, flat, squeezed};

use crate::{hits, known::assert_known};

const COVERAGE: &str = "tests/ui_harness/scenarios/coverage";

fn rust_sample(text: &str) -> SourceText {
    SourceText::new("tests/ui_harness/a.rs", text).expect("a Rust source sample")
}

/// The printed lines and thrown-away answers of a state file.
fn dropped_steps(source: &SourceText) -> Vec<Breach> {
    const RULE: &str = "harness_dropped-step";
    let mut dropped = hits(RULE, source, &["let _ ="]);
    for removal in hits(RULE, source, &["let _ = std::fs::remove_file("]) {
        if let Some(at) = dropped.iter().position(|breach| *breach == removal) {
            dropped.remove(at);
        }
    }
    dropped.extend(hits(RULE, source, &["println!("]));
    dropped
}

#[test]
fn a_state_file_drops_no_answer() {
    for (sample, expected) in [
        ("println!(\"x\");", 1),
        ("let _ = press(a, \"View\", None);", 1),
        ("let _ =\n    wait_until(d, || true);", 1),
        ("let _ = std::fs::remove_file(&path);", 0),
        ("let _: Option<()> = visit();", 0),
        ("press(a)?;", 0),
        ("// let _ = press(a);", 0),
        ("let text = \"println!(\";", 0),
    ] {
        assert_eq!(dropped_steps(&rust_sample(sample)).len(), expected, "{sample}");
    }

    let prefix = format!("{COVERAGE}/states_");
    let files: Vec<_> = sources(COVERAGE, "rs")
        .into_iter()
        .filter(|file| file.path().starts_with(&prefix))
        .collect();
    assert!(files.len() >= 15, "{} state files read", files.len());
    let breaches: Vec<_> = files.iter().flat_map(dropped_steps).collect();
    assert_known("harness_dropped-step", &breaches);
}

#[test]
fn no_state_writes_the_verdict() {
    const RULE: &str = "harness_written-verdict";
    const FORMS: &[&str] = &[
        ".set_reasons(",
        ".set_stale(",
        ".set_busy(",
        ".set_level(",
        ".set_word(",
    ];
    for (sample, expected) in [
        ("verdict.set_busy(false);", 1),
        ("verdict\n.set_reasons(rows);", 1),
        ("verdict.get_busy();", 0),
        ("// verdict.set_busy(false);", 0),
    ] {
        let found = hits(RULE, &rust_sample(sample), FORMS);
        assert_eq!(found.len(), expected, "{sample}");
    }

    let opens = source(&format!("{COVERAGE}/states_reach/opens.rs"));
    assert_eq!(hits(RULE, &opens, FORMS), [] as [Breach; 0]);
}

/// The header button names of the state file that the panel does not have.
fn unknown_panel_labels(state: &SourceText, panel: &SourceText) -> Result<Vec<String>, String> {
    let mut named: Vec<String> = Vec::new();
    for literal in state.literals() {
        let text = literal.text;
        if (text.starts_with("Help: ") || text.starts_with("Close the ")) && !named.contains(&text) {
            named.push(text);
        }
    }
    if named.len() < 2 {
        return Err(format!(
            "states_reach.rs names {} of the panel's two header buttons",
            named.len()
        ));
    }
    let on_panel: Vec<String> = panel.literals().into_iter().map(|literal| literal.text).collect();
    named.retain(|name| {
        let bare = name.strip_prefix("Help: ").unwrap_or(name);
        !on_panel.iter().any(|text| text == bare)
    });
    Ok(named)
}

#[test]
fn the_baseline_state_calls_the_buttons_by_the_names_on_the_panel() {
    let panel = SourceText::new(
        "sample.slint",
        "a: \"Open the manual page\"; b: \"Close the Baseline comparison\";",
    )
    .expect("a Slint sample");
    for (sample, expected) in [
        (
            "f(\"Help: Open the manual page\", \"Close the Baseline comparison\");",
            Ok(Vec::new()),
        ),
        (
            "f(\"Help: Open the manual page\", \"Close the snapshot comparison\");",
            Ok(vec!["Close the snapshot comparison".to_owned()]),
        ),
        (
            "f(\"Close the Baseline comparison\", \"Close the Baseline comparison\");",
            Err("states_reach.rs names 1 of the panel's two header buttons".to_owned()),
        ),
        (
            "// \"Help: Open the manual page\" \"Close the Baseline comparison\"",
            Err("states_reach.rs names 0 of the panel's two header buttons".to_owned()),
        ),
    ] {
        let found = unknown_panel_labels(&rust_sample(sample), &panel);
        assert_eq!(found, expected, "{sample}");
    }

    let state = source(&format!("{COVERAGE}/states_reach.rs"));
    let panel = source("ui/components/retarget_dialog/baseline_compare.slint");
    assert_eq!(unknown_panel_labels(&state, &panel), Ok(Vec::new()));
}

/// The coverage files whose path below the folder starts with one of `starts`.
fn coverage_files(starts: &[&str]) -> Vec<SourceText> {
    sources(COVERAGE, "rs")
        .into_iter()
        .filter(|file| {
            let below = file.path().strip_prefix(COVERAGE);
            below.is_some_and(|below| {
                let below = below.trim_start_matches('/');
                starts.iter().any(|start| below.starts_with(start))
            })
        })
        .collect()
}

#[test]
fn no_state_writes_what_the_app_owes() {
    const RULE: &str = "harness_owed-answer";
    const FORMS: &[&str] = &[
        ".set_can_jump(",
        ".set_can_revert(",
        ".set_diff_rows(",
        ".set_fanout_presets(",
        ".set_recent_native_files(",
        ".set_figures_help_open(",
        "slint::Timer",
    ];
    for (sample, expected) in [
        ("tune.set_can_jump(true);", 1),
        ("ui\n.set_recent_native_files(rows);", 1),
        ("let t = slint::Timer::default();", 1),
        ("tune.get_can_jump();", 0),
        ("// tune.set_can_jump(true);", 0),
    ] {
        let found = hits(RULE, &rust_sample(sample), FORMS);
        assert_eq!(found.len(), expected, "{sample}");
    }

    let files = coverage_files(&["states_"]);
    assert!(files.len() >= 15, "{} state files read", files.len());
    let breaches: Vec<_> = files
        .iter()
        .flat_map(|file| hits(RULE, file, FORMS))
        .collect();
    assert_eq!(breaches, [] as [Breach; 0]);
}

/// The number at the start of a word of code, such as `3_000.0_f32`.
fn number(word: &str) -> Option<f64> {
    let digits: String = word
        .chars()
        .take_while(|ch| ch.is_ascii_digit() || *ch == '_' || *ch == '.')
        .filter(|ch| *ch != '_')
        .collect();
    digits.parse().ok()
}

/// Whether the call that starts `code`, right behind its `(`, is handed a number of 1000 or
/// more.
fn turns_far(code: &str) -> bool {
    let mut open = 1_u32;
    let arguments: String = code
        .chars()
        .take_while(|ch| {
            open = match ch {
                '(' => open + 1,
                ')' => open - 1,
                _ => open,
            };
            open > 0
        })
        .collect();
    arguments
        .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '.'))
        .filter_map(number)
        .any(|value| value >= 1000.0)
}

/// The places where `source` scrolls by itself: an own walk, or a wheel turn that jumps to an end.
fn own_scrolling(source: &SourceText) -> Vec<Breach> {
    const RULE: &str = "harness_own-scrolling";
    let mut found = hits(
        RULE,
        source,
        &[
            "fn scroll_until_visible(",
            "fn scroll_to_label(",
            "fn wheel_design_settings(",
            "fn scroll_scope(",
        ],
    );
    let code = source.code();
    found.extend(
        code.match_indices("wheel_in(")
            .filter(|&(at, call)| turns_far(&code[at + call.len()..]))
            .map(|(at, call)| Breach {
                path: source.path().to_owned(),
                line: code[..at].matches('\n').count() + 1,
                rule: RULE,
                text: call.to_owned(),
                words: Vec::new(),
            }),
    );
    found
}

#[test]
fn no_coverage_file_scrolls_by_itself() {
    for (sample, expected) in [
        ("fn scroll_scope(a: &A) {}", 1),
        ("driving::wheel_in(app, \"X\", -2400.0)?;", 1),
        ("driving::wheel_in(app, \"X\", -3_000.0)?;", 1),
        ("driving::wheel_in(app, \"X\", -120.0)?;", 0),
        ("driving::scroll_to(app, \"X\", c)?;", 0),
        ("// fn scroll_scope(", 0),
    ] {
        assert_eq!(own_scrolling(&rust_sample(sample)).len(), expected, "{sample}");
    }

    let breaches: Vec<_> = sources(COVERAGE, "rs")
        .iter()
        .flat_map(own_scrolling)
        .collect();
    assert_eq!(breaches, [] as [Breach; 0]);
}

/// The library rows `source` reads without an answer for a row that is not there.
fn unanswered_rows(source: &SourceText) -> Vec<Breach> {
    const RULE: &str = "harness_missing-row";
    const READ: &str = "get_diagram_list().row_data(";
    let code = squeezed(&source.code());
    let answered = code.match_indices(READ).map(|(at, _)| {
        let rest = &code[at..];
        let statement = &rest[..rest.find([';', '{']).unwrap_or(rest.len())];
        statement.contains(".ok_or(") || statement.contains(".is_some_and(")
    });
    hits(RULE, source, &[READ])
        .into_iter()
        .zip(answered)
        .filter_map(|(breach, answered)| (!answered).then_some(breach))
        .collect()
}

#[test]
fn a_missing_library_row_is_an_error() {
    for (sample, expected) in [
        (
            "let Some(row) = l.get_diagram_list().row_data(0) else { return; };",
            1,
        ),
        ("if let Some(row) = l.get_diagram_list()\n.row_data(0) { }", 1),
        ("let r = l.get_diagram_list().row_data(0)?;", 1),
        (
            "let r = l.get_diagram_list().row_data(0).ok_or(\"the library lists no design\")?;",
            0,
        ),
        ("l.get_diagram_list().row_data(0).is_some_and(|r| r.id > 0);", 0),
        (
            "// let Some(row) = l.get_diagram_list().row_data(0) else { return; };",
            0,
        ),
    ] {
        assert_eq!(unanswered_rows(&rust_sample(sample)).len(), expected, "{sample}");
    }

    let files = coverage_files(&["states_editor", "states_popups", "states_reach"]);
    let breaches: Vec<_> = files.iter().flat_map(unanswered_rows).collect();
    assert_eq!(breaches, [] as [Breach; 0]);
}

/// The names of the states `source` writes down: the text that follows `state(`, `state!(` or
/// `name:`.
fn state_names(source: &SourceText) -> Vec<String> {
    let code = source.code_and_strings();
    let mut found: Vec<(usize, String)> = Vec::new();
    for head in ["state(", "state!(", "name:"] {
        for (at, _) in code.match_indices(head) {
            let longer_name = code[..at]
                .chars()
                .next_back()
                .is_some_and(|ch| ch.is_alphanumeric() || ch == '_');
            if longer_name {
                continue;
            }
            let literal = code[at + head.len()..].trim_start().strip_prefix('"');
            if let Some((name, rest)) = literal.and_then(|rest| rest.split_once('"')) {
                // A converted text (`"x".into()`) fills a row of a model, not a state.
                if !rest.starts_with('.') {
                    found.push((at, name.to_owned()));
                }
            }
        }
    }
    found.sort_by_key(|(at, _)| *at);
    found.into_iter().map(|(_, name)| name).collect()
}

#[test]
fn no_two_states_have_the_same_name() {
    for (sample, expected) in [
        ("state(\"A\", Base::Design);", &["A"][..]),
        ("state!(\"B\", Startup);", &["B"][..]),
        ("State { name: \"C\", };", &["C"][..]),
        ("my_state(\"D\");", &[][..]),
        ("// state(\"E\")", &[][..]),
    ] {
        assert_eq!(state_names(&rust_sample(sample)), expected, "{sample}");
    }

    let mut named: Vec<(String, String)> = sources(COVERAGE, "rs")
        .iter()
        .flat_map(|file| {
            state_names(file)
                .into_iter()
                .map(|name| (name, file.path().to_owned()))
        })
        .collect();
    assert!(named.len() > 150, "{} state names read", named.len());
    named.sort();
    let twice: Vec<_> = named
        .windows(2)
        .filter(|pair| pair[0].0 == pair[1].0)
        .collect();
    assert_eq!(twice, [] as [&[(String, String)]; 0]);
}

/// The paths of the files that hold `text` in their code or their strings.
fn files_with(sources: &[SourceText], text: &str) -> Vec<String> {
    sources
        .iter()
        .filter(|file| file.code_and_strings().contains(text))
        .map(|file| file.path().to_owned())
        .collect()
}

#[test]
fn one_deny_list_per_reason() {
    let samples = [
        rust_sample("const A: &str = \"run sweep\";"),
        rust_sample("// \"run sweep\"\nfn f() {}"),
    ];
    assert_eq!(
        files_with(&samples, "\"run sweep\""),
        ["tests/ui_harness/a.rs"]
    );

    let files = sources(COVERAGE, "rs");
    for reason in [
        "\"check for new versions\"",
        "\"start video export\"",
        "\"run sweep\"",
    ] {
        assert_eq!(
            files_with(&files, reason),
            [format!("{COVERAGE}/overlay_states.rs")],
            "{reason}"
        );
    }
}

#[test]
fn each_state_helper_is_written_once() {
    let files = sources(COVERAGE, "rs");
    for (helper, homes) in [
        ("fn strings(", 1),
        ("fn wait_settled(", 0),
        ("fn wait_solved(", 1),
        ("fn press_typed(", 0),
        ("fn list_of<", 1),
        ("fn simple_interface(", 1),
        ("const DENY_VIDEO:", 1),
    ] {
        let found = files_with(&files, helper);
        assert_eq!(found.len(), homes, "{helper}: {found:?}");
    }
}

/// The rule name of a comment that says what the code does not do.
const UNTRUE_COMMENT: &str = "harness_untrue-comment";

/// Sentences that are not true of the coverage pass.
const UNTRUE: &[&str] = &[
    "a missing file is a note",
    "then their Apply buttons pressed",
    "with the mouse wheel, at its right edge",
    "Like `keep_reasons`",
    "what held the notice back",
    "does not show it within the waits",
];

/// Each comment block of `source` (neighbouring comment lines, joined) that holds one of
/// [`UNTRUE`].
fn untrue_comments(source: &SourceText) -> Vec<Breach> {
    let mut blocks: Vec<(usize, usize, String)> = Vec::new();
    for comment in source.comments() {
        match blocks.last_mut() {
            Some((_, last, text)) if *last + 1 == comment.line => {
                *last = comment.line;
                text.push(' ');
                text.push_str(&comment.text);
            }
            _ => blocks.push((comment.line, comment.line, comment.text)),
        }
    }
    blocks
        .into_iter()
        .filter_map(|(line, _, text)| {
            let text = flat(&text);
            UNTRUE
                .iter()
                .any(|sentence| text.contains(sentence))
                .then(|| Breach {
                    path: source.path().to_owned(),
                    line,
                    rule: UNTRUE_COMMENT,
                    text,
                    words: Vec::new(),
                })
        })
        .collect()
}

#[test]
fn the_state_comments_say_what_the_code_does() {
    for (code, expected) in [
        ("/// (a missing file is a note: ..)", 1),
        ("/// relation does not\n/// show it within the waits", 1),
        ("let s = \"a missing file is a note\";", 0),
        ("/// A missing file is a finding.", 0),
    ] {
        assert_eq!(untrue_comments(&rust_sample(code)).len(), expected, "{code}");
    }

    let breaches: Vec<_> = sources(COVERAGE, "rs")
        .iter()
        .flat_map(untrue_comments)
        .collect();
    assert_eq!(breaches, [] as [Breach; 0]);
}
