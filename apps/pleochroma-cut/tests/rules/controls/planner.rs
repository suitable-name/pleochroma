//! The controls of the Rough Planner and of the headers above it: tooltips say what they do, a
//! screen reader says the words on them, and the elements that carry a role contain the focus.

use pleochroma_cut_test_support::{
    app_source::{read, source, sources},
    markdown::Page,
};
use pleochroma_rules::{SlintTree, SourceText, flat};
use std::collections::BTreeSet;

use super::{SHARED_CONTROLS, binding, uses};

mod windows;

const WINDOW: &str = "ui/rough_planner_window.slint";
const BROWSER_HEADER: &str = "../pleochroma-web/ui/planner/rough_planner_header.slint";
const HINT: &str = "\"Start again with an empty rough model and no cuts. The layouts on screen \
                    stay, and Undo brings the model back.\"";
const REASON: &str = "\"A plan is running. Wait for it to finish, or cancel it.\"";

/// The one `KitButton` "New Rough" of `tree`.
fn new_rough(tree: &SlintTree) -> usize {
    let found: Vec<usize> = uses(tree, &["KitButton"])
        .filter(|&id| binding(tree, id, "text").is_some_and(|value| value == "\"New Rough\""))
        .collect();
    assert_eq!(found.len(), 1, "one New Rough button");
    found[0]
}

/// The element with the role of a button contains the focus scope, and not the slot: the
/// controls of the slot would lie inside a button.
#[test]
fn the_slot_of_a_header_lies_outside_its_button() {
    let tree = SlintTree::new(&source("ui/components/section_header.slint"));
    let roles: Vec<usize> = (0..tree.blocks().len())
        .filter(|&id| {
            binding(&tree, id, "accessible-role")
                .is_some_and(|value| value == "AccessibleRole.button")
        })
        .collect();
    assert_eq!(roles.len(), 1, "one element is the button");
    let inside = tree.descendants(roles[0]);
    assert!(inside.iter().any(|&id| tree.blocks()[id].kind == "KitPress"));
    assert!(!tree.text(roles[0]).contains("@children"));
    for block in tree.blocks() {
        assert!(
            !matches!(block.kind.as_str(), "FocusScope" | "TouchArea"),
            "line {}",
            block.line
        );
    }
}

const RIG_WINDOW: &str = "ui/rig_window.slint";
const COLOR_WINDOW: &str = concat!("ui/rough_", "col", "our", "_window.slint");
const COLOR_PARTS: &str = concat!("ui/components/rough_", "col", "our");
const COLOR_STEPS: &str = concat!("ui/rough_", "col", "our", "_window");
const RELOAD_PILL: &str = "ColourReloadPill";
const PHOTO_PILLS: [&str; 3] = ["RoughPill", "ColourAcceptPill", RELOAD_PILL];
const LOCATE_PARTS: &str = "ui/components/locate";
const WIZARD_ACTIONS: &str = concat!("src/gui/rough_", "col", "our", "/wizard/actions.rs");

/// The two photo windows that run steps, with the files of their parts.
fn photo_window_files() -> Vec<SourceText> {
    let mut files = vec![source(RIG_WINDOW), source(COLOR_WINDOW)];
    files.extend(sources(COLOR_PARTS, "slint"));
    files.extend(sources(COLOR_STEPS, "slint"));
    files.extend(sources(LOCATE_PARTS, "slint"));
    files
}

/// Whether the pill shows a choice that is not marked as one, or marks one that it does not
/// show. A pill with `active: true` only stands out, and one that shows a loaded file is none.
fn wrong_choice(tree: &SlintTree, id: usize) -> bool {
    let Some(active) = binding(tree, id, "active") else {
        return false;
    };
    let marked = binding(tree, id, "choice").as_deref() == Some("true");
    let stands_out = active == "true"
        || LOADED_FILES
            .iter()
            .any(|&(value, _)| active.as_str() == value);
    marked == stands_out
}

/// The `active` bindings that read a property and are no choice, and why.
const LOADED_FILES: [(&str, &str); 4] = [
    ("root.slot.stone != \"\"", "a stone photo is loaded"),
    ("root.slot.white != \"\"", "a white frame is loaded"),
    ("root.slot.dark != \"\"", "a dark frame is loaded"),
    ("root.slot.second != \"\"", "a second exposure is loaded"),
];

