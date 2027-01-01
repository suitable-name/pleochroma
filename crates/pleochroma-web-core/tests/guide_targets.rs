//! Guards the on-screen hooks of the lessons the browser offers (`GuideCatalog::web_guides`):
//!
//! - every UI event a lesson waits for is raised somewhere in `apps/pleochroma-web/src`: a Rust
//!   call (`guide::raise`, `guide::raise_for` or `guide::notify` with the constant, or the quoted name) or a Slint
//!   call of `GuideModel.event("name")`. An event nobody raises is a step that never completes;
//! - every highlight target a lesson names is drawn by some `.slint` file under
//!   `apps/pleochroma-web/ui` (a component that compares `GuideModel.highlight-target` with it),
//!   unless it is one of the native-menu targets the web shows as text only
//!   (`WEB_TEXT_ONLY_TARGETS`). A target nobody draws would only mean "no outline", silently.
//!
//! The runner's own files (`src/editor/guide.rs` and `src/editor/guide/`) are not raise sites:
//! they mention event names to judge steps, not because a user acted.
//!
//! It only reads the sources as text, like `apps/pleochroma-cut/tests/rules/guide_hooks.rs`.
//! Each failure message lists every missing event or target with the first lesson that needs it.
//!
//! The sources are read through `common`: they are found next to this crate
//! (`../../apps/pleochroma-web`), and a copy of the crate without them (a packaged crate)
//! skips the checks.

use pleochroma_editor::guide::{
    Group, GuideCatalog, HIGHLIGHT_TARGETS, TIERS_MULTI_SELECTED, WEB_ONLY_TARGETS,
    WEB_TEXT_ONLY_TARGETS, WebLibrary, solving_events::OPTIMIZE_FINISHED,
    viewing_events::TIER_SELECTED,
};
mod common;
mod user_guide;

use common::{sources, web_app};
use std::{fs, path::Path};
use user_guide::read_source;

/// Names (events or targets), each with the first offered lesson that needs it.
type Needs = Vec<(String, String)>;

/// Source files as `(path relative to the web app, text)`.
type Files = [(String, String)];

/// Calls that hand an event name to the lesson runner, as the Rust sources spell them.
const RAISE_CALLS: &[&str] = &["raise(", "raise_for(", "guide::notify(", ".event("];

/// Whether `word` occurs in `text` as a whole identifier (no letter, digit or `_` next to it).
fn contains_word(text: &str, word: &str) -> bool {
    let is_part = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word).any(|(start, found)| {
        let before = text[..start].chars().next_back();
        let after = text[start + found.len()..].chars().next();
        !before.is_some_and(is_part) && !after.is_some_and(is_part)
    })
}

/// Whether `relative` is a file of the lesson runner (`src/editor/guide.rs`, `src/editor/guide/`).
///
/// The runner judges events; it never raises one for a user's action.
fn is_runner_file(relative: &str) -> bool {
    relative == "src/editor/guide.rs" || relative.starts_with("src/editor/guide/")
}

/// The web-core modules that decide WHICH events a change raises (their pure half is tested
/// natively): the page asks them and raises the answers with a `raise(ctx, name)` loop that
/// names no event itself.
const CORE_EVENT_MODULES: &[&str] = &["guide_events"];

/// The editor crate's modules that decide which events a change raises beside the web-core
/// ones: the page calls `stone_look::look_events` and raises its answers with the same
/// `raise(ctx, name)` loop.
const EDITOR_EVENT_MODULES: &[&str] = &["../pleochroma-editor/src/stone_look.rs"];

