//! Source facts about the shared routes of the harnesses.

mod reports;

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{Breach, SourceText, flat};

use super::coverage::names_a_callback;
use crate::{
    hits,
    settle::{body, spoken_body},
};

/// The white-space-folded code of the function `item` of the file `path`.
fn flat_body(path: &str, item: &str) -> String {
    let found = body(&source(path), item);
    flat(&found.unwrap_or_else(|| panic!("{path}: no {item}")))
}

#[test]
fn the_output_path_is_built_in_one_place() {
    let declared: Vec<String> = ["src", "tests/ui_harness", "tests/tutorial_videos"]
        .into_iter()
        .flat_map(|folder| sources(folder, "rs"))
        .flat_map(|file| hits("output-path", &file, &["fn output_file("]))
        .map(|hit| hit.path)
        .collect();
    assert_eq!(declared, ["src/harness_routes/operator.rs"]);
    let drive = source("tests/ui_harness/scenarios/tutorials/drive.rs");
    assert_eq!(
        hits("output-path", &drive, &["clear_lesson_output("]).len(),
        1
    );
}

/// What is wrong with the render job hold of the bodies of Start Queue and Pause Queue.
fn hold_problems(start: &str, pause: &str) -> Vec<&'static str> {
    let before = |text: &str, first: &str, then: &str| {
        text.find(first)
            .zip(text.find(then))
            .is_some_and(|(early, late)| early < late)
    };
    let mut problems = Vec::new();
    if !before(start, "hold_render_jobs().for_scenario()", "press_start(") {
        problems.push("start keeps no guard");
    }
    if !before(start, "press_start(", "let_render_jobs_go()") {
        problems.push("a failed start keeps the hold");
    }
    if !before(pause, "let_render_jobs_go()", "op.wait(") {
        problems.push("the pause waits on a held job");
    }
    problems
}

#[test]
fn the_render_hold_ends_before_the_wait_and_on_an_error() {
    let routes = "src/harness_routes/render.rs";
    let start = flat_body(routes, "fn start_queue(");
    let pause = flat_body(routes, "fn pause_queue(");
    assert_eq!(hold_problems(&start, &pause), [] as [&str; 0]);

    let good_start = "{ hold_render_jobs().for_scenario(); press_start(op); let_render_jobs_go(); }";
    let good_pause = "{ op.press(b); let_render_jobs_go(); op.wait(l, c); }";
    assert_eq!(
        hold_problems(
            "{ hold_render_jobs().for_scenario(); press_start(op) }",
            good_pause
        ),
        ["a failed start keeps the hold"]
    );
    assert_eq!(
        hold_problems(
            good_start,
            "{ op.press(b); op.wait(l, c); let_render_jobs_go(); }"
        ),
        ["the pause waits on a held job"]
    );
    assert_eq!(
        hold_problems(
            "{ hold_render_jobs(true); let s = press_start(op); let_render_jobs_go(); s }",
            good_pause
        ),
        ["start keeps no guard"]
    );

    for folder in ["src", "tests/ui_harness", "tests/tutorial_videos"] {
        for file in sources(folder, "rs") {
            let forms = ["hold_render_jobs(true)", "hold_render_jobs(false)"];
            let found = hits("render-hold", &file, &forms);
            assert_eq!(found, [] as [Breach; 0], "{}", file.path());
        }
    }
    let director = source("tests/tutorial_videos/director.rs");
    let reset = hits("render-hold", &director, &["let_render_jobs_go("]);
    assert_eq!(reset, [] as [Breach; 0]);
}

/// Whether a route reads the selection before each click of its loop and asks the rule.
fn judges_each_click(body: &str) -> bool {
    let Some(at) = body.find("for _ in 0..2 {") else {
        return false;
    };
    let (ahead, looped) = body.split_at(at);
    let read = "let before = model.get_selected_group();";
    !ahead.contains(read) && looped.contains(read) && looped.contains("card_click(before,")
}