#[test]
fn every_pill_that_shows_a_choice_is_one() {
    for (sample, breach) in [
        ("RoughPill { active: root.tab == 0; choice: true; }", false),
        ("RoughPill { active: root.tab == 0; }", true),
        ("RoughPill { active: param.locked; }", true),
        ("RoughPill { active: true; }", false),
        ("RoughPill { active: true; choice: true; }", true),
        ("RoughPill { active: root.slot.dark != \"\"; }", false),
    ] {
        let text = format!("component A inherits Rectangle {{ {sample} }}");
        let file = SourceText::new("a.slint", &text).expect("a sample");
        let tree = SlintTree::new(&file);
        let found = uses(&tree, &["RoughPill"]).any(|id| wrong_choice(&tree, id));
        assert_eq!(found, breach, "{sample}");
    }

    let mut files = photo_window_files();
    files.push(source("ui/locate_window.slint"));
    let mut choices = 0;
    let mut breaches = Vec::new();
    for file in &files {
        let tree = SlintTree::new(file);
        for id in uses(&tree, &PHOTO_PILLS) {
            choices += usize::from(binding(&tree, id, "choice").is_some());
            if wrong_choice(&tree, id) {
                breaches.push(format!("{}:{}", file.path(), tree.blocks()[id].line));
            }
        }
    }
    assert!(breaches.is_empty(), "{breaches:#?}");
    assert!(choices >= 30, "{choices} choices");
}

/// The pill is built on the one press area, and both small controls need a hint.
#[test]
fn the_kit_press_carries_the_pill() {
    let tree = SlintTree::new(&source("ui/components/rough_planner/fields.slint"));
    let pill = (0..tree.blocks().len())
        .find(|&id| tree.blocks()[id].component.as_deref() == Some("RoughPill"))
        .expect("the pill");
    let kinds: Vec<&str> = tree
        .descendants(pill)
        .into_iter()
        .map(|id| tree.blocks()[id].kind.as_str())
        .collect();
    for own in ["FocusScope", "TouchArea", "Tooltip"] {
        assert!(!kinds.contains(&own), "{own}");
    }
    assert_eq!(kinds.iter().filter(|&&kind| kind == "KitPress").count(), 1);
    for control in ["RoughPill", "RoughField"] {
        assert!(SHARED_CONTROLS.contains(&control), "{control}");
    }
    for rows in [
        include_str!("../known/control_without_hint.tsv"),
        include_str!("../known/mouse_only.tsv"),
        include_str!("../known/no_ring.tsv"),
    ] {
        assert!(!rows.contains("rough_planner/fields.slint"), "{rows}");
    }
}

#[test]
fn the_rig_window_has_no_callback_without_a_handler() {
    let window = source(RIG_WINDOW).code();
    let declared: Vec<&str> = window
        .split("callback ")
        .skip(1)
        .filter_map(|after| after.split('(').next())
        .map(str::trim)
        .collect();
    assert!(declared.len() >= 10, "{declared:?}");
    assert!(!declared.contains(&"mode_changed"));
    let mut rust = vec![source("src/gui/rough_plan/locate/rig_window.rs")];
    rust.extend(sources("src/gui/rough_plan/locate/rig_window", "rs"));
    let code: Vec<String> = rust.iter().map(SourceText::code).collect();
    for name in declared {
        let call = format!(".on_{name}(");
        assert!(code.iter().any(|text| text.contains(&call)), "{name}");
    }
}

#[test]
fn both_photo_windows_switch_the_picture_off() {
    for path in [RIG_WINDOW, COLOR_WINDOW] {
        let tree = SlintTree::new(&source(path));
        let bound: Vec<Option<String>> = uses(&tree, &["PhotoCanvas"])
            .map(|id| binding(&tree, id, "enabled"))
            .collect();
        assert_eq!(bound, [Some("!root.busy".to_owned())], "{path}");
    }
}

/// The callbacks that start a step, mark a photo or come from a part of a window that does.
/// The callbacks of the wizard that refuse while a step runs are read from its wiring.
const STEP_CALLBACKS: [&str; 22] = [
    "prepare",
    "apply_calibration",
    "use_locate_photos",
    "marks_fit",
    "refine",
    "start_fit",
    "suggest_zones",
    "accept_result",
    "export_report",
    "clear_trace_cache",
    "reload_stored",
    "pick_camera_file",
    "pick_backlight_file",
    "add_zones_from_prompt",
    "calibrate",
    "save_calibrated",
    "undo_click",
    "clear_view",
    "undo",
    "clear",
    "load",
    "canvas_clicked",
];