/// The code of the `CORE_EVENT_MODULES` files of this crate and the `EDITOR_EVENT_MODULES`
/// files of the editor crate (their `#[cfg(test)]` part cut off), as `(path, text)`.
fn core_event_modules() -> Vec<(String, String)> {
    let mut modules: Vec<(String, String)> =
        sources(Path::new(env!("CARGO_MANIFEST_DIR")), "src", "rs")
            .into_iter()
            .filter(|(path, _)| {
                CORE_EVENT_MODULES
                    .iter()
                    .any(|module| *path == format!("src/{module}.rs"))
            })
            .map(|(path, text)| {
                let code = text.split("#[cfg(test)]").next().unwrap_or_default();
                (path, code.to_owned())
            })
            .collect();
    for path in EDITOR_EVENT_MODULES {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
        let text = fs::read_to_string(&file)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", file.display()));
        let code = text.split("#[cfg(test)]").next().unwrap_or_default();
        modules.push(((*path).to_owned(), code.to_owned()));
    }
    modules
}

/// Whether the Rust source `text` makes a raising call.
fn makes_raising_call(text: &str) -> bool {
    RAISE_CALLS.iter().any(|call| text.contains(call))
}

/// Whether `name` is the Optimize run's event and a page file outside the runner takes it from
/// `solving_events::optimize_run_event` and raises what that returns.
fn run_event_raised(name: &str, rust: &Files) -> bool {
    name == OPTIMIZE_FINISHED
        && rust.iter().any(|(path, text)| {
            !is_runner_file(path)
                && text.contains("= optimize_run_event(")
                && text.contains("raise(ctx, event)")
        })
}

/// The Optimize run's event counts where the producer's answer is raised, and nowhere else.
#[test]
fn the_optimize_event_counts_only_where_its_answer_is_raised() {
    let file = |path: &str, text: &str| vec![(path.to_owned(), text.to_owned())];
    let raised = "if let Some(event) = optimize_run_event(can) { guide::raise(ctx, event); }";
    let dropped = "let event = optimize_run_event(can);";
    let optimize = "src/editor/optimize/mod.rs";
    assert!(run_event_raised(OPTIMIZE_FINISHED, &file(optimize, raised)));
    assert!(!run_event_raised(TIER_SELECTED, &file(optimize, raised)));
    assert!(!run_event_raised(
        OPTIMIZE_FINISHED,
        &file(optimize, dropped)
    ));
    assert!(!run_event_raised(
        OPTIMIZE_FINISHED,
        &file("src/editor/guide.rs", raised)
    ));
}

/// Whether `name` is raised: some Rust file outside the runner names it (its constant in
/// `UPPER_SNAKE_CASE` or the quoted name) and makes a raising call, or a Slint file calls
/// `.event("name")`, or a web-core event module (`core`) names it and a page file outside the
/// runner both uses a function of that module whose body names it and makes a raising call, or
/// a page file calls a preset event producer and makes a raising call (`axis_card`), or it
/// raises the answer of the Optimize run's event producer.
fn is_raised(name: &str, rust: &Files, slint: &Files, core: &Files) -> bool {
    let constant = name.to_ascii_uppercase();
    let quoted = format!("\"{name}\"");
    let slint_call = format!("event(\"{name}\")");
    let names = |text: &str| contains_word(text, &constant) || text.contains(&quoted);
    let in_rust = rust
        .iter()
        .any(|(path, text)| !is_runner_file(path) && names(text) && makes_raising_call(text));
    let through_core = core.iter().any(|(_, text)| {
        // The functions of the module whose body names the event, used by a raising page file.
        text.replace("pub const fn ", "pub fn ")
            .split("pub fn ")
            .skip(1)
            .filter(|chunk| names(chunk))
            .filter_map(|chunk| chunk.split('(').next())
            .any(|function| {
                rust.iter().any(|(page, source)| {
                    !is_runner_file(page)
                        && contains_word(source, function)
                        && makes_raising_call(source)
                })
            })
    });
    in_rust
        || through_core
        || axis_card::produced_event_raised(name, rust)
        || run_event_raised(name, rust)
        || slint.iter().any(|(_, text)| text.contains(&slint_call))
}

/// Whether some component compares the open step's highlight target with `target`.
fn is_drawn(target: &str, slint: &Files) -> bool {
    let kebab = format!("highlight-target == \"{target}\"");
    let snake = format!("highlight_target == \"{target}\"");
    slint
        .iter()
        .any(|(_, text)| text.contains(&kebab) || text.contains(&snake))
}