#[test]
fn the_card_route_judges_every_click() {
    let route = flat_body(
        "src/harness_routes/planner/results.rs",
        "fn design_selected(",
    );
    assert!(judges_each_click(&route), "{route}");
    assert!(!judges_each_click(
        "{ let before = model.get_selected_group(); for _ in 0..2 { click(); } }"
    ));
    assert!(judges_each_click(
        "{ for _ in 0..2 { let before = model.get_selected_group(); click(); match card_click(before, now) {} } }"
    ));
}

#[test]
fn no_route_counts_menu_rows_by_the_state_of_a_batch() {
    for file in sources("src/harness_routes", "rs") {
        let forms = [
            "get_preview_batch_running(",
            "get_tilt_batch_running(",
            "fn library_menu_plan_rough(",
        ];
        let found = hits("menu-rows", &file, &forms);
        assert_eq!(found, [] as [Breach; 0], "{}", file.path());
    }
    let planner = flat(&source("src/harness_routes/planner.rs").code_and_strings());
    let call = "menu_bar_item(op, \"Library\", \"Plan Rough...\")";
    assert_eq!(planner.matches(call).count(), 1);
}

/// [`flat_body`] with the strings of the code.
fn flat_spoken_body(path: &str, item: &str) -> String {
    let found = spoken_body(&source(path), item);
    flat(&found.unwrap_or_else(|| panic!("{path}: no {item}")))
}

#[test]
fn the_auto_solve_route_picks_one_entry() {
    let route = flat_spoken_body("src/harness_routes/solving/solve.rs", "fn auto_solve_off(");
    assert_eq!(route.matches("pick_auto_solve(").count(), 1, "{route}");
    assert!(route.contains("\"Auto-Solve Off\""), "{route}");
}

/// Whether `body` closes the dialog after the press of `uses` without a wait in between, or
/// never presses `uses`.
fn closes_unchecked(body: &str, uses: &str) -> bool {
    let Some(at) = body.find(uses) else {
        return true;
    };
    let rest = &body[at + uses.len()..];
    rest.find("\"Close\"")
        .is_none_or(|close| !rest[..close].contains("wait_for("))
}

#[test]
fn a_sweep_route_looks_before_it_closes() {
    for (code, expected) in [
        (
            "press(c(\"Use\")); wait_for(x); press(c(\"Close\"));",
            false,
        ),
        (
            "press(c(\"Use\")); press(c(\"Close\")); wait_for(x);",
            true,
        ),
        ("press(c(\"Close\"));", true),
    ] {
        assert_eq!(closes_unchecked(code, "c(\"Use\")"), expected, "{code}");
    }
    for (path, item, uses) in [
        (
            "src/harness_routes/solving/retarget.rs",
            "fn sweep_pavilion_and_use(",
            "sweep_control(&use_label)",
        ),
        (
            "src/harness_routes/solving/tuning.rs",
            "fn use_two_tier_pair(",
            "\"Use These Angles\"",
        ),
    ] {
        let route = flat_spoken_body(path, item);
        assert!(!closes_unchecked(&route, uses), "{route}");
    }
}

/// The fixed labels of `route` that no component scopes and that two files of `ui` draw.
fn unscoped_labels(route: &str, ui: &[(String, Vec<String>)]) -> Vec<String> {
    const START: &str = "Control::named(";
    const SCOPES: [&str; 4] = [
        ".inside_component(",
        ".inside_labelled(",
        ".kind(",
        ".id(",
    ];
    route
        .match_indices(START)
        .filter_map(|(at, _)| {
            let quoted = route[at + START.len()..].trim_start().strip_prefix('"')?;
            let (label, after) = quoted.split_once('"')?;
            let after = after.trim_start();
            let after = after.strip_prefix(',').unwrap_or(after).trim_start();
            let after = after.strip_prefix(')')?.trim_start();
            let scoped = SCOPES.iter().any(|scope| after.starts_with(scope));
            let places = ui
                .iter()
                .filter(|(_, texts)| texts.iter().any(|text| text == label))
                .count();
            (!scoped && places > 1).then(|| label.to_owned())
        })
        .collect()
}