/// The callbacks the wizard registers with `on_idle`.
fn refused_while_busy(wiring: &str) -> Vec<String> {
    wiring
        .split("w.on_")
        .skip(1)
        .filter(|after| {
            after
                .split(';')
                .next()
                .is_some_and(|statement| statement.contains("on_idle("))
        })
        .filter_map(|after| after.split('(').next())
        .map(str::to_owned)
        .collect()
}

/// Whether the element calls one of `callbacks` and does not say that a step switches it off.
fn looks_ready(tree: &SlintTree, id: usize, callbacks: &[String]) -> bool {
    let calls = tree
        .descendants(id)
        .into_iter()
        .filter(|&child| tree.blocks()[child].handler)
        .any(|child| {
            let text = tree.text(child);
            callbacks
                .iter()
                .any(|name| text.contains(&format!("root.{name}(")))
        });
    if !calls {
        return false;
    }
    if tree.blocks()[id].kind == RELOAD_PILL {
        // The wrapper owns enabled and reason. Each use must pass the live state and keep those bindings.
        return binding(tree, id, "busy").as_deref() != Some("root.busy")
            || binding(tree, id, "busy-reason").as_deref() != Some("root.busy_reason")
            || binding(tree, id, "enabled").is_some()
            || binding(tree, id, "reason").is_some();
    }
    let off = ["enabled", "editable"].iter().any(|name| {
        binding(tree, id, name).is_some_and(|value| value.contains("busy"))
    });
    let says = tree.blocks()[id].kind == "PhotoCanvas" || binding(tree, id, "reason").is_some();
    !(off && says)
}

#[test]
fn every_control_that_a_step_refuses_is_off_meanwhile() {
    const KINDS: [&str; 7] = [
        "RoughPill",
        "ColourAcceptPill",
        RELOAD_PILL,
        "RoughField",
        "FollowField",
        "FollowCombo",
        "PhotoCanvas",
    ];
    let reload = SlintTree::new(&source(&format!("{COLOR_STEPS}/reload_pill.slint")));
    let definition = reload
        .blocks()
        .iter()
        .position(|block| block.component.as_deref() == Some(RELOAD_PILL))
        .expect("the Reload pill");
    assert_eq!(reload.blocks()[definition].kind, "RoughPill");
    assert_eq!(binding(&reload, definition, "enabled").as_deref(), Some("!root.busy"));
    assert_eq!(binding(&reload, definition, "reason").as_deref(), Some("root.busy_reason"));

    let mut callbacks = refused_while_busy(&source(WIZARD_ACTIONS).code());
    assert!(callbacks.len() >= 10, "{callbacks:?}");
    callbacks.extend(STEP_CALLBACKS.iter().map(|&name| name.to_owned()));

    for (sample, breach) in [
        ("RoughPill { enabled: !root.busy; clicked => { root.undo(); } }", true),
        (
            "RoughPill { enabled: !root.busy; reason: root.why; clicked => { root.undo(); } }",
            false,
        ),
        (
            "ColourReloadPill { busy: false; busy_reason: root.busy_reason; clicked => { root.reload_stored(); } }",
            true,
        ),
        (
            "ColourReloadPill { busy: root.busy; busy_reason: root.busy_reason; clicked => { root.reload_stored(); } }",
            false,
        ),
    ] {
        let text = format!("component A inherits Rectangle {{ {sample} }}");
        let file = SourceText::new("a.slint", &text).expect("a sample");
        let tree = SlintTree::new(&file);
        let found = uses(&tree, &KINDS).any(|id| looks_ready(&tree, id, &callbacks));
        assert_eq!(found, breach, "{sample}");
    }

    let mut breaches = Vec::new();
    let mut reasons = Vec::new();
    for file in &photo_window_files() {
        let tree = SlintTree::new(file);
        for id in uses(&tree, &KINDS) {
            if looks_ready(&tree, id, &callbacks) {
                breaches.push(format!("{}:{}", file.path(), tree.blocks()[id].line));
            }
            let hint = binding(&tree, id, "hint").unwrap_or_default();
            let reason = binding(&tree, id, "reason").unwrap_or_default();
            for sentence in ["Calibrate first.", "Save the plan in the Rough Planner first"] {
                assert!(!hint.contains(sentence), "{}: {hint}", file.path());
                if reason.contains(sentence) {
                    assert!(reason.starts_with("root.busy ?"), "{reason}");
                    reasons.push(sentence);
                }
            }
        }
    }
    assert!(breaches.is_empty(), "{breaches:#?}");
    reasons.sort_unstable();
    assert_eq!(
        reasons,
        ["Calibrate first.", "Save the plan in the Rough Planner first"]
    );
}