/// The control groups the web UI locks around the control it outlines for `target`.
///
/// Every Slint line that compares `GuideModel.highlight-target == "<target>"` is read with the
/// three lines above and below it; each `GuideModel.allows-<name>()` found there names a group
/// the outlined control is locked by.
fn lock_groups_of(target: &str, slint: &Files) -> Vec<Group> {
    let needle = format!("highlight-target == \"{target}\"");
    let mut groups: Vec<Group> = Vec::new();
    for (_, text) in slint {
        let lines: Vec<&str> = text.lines().collect();
        for (at, line) in lines.iter().enumerate() {
            if !line.contains(&needle) {
                continue;
            }
            let from = at.saturating_sub(3);
            let to = (at + 4).min(lines.len());
            for near in &lines[from..to] {
                let mut rest = *near;
                while let Some(found) = rest.find("GuideModel.allows-") {
                    rest = &rest[found + "GuideModel.allows-".len()..];
                    let name = rest.split('(').next().unwrap_or_default();
                    let group = match name {
                        "new-design" => Group::NewDesign,
                        "tier-form" => Group::TierForm,
                        "tier-table" => Group::TierTable,
                        "design-settings" => Group::DesignSettings,
                        "solve" => Group::Solve,
                        "preform-tab" => Group::PreformTab,
                        "advanced" => Group::Advanced,
                        "file-ops" => Group::FileOps,
                        "history" => Group::History,
                        "view-tabs" => Group::ViewTabs,
                        _ => continue,
                    };
                    if !groups.contains(&group) {
                        groups.push(group);
                    }
                }
            }
        }
    }
    groups
}

/// Every event the goals of the offered lessons wait for, and every target they outline, each
/// with the first lesson that needs it.
fn offered_hooks() -> (Needs, Needs) {
    let mut events = Needs::new();
    let mut targets = Needs::new();
    for guide in GuideCatalog::new().web_guides(WebLibrary::Available) {
        for step in &guide.steps {
            for name in step.goal.events() {
                if !events.iter().any(|(seen, _)| seen == name) {
                    events.push((name.to_owned(), guide.id.clone()));
                }
            }
            let target = step.highlight_target.as_str();
            if !target.is_empty() && !targets.iter().any(|(seen, _)| seen == target) {
                targets.push((target.to_owned(), guide.id.clone()));
            }
        }
    }
    (events, targets)
}

#[test]
fn every_event_of_an_offered_lesson_is_raised_by_the_browser() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let slint = sources(&app, "ui", "slint");
    let core = core_event_modules();
    assert_eq!(
        core.len(),
        CORE_EVENT_MODULES.len() + EDITOR_EVENT_MODULES.len(),
        "an event module is missing"
    );
    let (events, _) = offered_hooks();
    assert!(
        events.len() > 1,
        "the offered lessons wait for no events at all: the catalog read went wrong"
    );
    let missing: Vec<String> = events
        .iter()
        .filter(|(name, _)| !is_raised(name, &rust, &slint, &core))
        .map(|(name, lesson)| format!("{name} (first needed by {lesson})"))
        .collect();
    assert!(
        missing.is_empty(),
        "nothing in apps/pleochroma-web raises these events, so their steps never complete: call \
         `guide::raise(ctx, EVENT)` where the action succeeds, or `GuideModel.event(\"name\")` \
         from Slint:\n  {}",
        missing.join("\n  ")
    );
}

#[test]
fn every_target_of_an_offered_lesson_is_drawn_by_the_browser() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let (_, targets) = offered_hooks();
    assert!(
        targets.len() > 1,
        "the offered lessons outline no targets at all: the catalog read went wrong"
    );
    let missing: Vec<String> = targets
        .iter()
        .filter(|(target, _)| {
            !WEB_TEXT_ONLY_TARGETS.contains(&target.as_str()) && !is_drawn(target, &slint)
        })
        .map(|(target, lesson)| format!("{target} (first named by {lesson})"))
        .collect();
    assert!(
        missing.is_empty(),
        "no component of apps/pleochroma-web/ui draws an outline for these targets: compare \
         `GuideModel.highlight-target == \"name\"` on the control that does the job:\n  {}",
        missing.join("\n  ")
    );
}