#[test]
fn a_label_with_two_places_is_scoped() {
    let texts = |list: &[&str]| {
        list.iter()
            .map(|&text| text.to_owned())
            .collect::<Vec<_>>()
    };
    let sample = [
        ("a.slint".to_owned(), texts(&["Go", "Stop"])),
        ("b.slint".to_owned(), texts(&["Go"])),
    ];
    for (code, expected) in [
        ("Control::named(\"Go\"), AREA", &["Go"][..]),
        ("Control::named(\"Go\").inside_component(\"A\")", &[][..]),
        ("Control::named(\"Stop\")", &[][..]),
        ("Control::named(label)", &[][..]),
    ] {
        assert_eq!(unscoped_labels(code, &sample), expected, "{code}");
    }

    let ui: Vec<(String, Vec<String>)> = sources("ui/components", "slint")
        .iter()
        .map(|file| {
            let literals = file.literals().into_iter();
            (
                file.path().to_owned(),
                literals.map(|literal| literal.text).collect(),
            )
        })
        .collect();
    let route = flat(&source("src/harness_routes/solving/paths.rs").code_and_strings());
    assert_eq!(unscoped_labels(&route, &ui), [] as [String; 0]);
}

/// The number of `.display()` whose expression does not start directly after `redact(&`.
fn raw_paths(source: &SourceText) -> usize {
    let code = flat(&source.code())
        .replace("( &", "(&")
        .replace(" .display()", ".display()");
    code.match_indices(".display()")
        .filter(|&(at, _)| {
            let start = code[..at]
                .trim_end_matches(|ch: char| ch.is_alphanumeric() || ch == '_' || ch == '.');
            !start.ends_with("redact(&")
        })
        .count()
}

#[test]
fn every_path_in_a_route_error_is_redacted() {
    let samples = [
        ("format!(\"{}\", path.display())", 1),
        ("op.redact(&path.display().to_string(), \"the written path\")", 0),
        ("op.redact(&self.path.display().to_string(), \"x\")", 0),
        ("// path.display()", 0),
    ];
    for (code, expected) in samples {
        let sample = SourceText::new("src/harness_routes/a.rs", code).expect("a Rust sample");
        assert_eq!(raw_paths(&sample), expected, "{code}");
    }
    for file in sources("src/harness_routes", "rs") {
        assert_eq!(raw_paths(&file), 0, "{}", file.path());
    }
}

#[test]
fn a_written_file_is_waited_for_once() {
    let written = flat_body("src/harness_routes/files.rs", "fn written(");
    assert_eq!(written.matches("op.wait(").count(), 1);
    assert!(written.contains("if editor.get_write_confirm_open() {"));
}

#[test]
fn no_route_opens_the_tutorial_browser() {
    let files = sources("src/harness_routes", "rs");
    // The scan has to see the file the command palette's routes live in.
    assert!(
        files
            .iter()
            .any(|file| file.path() == "src/harness_routes/preferences/palette.rs")
    );
    for name in [
        "tutorials_opened",
        "TUTORIALS_OPENED",
        "fn tutorial_browser(",
        "TutorialsModel",
    ] {
        let count: usize = files
            .iter()
            .map(|file| file.code_and_strings().matches(name).count())
            .sum();
        assert_eq!(count, 0, "{name}");
    }
}

/// [`flat_body`] without the blank after an opening bracket, so a wrapped call reads as one.
fn joined_body(path: &str, item: &str) -> String {
    flat_body(path, item).replace("( ", "(")
}