/// A message or a status is wrapped, never cut, and a cut name has a tooltip.
#[test]
fn no_message_of_the_photo_windows_is_elided() {
    let rig = SlintTree::new(&source(RIG_WINDOW));
    let line: Vec<usize> = uses(&rig, &["MessageLine"]).collect();
    assert_eq!(line.len(), 1, "one message line");
    for (name, value) in [
        ("busy-text", "root.busy_text"),
        ("error-text", "root.error_text"),
        ("status-text", "root.message"),
    ] {
        let bound = binding(&rig, line[0], name)
            .or_else(|| binding(&rig, line[0], &name.replace('-', "_")));
        assert_eq!(bound.as_deref(), Some(value), "{name}");
    }

    let mut breaches = Vec::new();
    for file in &photo_window_files() {
        let tree = SlintTree::new(file);
        for id in 0..tree.blocks().len() {
            let text = binding(&tree, id, "text").unwrap_or_default();
            let message = [
                "root.busy_text",
                "root.error_text",
                "root.message",
                "status",
                "root.next_hint",
            ]
            .iter()
            .any(|part| text.contains(part));
            let cut = binding(&tree, id, "overflow").as_deref() == Some("elide");
            let bare_name = tree.blocks()[id].kind == "ElidedText"
                && !text.starts_with('"')
                && text != "root.slot.name"
                && binding(&tree, id, "tip").as_deref() != Some("true")
                && !tree
                    .ancestors(id)
                    .into_iter()
                    .any(|outer| tree.blocks()[outer].kind == "TipBox");
            if (message && cut) || bare_name {
                breaches.push(format!("{}:{}", file.path(), tree.blocks()[id].line));
            }
        }
    }
    assert!(breaches.is_empty(), "{breaches:#?}");
}

/// The messages of the Locate window stand in the one wrapped message line.
#[test]
fn the_locate_window_shows_its_messages_in_the_message_line() {
    let line = source("ui/components/locate/message_line.slint");
    assert!(!line.code().contains("overflow"));
    let tree = SlintTree::new(&line);
    let wrapped: Vec<usize> = uses(&tree, &["WrapText"]).collect();
    assert_eq!(wrapped.len(), 1, "one wrapped text");
    assert_eq!(binding(&tree, wrapped[0], "live").as_deref(), Some("true"));
    assert_eq!(uses(&tree, &["Text", "LiveText"]).count(), 0);

    let window = source("ui/locate_window.slint");
    assert_eq!(window.code().matches("root.error_text").count(), 1);
    let tree = SlintTree::new(&window);
    assert_eq!(uses(&tree, &["MessageLine"]).count(), 1);
    for id in uses(&tree, &["Text", "LiveText"]) {
        let text = binding(&tree, id, "text").unwrap_or_default();
        assert!(!text.contains("root.status_text"), "{text}");
    }
}

