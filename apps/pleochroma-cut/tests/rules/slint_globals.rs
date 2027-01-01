//! What single Slint files may read of the app's globals, and what the callbacks of the
//! app's globals and windows ask for.

use std::{collections::BTreeSet, ops::Range, sync::LazyLock};

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::{SourceText, flat};

mod chosen_sizes;
mod gear_lists;

/// How many string literals of `file` hold the words of the refused export start.
fn busy_sentences(file: &SourceText) -> usize {
    file.literals()
        .iter()
        .filter(|literal| literal.text.contains("wait for it or cancel it"))
        .count()
}

/// The inspector has no input nobody reads, no note that never shows and one Girdle preset.
#[test]
fn the_inspector_has_no_dead_inputs() {
    let pills = source("ui/components/editor_inspector/tab_pills.slint").code_and_strings();
    let pills = flat(&pills);
    let (_, tab_pills) = pills
        .split_once("component InspectorTabPills")
        .expect("the tab pills");
    assert_eq!(tab_pills.matches("in property").count(), 1);
    assert!(tab_pills.contains("in property <bool> concave_loaded"));

    let tune = source("ui/components/editor_inspector/tune_tab.slint").code_and_strings();
    assert!(!tune.contains("hidden_in_use"));

    let presets: Vec<_> = sources("ui/components", "slint")
        .iter()
        .filter(|file| flat(&file.code_and_strings()).contains("tier_constraint_text = \"1\""))
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(presets, ["ui/components/editor_inspector.slint"]);
}