#[test]
fn no_route_takes_a_message_or_a_counter_for_success() {
    for file in sources("src/harness_routes", "rs") {
        let counter = hits("success-signal", &file, &["get_import_done("]);
        assert_eq!(counter, [] as [Breach; 0], "{}", file.path());
        if file.path() != "src/harness_routes/files.rs" {
            let message = hits("success-signal", &file, &["get_toast_message("]);
            assert_eq!(message, [] as [Breach; 0], "{}", file.path());
        }
    }
    for (file, item, event) in [
        (
            "planner/results.rs",
            "fn stone_opened(",
            "ROUGH_STONE_OPENED",
        ),
        ("library/open.rs", "fn import(", "LIBRARY_IMPORTED"),
        ("planner/stones.rs", "fn axis_set(", "ROUGH_AXIS_SET"),
    ] {
        let body = joined_body(&format!("src/harness_routes/{file}"), item);
        let count = format!("tutorial_event_count({event})");
        let wait = format!("wait_reported(op, {event},");
        let counted = body.find(&count);
        assert!(
            counted.is_some_and(|at| body[at..].contains(&wait)),
            "{file}: {body}"
        );
    }
    let raised = source("src/gui/tutorial_events.rs");
    let noted = hits("success-signal", &raised, &["note_tutorial_event("]);
    assert_eq!(noted.len(), 1);
}

/// Whether the shared editor route leaves the view-only list and never the preview.
fn leaves_the_list(body: &str) -> bool {
    let in_order = body
        .find("\"Tiers\"")
        .zip(body.find("\"LibraryTiersView\""))
        .is_some_and(|(tab, list)| tab < list);
    in_order
        && body.contains("starting(\"Back to \")")
        && body.contains("get_view_owner()")
        && !body.contains("\"Back to Design\"")
}

#[test]
fn the_editor_route_leaves_the_view_only_list_and_no_preview() {
    let route = flat_spoken_body("src/harness_routes/solving.rs", "fn show_editor(");
    assert!(leaves_the_list(&route), "{route}");
    assert!(!leaves_the_list(
        "{ let back = Control::named(\"Back to Design\"); op.press(back)?; \
         let tiers = Control::named(\"Tiers\"); op.press(tiers)?; }"
    ));
    assert!(leaves_the_list(
        "{ let tiers = Control::named(\"Tiers\"); op.press(tiers)?; \
         let back = Control::starting(\"Back to \").inside_component(\"LibraryTiersView\"); \
         let before = viewport.get_view_owner(); op.press(back)?; }"
    ));
}

#[test]
fn the_only_back_to_design_button_ends_a_preview() {
    let ui = sources("ui", "slint");
    let labelled: Vec<&str> = ui
        .iter()
        .filter(|file| {
            file.code_and_strings()
                .contains("accessible-label: \"Back to Design\"")
        })
        .map(SourceText::path)
        .collect();
    assert_eq!(labelled, ["ui/components/material_chip.slint"]);
    let list = source("ui/components/library_tiers_view.slint");
    assert!(
        list.code_and_strings()
            .contains("text: \"Back to \" + root.open_name")
    );
}

/// The 1-based numbers of the doc comment lines that stand directly below a closing brace.
fn glued_docs(text: &str) -> Vec<usize> {
    let lines: Vec<&str> = text.lines().collect();
    lines
        .windows(2)
        .zip(2..)
        .filter(|(pair, _)| pair[0] == "}" && pair[1].starts_with("///"))
        .map(|(_, line)| line)
        .collect()
}

#[test]
fn the_event_list_stands_in_a_block_of_its_own() {
    assert_eq!(glued_docs("}\n/// Doc.\nfn a() {}\n"), [2]);
    assert_eq!(glued_docs("}\n\n/// Doc.\nfn a() {}\n"), [] as [usize; 0]);
    let counters = source("src/harness_support/generations.rs");
    assert_eq!(glued_docs(counters.text()), [] as [usize; 0]);
}