/// The Locate window hands the calls of its tool row on and gives it the state Rust wrote.
#[test]
fn the_locate_window_hands_the_tools_to_rust() {
    let window = source("ui/locate_window.slint");
    let code = window.code();
    assert!(code.contains("in property <int> mode_index"));
    assert!(!code.contains("in-out property <int> mode_index"));
    assert!(!code.contains("root.mode_index ="));

    let tree = SlintTree::new(&window);
    let tools: Vec<usize> = uses(&tree, &["MarkTools"]).collect();
    assert_eq!(tools.len(), 1, "one tool row");
    for (name, value) in [
        ("mode-index", "root.mode_index"),
        ("busy", "root.busy"),
        ("zoom", "root.zoom"),
    ] {
        assert_eq!(binding(&tree, tools[0], name).as_deref(), Some(value), "{name}");
    }
    let handlers: Vec<(String, String)> = tree
        .descendants(tools[0])
        .into_iter()
        .filter(|&id| tree.blocks()[id].handler)
        .map(|id| {
            let body = tree
                .text(id)
                .trim_matches(|c: char| c == '{' || c == '}' || c.is_whitespace());
            (tree.blocks()[id].name.clone(), body.to_owned())
        })
        .collect();
    let expected = [
        ("mode-changed", "root.mode_changed(tool);"),
        ("undo-click", "root.undo_click();"),
        ("clear-view", "root.clear_view();"),
    ]
    .map(|(name, body)| (name.to_owned(), body.to_owned()));
    assert_eq!(handlers, expected);
}

/// The ids a refusal can mark. `material` is a drop-down: its sentence stands below it.
const IDS: [&str; 30] = [
    "rough-x",
    "rough-y",
    "rough-z",
    "cylinder-diameter",
    "cylinder-length",
    "carat",
    "inclusion-x",
    "inclusion-y",
    "inclusion-z",
    "inclusion-size-x",
    "inclusion-size-y",
    "inclusion-size-z",
    "inclusion-margin",
    "kerf",
    "allowance",
    "skin",
    "min-width",
    "time-limit",
    "axis-tilt",
    "axis-turn",
    "axis-second",
    "plan-tolerance",
    "plan-weight",
    "plan-tilt",
    "plan-turn",
    "design-tolerance",
    "design-weight",
    "design-tilt",
    "design-turn",
    "material",
];

/// Every typed field that can be refused has an id the code marks it by, there is no dimmed
/// list and there is one scroll fade.
#[test]
fn every_planner_field_that_can_be_refused_has_a_name() {
    let mut bound = BTreeSet::new();
    for file in sources("ui/components/rough_planner", "slint") {
        let tree = SlintTree::new(&file);
        for id in uses(&tree, &["PlanField"]) {
            let line = tree.blocks()[id].line;
            let Some(field) = binding(&tree, id, "field") else {
                assert!(
                    tree.text(id).contains("\"Reason"),
                    "{}:{line}: a field without an id",
                    file.path()
                );
                continue;
            };
            if let Some(suffix) = field.strip_prefix("root.id_prefix + ") {
                for prefix in ["plan", "design"] {
                    bound.insert(format!("{prefix}{}", suffix.trim_matches('"')));
                }
            } else {
                bound.insert(field.trim_matches('"').to_owned());
            }
        }
    }
    bound.insert("material".to_owned());
    let ids: BTreeSet<String> = IDS.iter().map(|&id| id.to_owned()).collect();
    assert_eq!(bound, ids);

    let mut rust = sources("src/gui/rough_plan", "rs");
    rust.extend(sources("../../crates/pleochroma-editor/src/rough_planner", "rs"));
    let code: Vec<String> = rust.iter().map(SourceText::code_and_strings).collect();
    for id in &ids {
        let literal = format!("\"{id}\"");
        assert!(code.iter().any(|text| text.contains(&literal)), "{id}");
    }

    let results = source("ui/components/rough_planner/results_panel.slint");
    assert!(!results.code_and_strings().contains("opacity"));

    let mut ui = sources("ui", "slint");
    ui.extend(sources("../../crates/pleochroma-ui-kit/ui", "slint"));
    let fades: usize = ui
        .iter()
        .map(|file| file.code().matches("component ScrollFade ").count())
        .sum();
    assert_eq!(fades, 1, "one scroll fade");
}

/// The window has no second copy of the right column.
#[test]
fn the_planner_window_shows_the_shared_right_column() {
    let code = source(WINDOW).code();
    assert!(code.contains("RightColumn {}"));
    for copy in ["SavedList {", "ResultsColumn {"] {
        assert!(!code.contains(copy), "{copy}");
    }
}

/// The spoken names that do not start with the drawn text, and why each is right.
const NAME_DIFFERS: [(&str, &str); 4] = [
    ("Current Filter", "the drawn word stands whole at the end"),
    ("Whole Library", "the drawn word stands whole at the end"),
    ("Keep Planner Pose", "the drawn words stand whole at the end"),
    ("Locate Inclusion from Photos...", "a photo feature"),
];

