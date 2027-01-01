//! Every outline target and lesson event of the catalog has its place in the desktop app.
//!
//! A target needs a component that draws its outline: a binding of a drawing property, a flag
//! that a border reads, or an element that exists only for the outline. An event needs a call
//! that raises it, in Rust or in Slint.

use pleochroma_cut_test_support::app_source::{
    folded_tree, parts, production_sources, source, sources,
};
use pleochroma_editor::guide::{
    EVENTS, HIGHLIGHT_TARGETS, NEW_DESIGN_CREATED, TUTORIALS_OPENED, solving_events, viewing_events,
};
use pleochroma_rules::{SlintTree, SourceText};

/// The properties whose value draws an outline.
const DRAWING: &[&str] = &[
    "highlighted",
    "highlight",
    "outlined",
    "border-width",
    "border-color",
    "edge-width",
    "edge-color",
];

/// The calls that raise an event: the two of `gui::tutorial_events`, then the two of the
/// guide's own entry, which New Design and the tutorial browser use.
const RAISING: &[&str] = &["raise(", "raise_weak(", "notify(", "guide_event("];

/// Events whose name a function chooses: where it chooses, and the call that raises the answer.
struct Decided {
    events: &'static [&'static str],
    file: &'static str,
    function: &'static str,
    raised_in: &'static str,
    call: &'static str,
}

const DECIDED: &[Decided] = &[
    Decided {
        events: &[viewing_events::RENDER_JOB_RESUMED],
        file: "src/gui/render_jobs/controller/commands.rs",
        function: "fn send_command",
        raised_in: "src/gui/render_jobs/controller.rs",
        call: "raise(&ui, event)",
    },
    Decided {
        events: &[viewing_events::RENDER_QUEUE_PAUSED],
        file: "src/gui/render_jobs/controller.rs",
        function: "fn pause_queue",
        raised_in: "src/gui/render_jobs/controller.rs",
        call: "raise(&ui, event)",
    },
    Decided {
        events: &[viewing_events::RENDER_QUEUE_STARTED],
        file: "src/gui/render_jobs/controller/start.rs",
        function: "fn land_next",
        raised_in: "src/gui/render_jobs/controller.rs",
        call: "raise(&ui, event)",
    },
    Decided {
        events: &[
            viewing_events::LIBRARY_SORTED,
            viewing_events::LIBRARY_RANGE_SET,
            viewing_events::LIBRARY_FILTERED,
        ],
        file: "src/gui/library/tutorial_state.rs",
        function: "fn filter_event",
        raised_in: "src/gui/library/diagram_list.rs",
        call: "raise(&ui, event)",
    },
    Decided {
        events: &[
            viewing_events::LIBRARY_SEARCHED,
            viewing_events::LIBRARY_SEARCH_CLEARED,
        ],
        file: "src/gui/library/tutorial_state.rs",
        function: "fn search_event",
        raised_in: "src/gui/library/diagram_list.rs",
        call: "raise(&ui, search_event(&text))",
    },
    Decided {
        events: &[
            viewing_events::ROUGH_STONE_REASON_GIVEN,
            viewing_events::ROUGH_STONE_LOCKED,
        ],
        file: "src/gui/rough_plan/axis/stone.rs",
        function: "fn guide_event",
        raised_in: "src/gui/rough_plan/axis/stone.rs",
        call: "raise_weak(&host.main, event)",
    },
    Decided {
        events: &[solving_events::OPTIMIZE_FINISHED],
        file: "crates/pleochroma-editor/src/guide/tutorials/solving_events.rs",
        function: "fn optimize_run_event",
        raised_in: "src/gui/editor/callbacks/solve_actions/optimize_outcome.rs",
        call: "raise(ui, event)",
    },
    Decided {
        events: &[viewing_events::PATTERN_TEMPLATE_PICKED],
        file: "crates/pleochroma-editor/src/color_pattern/session/layers.rs",
        function: "fn template_picked",
        raised_in: "src/gui/color_pattern/actions.rs",
        call: "raise(&ui, event)",
    },
    Decided {
        events: &[
            viewing_events::PATTERN_SAVED,
            viewing_events::PATTERN_WATERMELON_SAVED,
        ],
        file: "src/gui/color_pattern/save.rs",
        function: "fn stored_events",
        raised_in: "src/gui/color_pattern/save.rs",
        call: "raise(&ui, event)",
    },
    Decided {
        events: &[
            viewing_events::CUT_SLIDER_ROUGH,
            viewing_events::CUT_SLIDER_STEP,
            viewing_events::CUT_SLIDER_FINISHED,
        ],
        file: "crates/pleochroma-editor/src/guide/tutorials/viewing_events.rs",
        function: "fn cut_slider_event",
        raised_in: "src/gui/editor/setup.rs",
        call: "raise(&ui, cut_slider_event(count))",
    },
    Decided {
        events: &[
            viewing_events::CRYSTAL_AXIS_THROUGH_TABLE_CHOSEN,
            viewing_events::CRYSTAL_AXIS_IN_TABLE_PLANE_CHOSEN,
            viewing_events::CRYSTAL_AXIS_ALONG_WIDTH_CHOSEN,
        ],
        file: "crates/pleochroma-editor/src/guide/tutorials/viewing_events.rs",
        function: "fn geometry_preset_event",
        raised_in: "src/gui/render/crystal_axis_ui.rs",
        call: "raise(ui, events::geometry_preset_event(preset))",
    },
    Decided {
        events: &[
            viewing_events::CRYSTAL_AXIS_BEST_BLUE_CHOSEN,
            viewing_events::CRYSTAL_AXIS_VIOLET_CHOSEN,
            viewing_events::CRYSTAL_AXIS_STRONGEST_CHANGE_CHOSEN,
            viewing_events::CRYSTAL_AXIS_BEST_GREEN_CHOSEN,
        ],
        file: "crates/pleochroma-editor/src/guide/tutorials/viewing_events.rs",
        function: "fn color_preset_event",
        raised_in: "src/gui/render/crystal_axis_ui.rs",
        call: "raise(ui, events::color_preset_event(id))",
    },
];