/// Whether every drag of `body` has a read of the search number after the drag before it.
fn drags_follow_a_read(body: &str) -> bool {
    let mut drags: Vec<usize> = ["op.drag(", "drag_to("]
        .iter()
        .flat_map(|call| body.match_indices(call).map(|(at, _)| at))
        .collect();
    drags.sort_unstable();
    let mut from = 0;
    !drags.is_empty()
        && drags.iter().all(|&at| {
            let read = body[from..at].contains("get_local_search_request()");
            from = at + 1;
            read
        })
}

#[test]
fn every_shown_list_leaves_its_receipt() {
    let shows = flat_body(
        "src/gui/library/search/fetch.rs",
        "fn apply_diagram_list_to_ui(",
    );
    assert!(shows.contains("note_search_landed("), "{shows}");
    let noted: Vec<Breach> = sources("src/gui", "rs")
        .iter()
        .flat_map(|file| hits("search-receipt", file, &["note_search_landed("]))
        .collect();
    assert_eq!(noted.len(), 1, "{noted:?}");

    let filters = "src/harness_routes/library/filters.rs";
    let waits = flat_body(filters, "fn wait_for_range(");
    assert!(waits.contains("search_landed()"), "{waits}");
    let sorts = flat_body(filters, "fn sort(");
    assert!(sorts.contains("search_shown("), "{sorts}");
    let range = flat_body(filters, "fn range(");
    assert!(drags_follow_a_read(&range), "{range}");
}

/// The methods of the trait `Operator` in `operator` that nothing reaches: no file of `others`
/// calls them, and no method that is itself called does.
fn uncalled(operator: &SourceText, others: &[SourceText]) -> Vec<String> {
    let block = body(operator, "pub trait Operator").expect("the trait Operator");
    let others: Vec<String> = others.iter().map(SourceText::code).collect();
    let methods: Vec<(String, &str)> = block
        .split("fn ")
        .skip(1)
        .map(|chunk| {
            let name = chunk
                .chars()
                .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
                .collect();
            (name, chunk)
        })
        .collect();
    let mut called: Vec<bool> = methods
        .iter()
        .map(|(name, _)| {
            let call = format!(".{name}(");
            others.iter().any(|code| code.contains(&call))
        })
        .collect();
    loop {
        let next: Vec<bool> = methods
            .iter()
            .zip(&called)
            .map(|((name, _), &done)| {
                let call = format!(".{name}(");
                done || methods
                    .iter()
                    .zip(&called)
                    .any(|((_, chunk), &live)| live && chunk.contains(&call))
            })
            .collect();
        if next == called {
            break;
        }
        called = next;
    }
    methods
        .into_iter()
        .zip(called)
        .filter(|(_, reached)| !reached)
        .map(|((name, _), _)| name)
        .collect()
}

#[test]
fn every_method_of_the_operator_has_a_caller() {
    let sample = |text: &str| SourceText::new("a.rs", text).expect("a Rust sample");
    let trait_text = "pub trait Operator { fn a(&self); fn b(&self) { self.a(); } \
                      fn c(&self) { self.d(); } fn d(&self); }";
    let uses = [sample("fn x() { op.b(); }")];
    assert_eq!(uncalled(&sample(trait_text), &uses), ["c", "d"]);

    let home = "src/harness_routes/operator.rs";
    let others: Vec<SourceText> = sources("src/harness_routes", "rs")
        .into_iter()
        .filter(|file| file.path() != home)
        .collect();
    assert_eq!(uncalled(&source(home), &others), [] as [String; 0]);
}

/// The callback names among the literals of the shipped code of `routes`.
fn callback_names(routes: &[SourceText]) -> Vec<String> {
    routes
        .iter()
        .flat_map(|file| file.without_test_items(&[]).literals())
        .map(|literal| literal.text)
        .filter(|text| names_a_callback(text))
        .collect()
}