/// The sentence of a running export stands in Rust alone; the window receives it.
#[test]
fn the_sentence_of_a_running_export_stands_in_one_place() {
    let sample = |text: &str| {
        busy_sentences(&SourceText::new("a.slint", text).expect("a Slint sample"))
    };
    assert_eq!(
        sample(r#"hint: "An export is running -- wait for it or cancel it.";"#),
        1
    );
    assert_eq!(
        sample("// An export is running -- wait for it or cancel it."),
        0
    );
    assert_eq!(
        sample(r#"hint: "An export is running. Show its progress window again.";"#),
        0
    );

    let holders: Vec<_> = sources("ui", "slint")
        .iter()
        .filter(|file| busy_sentences(file) > 0)
        .map(|file| file.path().to_owned())
        .collect();
    assert!(holders.is_empty(), "{holders:?}");
    let rust = source("src/gui/export_run.rs").without_test_items(&[]);
    assert_eq!(busy_sentences(&rust), 1);
}

/// The names in `text`: its runs of letters, digits and underscores.
fn names(text: &str) -> impl Iterator<Item = &str> {
    text.split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
        .filter(|name| !name.is_empty())
}

/// The parameter lists of the closures given to the call whose `(` stands at `open`: the
/// argument itself, or the value of a block written as the argument. With `any_depth`, every
/// closure inside the parentheses, also one handed to a helper.
fn closure_lists(code: &str, open: usize, any_depth: bool) -> Vec<Range<usize>> {
    let block = code[open + 1..].trim_start().starts_with('{');
    let (mut round, mut brace) = (0_i32, 0_i32);
    let mut lists = Vec::new();
    let mut after = open + 1;
    for (at, byte) in code.bytes().enumerate().skip(open + 1) {
        match byte {
            b'(' | b'[' => round += 1,
            b')' | b']' => round -= 1,
            b'{' => brace += 1,
            b'}' => brace -= 1,
            b'|' if at >= after && (any_depth || (round == 0 && brace == i32::from(block))) => {
                let before = code[..at].trim_end();
                let opens = before.ends_with("move") || before.ends_with(['(', '{', ';', '=', ',']);
                if let Some(length) = code[at + 1..].find('|').filter(|_| opens) {
                    lists.push(at + 1..at + 1 + length);
                    after = at + length + 2;
                }
            }
            _ => {}
        }
        if round < 0 {
            break;
        }
    }
    lists
}

/// The names in a closure's parameter list that begin with an underscore, a bare `_` too.
fn underscored(list: &str) -> Vec<&str> {
    let mut depth = 0_i32;
    list.split(|ch: char| {
        match ch {
            '(' | '[' | '<' => depth += 1,
            ')' | ']' | '>' => depth -= 1,
            _ => {}
        }
        ch == ',' && depth == 0
    })
    .filter_map(|parameter| parameter.split(':').next())
    .flat_map(names)
    .filter(|name| name.starts_with('_'))
    .collect()
}

/// The callbacks `code` declares, as Rust spells their names, each with whether it is pure.
fn callbacks(code: &str) -> Vec<(String, bool)> {
    let part_of_a_name = |ch: char| ch.is_alphanumeric() || ch == '_' || ch == '-';
    code.match_indices("callback ")
        .filter_map(|(at, keyword)| {
            let before = &code[..at];
            if before.ends_with(part_of_a_name) {
                return None;
            }
            let name: String = code[at + keyword.len()..]
                .trim_start()
                .chars()
                .take_while(|&ch| part_of_a_name(ch))
                .map(|ch| if ch == '-' { '_' } else { ch })
                .collect();
            (!name.is_empty()).then(|| (name, before.trim_end().ends_with("pure")))
        })
        .collect()
}

/// The callbacks of every Slint global, window and component of the app.
static DECLARED: LazyLock<Vec<(String, bool)>> = LazyLock::new(|| {
    sources("ui", "slint")
        .iter()
        .flat_map(|file| callbacks(&file.code()))
        .collect()
});

/// The arguments that a closure given to a Slint callback takes and does not read. The closure
/// is the first one inside the parentheses of `.on_<name>(`, directly or in a helper. A
/// callback in `pure` may ignore one: there it makes a binding ask again.
fn ignored_arguments(text: &SourceText, pure: &BTreeSet<String>) -> Vec<String> {
    let code = text.code();
    let mut hits = Vec::new();
    for (at, _) in code.match_indices(".on_") {
        let Some(handler) = names(&code[at + 1..]).next() else {
            continue;
        };
        let Some(callback) = handler.strip_prefix("on_") else {
            continue;
        };
        if pure.contains(callback) || !DECLARED.iter().any(|(name, _)| name == callback) {
            continue;
        }
        let rest = code[at + 1 + handler.len()..].trim_start();
        if !rest.starts_with('(') {
            continue;
        }
        let open = code.len() - rest.len();
        let list = closure_lists(&code, open, false)
            .into_iter()
            .next()
            .or_else(|| closure_lists(&code, open, true).into_iter().next());
        let Some(list) = list else {
            continue;
        };
        for name in underscored(&code[list]) {
            hits.push(format!("{}: {handler} ignores {name}", text.path()));
        }
    }
    hits
}

/// A callback of a global or a window asks only for what its handler reads.
#[test]
fn no_callback_ignores_an_argument() {
    let thumbnail = BTreeSet::from(["thumbnail".to_owned()]);
    let sample = |text: &str| {
        ignored_arguments(
            &SourceText::new("a.rs", text).expect("a Rust sample"),
            &thumbnail,
        )
    };
    for (text, hit) in [
        (
            "palette.on_query_changed(move |_query| refresh());",
            "a.rs: on_query_changed ignores _query",
        ),
        (
            "model.on_mode_changed(move |_| {});",
            "a.rs: on_mode_changed ignores _",
        ),
        (
            "model.on_size_picked(numbered(weak, side, |ui, _size: i32| {}));",
            "a.rs: on_size_picked ignores _size",
        ),
        (
            "model.on_vary_toggled({\n    let n = 1;\n    move |_unused| n\n});",
            "a.rs: on_vary_toggled ignores _unused",
        ),
        (
            "model.on_mode_changed(\n    move |a: i32,\n          _material: i32| a,\n);",
            "a.rs: on_mode_changed ignores _material",
        ),
    ] {
        assert_eq!(sample(text), [hit], "{text}");
    }
    for silent in [
        "history.on_thumbnail(move |position, _version| {});",
        "model.on_cut_selected(|| rows.iter().map(|_| 1));",
        "ui.window().on_winit_window_event(move |_, event| {});",
        "native_io::on_save_completed(|ui, state, _| {});",
        "model.on_mode_changed(move |a, b| add(a, b));",
        "// model.on_mode_changed(|_x| 1);",
    ] {
        assert!(sample(silent).is_empty(), "{silent}");
    }

    let pure: BTreeSet<String> = DECLARED
        .iter()
        .filter(|(_, pure)| *pure)
        .map(|(name, _)| name.clone())
        .collect();
    let hits: Vec<_> = production_sources()
        .iter()
        .flat_map(|file| ignored_arguments(file, &pure))
        .collect();
    assert!(hits.is_empty(), "{hits:?}");
}

/// The name the last statement of `code` assigns to, without what holds it.
fn assigned(code: &str) -> Option<&str> {
    let statement = code.strip_suffix(';')?;
    let start = statement.rfind([';', '{', '}']).map_or(0, |end| end + 1);
    let (target, value) = statement[start..].split_once('=')?;
    if value.starts_with('=') {
        return None;
    }
    names(target).last()
}

/// A caller writes the property and then tells: the callback carries no value.
#[test]
fn every_caller_writes_the_property_before_it_tells() {
    let files = [
        "ui/components/rough_planner/cut_list.slint",
        "ui/components/compare_view.slint",
        "ui/components/app/shortcut_scope.slint",
        "ui/components/app/tab_pill_row.slint",
        "ui/components/editor_inspector/paths_view.slint",
        "ui/app.slint",
    ]
    .map(|path| source(path).code());
    for (call, property) in [
        ("RoughPlanModel.cut_selected()", "selected_cut"),
        ("CompareModel.mode_changed()", "mode_index"),
        ("PathsModel.size_picked()", "size"),
        ("root.active_tab_changed()", "active_tab"),
    ] {
        let mut found = 0;
        for code in &files {
            for (at, _) in code.match_indices(call) {
                let before = code[..at].trim_end();
                // A forwarding handler passes on what its own caller wrote.
                if before.ends_with("active_tab_changed => {") {
                    continue;
                }
                found += 1;
                assert_eq!(assigned(before), Some(property), "{call}");
            }
        }
        assert!(found > 0, "{call} is called nowhere");
    }
}

/// The comment lines directly above the line of `text` that declares `property`.
fn comment_above(text: &str, property: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let declared = format!("property <string> {property}:");
    let at = lines
        .iter()
        .position(|line| line.contains(&declared))
        .unwrap_or_else(|| panic!("{property} is not declared"));
    let first = lines[..at]
        .iter()
        .rposition(|line| !line.starts_with("//"))
        .map_or(0, |line| line + 1);
    lines[first..at].join("\n")
}

/// The girdle width and the specific gravity have a callback each, and the one callback that
/// took both is nowhere in the app.
#[test]
fn the_retired_yield_callback_is_gone() {
    let retired = concat!("apply_yield", "_inputs");
    let tests = sources("tests", "rs");
    let mut holders: Vec<String> = sources("ui", "slint")
        .iter()
        .chain(&sources("src", "rs"))
        .chain(&tests)
        .filter(|file| file.code().contains(retired))
        .map(|file| file.path().to_owned())
        .collect();
    holders.extend(
        tests
            .iter()
            .filter(|file| file.literals().iter().any(|literal| literal.text.contains(retired)))
            .map(|file| file.path().to_owned()),
    );
    assert!(holders.is_empty(), "{holders:?}");

    let model = source("ui/models/editor.slint");
    let code = model.code();
    for (property, callback) in [
        ("design_girdle_diameter_text", "commit_stone_width"),
        ("design_specific_gravity_text", "commit_specific_gravity"),
        ("design_ri_override_text", "commit_ri_override"),
    ] {
        let comment = comment_above(model.text(), property);
        assert!(comment.contains(callback), "{property}: {comment}");
        assert!(code.contains(&format!("callback {callback}(")), "{callback}");
    }
    for gone in ["girdle_diameter_mm", "specific_gravity_override", "yield_edit_pending"] {
        assert!(!code.contains(gone), "{gone}");
    }
}

/// How often each file of `files` holds `needle` in its code and string literals.
fn held(files: &[SourceText], needle: &str) -> Vec<(String, usize)> {
    files
        .iter()
        .map(|file| {
            let count = file.code_and_strings().matches(needle).count();
            (file.path().to_owned(), count)
        })
        .filter(|(_, count)| *count > 0)
        .collect()
}

/// No component draws a fold of the DESIGN line, so the app holds no flag for one and asks for
/// none. The inspector height the cutter chose is written by the drag and by the start-up only.
#[test]
fn no_section_is_folded_that_nobody_draws() {
    let ui = sources("ui", "slint");
    let rust = sources("src", "rs");
    let flag = [
        "settings_collapsed",
        "set_settings_collapsed",
        "get_settings_collapsed",
    ];
    for file in ui.iter().chain(&rust) {
        let code = file.code_and_strings();
        assert!(
            !names(&code).any(|name| flag.contains(&name)),
            "{}",
            file.path()
        );
        assert!(!code.contains("open Design Settings"), "{}", file.path());
    }

    let written = held(&ui, "EditorModel.inspector_height =");
    assert!(
        matches!(written.as_slice(), [(path, 1)] if path.ends_with("editor_view.slint")),
        "{written:?}"
    );
    let set: Vec<_> = held(&rust, "set_inspector_height(")
        .into_iter()
        .filter(|(path, _)| !path.contains("harness_"))
        .collect();
    assert!(
        matches!(set.as_slice(), [(path, _)] if path.ends_with("gui/editor_layout.rs")),
        "{set:?}"
    );
}

/// The color readouts are asked for by one handler of the editor model, and a new stone width
/// has no call of its own beside it.
#[test]
fn the_model_file_asks_for_the_colors_in_one_place() {
    let model = source("ui/models/editor.slint").code();
    assert_eq!(
        model.matches("ViewportModel.render_color_refresh()").count(),
        1
    );
    let inspector = source("src/gui/editor/view/inspector.rs").code();
    let (_, rest) = inspector
        .split_once("fn push_stone_fields(")
        .expect("the function");
    let (body, _) = rest.split_once("\n}").expect("its end");
    assert!(!body.contains("invoke_render_color_refresh"), "{body}");
}

/// The words of every comment of `path`, in one line.
fn comment_words(path: &str) -> String {
    let words: Vec<_> = source(path)
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    flat(&words.join(" "))
}

/// The paths the comments of the UI models name lead to items that exist, and the lists of
/// numbers in them are the lists of the program.
#[test]
fn the_functions_the_models_name_exist() {
    for (model, words, file, item) in [
        (
            "ui/models/export.slint",
            "gui::render::render_export::wiring::setup_populate_export_fanout_presets_callback",
            "src/gui/render/render_export/wiring.rs",
            "fn setup_populate_export_fanout_presets_callback",
        ),
        (
            "ui/models/compare.slint",
            "pleochroma_editor::compare_view::session::figures_note_text",
            "../../crates/pleochroma-editor/src/compare_view/session.rs",
            "pub fn figures_note_text",
        ),
        (
            "ui/models/baseline.slint",
            "pleochroma_editor::baseline_view::present::card_of",
            "../../crates/pleochroma-editor/src/baseline_view/present.rs",
            "pub fn card_of",
        ),
        (
            "ui/models/guide.slint",
            "pleochroma_editor::guide::HIGHLIGHT_TARGETS",
            "../../crates/pleochroma-editor/src/guide/catalog.rs",
            "pub const HIGHLIGHT_TARGETS",
        ),
        (
            "ui/models/editor.slint",
            "pleochroma_editor::guide::InspectorTab",
            "../../crates/pleochroma-editor/src/guide/facts.rs",
            "pub enum InspectorTab",
        ),
    ] {
        assert!(comment_words(model).contains(words), "{model}: {words}");
        assert!(source(file).code().contains(item), "{file}: {item}");
    }
    // The crate items are used too, so that a path that moved does not compile.
    let _ = std::hint::black_box(pleochroma_editor::compare_view::session::figures_note_text);
    let _ = std::hint::black_box(pleochroma_editor::baseline_view::present::card_of);
    let _ = std::hint::black_box(pleochroma_editor::guide::HIGHLIGHT_TARGETS);
    let _ = std::hint::black_box(pleochroma_editor::guide::InspectorTab::History);

    let cards = comment_words("ui/models/parameters.slint");
    assert!(
        cards.contains("1 Crystal Axis, 2 Girdle & Edges, 4 Clarity, 8 Structure"),
        "{cards}"
    );
    assert!(!cards.contains("Gem Data"), "{cards}");
    let editor = comment_words("ui/models/editor.slint");
    assert!(
        editor.contains("0 Tier, 1 Preform, 2 Optimize, 4 History"),
        "{editor}"
    );
    assert!(!editor.contains("Slint-only UI state that Rust never reads"));
}

/// The places where `needle` starts in `code`, as character positions.
fn places(code: &str, needle: &str) -> Vec<usize> {
    code.match_indices(needle)
        .map(|(at, _)| code[..at].chars().count())
        .collect()
}

/// `text` from its character `at` on.
fn from_char(text: &str, at: usize) -> &str {
    text.char_indices()
        .nth(at)
        .map_or("", |(byte, _)| &text[byte..])
}

/// Whether `rest` goes on with one of `operators` and then a string literal.
fn followed_by_text(rest: &str, operators: &[&str]) -> bool {
    operators.iter().any(|operator| {
        rest.trim_start()
            .strip_prefix(operator)
            .is_some_and(|value| value.trim_start().starts_with('"'))
    })
}

/// How often a Slint file compares the solver state with a string literal.
fn slint_state_texts(file: &SourceText) -> usize {
    let (code, strings) = (file.code(), file.code_and_strings());
    ["solve_state", "sstate"]
        .iter()
        .flat_map(|name| {
            let length = name.len();
            places(&code, name).into_iter().map(move |at| at + length)
        })
        .filter(|&end| followed_by_text(from_char(&strings, end), &["==", "!="]))
        .count()
}

/// The characters between the bracket at `open` of `code` and its partner.
fn bracket_length(code: &str, open: usize) -> usize {
    let mut depth = 0_usize;
    from_char(code, open)
        .chars()
        .take_while(|&ch| {
            match ch {
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                _ => {}
            }
            depth > 0
        })
        .count()
}

/// How often a Rust file gives the solver state as a string literal, or compares or matches it
/// with one.
fn rust_state_texts(file: &SourceText) -> usize {
    let (code, strings) = (file.code(), file.code_and_strings());
    let setter = "set_solve_state";
    let set = places(&code, "set_solve_state(")
        .into_iter()
        .filter(|at| {
            let open = at + setter.len();
            from_char(&strings, open)
                .chars()
                .take(bracket_length(&code, open))
                .any(|ch| ch == '"')
        })
        .count();
    let getter = "get_solve_state()";
    let read = places(&code, getter)
        .into_iter()
        .filter(|at| {
            let mut rest = from_char(&strings, at + getter.len()).trim_start();
            while let Some(more) = rest
                .strip_prefix(".as_str()")
                .or_else(|| rest.strip_prefix(".to_string()"))
            {
                rest = more.trim_start();
            }
            followed_by_text(rest, &["==", "!=", ",", "{"])
        })
        .count();
    set + read
}

/// The solver state is a `SolverState` in the models, in Rust and in the tests.
#[test]
fn no_code_writes_a_solver_state_as_text() {
    let sample = |path: &str, text: &str| {
        let file = SourceText::new(path, text).expect("a sample");
        if path == "a.rs" {
            rust_state_texts(&file)
        } else {
            slint_state_texts(&file)
        }
    };
    for (path, text, hits) in [
        ("a.slint", r#"x: EditorModel.solve_state == "solved";"#, 1),
        ("a.slint", r#"x: root.sstate != "stale";"#, 1),
        ("a.slint", r#"x: root.sstate == SolverState.stale ? "Stale" : "";"#, 0),
        ("a.rs", r#"model.set_solve_state("stale".into());"#, 1),
        ("a.rs", r#"assert_eq!(model.get_solve_state(), "solved");"#, 1),
        ("a.rs", r#"ready = ui.get_solve_state().as_str() == "solved";"#, 1),
        ("a.rs", r#"match ui.get_solve_state().as_str() { "solved" => 1, _ => 0 }"#, 1),
        (
            "a.rs",
            r#"assert!(ui.get_solve_state() == SolverState::Solved, "not solved");"#,
            0,
        ),
        (
            "a.rs",
            "model.set_solve_state(if bad { SolverState::Failed } else { SolverState::Solved });",
            0,
        ),
    ] {
        assert_eq!(sample(path, text), hits, "{text}");
    }

    let mut holders: Vec<String> = sources("ui", "slint")
        .iter()
        .filter(|file| slint_state_texts(file) > 0)
        .map(|file| file.path().to_owned())
        .collect();
    for dir in ["src", "tests"] {
        holders.extend(
            sources(dir, "rs")
                .iter()
                .filter(|file| rust_state_texts(file) > 0)
                .map(|file| file.path().to_owned()),
        );
    }
    assert!(holders.is_empty(), "{holders:?}");
}

/// The Deep Solve hint belongs to the button. The Details window shows a run and its result
/// only, so its dot and its line have no color for a missing status.
#[test]
fn details_reads_no_advice_about_the_deep_solve_button() {
    let code = flat(&source("ui/components/editor_log_popup.slint").code());
    for name in ["deep_solve_hint", "deep_solve_line", "deep_solve_available"] {
        assert_eq!(code.matches(name).count(), 0, "{name}");
    }
    let color = "EditorModel.deep_solve_running ? Theme.accent-amber : \
                 (EditorModel.deep_solve_status_is_problem ? Theme.accent-ruby : \
                 Theme.accent-emerald)";
    assert_eq!(code.matches(color).count(), 2);
}