fn app_trees() -> Vec<SlintTree> {
    sources("ui", "slint").iter().map(folded_tree).collect()
}

fn is_element(tree: &SlintTree, id: usize) -> bool {
    let block = &tree.blocks()[id];
    !block.kind.is_empty() || block.component.is_some()
}

/// Whether `value` reads `flag` itself, not a longer name that starts with it.
fn reads(value: &str, flag: &str) -> bool {
    value.match_indices(flag).any(|(at, _)| {
        !value[at + flag.len()..]
            .starts_with(|ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '-'))
    })
}

/// Whether a border of the component around `id` reads the property `name`.
fn read_by_a_border(tree: &SlintTree, id: usize, name: &str) -> bool {
    let component = tree.ancestors(id).last().copied().unwrap_or(id);
    let flag = format!("root.{name}");
    std::iter::once(component)
        .chain(tree.descendants(component))
        .any(|block| {
            tree.bindings(block)
                .iter()
                .any(|binding| binding.name == "border-width" && reads(&binding.value, &flag))
        })
}

fn has_a_border(tree: &SlintTree, id: usize) -> bool {
    std::iter::once(id)
        .chain(tree.descendants(id))
        .any(|block| {
            tree.bindings(block)
                .iter()
                .any(|binding| matches!(binding.name.as_str(), "border-width" | "border-color"))
        })
}

/// Whether the element `id` draws an outline while `check` holds.
fn block_draws(tree: &SlintTree, id: usize, check: &str) -> bool {
    if !is_element(tree, id) {
        return false;
    }
    let drawn_by_a_binding = tree.bindings(id).iter().any(|binding| {
        binding.value.contains(check)
            && (DRAWING.contains(&binding.name.as_str())
                || read_by_a_border(tree, id, &binding.name))
    });
    drawn_by_a_binding
        || (tree.condition(id).is_some_and(|test| test.contains(check)) && has_a_border(tree, id))
}

/// Whether some element draws the outline of `target`.
fn is_drawn(target: &str, trees: &[SlintTree]) -> bool {
    let check = format!("highlight-target == \"{target}\"");
    trees
        .iter()
        .any(|tree| (0..tree.blocks().len()).any(|id| block_draws(tree, id, &check)))
        || is_listed(target, trees)
}