#[test]
fn every_target_of_an_offered_lesson_is_one_the_catalogue_knows() {
    let (_, targets) = offered_hooks();
    for (target, lesson) in &targets {
        assert!(
            HIGHLIGHT_TARGETS.contains(&target.as_str())
                || WEB_ONLY_TARGETS.contains(&target.as_str()),
            "{lesson} outlines {target}, which is neither a catalog target nor a web-only one"
        );
    }
}

#[test]
fn a_text_only_target_is_one_the_catalogue_knows() {
    for target in WEB_TEXT_ONLY_TARGETS {
        assert!(
            HIGHLIGHT_TARGETS.contains(target),
            "{target} is a text-only web target but not a catalog target"
        );
    }
}

/// A step may outline only a control the lesson leaves usable: a lock group on the outlined
/// control is in the step's allow list, or the learner is told to use a locked control.
#[test]
fn an_offered_step_leaves_the_control_it_outlines_usable() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    for guide in GuideCatalog::new().web_guides(WebLibrary::Available) {
        for step in &guide.steps {
            let target = step.highlight_target.as_str();
            if target.is_empty() || WEB_TEXT_ONLY_TARGETS.contains(&target) {
                continue;
            }
            for group in lock_groups_of(target, &slint) {
                assert!(
                    step.allow.contains(&group),
                    "{} / {:?} outlines {target}, whose control the lesson locks by {group:?}",
                    guide.id,
                    step.title
                );
            }
        }
    }
}

/// The text of `source` from the first `from` up to the next `to`.
fn block_between<'a>(source: &'a str, from: &str, to: &str) -> &'a str {
    let start = source.find(from).unwrap_or_else(|| panic!("no {from:?}"));
    let rest = &source[start..];
    let end = rest
        .find(to)
        .unwrap_or_else(|| panic!("no {to:?} after {from:?}"));
    &rest[..end]
}

/// No view tab of the browser reads a lesson's lock. Fails when a step's lock group
/// reaches Render, Solid or Diagram, the pill they share or Alt+1/2/3.
#[test]
fn no_view_tab_of_the_browser_is_locked_by_a_lesson() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let rust = sources(&app, "src", "rs");
    for target in ["view_modes", "live_render_tab"] {
        assert_eq!(
            lock_groups_of(target, &slint),
            [] as [Group; 0],
            "{target}: a view tab is locked"
        );
    }
    for (path, text) in slint.iter().chain(&rust) {
        assert!(
            !text.contains("allows-view-tabs") && !text.contains("allows_view_tabs"),
            "{path} reads a view tab lock"
        );
    }
    let header = read_source(&app, "ui/components/header.slint");
    let pill = block_between(&header, "component TabPill", "component LightingCombo");
    let tabs = block_between(&header, "component ViewTabs", "// The Cutting Mode entry");
    for lock in ["GuideModel.allows-", "enabled", "locked"] {
        assert!(!pill.contains(lock), "the view tab pill reads {lock:?}");
        assert!(!tabs.contains(lock), "a view tab reads {lock:?}");
    }
    let window = read_source(&app, "ui/app.slint");
    let keys = block_between(&window, "// Alt+1/2/3", "return accept;");
    assert!(
        !keys.contains("GuideModel"),
        "Alt+1/2/3 asks a lesson: {keys}"
    );
}