/// The callback names of `routes` that no global of `models` declares.
fn unknown_callbacks(routes: &[SourceText], models: &[SourceText]) -> Vec<String> {
    callback_names(routes)
        .into_iter()
        .filter(|name| {
            let Some((model, callback)) = name.split_once('.') else {
                return true;
            };
            let global = format!("global {model} ");
            !models
                .iter()
                .filter_map(|file| body(file, &global))
                .map(|block| flat(&block))
                .any(|block| {
                    ['(', ';', '-', ' ']
                        .iter()
                        .any(|next| block.contains(&format!("callback {callback}{next}")))
                })
        })
        .collect()
}

#[test]
fn every_credited_callback_exists() {
    let model = "export global AModel { callback go(int); in property <int> stay; }";
    let credits = "fn a() { c(\"AModel.go\"); c(\"AModel.gone\"); c(\"AModel.stay\"); \
                   c(\"BModel.go\"); c(\"a Model. text\"); }";
    let models = [SourceText::new("a.slint", model).expect("a Slint sample")];
    let routes = [SourceText::new("a.rs", credits).expect("a Rust sample")];
    assert_eq!(
        unknown_callbacks(&routes, &models),
        ["AModel.gone", "AModel.stay", "BModel.go"]
    );

    let mut routes = sources("src/harness_routes", "rs");
    routes.push(source("src/harness_effects/route_rules.rs"));
    let models = sources("ui/models", "slint");
    assert_eq!(unknown_callbacks(&routes, &models), [] as [String; 0]);
    let looked_up = callback_names(&routes).len();
    assert!(looked_up >= 60, "only {looked_up} names were looked up");
}

#[test]
fn a_facet_route_asks_the_view_it_clicked() {
    let viewport = "src/harness_routes/cutting/viewport.rs";
    let click = flat_body(viewport, "fn click_facet(");
    assert!(click.contains("facet_callback(is_diagram("), "{click}");
    for item in ["fn pick_crown_facet(", "fn pick_other_tier_facet("] {
        let pick = flat_body(viewport, item);
        let waited = pick.rfind("op.wait(");
        assert!(
            waited.is_some_and(|at| pick[at..].contains("op.credit(")),
            "{item}: {pick}"
        );
    }

    let crown = flat_body(viewport, "fn pick_crown_facet(");
    assert!(
        crown.contains("if before != crown { op.credit(callback); }"),
        "{crown}"
    );

    let planner = "src/harness_routes/planner.rs";
    let open = flat_body(planner, "fn open_planner(");
    assert_eq!(open.matches("op.credit(").count(), 1, "{open}");
    let opens = flat_body(planner, "if PLANNER.shown_window().is_none()");
    assert!(opens.contains("op.credit("), "{opens}");
}

/// Whether Shift is let go after the drag and before its result is looked at.
fn releases_first(body: &str) -> bool {
    let places: Option<Vec<usize>> = [
        "hold(None, HeldKey::Shift, true)",
        "press_and_drag(",
        "hold(None, HeldKey::Shift, false)",
        "dragged?",
    ]
    .iter()
    .map(|step| body.find(step))
    .collect();
    places.is_some_and(|places| places.is_sorted())
}

#[test]
fn a_fine_drag_releases_shift_before_it_looks_at_the_result() {
    let drag = flat_body("src/harness_routes/cutting/drag.rs", "fn drag_handle(");
    assert!(releases_first(&drag), "{drag}");
    assert!(releases_first(
        "{ hold(None, HeldKey::Shift, true)?; let dragged = press_and_drag(op); \
         hold(None, HeldKey::Shift, false)?; dragged?; }"
    ));
    assert!(!releases_first(
        "{ hold(None, HeldKey::Shift, true)?; let dragged = press_and_drag(op); \
         dragged?; hold(None, HeldKey::Shift, false)?; }"
    ));

    let forms = ["Click::", "Modifiers::", "enum Click", "struct Modifiers"];
    for folder in [
        "src/harness_routes",
        "src/harness_kit",
        "tests/ui_harness/scenarios/tutorials",
        "tests/tutorial_videos",
    ] {
        for file in sources(folder, "rs") {
            let found = hits("held-keys", &file, &forms);
            assert_eq!(found, [] as [Breach; 0], "{}", file.path());
        }
    }
}