/// Whether some binding called `name` holds one of `parts`.
fn has_binding(tree: &SlintTree, name: &str, parts: &[&str]) -> bool {
    (0..tree.blocks().len()).any(|id| {
        tree.bindings(id).iter().any(|binding| {
            binding.name == name && parts.iter().any(|part| binding.value.contains(part))
        })
    })
}

/// Whether `target` is one of the Show toggles' targets (`ShowState.targets`) and the wide
/// toggle, the menu's entry and the menu's button all outline it.
fn is_listed(target: &str, trees: &[SlintTree]) -> bool {
    let listed = format!("\"{target}\"");
    let binds = |component: &str, name: &str, parts: &[&str]| {
        trees
            .iter()
            .filter(|tree| {
                tree.blocks()
                    .iter()
                    .any(|block| block.component.as_deref() == Some(component))
            })
            .any(|tree| has_binding(tree, name, parts))
    };
    let shown = ["highlight-target == ShowState.targets[", "ShowState.guided("];
    trees
        .iter()
        .any(|tree| has_binding(tree, "targets", &[listed.as_str()]))
        && binds("SolidViewportToolbar", "highlighted", &shown)
        && binds("ShowMenu", "highlighted", &shown)
        && binds("ShowMenu", "border-width", &["ShowState.any-guided"])
}

/// The constant that `name` is the value of: the event names are `lower_snake_case`, the
/// constants the same words in `UPPER_SNAKE_CASE`.
fn constant_for(name: &str) -> String {
    name.to_ascii_uppercase()
}