/// The string literals of `value` with the last character before each that is not a space.
fn literals(value: &str) -> Vec<(Option<char>, &str)> {
    let mut found = Vec::new();
    let mut open: Option<(usize, Option<char>)> = None;
    let (mut before, mut escaped) = (None, false);
    for (at, letter) in value.char_indices() {
        match open {
            Some((start, lead)) if letter == '"' && !escaped => {
                found.push((lead, &value[start..at]));
                open = None;
                before = Some(letter);
            }
            Some(_) => escaped = letter == '\\' && !escaped,
            None if letter == '"' => open = Some((at + 1, before)),
            None if !letter.is_whitespace() => before = Some(letter),
            None => {}
        }
    }
    found
}

/// `literal` as names are compared: lower case, without a leading `+`, an ellipsis or a
/// bracket that follows.
fn said(literal: &str) -> String {
    let text = literal.trim_start_matches('+');
    let text = text.split(" (").next().unwrap_or(text);
    text.trim_end_matches("...")
        .trim_end_matches('\u{2026}')
        .trim_end_matches("\\u{2026}")
        .to_lowercase()
}

/// The spoken texts of the element `id` that do not start with anything it draws. A literal
/// behind `+` continues a name, and one behind `=` is compared, not spoken. The `text` of a
/// `LineEdit` is what the cutter typed, not a name it draws.
fn renamed(tree: &SlintTree, id: usize) -> Vec<String> {
    let menu_item = tree.blocks()[id].kind == "KitMenuItem";
    let mut found = Vec::new();
    for (drawn, spoken) in [
        ("text", "accessible-label"),
        ("text", "label"),
        ("text", "alabel"),
        ("label", "alabel"),
    ] {
        if drawn == "text" && tree.blocks()[id].kind == "LineEdit" {
            continue;
        }
        if spoken == "label" && !menu_item {
            continue;
        }
        let (Some(drawn), Some(spoken)) = (binding(tree, id, drawn), binding(tree, id, spoken))
        else {
            continue;
        };
        let drawn: Vec<String> = literals(&drawn)
            .into_iter()
            .map(|(_, text)| said(text))
            .filter(|text| !text.is_empty())
            .collect();
        for (lead, text) in literals(&spoken) {
            let head = !matches!(lead, Some('+' | '='));
            let name = said(text);
            if head && !text.is_empty() && !drawn.iter().any(|drawn| name.starts_with(drawn)) {
                found.push(text.to_owned());
            }
        }
    }
    found
}

/// The spoken name of a control starts with the text it draws.
#[test]
fn the_planner_speaks_the_names_it_draws() {
    for (sample, breaches) in [
        ("KitButton { text: \"Cancel\"; accessible-label: \"Click a Face...\"; }", 1),
        ("KitButton { text: \"Cancel\"; accessible-label: \"Cancel the Pick\"; }", 0),
        ("KitButton { text: \"Edge\"; accessible-label: \"+Edge\"; }", 0),
        (
            concat!("PlanField { label: \"Turn\"; alabel: \"Azimuth", " (deg)\"; }"),
            1,
        ),
        ("KitButton { text: \"Edge\"; }", 0),
        (
            "LineEdit { text <=> root.name; accessible-label: \"Plan Name\"; }",
            0,
        ),
        (
            "KitButton { text: root.name; accessible-label: \"Plan Name\"; }",
            1,
        ),
    ] {
        let text = format!("component A inherits Rectangle {{ {sample} }}");
        let file = SourceText::new("a.slint", &text).expect("a sample");
        let tree = SlintTree::new(&file);
        let found: usize = (0..tree.blocks().len())
            .map(|id| renamed(&tree, id).len())
            .sum();
        assert_eq!(found, breaches, "{sample}");
    }

    let mut files = sources("ui/components/rough_planner", "slint");
    files.push(source(WINDOW));
    let mut excused = BTreeSet::new();
    let mut breaches = Vec::new();
    for file in &files {
        let tree = SlintTree::new(file);
        for id in 0..tree.blocks().len() {
            for name in renamed(&tree, id) {
                if NAME_DIFFERS.iter().any(|&(entry, _)| entry == name) {
                    excused.insert(name);
                } else {
                    let line = tree.blocks()[id].line;
                    breaches.push(format!("{}:{line}: {name}", file.path()));
                }
            }
        }
    }
    assert!(breaches.is_empty(), "{breaches:#?}");
    for (entry, reason) in NAME_DIFFERS {
        assert!(excused.contains(entry), "no element has {entry:?} ({reason})");
    }
}

