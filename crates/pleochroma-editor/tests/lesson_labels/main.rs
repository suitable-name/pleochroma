//! Editor-side lesson contract. "Drawn" below means a name independently
//! documented for that interface in the editor or supplied in the label review.
//! This target reads no UI files and cannot certify a running desktop or web app.
//! A new name needs independent evidence in reference.rs. A repeated spelling
//! in lessons is never evidence. The panel boundary here is the editor's public
//! plain strings and `GuideStep::for_screen`, before any UI widget receives them.

mod audit;
mod bindings;
mod caption_models;
mod clarity_drawn;
mod color_pattern_drawn;
mod crystal_axis_drawn;
mod crystal_presets_drawn;
mod fixtures;
mod grades;
mod material_editor_drawn;
mod paths_drawn;
mod reference;
mod silk_drawn;
mod views;

use audit::inspect;
use pleochroma_editor::guide::{
    Goal, Group, Guide, GuideCategory, GuideStep, GuideText, Platform, StepField, WebLibrary,
    web_text_problems,
};
use reference::{PARKED_FILES, WEB_ADVANCED_ONLY, approved, is_drawn};
use views::{offered, panel, panel_step, registered};

fn check_names(guides: &[Guide], platform: Platform) {
    let findings = inspect(guides, platform, &approved(platform), &[]);
    assert!(findings.names.is_empty(), "{}", findings.names.join("\n"));
}

#[test]
fn desktop_lessons_name_only_reviewed_desktop_controls() {
    let catalog = registered();
    check_names(catalog.all(), Platform::Desktop);
    check_names(&catalog.guides_for(Platform::Desktop), Platform::Desktop);
}

#[test]
fn web_lessons_name_only_reviewed_web_controls() {
    let catalog = registered();
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        check_names(&offered(&catalog, library), Platform::Web);
    }
}

#[test]
fn a_step_that_names_an_advanced_only_control_allows_advanced() {
    let catalog = registered();
    let desktop = Platform::Desktop;
    let findings = inspect(catalog.all(), desktop, &approved(desktop), &[]);
    assert!(
        findings.advanced_count > 0,
        "no Advanced-only controls marked"
    );
    assert!(
        findings.advanced.is_empty(),
        "{}",
        findings.advanced.join("\n")
    );
}

#[test]
fn a_web_step_naming_a_parked_control_allows_the_advanced_group() {
    for label in WEB_ADVANCED_ONLY {
        assert!(
            PARKED_FILES.iter().any(|(parked, _)| parked == label),
            "{label:?} is not listed in PARKED_FILES"
        );
    }
    let catalog = registered();
    let mut named = 0_usize;
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        for guide in offered(&catalog, library) {
            for step in &guide.steps {
                for field in std::iter::once(StepField::Title).chain(step.fields()) {
                    let text = step.text(field);
                    for span in step.control_ranges(field) {
                        let name = &text[span];
                        if !is_drawn(WEB_ADVANCED_ONLY, name) {
                            continue;
                        }
                        named += 1;
                        assert!(
                            step.allow.contains(&Group::Advanced),
                            "{} / {:?} / {field:?}: the parked control {name:?} needs Group::Advanced",
                            guide.id,
                            step.title
                        );
                    }
                }
            }
        }
    }
    assert!(
        named > 0,
        "no offered web step names a parked control; the guard checked nothing"
    );
}

#[test]
fn an_action_that_starts_with_a_click_verb_marks_its_control() {
    let catalog = registered();
    let desktop = Platform::Desktop;
    let mut missing = inspect(catalog.all(), desktop, &approved(desktop), &[]).actions;
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        let web = offered(&catalog, library);
        missing.extend(inspect(&web, Platform::Web, &approved(Platform::Web), &[]).actions);
    }
    missing.sort();
    missing.dedup();
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

#[test]
fn a_step_reaches_the_panel_without_marks() {
    let line = GuideText::from("Click [[Tiers]]. [")
        .then(GuideText::literal("[雪 [[Not a button]] ]] ["))
        .then("[ now.");
    let step = GuideStep::new("Read", line.clone())
        .actions([line.clone(), GuideText::from("[[View]][[Tiers]]")])
        .check(line.clone())
        .why(line.clone())
        .goal(Goal::ViewMode(1), line);
    panel_step("sample", 0, &step);
    for field in step.fields() {
        if field == StepField::Action(1) {
            assert_eq!(step.text(field), "ViewTiers");
            assert_eq!(step.field_control_names(field), ["View", "Tiers"]);
        } else {
            assert_eq!(
                step.text(field),
                "Click Tiers. [[雪 [[Not a button]] ]] [[ now."
            );
            assert_eq!(step.field_control_names(field), ["Tiers"]);
        }
    }
    let catalog = registered();
    panel(&catalog, catalog.all(), Platform::Desktop);
}