fn in_a_name(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Whether `word` stands in `text` as a whole identifier.
fn holds_word(text: &str, word: &str) -> bool {
    text.split(|ch: char| !in_a_name(ch))
        .any(|part| part == word)
}

/// The text up to the bracket that closes the one before `rest`; `None` when it is never
/// closed.
fn up_to_the_closing_bracket(rest: &str) -> Option<&str> {
    let mut depth = 0_usize;
    for (at, ch) in rest.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(&rest[..at]),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The arguments of every call of one of `calls` (`"raise("`) in `code`.
///
/// A method, a longer name and the definition of a function are no call.
fn call_arguments(code: &str, calls: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for call in calls {
        for (at, _) in code.match_indices(call) {
            let before = &code[..at];
            let joined = before
                .chars()
                .next_back()
                .is_some_and(|ch| in_a_name(ch) || ch == '.');
            let defined = before.trim_end().rsplit(|ch: char| !in_a_name(ch)).next() == Some("fn");
            if joined || defined {
                continue;
            }
            if let Some(arguments) = up_to_the_closing_bracket(&code[at + call.len()..]) {
                found.push(arguments.to_owned());
            }
        }
    }
    found
}

/// The arguments of the raising calls in all of `codes`.
fn raising_arguments(codes: &[String]) -> Vec<String> {
    codes
        .iter()
        .flat_map(|code| call_arguments(code, RAISING))
        .collect()
}

/// Whether `name` is raised: its constant stands in the arguments of a raising call, or a
/// Slint file calls `GuideModel.event` with it.
fn is_raised(name: &str, arguments: &[String], slint: &[String]) -> bool {
    let constant = constant_for(name);
    arguments
        .iter()
        .any(|argument| holds_word(argument, &constant))
        || slint
            .iter()
            .any(|text| text.contains(&format!("event(\"{name}\")")))
}

/// What is stale about `row`, given the file that chooses and the file that raises.
fn row_problems(row: &Decided, chosen: &SourceText, raised: &SourceText) -> Vec<String> {
    let mut problems = Vec::new();
    match crate::settle::body(chosen, row.function) {
        None => problems.push(format!("no `{}` in `{}`", row.function, row.file)),
        Some(body) => {
            for event in row.events {
                let constant = constant_for(event);
                if !holds_word(&body, &constant) {
                    problems.push(format!(
                        "`{}` no longer chooses `{constant}`",
                        row.function
                    ));
                }
            }
        }
    }
    if crate::hits("DECIDED_EVENT", raised, &[row.call]).is_empty() {
        problems.push(format!(
            "`{}` no longer calls `{}`",
            row.raised_in, row.call
        ));
    }
    problems
}

/// The file of a row: a path below `crates/` is beside the app.
fn row_source(path: &str) -> SourceText {
    if path.starts_with("crates/") {
        source(&format!("../../{path}"))
    } else {
        source(path)
    }
}

fn production_arguments() -> Vec<String> {
    let codes: Vec<String> = production_sources().iter().map(SourceText::code).collect();
    raising_arguments(&codes)
}

fn slint_texts() -> Vec<String> {
    sources("ui", "slint")
        .iter()
        .map(SourceText::code_and_strings)
        .collect()
}

#[test]
fn every_outline_target_of_the_catalog_is_drawn() {
    let trees = app_trees();
    let asked: Vec<&str> = HIGHLIGHT_TARGETS
        .iter()
        .copied()
        .filter(|target| !target.is_empty())
        .collect();
    assert!(asked.len() > 40, "only {} targets were asked", asked.len());
    let missing: Vec<&str> = asked
        .into_iter()
        .filter(|target| !is_drawn(target, &trees))
        .collect();
    assert_eq!(missing, [] as [&str; 0], "no component draws an outline for these");
}

#[test]
fn every_event_of_the_catalog_is_raised() {
    let arguments = production_arguments();
    let slint = slint_texts();
    let asked: Vec<&str> = EVENTS.to_vec();
    assert!(asked.len() > 100, "only {} events were asked", asked.len());
    for name in [TUTORIALS_OPENED, NEW_DESIGN_CREATED] {
        assert!(asked.contains(&name), "{name} is missing from the catalog");
    }
    let missing: Vec<&str> = asked
        .into_iter()
        .filter(|name| {
            !is_raised(name, &arguments, &slint)
                && !DECIDED.iter().any(|row| row.events.contains(name))
        })
        .collect();
    assert_eq!(missing, [] as [&str; 0], "nothing raises these");
}

#[test]
fn every_decided_event_is_still_decided_and_raised() {
    let problems: Vec<String> = DECIDED
        .iter()
        .flat_map(|row| row_problems(row, &row_source(row.file), &row_source(row.raised_in)))
        .collect();
    assert_eq!(problems, [] as [String; 0]);
    let arguments = production_arguments();
    let slint = slint_texts();
    let needless: Vec<&str> = DECIDED
        .iter()
        .flat_map(|row| row.events.iter().copied())
        .filter(|name| is_raised(name, &arguments, &slint))
        .collect();
    assert_eq!(needless, [] as [&str; 0], "raised directly, so no row is needed");
}

#[test]
fn a_row_that_went_stale_is_named() {
    let row = Decided {
        events: &["snap_toggled", "help_opened"],
        file: "a.rs",
        function: "fn pick",
        raised_in: "b.rs",
        call: "raise(&ui, event)",
    };
    let read = |path: &str, text: &str| {
        SourceText::new(path, text).unwrap_or_else(|| panic!("read sample"))
    };
    let chosen = "fn pick(n: i32) -> &'static str { if n > 0 { SNAP_TOGGLED } else { HELP_OPENED } }";
    let raised = "raise(&ui, event);";
    let problems = |first: &str, second: &str| {
        row_problems(&row, &read("a.rs", first), &read("b.rs", second))
    };
    assert_eq!(problems(chosen, raised), [] as [String; 0]);
    assert_eq!(
        problems(&chosen.replace("fn pick", "fn choose"), raised),
        ["no `fn pick` in `a.rs`"]
    );
    let moved = chosen.replace("else { HELP_OPENED }", "else { OTHER }")
        + " fn next() -> &'static str { HELP_OPENED }";
    assert_eq!(
        problems(&moved, raised),
        ["`fn pick` no longer chooses `HELP_OPENED`"]
    );
    assert_eq!(
        problems(chosen, "raise(&ui, other);"),
        ["`b.rs` no longer calls `raise(&ui, event)`"]
    );
}

#[test]
fn the_catalog_names_every_event_of_the_lessons() {
    let missing: Vec<&str> = viewing_events::ALL
        .iter()
        .chain(solving_events::ALL)
        .copied()
        .filter(|name| !EVENTS.contains(name))
        .collect();
    assert_eq!(missing, [] as [&str; 0], "missing from the catalog");
}

fn sample_tree(path: &str, text: &str) -> SlintTree {
    folded_tree(&SourceText::new(path, text).unwrap_or_else(|| panic!("read sample")))
}

#[test]
fn a_comparison_that_draws_nothing_is_no_outline() {
    let check = "GuideModel.highlight_target == \"x_y\"";
    let cases: &[(&str, bool)] = &[
        ("TabRing { highlighted: C; }", true),
        ("PathsGallery { highlight: C; }", true),
        ("SearchBox { outlined: C; }", true),
        ("Edge { edge_width: C ? 2px : 1px; }", true),
        ("border-width: fs.has-focus\n|| C ? 2px : 0px;", true),
        ("border-color: C ? red : blue;", true),
        (
            "property <bool> guide_lit: C; Rectangle { border-width: root.guide_lit ? 2px : 1px; }",
            true,
        ),
        ("property <bool> guide_lit: C;", false),
        (
            "property <bool> guide_lit: C; Rectangle { border-width: root.guide_lit_too ? 2px : 1px; }",
            false,
        ),
        (
            "property <bool> guide_lit: C; Rectangle { opacity: root.guide_lit ? 1 : 0; }",
            false,
        ),
        ("if C: Rectangle { border-width: 2px; }", true),
        ("if C: Rectangle { Rectangle { border-color: red; } }", true),
        ("if C: Timer { }", false),
        ("init => { if C { root.open(); } }", false),
        ("// highlighted: C;", false),
        (
            "TabRing { highlighted: GuideModel.highlight_target == \"x_y_z\"; }",
            false,
        ),
    ];
    for &(body, drawn) in cases {
        let text = format!(
            "component A inherits Rectangle {{\n{}\n}}",
            body.replace('C', check)
        );
        let trees = [sample_tree("ui/sample.slint", &text)];
        assert_eq!(is_drawn("x_y", &trees), drawn, "{body}");
    }
}

#[test]
fn the_table_of_the_show_menu_draws_its_targets() {
    let table = "global ShowState { out property <[string]> targets: [\"\", \"snap_pill\"]; }";
    let toolbar = "component SolidViewportToolbar inherits Rectangle { ToolToggle { \
                   highlighted: GuideModel.highlight_target == ShowState.targets[kind]; } }";
    let menu = "component ShowMenu inherits Rectangle { ToolToggle { \
                highlighted: GuideModel.highlight_target == ShowState.targets[kind]; } }\n\
                component ShowMenuButton inherits Rectangle { \
                border-width: ShowState.any_guided ? 2px : 1px; }";
    let listed = |target: &str, texts: &[&str]| {
        let trees: Vec<SlintTree> = texts
            .iter()
            .map(|text| sample_tree("ui/sample.slint", text))
            .collect();
        is_listed(target, &trees)
    };
    let compared = "highlighted: GuideModel.highlight_target == ShowState.targets[kind];";
    let as_text =
        "text: GuideModel.highlight_target == ShowState.targets[kind] ? \"a\" : \"b\";";
    let guided = "highlighted: ShowState.guided(kind);";
    assert!(listed("snap_pill", &[table, toolbar, menu]));
    assert!(!listed("snap_pill", &[table]));
    assert!(!listed("snap_pill", &[toolbar, menu]));
    assert!(!listed("slice_pill", &[table, toolbar, menu]));
    assert!(!listed("snap_pill", &[table, &toolbar.replace(compared, as_text), menu]));
    assert!(!listed("snap_pill", &[table, toolbar, &menu.replace(compared, "")]));
    let unringed = menu.replace("ShowState.any_guided ? 2px : 1px", "1px");
    assert!(!listed("snap_pill", &[table, toolbar, &unringed]));
    let toolbar_guided = toolbar.replace(compared, guided);
    let menu_guided = menu.replace(compared, guided);
    assert!(listed("snap_pill", &[table, &toolbar_guided, &menu_guided]));
}

#[test]
fn only_a_raising_call_counts_as_a_raise() {
    let cases: &[(&str, bool)] = &[
        ("raise(&ui, events::SNAP_TOGGLED);", true),
        ("raise(\n    &ui,\n    events::SNAP_TOGGLED);", true),
        ("crate::gui::tutorial_events::raise_weak(&w, SNAP_TOGGLED);", true),
        ("guide::notify(ui, SNAP_TOGGLED);", true),
        ("progress::guide_event(&ui, SNAP_TOGGLED);", true),
        (
            "raise(&ui, match f { A => events::SNAP_TOGGLED, B => events::HELP_OPENED });",
            true,
        ),
        ("key: Key::Event(SNAP_TOGGLED),", false),
        ("use events::SNAP_TOGGLED;", false),
        ("if name == SNAP_TOGGLED { }", false),
        ("raise(&ui, NOT_SNAP_TOGGLED);", false),
        ("self.raise(SNAP_TOGGLED);", false),
        ("fn raise(a: SNAP_TOGGLED) {}", false),
        ("// raise(&ui, SNAP_TOGGLED);", false),
        ("let s = \"raise(SNAP_TOGGLED)\";", false),
        ("raise(&ui, SNAP_TOGGLED", false),
        (
            "#[cfg(test)]\nmod tests { fn t() { raise(&ui, SNAP_TOGGLED); } }",
            false,
        ),
    ];
    for &(sample, raised) in cases {
        let code = SourceText::new("a.rs", sample)
            .unwrap_or_else(|| panic!("read sample"))
            .without_test_items(&["ui-harness"])
            .code();
        let arguments = raising_arguments(&[code]);
        assert_eq!(is_raised("snap_toggled", &arguments, &[]), raised, "{sample}");
    }

    for (sample, raised) in [
        ("GuideModel.event(\"snap_toggled\");", true),
        ("// GuideModel.event(\"snap_toggled\");", false),
        ("GuideModel.event(\"snap_toggled_later\");", false),
    ] {
        let slint = [SourceText::new("a.slint", sample)
            .unwrap_or_else(|| panic!("read sample"))
            .code_and_strings()];
        assert_eq!(is_raised("snap_toggled", &[], &slint), raised, "{sample}");
    }
    assert_eq!(constant_for("tier_selected"), "TIER_SELECTED");
}

#[test]
fn ray_traced_guide_target_has_a_real_viewport_pill_and_video_route() {
    let toolbar = source("ui/components/solid_viewport/toolbar.slint").code_and_strings();
    let targets = source("tests/tutorial_videos/targets/pills.rs").code_and_strings();
    // The pill reads "Ray" on a narrow toolbar; its accessible label stays "Ray-Traced".
    assert!(toolbar.contains("label: \"Ray-Traced\";"));
    assert!(toolbar.contains("SolidPreviewModel.toggle_ray();"));
    assert!(targets.contains("4 => \"Ray-Traced\""));
}

#[test]
fn the_new_render_job_layout_keeps_the_outlines_of_the_jobs_lessons() {
    let read = |name: &str| source(&format!("ui/components/render_jobs/{name}"));
    // The row's Resume button stays on the row (not in the "..." menu), so the lesson can point
    // at it, and the panel keeps the queue buttons the lessons name.
    let row = [folded_tree(&read("job_row.slint"))];
    assert!(is_drawn("job_resume_button", &row));
    let panel = [folded_tree(&read("jobs_panel.slint"))];
    for target in [
        "start_queue_button",
        "pause_queue_button",
        "export_script_button",
    ] {
        assert!(
            is_drawn(target, &panel),
            "jobs_panel.slint no longer draws an outline for {target}"
        );
    }
    // The menu and the dialogs are surfaces that no lesson outlines; they must not claim a
    // target the catalog does not list.
    for name in [
        "job_row_menu.slint",
        "job_edit_dialog.slint",
        "copy_materials.slint",
        "job_view_banner.slint",
    ] {
        let text: Vec<String> = parts(&format!("ui/components/render_jobs/{name}"))
            .iter()
            .map(SourceText::code_and_strings)
            .collect();
        for line in text
            .iter()
            .flat_map(|part| part.lines())
            .filter(|l| l.contains("highlight_target =="))
        {
            let target = line
                .split("highlight_target == \"")
                .nth(1)
                .and_then(|rest| rest.split('"').next())
                .unwrap_or_default();
            assert!(
                HIGHLIGHT_TARGETS.contains(&target),
                "{name} draws an outline for {target}, which is not in HIGHLIGHT_TARGETS"
            );
        }
    }
}