/// Routes, harness and videos look for the names the window has.
#[test]
fn no_old_name_is_looked_for() {
    let old = [
        concat!("Click the First", " End..."),
        concat!("Azimuth", " (deg)"),
        concat!("Keep", " Result "),
        concat!("Save", " Selected ("),
        concat!("Show All", " in Library"),
        concat!("Excluded", " Designs ("),
        concat!("Losses", ": Kerf"),
        concat!("Follow", " the Plan"),
        concat!("} from", " planning"),
        concat!("} in the", " editor"),
        concat!("\"Resu", "lt {"),
    ];
    let mut files = sources("src", "rs");
    files.extend(sources("tests", "rs"));
    for file in &files {
        let code = file.code_and_strings();
        for name in old {
            assert!(!code.contains(name), "{}: {name}", file.path());
        }
    }
}

#[test]
fn the_tooltip_of_new_rough_says_what_it_does() {
    let tree = SlintTree::new(&source(WINDOW));
    let button = new_rough(&tree);
    assert_eq!(binding(&tree, button, "hint").as_deref(), Some(HINT));
    assert_eq!(binding(&tree, button, "reason").as_deref(), Some(REASON));

    let mut files = sources("ui/components/rough_planner", "slint");
    files.push(source(WINDOW));
    for file in &files {
        assert!(
            !file.code_and_strings().contains("you are asked first"),
            "{}",
            file.path()
        );
    }

    let chapter = Page::topic("15-planning-a-rough");
    assert!(chapter.contains("**New Rough**, also in the header,"));
    let text = read("docs/manual/15-planning-a-rough.md").replace("\r\n", "\n");
    let paragraph = text
        .split("\n\n")
        .map(flat)
        .find(|paragraph| paragraph.contains("**New Rough**, also in the header,"))
        .expect("the paragraph on New Rough");
    for claim in ["**Undo** brings the model back", "the layouts on screen"] {
        assert!(paragraph.contains(claim), "{claim}: {paragraph}");
    }
}

/// How many names the `import { .. } from` statements of `code` bring in.
fn imported_names(code: &str) -> usize {
    code.split("import")
        .skip(1)
        .filter_map(|rest| rest.trim_start().strip_prefix('{')?.split_once('}'))
        .filter(|(_, after)| after.trim_start().starts_with("from"))
        .map(|(list, _)| list.split(',').filter(|name| !name.trim().is_empty()).count())
        .sum()
}

/// The file of the main window imports nothing it does not use.
#[test]
fn every_import_of_the_main_window_file_is_used() {
    let window = source("ui/app.slint");
    assert_eq!(crate::imports::unused_imports(&window), [] as [String; 0]);
    let counted = imported_names(&window.code());
    assert!(counted > 20, "{counted} imported names");

    for (text, expected) in [
        (r#"import { A, B } from "x.slint"; export { A }"#, "B"),
        (
            r#"import { Tone } from "x.slint"; export component W { property <int> ToneRow; }"#,
            "Tone",
        ),
    ] {
        let sample = SourceText::new("a.slint", text).expect("a sample");
        assert_eq!(crate::imports::unused_imports(&sample), [expected], "{text}");
    }

    let listed = include_str!("../known/unused_import.tsv");
    assert!(!listed.lines().any(|row| row.starts_with("ui/app.slint\t")));
}

#[test]
fn new_rough_is_announced_by_its_text() {
    for path in [WINDOW, BROWSER_HEADER] {
        let tree = SlintTree::new(&source(path));
        let button = new_rough(&tree);
        assert_eq!(binding(&tree, button, "accessible-label"), None, "{path}");
    }

    let mut files = sources("ui/components/rough_planner", "slint");
    files.push(source(WINDOW));
    for file in &files {
        let tree = SlintTree::new(file);
        for id in 0..tree.blocks().len() {
            assert_ne!(
                binding(&tree, id, "accessible-label").as_deref(),
                Some("\"New\""),
                "{}:{}",
                file.path(),
                tree.blocks()[id].line
            );
        }
    }
}