/// The files of `files` in which `text` stands, once for each time it stands there.
fn places(files: &[(String, String)], text: &str) -> Vec<String> {
    files
        .iter()
        .flat_map(|(path, code)| code.matches(text).map(|_| path.clone()))
        .collect()
}

#[test]
fn the_routes_hold_each_helper_once() {
    let routes = sources("src/harness_routes", "rs");
    let code: Vec<(String, String)> = routes
        .iter()
        .map(|file| (file.path().to_owned(), file.code()))
        .collect();
    let spoken: Vec<(String, String)> = routes
        .iter()
        .map(|file| {
            let shipped = file.without_test_items(&[]);
            (file.path().to_owned(), shipped.code_and_strings())
        })
        .collect();
    for (files, text, home) in [
        (&code, "fn wait_for(", Some("operator.rs")),
        (&code, "fn wait_within(", Some("operator.rs")),
        (&code, "fn contains(", None),
        (&code, "fn inside(", None),
        (&code, "const LIST:", Some("planner/results.rs")),
        (&spoken, "\"Slider::thumb\"", Some("slider.rs")),
        (&spoken, "\"tutorial-design.psdd\"", Some("files.rs")),
        (&spoken, "\"edited.asc\"", Some("files.rs")),
    ] {
        let expected: Vec<String> = home
            .into_iter()
            .map(|file| format!("src/harness_routes/{file}"))
            .collect();
        assert_eq!(places(files, text), expected, "{text}");
    }
    let open = source("src/harness_routes/library/open.rs").code_and_strings();
    let open = flat(&open).replace("( ", "(");
    let press = "press_file_item(op, \"Open\", &path, Access::Reads)";
    assert_eq!(open.matches(press).count(), 1);
}

/// How often `source` compares the view mode with a digit or keeps the Diagram's as a number.
fn mode_numbers(source: &SourceText) -> usize {
    let code = flat(&source.code());
    let digit = |rest: &str| rest.starts_with(|ch: char| ch.is_ascii_digit());
    let compared = ["get_view_mode() == ", "get_view_mode() != "]
        .iter()
        .flat_map(|form| code.match_indices(form))
        .filter(|&(at, form)| digit(&code[at + form.len()..]))
        .count();
    let kept = code
        .match_indices("const ")
        .filter_map(|(at, start)| code[at + start.len()..].split_once(": i32 = "))
        .filter(|(name, value)| {
            name.chars().all(|ch| ch.is_alphanumeric() || ch == '_')
                && name.contains("DIAGRAM")
                && digit(value)
        })
        .count();
    compared + kept
}

#[test]
fn the_routes_hold_no_view_mode_number() {
    for (text, expected) in [
        ("if s.get_view_mode() != 3 {", 1),
        ("const DIAGRAM_MODE: i32 = 3;", 1),
        ("s.get_view_mode() == EditViewMode::Diagram.raw()", 0),
        ("const HISTORY_TAB: i32 = 4;", 0),
    ] {
        let sample = SourceText::new("a.rs", text).expect("a Rust sample");
        assert_eq!(mode_numbers(&sample), expected, "{text}");
    }
    // The planner's `view_mode` is another property: 0 the model, 1 the layout.
    let routes = sources("src/harness_routes", "rs");
    for file in &routes {
        if !file.path().starts_with("src/harness_routes/planner/") {
            assert_eq!(mode_numbers(file), 0, "{}", file.path());
        }
    }
    let declared: Vec<String> = routes
        .iter()
        .flat_map(|file| hits("view-mode", file, &["fn is_diagram("]))
        .map(|hit| hit.path)
        .collect();
    assert_eq!(declared, ["src/harness_routes/cutting/viewport.rs"]);
}
