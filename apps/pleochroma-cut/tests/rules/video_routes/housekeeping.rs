//! Rules that keep the video harness free of dead paths and of comments that no longer fit.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::{SourceText, flat};

use super::film;
use crate::settle::{body, spoken_body};

const DIAGNOSTICS_ROUTE: &str = "src/harness_routes/lighting.rs";
const FLUENT_CHECKBOX_SURFACE: &str = "CheckBox::touch-area";

/// Slint's Fluent checkbox defines this `TouchArea` in `widgets/fluent/checkbox.slint`.
/// Its click changes the checked state. The caption hitbox test exercises that real surface.
fn standard_widget_id(path: &str, id: &str) -> bool {
    id == "Slider::thumb" || (path == DIAGNOSTICS_ROUTE && id == FLUENT_CHECKBOX_SURFACE)
}

/// The calls whose first string argument is an element id.
const ID_CALLS: [&str; 3] = ["Query::Id(", "match_id(", "Control::element("];

/// The fields the stage of a video keeps and reads.
const STAGE_FIELDS: [&str; 5] = [
    "camera_moves",
    "focus",
    "last_fit_radius",
    "library_toggles",
    "view_switches",
];

/// Whether `ch` can be part of a name.
const fn in_name(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_')
}

/// Whether `code` holds `form` with no part of a longer name around it.
fn holds_name(code: &str, form: &str) -> bool {
    code.match_indices(form).any(|(at, _)| {
        let before = code[..at].chars().next_back().is_some_and(in_name);
        let after = form.ends_with(in_name)
            && code[at + form.len()..].chars().next().is_some_and(in_name);
        !before && !after
    })
}

/// Whether the element id names an element of the interface; `_` and `-` count as the same.
fn known(id: &str, slint: &[SourceText]) -> bool {
    let id = id.replace('_', "-");
    let (component, name) = id.split_once("::").unwrap_or(("", id.as_str()));
    let declared = format!("{name} :=");
    slint.iter().any(|file| {
        let code = flat(&file.code()).replace('_', "-");
        (component.is_empty() || holds_name(&code, &format!("component {component}")))
            && holds_name(&code, &declared)
    })
}

/// The literal element ids that the code of `source` looks up.
fn looked_up_ids(source: &SourceText) -> Vec<String> {
    let code = source.code_and_strings();
    let mut ids = Vec::new();
    for call in ID_CALLS {
        for (at, _) in code.match_indices(call) {
            let argument = code[at + call.len()..].trim_start();
            if let Some((id, _)) = argument
                .strip_prefix('"')
                .and_then(|rest| rest.split_once('"'))
            {
                ids.push(id.to_owned());
            }
        }
    }
    ids
}

#[test]
fn every_element_id_a_video_looks_up_exists() {
    let mut slint = sources("ui", "slint");
    slint.extend(sources("../../crates/pleochroma-ui-kit/ui", "slint"));
    let files: Vec<_> = [
        "tests/tutorial_videos",
        "src/harness_routes",
        "src/harness_lessons",
    ]
    .into_iter()
    .flat_map(|folder| sources(folder, "rs"))
    .collect();
    let ids: BTreeSet<_> = files.iter().flat_map(looked_up_ids).collect();
    for id in ["EditorView::dock_scroll", "SolidViewportView::drag_area"] {
        assert!(ids.contains(id), "{id} is not among {ids:?}");
    }
    let checks = files.iter().find(|file| file.path() == DIAGNOSTICS_ROUTE).expect("diagnostics route");
    assert!(looked_up_ids(checks).iter().any(|id| id == FLUENT_CHECKBOX_SURFACE));
    let unknown: Vec<_> = files
        .iter()
        .flat_map(|file| looked_up_ids(file).into_iter().map(move |id| (file.path(), id)))
        .filter(|(path, id)| !standard_widget_id(path, id) && !known(id, &slint))
        .collect();
    assert_eq!(unknown, [] as [(&str, String); 0]);

    for (path, id, valid) in [
        (DIAGNOSTICS_ROUTE, FLUENT_CHECKBOX_SURFACE, true),
        ("src/harness_routes/other.rs", FLUENT_CHECKBOX_SURFACE, false),
        (DIAGNOSTICS_ROUTE, "CheckBox::touch-area-extra", false),
        (DIAGNOSTICS_ROUTE, "Button::touch-area", false),
        ("src/harness_routes/slider.rs", "Slider::thumb", true),
        ("src/harness_routes/slider.rs", "Slider::thumb-extra", false),
    ] {
        assert_eq!(standard_widget_id(path, id), valid, "{path}: {id}");
    }

    let sample = [SourceText::new(
        "a.slint",
        "component EditorView { dock-scroll := ScrollView {} }",
    )
    .expect("read sample")];
    for (id, expected) in [
        ("EditorView::dock_scroll", true),
        ("EditorView::gone", false),
        ("Other::dock_scroll", false),
        ("::dock_scroll", true),
        ("dock_scroll", true),
    ] {
        assert_eq!(known(id, &sample), expected, "{id}");
    }
}

