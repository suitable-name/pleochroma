//! Working-window messages for callers with no usable secondary window.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::SourceText;

use crate::settle::spoken_body;

struct Route {
    path: &'static str,
    function: &'static str,
    branch: &'static str,
}

const fn route(path: &'static str, function: &'static str, branch: &'static str) -> Route {
    Route {
        path,
        function,
        branch,
    }
}

const PLANNER: &str = "src/gui/rough_plan/host.rs";
const REFERENCE: &str = "src/gui/material_reference/mod.rs";
const COMPARE: &str = "src/gui/editor/compare/wiring.rs";
const HELP_VIEWER: &str = "src/gui/help/viewer.rs";

const ROUTES: &[Route] = &[
    // A worker's planner answer remains readable when the planner has been closed.
    route(
        PLANNER,
        "answer",
        r"
        if host.window.window().is_visible() {
            messages::tell_in(&host.window, text, kind);
        } else if let Some(main) = host.main.upgrade() {
            show_toast(&main, text, kind);
        }
    ",
    ),
    // Both failures belong to the action that tried to open the planner.
    route(
        PLANNER,
        "open_planner",
        r#"
        let Some(host) = held.or_else(|| create_host(main, db, source, color_presets)) else {
            show_toast(
                main,
                "Could not open the Rough Planner window.",
                MessageKind::Error,
            );
            return;
        };
    "#,
    ),
    route(
        PLANNER,
        "open_planner",
        r#"
        if let Err(error) = window_front::show_in_front(&host.window) {
            warn!("Could not show the rough planner window: {error}");
            show_toast(
                main,
                "Could not open the Rough Planner window.",
                MessageKind::Error,
            );
            return;
        }
    "#,
    ),
    route(
        "src/gui/color_pattern/wiring.rs",
        "open_session",
        r#"
        let Some(host) = slot.host().or_else(|| create(main, deps)) else {
            show_toast(
                main,
                "The color pattern window could not be opened.",
                MessageKind::Error,
            );
            return;
        };
    "#,
    ),
    route(
        "src/gui/color_pattern/stone.rs",
        "open_stone_pattern",
        r"
        let Some(deps) = HostSlot::of(drafts).deps() else {
            show_toast(ui, NOT_READY, MessageKind::Warning);
            return;
        };
    ",
    ),
    route(
        "src/gui/color_pattern/stone.rs",
        "land_stone_opening",
        r#"
        let stored = match answer {
            Ok(stored) => stored,
            Err(lost) => {
                let text = lost.sentence("The color pattern could not be opened");
                show_toast(ui, &text, MessageKind::Error);
                return;
            }
        };
    "#,
    ),
    // The material dialog and embedded Compare buttons belong to MainWindow.
    route(
        "src/gui/color_pattern/entry.rs",
        "tell_dialog",
        r"
        ) { show_toast(ui, text, kind); }
    ",
    ),
    route(
        COMPARE,
        "on_keep",
        r#"
        if !still_current {
            show_toast(
                &ui,
                "The change you compared is no longer the pending one -- open Compare again to \
                 see the current one.",
                MessageKind::Warning,
            );
            return;
        }
    "#,
    ),
    // Compare uses this for an embedded refusal and for a pop-out or worker result.
    route(
        COMPARE,
        "tell",
        r"
        ) { show_toast(ui, text, kind); }
    ",
    ),
    route(
        "src/gui/help/context.rs",
        "open_context_help",
        r"
        let topic = context_topic(current_screen(ui));
        if let Err(message) = open_topic(ui, topic) {
            show_toast(ui, &message, MessageKind::Error);
        } else {
            raise(ui, events::CONTEXT_HELP_OPENED);
        }
    ",
    ),
    route(
        HELP_VIEWER,
        "setup_help_callbacks",
        r"
        let model = ui.global::<HelpModel>();
        let weak = ui.as_weak();
        model.on_open_topic(move |topic| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if let Err(message) = open_topic(&ui, topic.as_str()) {
                show_toast(&ui, &message, MessageKind::Error);
            }
        });
    ",
    ),
    route(
        REFERENCE,
        "open",
        r#"
        if let Err(error) = window_front::show_in_front(&host.window) {
            warn!("Could not show the Material Reference window: {error}");
            show_toast(
                &ui,
                "Could not open the Material Reference window.",
                MessageKind::Error,
            );
        }
    "#,
    ),
    route(
        REFERENCE,
        "ensure_host",
        r#"
        let window = match MaterialReferenceWindow::new() {
            Ok(window) => window,
            Err(error) => {
                warn!("Could not create the Material Reference window: {error}");
                show_toast(
                    ui,
                    "Could not open the Material Reference window.",
                    MessageKind::Error,
                );
                return None;
            }
        };
    "#,
    ),
    route(
        REFERENCE,
        "answer",
        r"
        if let Some(host) = host.filter(|host| host.window.window().is_visible()) {
            messages::tell_in(&host.window, text, kind);
        } else {
            show_toast(ui, text, kind);
        }
    ",
    ),
];