#[test]
fn the_tier_selection_raises_the_events_of_the_tier_lessons() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let (_, selection) = rust
        .iter()
        .find(|(path, _)| path == "src/editor/selection.rs")
        .expect("src/editor/selection.rs");
    assert!(
        contains_word(selection, "TIERS_MULTI_SELECTED")
            && contains_word(selection, "TIER_SELECTED"),
        "selection.rs must raise TIERS_MULTI_SELECTED (a group of two or more) and TIER_SELECTED \
         (a row picked)"
    );
    assert!(
        selection.contains("report_group(ctx, count)"),
        "both the Ctrl+click toggle and the Shift+click range must report their group size"
    );
    let (events, _) = offered_hooks();
    assert!(
        events.iter().any(|(name, _)| name == TIERS_MULTI_SELECTED),
        "a lesson of the browser waits for the multi-select event"
    );
    assert_eq!(TIER_SELECTED, "tier_selected");
}

#[test]
fn the_helpers_find_what_they_look_for() {
    let slint = vec![
        (
            "ui/a.slint".to_owned(),
            "highlighted: GuideModel.highlight-target == \"solve_button\";".to_owned(),
        ),
        (
            "ui/b.slint".to_owned(),
            "GuideModel.event(\"shortcuts_opened\");".to_owned(),
        ),
    ];
    assert!(is_drawn("solve_button", &slint));
    assert!(!is_drawn("open_button", &slint));

    let rust = vec![
        (
            "src/app/a.rs".to_owned(),
            "guide::raise(ctx, TIER_SELECTED);".to_owned(),
        ),
        (
            "src/editor/guide/events.rs".to_owned(),
            "raise(ctx, SLICE_STARTED); // the runner".to_owned(),
        ),
        (
            "src/library/b.rs".to_owned(),
            "const NAME: &str = \"library_searched\"; notify(ctx, kind, text);".to_owned(),
        ),
    ];
    let core = vec![(
        "src/guide_events.rs".to_owned(),
        "pub fn library_events(a: &Q) { raised.push(viewing_events::LIBRARY_SEARCHED); }\n\
         pub const fn other(a: u32) { LIBRARY_FILTERED }"
            .to_owned(),
    )];
    assert!(is_raised("tier_selected", &rust, &slint, &[]));
    let late = vec![(
        "src/render/add.rs".to_owned(),
        "guide::raise_for(&ctx, asked, RENDER_JOB_ADDED);".to_owned(),
    )];
    assert!(is_raised("render_job_added", &late, &slint, &[]));
    assert!(is_raised("shortcuts_opened", &rust, &slint, &[]));
    assert!(!is_raised("slice_started", &rust, &slint, &[]));
    assert!(!is_raised("library_searched", &rust, &slint, &[]));
    // Named by a web-core event module: raised only when a page file uses the function that
    // names it (another function of the module, or a different name, does not count).
    assert!(!is_raised("library_searched", &rust, &slint, &core));
    let mut with_caller = rust;
    with_caller.push((
        "src/library/mod.rs".to_owned(),
        "for name in guide_events::library_events(&a, &b) { raise(ctx, name); }".to_owned(),
    ));
    assert!(is_raised("library_searched", &with_caller, &slint, &core));
    // `library_filtered` is named only by `other`, which no page file uses.
    assert!(!is_raised("library_filtered", &with_caller, &slint, &core));

    assert!(contains_word("raise(ctx, TIER_SELECTED);", "TIER_SELECTED"));
    assert!(!contains_word(
        "raise(ctx, TIER_SELECTED_ALL);",
        "TIER_SELECTED"
    ));
    assert!(!contains_word(
        "raise(ctx, MY_TIER_SELECTED);",
        "TIER_SELECTED"
    ));
    assert!(is_runner_file("src/editor/guide.rs"));
    assert!(is_runner_file("src/editor/guide/judge.rs"));
    assert!(!is_runner_file("src/editor/guided.rs"));

    let locked = vec![(
        "ui/locked.slint".to_owned(),
        "locked: !GuideModel.allows-design-settings();\n\
         highlighted: GuideModel.highlight-target == \"design_settings\";"
            .to_owned(),
    )];
    assert_eq!(
        lock_groups_of("design_settings", &locked),
        [Group::DesignSettings]
    );
}

mod axis_card;
mod clarity_card;
mod pattern_card;
mod pick_corner;
mod planner_raises;
mod stone_effects;
mod structure_card;