#[test]
fn a_video_reads_nothing_of_the_apps_own_recipe_run() {
    let mut read = BTreeSet::new();
    for file in sources("tests/tutorial_videos", "rs") {
        let code = file.code();
        for gone in [
            "get_perform_failed",
            "get_perform_busy",
            "GIVE_UP_GRACE",
            "PerformFlags",
        ] {
            assert!(!code.contains(gone), "{} holds {gone}", file.path());
        }
        let joined: String = code.split_whitespace().collect();
        for rest in joined.split("stage_state.").skip(1) {
            read.insert(
                rest.chars()
                    .take_while(|&ch| ch.is_ascii_alphanumeric() || ch == '_')
                    .collect::<String>(),
            );
        }
    }
    let declared = body(&film("stage.rs"), "pub struct StageState {").expect("the stage state");
    let fields: BTreeSet<String> = declared
        .split_once('{')
        .map(|(_, rest)| rest.trim_end_matches('}'))
        .expect("the fields")
        .split(',')
        .filter_map(|field| field.split_once(':'))
        .map(|(name, _)| name.trim().trim_start_matches("pub ").to_owned())
        .collect();
    let kept: BTreeSet<String> = STAGE_FIELDS.iter().map(|&name| name.to_owned()).collect();
    assert_eq!(read, kept, "the fields that are read or written");
    assert_eq!(fields, kept, "the fields of the struct");
}

#[test]
fn a_target_that_is_not_shown_ends_the_video() {
    let point = body(&film("director.rs"), "fn point_at(").expect("the pointing");
    let (_, unmapped) = point
        .split_once("Resolved::Unmapped")
        .expect("the arm of a target without a row");
    let arms = unmapped
        .split_once("Resolved::NotOnScreen(files) =>")
        .expect("the arm of a target off screen");
    for arm in <[&str; 2]>::from(arms) {
        assert!(arm.contains("Err("), "{arm}");
        assert!(!arm.contains("note_once("), "{arm}");
    }
}

/// The comments of `file`, joined and folded.
fn said(file: &str) -> String {
    let texts: Vec<String> = film(file)
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    flat(&texts.join(" "))
}

#[test]
fn the_tool_and_the_notes_are_filmed_as_their_comments_say() {
    let tool = body(
        &film("perform_routes/concave.rs"),
        "fn choose_concave_tool(",
    )
    .expect("the tool choice");
    assert!(tool.contains("AccessibleRole::RadioButton"), "{tool}");
    assert!(!tool.contains("press_keys("), "{tool}");

    let actions = film("perform_actions.rs");
    for (item, clear) in [
        ("fn film_tier_note(", "\"Clear Note\""),
        ("fn film_cheater_offset(", "\"Clear Cheater Offset\""),
    ] {
        let code = spoken_body(&actions, item).expect(item);
        assert_eq!(code.matches("press_keys(").count(), 1, "{code}");
        assert!(code.contains("\"Return\""), "{code}");
        assert!(code.contains(clear), "{code}");
    }

    for file in [
        "perform_routes/concave.rs",
        "perform_routes/row_helpers.rs",
        "perform_actions.rs",
        "stage.rs",
        "targets/pills.rs",
    ] {
        let comments = said(file);
        for wrong in [
            "Tool Shape combo",
            "matching visible button",
            "with its visible button",
            "split out of",
            "button any more",
            "stages it any more",
            "(index 3) any more",
            "filming transitions if",
        ] {
            assert!(!comments.contains(wrong), "{file} says {wrong:?}");
        }
    }
}

/// The part of `code` up to the brace that closes its first block.
fn first_block(code: &str) -> &str {
    let mut depth = 0_usize;
    for (at, ch) in code.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return &code[..=at];
                }
            }
            _ => {}
        }
    }
    code
}

#[test]
fn an_unfilmed_stage_change_only_skips_the_hold() {
    let code = film("stage.rs").code();
    let blocks: Vec<&str> = code
        .match_indices("if filmed")
        .map(|(at, _)| first_block(&code[at..]))
        .collect();
    assert!(blocks.len() >= 5, "{blocks:#?}");
    for block in blocks {
        assert!(block.contains("hold("), "{block}");
        for input in ["click_", "glide_to(", "press", "dispatch_event("] {
            assert!(!block.contains(input), "{input}: {block}");
        }
    }
}

#[test]
fn the_first_inspector_pill_reads_tier() {
    let pill = spoken_body(&film("targets/pills.rs"), "fn inspector_tab_pill(")
        .expect("the inspector pill");
    for arm in [
        "0 => \"Tier\"",
        "1 => \"Preform\"",
        "2 => \"Optimize\"",
        "4 => \"History\"",
    ] {
        assert!(pill.contains(arm), "{arm}: {pill}");
    }
    assert!(!pill.contains("3 =>"), "{pill}");
}

#[test]
fn the_intro_chapter_is_set_before_anything_is_filmed() {
    let director = film("director.rs");
    let whole = director.code_and_strings();
    assert_eq!(whole.matches("chapter(\"Intro\")").count(), 1);

    let made = spoken_body(&director, "pub fn film(").expect("the recording");
    let film_value = made.find("Film {").expect("the value is made");
    let chapter = made.find("chapter(\"Intro\")").expect("the first chapter");
    let staged = made.find(".stage(&opening").expect("the opening is staged");
    assert!(film_value < chapter && chapter < staged, "{made}");

    let played = spoken_body(&director, "fn play(").expect("the tutorial");
    assert!(!played.contains("chapter(\"Intro\")"), "{played}");
}