fn compact(text: &str) -> String {
    text.split_whitespace().collect()
}

/// Identifies the named branch's single call by its source line. The scanner reports
/// calls outside that branch and any additional calls.
fn route_line(file: &SourceText, route: &Route) -> Option<usize> {
    let code = file.code();
    let item = format!("fn {}(", route.function);
    let at = code.find(&item)?;
    let first = code[..at].split('\n').count();
    let body = spoken_body(file, &item)?;
    let branch = compact(route.branch);
    let call = branch.find("show_toast(")?;
    let normalized = compact(&body);
    let mut matching = normalized.match_indices(&branch);
    let (offset, _) = matching.next()?;
    if matching.next().is_some() {
        return None;
    }
    let mut remaining = offset + call;
    for (index, line) in body.lines().enumerate() {
        let bytes = compact(line).len();
        if remaining < bytes {
            return Some(first + index);
        }
        remaining -= bytes;
    }
    None
}

pub(super) fn working_calls() -> BTreeSet<(String, usize)> {
    ROUTES
        .iter()
        .map(|route| {
            let file = source(route.path);
            let line = route_line(&file, route).unwrap_or_else(|| {
                panic!(
                    "{}: {} lost its working-window branch",
                    route.path, route.function
                )
            });
            (route.path.to_owned(), line)
        })
        .collect()
}

#[test]
fn the_working_window_rule_follows_the_branch_instead_of_the_call_spelling() {
    let approved = route(
        "sample.rs",
        "answer",
        r"
        if let Some(window) = source {
            messages::tell_in(window, text, kind);
        } else {
            show_toast(ui, text, kind);
        }
    ",
    );
    let valid = format!("\nfn answer() {{\n{}\n}}\n", approved.branch);
    let file = |text| SourceText::new("sample.rs", text).expect("a Rust sample");
    let actual = route_line(&file(&valid), &approved);
    assert_eq!(
        actual,
        valid
            .lines()
            .position(|line| line.contains("show_toast"))
            .map(|at| at + 1)
    );
    let unguarded = "fn answer() { show_toast(ui, text, kind); }";
    assert_eq!(route_line(&file(unguarded), &approved), None);
    let wrong = valid.replace("fn answer(", "fn other(");
    assert_eq!(route_line(&file(&wrong), &approved), None);
    let changed = valid.replace("if let Some(window)", "if let None");
    assert_eq!(route_line(&file(&changed), &approved), None);
}

#[test]
fn help_and_compare_working_messages_have_main_window_callers() {
    let contains = |path, item, call| {
        let body = spoken_body(&source(path), item).expect("the caller is present");
        assert!(compact(&body).contains(&compact(call)), "{path}: {item}");
    };
    contains(
        "src/gui/help/context.rs",
        "fn setup_context_help(",
        "open_context_help(&ui);",
    );
    contains(
        "src/gui/commands/table/table_help.rs",
        "fn help_context(",
        "ui.global::<crate::HelpModel>().invoke_open_context_help()",
    );
    contains(
        "src/gui/commands/table/table_help.rs",
        "fn help_context(",
        "Some(\"F1\")",
    );
    let keys = source("ui/components/app/shortcut_scope.slint").code_and_strings();
    let f1 = r#"else if event.text == Key.F1 { CommandModel.run("help.context"); return accept; }"#;
    assert!(compact(&keys).contains(&compact(f1)));
    contains(
        HELP_VIEWER,
        "fn wire_help_buttons_with<",
        "if let Err(message) = open(&main, topic.as_str()) { messages::tell_in(&window, &message, MessageKind::Error); }",
    );
    contains(
        COMPARE,
        "fn setup_entry_callbacks(",
        "model.on_keep(move || on_keep(&keep_deps));",
    );
    contains(
        COMPARE,
        "fn setup_entry_callbacks(",
        "change_reference(&reference_deps, index);",
    );
    contains(COMPARE, "fn change_reference(", "tell(&ui, &text, kind);");
    contains(
        "src/gui/editor/compare/entries.rs",
        "fn refused(",
        "tell(ui, &text, kind);",
    );
}