#[test]
fn every_step_of_every_offered_lesson_reaches_the_panel_whole() {
    let catalog = registered();
    panel(
        &catalog,
        &catalog.guides_for(Platform::Desktop),
        Platform::Desktop,
    );
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        let web = offered(&catalog, library);
        panel(&catalog, &web, Platform::Web);
    }
}

#[test]
fn a_blocked_phrase_crosses_a_control_mark_in_every_body_field() {
    let line = "Read the [[Tiers]] tab.";
    let step = GuideStep::new("Read", line)
        .actions([line])
        .check(line)
        .why(line)
        .goal(Goal::ViewMode(1), line);
    let sample = Guide::new("sample", "Read", "Read it.", GuideCategory::Tiers).step(step);
    let problems = web_text_problems(&sample, true);
    assert_eq!(problems.len(), 5);
    for field in ["intro", "action", "look-for", "explanation", "waiting-for"] {
        assert!(
            problems.iter().any(|issue| {
                issue.contains("sample") && issue.contains(field) && issue.contains("Tiers tab")
            }),
            "{field}: {problems:#?}"
        );
    }
}

fn check_labels(platform: Platform, captions: &[&str]) {
    let labels = approved(platform);
    for caption in captions {
        assert!(
            is_drawn(&labels, caption),
            "{caption:?} is missing from the {platform:?} contract"
        );
    }
}

/// Check the controls each lesson must teach as well as any additional names it marks.
fn check_web_lesson(id: &str, required: &[&str]) {
    let catalogue = registered();
    let labels = approved(Platform::Web);
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        let guide = catalogue
            .web_guide(id, library)
            .unwrap_or_else(|| panic!("{id} is missing from the {library:?} web offer"));
        let mut marked = std::collections::BTreeSet::new();
        for step in &guide.steps {
            for name in step.control_names() {
                assert!(
                    is_drawn(&labels, name),
                    "{id} marks {name:?} outside the web contract"
                );
                marked.insert(name);
            }
        }
        for &name in required {
            assert!(
                marked.contains(name),
                "{id} does not mark {name:?}: {marked:?}"
            );
        }
    }
}

#[test]
fn the_material_editor_lesson_controls_are_approved_for_both_platforms() {
    for platform in [Platform::Desktop, Platform::Web] {
        check_labels(
            platform,
            &[
                "Sellmeier, 3 Terms",
                "Glass (N-BK7)",
                "Coefficients",
                "Copy From",
                "Material Name",
                "New/Edit Material...",
            ],
        );
    }
}

#[test]
fn the_axis_curves_lesson_controls_are_approved_for_both_platforms() {
    for platform in [Platform::Desktop, Platform::Web] {
        check_labels(
            platform,
            &[
                "Per-Axis Curves",
                "Curves",
                "Curve For",
                "Cauchy",
                "Load Preset Template",
                "Material Name",
                "Sapphire",
                "New/Edit Material...",
                "Save",
            ],
        );
    }
}

#[test]
fn the_structure_card_titles_switches_and_patterns_match_the_web_contract() {
    use pleochroma_editor::structure_card::{PATTERN_LABELS, title_for};

    for (material, expected) in [
        ("Precious Opal (White)", "Play-of-Color"),
        ("Labradorite", "Schiller"),
    ] {
        let title = title_for(material);
        assert_eq!(title, expected);
        check_labels(Platform::Web, &[title, &format!("Show {title}")]);
    }
    assert_eq!(PATTERN_LABELS, ["Pinfire", "Harlequin", "Broad Flash"]);
    check_labels(Platform::Web, &PATTERN_LABELS);
    check_labels(
        Platform::Web,
        &[
            "Pattern",
            "Color Range, Low End",
            "Color Range, High End",
            "Purity",
            "Coverage",
            "Reseed",
        ],
    );
}

#[test]
fn the_tourmaline_lesson_uses_the_web_axis_controls() {
    check_labels(
        Platform::Web,
        &[
            "Crystal Axis",
            "Through the Table",
            "In the Table Plane",
            "Along the Width",
            "Azimuth",
            "Tilt",
            "As Material",
            "Undo",
        ],
    );
    check_web_lesson(
        "materials-tourmaline-axis-in-table",
        &[
            "In the Table Plane",
            "Along the Width",
            "As Material",
            "Undo",
        ],
    );
}

#[test]
fn the_tanzanite_lesson_uses_the_web_axis_controls() {
    check_web_lesson(
        "materials-best-blue-tanzanite",
        &[
            "Crystal Axis",
            "Second Axis",
            "Set for This Stone",
            "Not Set",
            "Set",
            "Turn",
            "Best Blue Face-Up",
            "Violet Face-Up",
            "X (α)",
            "Z (γ)",
            "Undo",
        ],
    );
}

#[test]
fn the_set_axis_lesson_uses_the_web_axis_controls() {
    check_web_lesson(
        "materials-set-crystal-axis",
        &[
            "c-axis",
            "Stone",
            "Set for This Stone",
            "As Material",
            "Tilt",
            "Azimuth",
            "Undo",
        ],
    );
}
