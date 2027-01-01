//! The questions of the main window: every one holds the commands back, and the comments of the
//! main window say where they lie.

use pleochroma_cut_test_support::app_source::{folded_tree, source};
use pleochroma_rules::{SlintTree, SourceText, flat};

use super::{dialog_z, mount_condition, state_binding, terms, tree};

/// The number of `if` conditions of the questions in `mounts`, and those that are no term of
/// `WindowState.question_open` in `state`. A term of `confirm_open` counts when
/// `question_open` holds it.
fn missing_terms(mounts: &SlintTree, state: &SlintTree) -> (usize, Vec<String>) {
    let window = folded_tree(&source("ui/app.slint"));
    let bindings = window
        .blocks()
        .iter()
        .position(|block| block.kind == "WindowQuestionDialogs")
        .map_or_default(|id| window.bindings(id));
    let mut counted =
        state_binding(state, "question-open").map_or_default(|value| terms(&value));
    if counted.iter().any(|term| term == "root.confirm-open") {
        counted.extend(
            state_binding(state, "confirm-open").map_or_default(|value| terms(&value)),
        );
    }
    let root = mounts
        .blocks()
        .iter()
        .position(|block| block.component.is_some());
    let conditions: Vec<String> = mounts
        .blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| root.is_some() && block.parent == root)
        .filter_map(|(id, _)| mounts.condition(id))
        .collect();
    let missing = conditions
        .iter()
        .flat_map(|condition| terms(condition))
        .map(|term| mount_condition(term, &bindings))
        .filter(|term| !counted.contains(term))
        .collect();
    (conditions.len(), missing)
}

#[test]
fn every_question_counts_as_a_question() {
    let mounts = folded_tree(&source("ui/components/app/window_dialogs.slint"));
    let state = folded_tree(&source("ui/components/app/window_state.slint"));
    let (conditions, missing) = missing_terms(&mounts, &state);
    assert!(conditions >= 8, "{conditions} questions");
    assert_eq!(missing, [] as [String; 0]);

    let mounts = tree(
        "component Overlay { if A.open: ConfirmActionDialog {} if B.open: ConfirmActionDialog {} }",
    );
    let one = tree("component WindowState { out property <bool> question_open: A.open; }");
    assert_eq!(missing_terms(&mounts, &one), (2, vec!["B.open".to_owned()]));
    let both = tree("component WindowState { out property <bool> question_open: A.open || B.open; }");
    assert_eq!(missing_terms(&mounts, &both), (2, Vec::new()));
}

/// The comment lines that stand directly above the line `line` of `file`, as one text.
fn comment_above(file: &SourceText, line: usize) -> String {
    let comments = file.comments();
    let mut found: Vec<&str> = Vec::new();
    let mut below = line;
    for comment in comments.iter().rev() {
        if comment.line + 1 == below {
            found.push(&comment.text);
            below = comment.line;
        }
    }
    found.reverse();
    flat(&found.join(" "))
}

#[test]
fn messages_lie_above_every_question() {
    let app = source("ui/app.slint");
    let window = folded_tree(&app);
    let mounted = |kind: &str| {
        window
            .blocks()
            .iter()
            .position(|block| block.kind == kind)
            .unwrap_or_else(|| panic!("The main window does not mount {kind}."))
    };
    let layer = |kind: &str| dialog_z(&window, mounted(kind), "z").unwrap_or(0);
    let messages = layer("MessageStack");
    let questions = layer("WindowQuestionDialogs");
    let dialogs = layer("GlobalDialogsOverlay");
    assert_eq!(messages, 700);
    assert!(messages > questions && messages > dialogs);
    assert!(questions > dialogs, "{questions} {dialogs}");

    let line = window.blocks()[mounted("WindowQuestionDialogs")].line;
    let said = comment_above(&app, line);
    assert!(said.contains("below the messages"), "{said}");

    let file = source("ui/components/app/window_dialogs.slint");
    let line = folded_tree(&file)
        .blocks()
        .iter()
        .find(|block| block.component.as_deref() == Some("WindowQuestionDialogs"))
        .map(|block| block.line)
        .expect("the questions");
    let header = comment_above(&file, line);
    assert!(!header.is_empty() && !header.contains("and the toast"), "{header}");
}

#[test]
fn the_comments_of_the_main_window_stand_where_they_belong() {
    let file = source("ui/app.slint");
    let comments = file.comments();
    let code = file.code();
    let line_of = |start: &str| {
        code.lines()
            .position(|line| line.trim_start().starts_with(start))
            .map_or_else(|| panic!("no line starts with {start}"), |at| at + 1)
    };

    assert!(
        !comments
            .iter()
            .any(|comment| comment.text.contains("re-exported"))
    );
    let close = line_of("in-out property <bool> close_confirm_open");
    assert!(comments.iter().any(|comment| {
        comment.line + 1 == close
            && comment
                .text
                .contains("Rust decides about closing (`gui::window_close`).")
    }));
    assert!(
        !comments
            .iter()
            .any(|comment| comment.text.contains("min-width/min-height: 0px"))
    );
}
