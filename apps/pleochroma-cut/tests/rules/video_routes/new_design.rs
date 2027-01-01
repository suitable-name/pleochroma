//! Rules for the filmed route of the New Design dialog and for the way back from a view-only
//! design.

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::flat;

use super::film;
use crate::settle::spoken_body;

/// The lookups of `code` that search the whole window instead of the New Design dialog.
fn unbound(code: &str) -> Vec<String> {
    let code = flat(code);
    let mut found: Vec<String> = Vec::new();
    for call in ["run_label(", "run_label_start(", "text_input("] {
        found.extend(code.matches(call).map(str::to_owned));
    }
    for rest in code.split("role_label(").skip(1) {
        let mut depth = 0_usize;
        let end = rest.char_indices().find_map(|(at, c)| {
            match c {
                '(' => depth += 1,
                ')' if depth == 0 => return Some(at),
                ')' => depth -= 1,
                _ => {}
            }
            None
        });
        let arguments = &rest[..end.unwrap_or(rest.len())];
        let trimmed = arguments.trim().trim_end_matches(',').trim_end();
        if !trimmed.ends_with("Some(DIALOG)") {
            found.push("role_label(".to_owned());
        }
    }
    found
}

#[test]
fn the_new_design_dialog_has_one_route_and_looks_inside_itself() {
    let route = "perform_routes/new_design.rs";
    for sentence in [
        "New Design menu item is missing",
        "Create click left the New Design dialog open",
    ] {
        let places: Vec<(String, usize)> = sources("tests/tutorial_videos", "rs")
            .iter()
            .filter_map(|file| {
                let count = file.code_and_strings().matches(sentence).count();
                (count > 0).then(|| (file.path().to_owned(), count))
            })
            .collect();
        assert_eq!(
            places,
            [(format!("tests/tutorial_videos/{route}"), 1)],
            "{sentence}"
        );
    }

    assert_eq!(unbound(&film(route).code()), [] as [String; 0]);
    for (sample, count) in [
        ("targets::run_label(&v, \"Mirror\")", 1),
        ("targets::role_label(&v, \"Mirror\", R, None)", 1),
        ("targets::role_label(&v, \"Mirror\", R, Some(DIALOG))", 0),
        ("targets::run_label_start_in(&v, DIALOG, \"Empty\")", 0),
    ] {
        assert_eq!(unbound(sample).len(), count, "{sample}");
    }

    let setup = film("scripts/setup_routes.rs").code();
    for call in [
        "open_new_design(",
        "pick_template_card(",
        "click_create_design(",
    ] {
        assert!(setup.contains(call), "{call}");
    }
    assert!(!setup.contains("scoped_button("), "{setup}");
}

#[test]
fn the_stage_takes_the_back_button_of_the_view_only_list() {
    let body = spoken_body(&film("stage.rs"), "fn show_own_design(").expect("the way back");
    for form in [
        "run_label_start_in(",
        "\"LibraryTiersView\"",
        "\"Back to \"",
    ] {
        assert!(body.contains(form), "{form}: {body}");
    }
    assert!(!body.contains("Query::LabelStart("), "{body}");
}
