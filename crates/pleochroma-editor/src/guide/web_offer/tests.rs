//! Tests for the web offer table and the web overlays, run against the real catalogue.

use super::{
    DESKTOP_ONLY_PHRASES, WEB_LESSONS, WEB_ONLY_TARGETS, WebClass, WebLibrary, is_offered_on_web,
    overlay::{adapt_traced, all_control_overlays, all_overlays, control_overlay_for, overlay_for},
    web_adapt, web_lesson, web_text_problems,
};
use crate::guide::{
    CURRICULUM, Goal, Group, Guide, GuideCatalog, HIGHLIGHT_TARGETS, Perform, Platform,
};
use std::collections::BTreeSet;

/// Every text a learner reads in `guide`, one per line.
pub(super) fn words(guide: &Guide) -> String {
    let mut lines = vec![guide.title.clone(), guide.summary.clone()];
    for step in &guide.steps {
        lines.push(step.title.clone());
        lines.push(step.intro.clone());
        lines.extend(step.actions.iter().cloned());
        lines.push(step.check.clone());
        lines.push(step.why.clone());
        lines.push(step.waiting.clone());
    }
    lines.join("\n")
}

/// Every lesson of the learning path, in its order.
fn curriculum_ids() -> Vec<&'static str> {
    CURRICULUM
        .iter()
        .flat_map(|(_, ids)| ids.iter().copied())
        .collect()
}

/// Fails when the table leaves a lesson of the path out, lists one
/// twice or in another order.
#[test]
fn the_offer_table_lists_the_learning_path_in_order() {
    let path = curriculum_ids();
    let unique: BTreeSet<&str> = path.iter().copied().collect();
    assert_eq!(path.len(), unique.len());
    let table: Vec<&str> = WEB_LESSONS.iter().map(|lesson| lesson.id).collect();
    let table_set: BTreeSet<&str> = table.iter().copied().collect();
    assert_eq!(table.len(), table_set.len(), "a lesson is classified twice");
    assert_eq!(
        table, path,
        "the offer table and the learning path list different lessons or a different order"
    );
}

#[test]
fn each_class_holds_the_counted_number_of_lessons() {
    let count = |class: WebClass| {
        WEB_LESSONS
            .iter()
            .filter(|lesson| lesson.class == class)
            .count()
    };
    assert_eq!(
        (count(WebClass::A), count(WebClass::B), count(WebClass::D)),
        (12, 4, 82)
    );
}

#[test]
fn the_library_waits_for_exactly_the_lessons_that_use_it() {
    let waiting: BTreeSet<&str> = WEB_LESSONS
        .iter()
        .filter(|lesson| lesson.needs_library)
        .map(|lesson| lesson.id)
        .collect();
    assert_eq!(
        waiting,
        BTreeSet::from([
            "library-import",
            "library-search",
            "library-filters",
            "library-load-design",
            "library-rough-planner",
            "library-planner-model-rough",
            "library-planner-results",
            "library-planner-saved-plans",
            "library-planner-open-in-editor",
            "planning-override-orientation",
            "tiers-adopt-imported-meets",
            "solving-variants",
            "viewing-design-lighting",
        ])
    );
    for lesson in WEB_LESSONS {
        if lesson.class == WebClass::B {
            assert!(
                lesson.needs_library,
                "{} is class B and must wait for the library",
                lesson.id
            );
        }
    }
}

#[test]
fn the_optimize_lesson_is_offered_on_every_browser() {
    let lesson = web_lesson("optimizing-optimize").expect("the optimize lesson is classified");
    assert_eq!(lesson.class, WebClass::D);
    assert!(is_offered_on_web(
        "optimizing-optimize",
        WebLibrary::Unavailable
    ));
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("optimizing-optimize", WebLibrary::Unavailable)
        .expect("the optimize lesson is offered without the library");
    let titles: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
    assert_eq!(titles.len(), 8, "{titles:?}");
    assert!(titles.contains(&"Read the result"), "{titles:?}");
    assert!(titles.contains(&"Apply the result"), "{titles:?}");
    let text = words(&guide);
    for gone in [
        "Aim For",
        "AIM FOR",
        "candidate row",
        "MIN and MAX",
        "Compare",
        "Preview",
    ] {
        assert!(
            !text.contains(gone),
            "the optimize lesson still says {gone:?}: {text}"
        );
    }
}

#[test]
fn the_offer_follows_the_library_only() {
    let catalogue = GuideCatalog::new();
    assert_eq!(catalogue.web_guides(WebLibrary::Unavailable).len(), 85);
    assert_eq!(catalogue.web_guides(WebLibrary::Available).len(), 98);
    for id in [
        "output-render-jobs",
        "output-render-jobs-queue",
        "optimizing-deep-solve",
        "output-cutting-mode",
        "tiers-concave-sphere-disc",
    ] {
        assert!(
            catalogue.web_guide(id, WebLibrary::Unavailable).is_some(),
            "{id} is offered without the library"
        );
    }
    for id in ["library-search", "tiers-adopt-imported-meets"] {
        assert!(
            catalogue.web_guide(id, WebLibrary::Unavailable).is_none(),
            "{id} waits for the library"
        );
        assert!(
            catalogue.web_guide(id, WebLibrary::Available).is_some(),
            "{id} is offered with the library"
        );
    }
    assert!(is_offered_on_web(
        "build:some-design",
        WebLibrary::Available
    ));
    assert!(!is_offered_on_web(
        "build:some-design",
        WebLibrary::Unavailable
    ));
}

/// The browser hands out the whole path, in
/// order; without the library only the thirteen lessons that need it are missing. Fails when
/// a lesson is dropped, doubled or moved.
#[test]
fn every_lesson_of_the_learning_path_is_offered_once_the_library_has_opened() {
    const NEEDS_THE_LIBRARY: [&str; 13] = [
        "tiers-adopt-imported-meets",
        "solving-variants",
        "viewing-design-lighting",
        "library-import",
        "library-search",
        "library-filters",
        "library-load-design",
        "library-rough-planner",
        "library-planner-model-rough",
        "library-planner-results",
        "library-planner-saved-plans",
        "library-planner-open-in-editor",
        "planning-override-orientation",
    ];
    let catalogue = GuideCatalog::new();
    let ids = |library| -> Vec<String> {
        catalogue
            .web_guides(library)
            .into_iter()
            .map(|guide| guide.id)
            .collect()
    };
    let path = curriculum_ids();
    assert_eq!(ids(WebLibrary::Available), path);
    let without: Vec<&str> = path
        .iter()
        .copied()
        .filter(|id| !NEEDS_THE_LIBRARY.contains(id))
        .collect();
    assert_eq!(without.len() + NEEDS_THE_LIBRARY.len(), path.len());
    assert_eq!(ids(WebLibrary::Unavailable), without);
}

#[test]
fn without_the_library_exactly_the_lessons_that_do_not_wait_for_it_are_offered() {
    let catalogue = GuideCatalog::new();
    let guides = catalogue.web_guides(WebLibrary::Unavailable);
    let offered: BTreeSet<&str> = guides.iter().map(|guide| guide.id.as_str()).collect();
    for lesson in WEB_LESSONS {
        let expected = !lesson.needs_library;
        assert_eq!(offered.contains(lesson.id), expected, "{}", lesson.id);
    }
    assert!(!offered.contains("tiers-adopt-imported-meets"));
    assert!(is_offered_on_web(
        "tiers-adopt-imported-meets",
        WebLibrary::Available
    ));
}

#[test]
fn a_generated_lesson_follows_the_library_and_an_unknown_id_is_never_offered() {
    assert!(is_offered_on_web(
        "build:some-design",
        WebLibrary::Available
    ));
    assert!(!is_offered_on_web(
        "build:some-design",
        WebLibrary::Unavailable
    ));
    assert!(!is_offered_on_web("no-such-lesson", WebLibrary::Available));
    assert!(web_lesson("no-such-lesson").is_none());
}

#[test]
fn build_id_eligibility_checks_key_syntax_but_only_the_catalog_knows_registration() {
    let catalog = GuideCatalog::new();
    let long = format!("build:{}", "x".repeat(301));
    for id in [
        "build:",
        "build: ",
        "build:a b",
        "build:t\tb",
        "build:é",
        long.as_str(),
    ] {
        assert!(!is_offered_on_web(id, WebLibrary::Available), "{id:?}");
        assert!(
            !catalog.is_offered_on_web(id, WebLibrary::Available),
            "{id:?}"
        );
        assert!(catalog.web_guide(id, WebLibrary::Available).is_none());
    }
    let limit = format!("build:{}", "x".repeat(300));
    for id in ["build:Catalog/A:47#Z", limit.as_str()] {
        assert!(is_offered_on_web(id, WebLibrary::Available), "{id}");
        assert!(
            !catalog.is_offered_on_web(id, WebLibrary::Available),
            "{id}"
        );
        assert!(catalog.web_guide(id, WebLibrary::Available).is_none());
    }
}

#[test]
fn catalog_eligibility_and_id_eligibility_agree_for_every_builtin() {
    let catalog = GuideCatalog::new();
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        for lesson in WEB_LESSONS {
            assert_eq!(
                catalog.is_offered_on_web(lesson.id, library),
                is_offered_on_web(lesson.id, library),
                "{} with {library:?}",
                lesson.id
            );
        }
    }
}

#[test]
fn the_catalogue_hands_out_exactly_the_offered_lessons() {
    let catalogue = GuideCatalog::new();
    assert_eq!(catalogue.all().len(), WEB_LESSONS.len());
    assert_eq!(catalogue.web_guides(WebLibrary::Unavailable).len(), 85);
    assert_eq!(catalogue.web_guides(WebLibrary::Available).len(), 98);
    assert!(
        catalogue
            .web_guide("library-search", WebLibrary::Unavailable)
            .is_none()
    );
    assert!(
        catalogue
            .web_guide("optimizing-deep-solve", WebLibrary::Unavailable)
            .is_some()
    );
    assert!(
        catalogue
            .web_guide("no-such-lesson", WebLibrary::Available)
            .is_none()
    );
}

#[test]
fn every_overlay_belongs_to_one_lesson_the_web_can_offer() {
    let mut seen = BTreeSet::new();
    for overlay in all_overlays() {
        assert!(
            seen.insert(overlay.guide.as_str()),
            "{} has two overlays",
            overlay.guide
        );
        assert!(
            web_lesson(&overlay.guide).is_some(),
            "{} is not a lesson of the learning path",
            overlay.guide
        );
    }
}

#[test]
fn every_reworded_and_every_feature_lesson_has_an_overlay() {
    let with_overlay: BTreeSet<&str> = all_overlays()
        .iter()
        .map(|overlay| overlay.guide.as_str())
        .collect();
    for lesson in WEB_LESSONS {
        if matches!(lesson.class, WebClass::B | WebClass::D) {
            assert!(
                with_overlay.contains(lesson.id),
                "{} has no overlay",
                lesson.id
            );
        }
    }
}

#[test]
fn every_part_of_every_overlay_still_matches_the_catalogue() {
    let catalogue = GuideCatalog::new();
    for overlay in all_overlays() {
        let guide = catalogue
            .get(&overlay.guide)
            .unwrap_or_else(|| panic!("the catalog has no lesson {}", overlay.guide));
        let (_, unmatched) = web_adapt(guide);
        assert!(
            unmatched.is_empty(),
            "the overlay of {} is stale: {unmatched:#?}",
            overlay.guide
        );
    }
}

#[test]
fn no_class_a_lesson_has_a_lesson_overlay() {
    for lesson in WEB_LESSONS
        .iter()
        .filter(|lesson| lesson.class == WebClass::A)
    {
        assert!(
            overlay_for(lesson.id).is_none(),
            "{} is class A but has a lesson overlay",
            lesson.id
        );
    }
}

#[test]
fn every_offered_lesson_adapts_without_a_stale_edit() {
    let catalogue = GuideCatalog::new();
    for guide in catalogue.all() {
        if web_lesson(&guide.id).is_none() {
            continue;
        }
        let (_, unmatched) = web_adapt(guide);
        assert!(
            unmatched.is_empty(),
            "{} has a stale edit: {unmatched:#?}",
            guide.id
        );
    }
}

#[test]
fn every_control_overlay_belongs_to_one_offered_lesson() {
    let mut seen = BTreeSet::new();
    for overlay in all_control_overlays() {
        assert!(
            seen.insert(overlay.guide.as_str()),
            "{} has two control overlays",
            overlay.guide
        );
        assert!(
            web_lesson(&overlay.guide).is_some(),
            "{} is not a lesson of the learning path",
            overlay.guide
        );
    }
}

#[test]
fn the_web_tour_says_where_the_tutorials_are() {
    let catalogue = GuideCatalog::new();
    let web = catalogue
        .web_guide("welcome-tour", WebLibrary::Available)
        .expect("the tour is offered");
    let step = web
        .steps
        .iter()
        .find(|step| step.title == "Help and shortcuts")
        .expect("the tour has the help step");
    let line = "Help > Tutorials... lists short guided lessons, one for each tool, and Help > Guided Walkthrough builds a first stone step by step.";
    assert!(
        step.actions.iter().any(|action| action == line),
        "{:?}",
        step.actions
    );
    assert!(!DESKTOP_ONLY_PHRASES.contains(&"Tutorials..."));
}

#[test]
fn the_phrase_list_holds_the_desktop_words_found_on_the_web() {
    for phrase in [
        "detail line",
        "Does not solve",
        "Failed pill",
        "Add This Tier",
        "toast",
        "Tier Table Menu",
        "Show menu",
        "mode segment",
        "view pills",
        "chevron",
        "window title",
        "tier list",
        "Crown Handling",
        "inline comparison",
    ] {
        assert!(
            DESKTOP_ONLY_PHRASES.contains(&phrase),
            "the phrase list lacks {phrase:?}"
        );
    }
}

/// The browser now has a Preferences dialog (Edit > Preferences..., Ctrl+,), and the desktop
/// settings that remain out of it are desktop-only words.
#[test]
fn the_preferences_words_are_no_longer_desktop_only() {
    assert!(
        !DESKTOP_ONLY_PHRASES.contains(&"Preferences"),
        "the browser has a Preferences dialog"
    );
    assert!(
        !DESKTOP_ONLY_PHRASES.contains(&"Ctrl+,"),
        "Ctrl+, opens the browser's Preferences dialog"
    );
    for phrase in [
        "Tilt Average Range",
        "Adaptive Sampling",
        "Path Cache",
        "Check for New Versions",
        "RADV",
        "Reset Tutorial Progress",
        "Show the Welcome Tour Again",
    ] {
        assert!(
            DESKTOP_ONLY_PHRASES.contains(&phrase),
            "the phrase list lacks the desktop-only {phrase:?}"
        );
    }
}

/// The browser has the compare window: the Baseline lesson keeps all its desktop steps.
#[test]
fn the_snapshot_lesson_keeps_all_its_steps_on_the_web() {
    baseline::snapshot_lesson_keeps_all_its_steps();
}

/// No edit of the shipped overlays, in the lesson pass or the control pass, matches
/// text that an earlier edit of the same step and field wrote.
#[test]
fn no_edit_of_an_overlay_rewrites_what_another_edit_wrote() {
    let catalogue = GuideCatalog::new();
    let overlaid: BTreeSet<&str> = all_overlays()
        .iter()
        .chain(all_control_overlays())
        .map(|overlay| overlay.guide.as_str())
        .collect();
    let mut checked = 0;
    for guide in catalogue.all() {
        if !overlaid.contains(guide.id.as_str()) {
            continue;
        }
        let overlays = overlay_for(&guide.id)
            .into_iter()
            .chain(control_overlay_for(&guide.id));
        let (_, _, dependencies) = adapt_traced(guide, overlays);
        assert_eq!(dependencies, [] as [String; 0], "{}", guide.id);
        checked += 1;
    }
    assert_eq!(checked, overlaid.len(), "every overlaid lesson was checked");
}

#[test]
fn the_desktop_view_of_every_guide_is_the_catalogue_guide() {
    let catalogue = GuideCatalog::new();
    for guide in catalogue.all() {
        assert_eq!(
            format!("{:?}", guide.for_platform(Platform::Desktop)),
            format!("{guide:?}"),
            "{} changed on the desktop",
            guide.id
        );
    }
    let desktop = catalogue.guides_for(Platform::Desktop);
    assert_eq!(
        format!("{desktop:?}"),
        format!("{:?}", catalogue.all()),
        "the desktop's guides are not the catalog's"
    );
}

#[test]
fn building_the_web_views_leaves_the_catalogue_alone() {
    let catalogue = GuideCatalog::new();
    let before = format!("{:?}", catalogue.all());
    let web = catalogue.guides_for(Platform::Web);
    assert_eq!(web.len(), catalogue.all().len());
    assert_eq!(before, format!("{:?}", catalogue.all()));
}

#[test]
fn every_web_view_is_fit_to_run() {
    let catalogue = GuideCatalog::new();
    for guide in catalogue.guides_for(Platform::Web) {
        assert_eq!(guide.problem_on(Platform::Web), None, "{}", guide.id);
    }
}

#[test]
fn no_web_view_outlines_a_target_nobody_knows() {
    let catalogue = GuideCatalog::new();
    for guide in catalogue.guides_for(Platform::Web) {
        for step in &guide.steps {
            let target = step.highlight_target.as_str();
            assert!(
                HIGHLIGHT_TARGETS.contains(&target) || WEB_ONLY_TARGETS.contains(&target),
                "{} / {:?} outlines {target:?}",
                guide.id,
                step.title
            );
        }
    }
    for guide in catalogue.all() {
        for step in &guide.steps {
            assert!(
                !WEB_ONLY_TARGETS.contains(&step.highlight_target.as_str()),
                "the desktop lesson {} outlines a target only the web has",
                guide.id
            );
        }
    }
}

#[test]
fn no_offered_lesson_names_a_desktop_only_place_on_the_web() {
    let catalogue = GuideCatalog::new();
    for lesson in WEB_LESSONS {
        let guide = catalogue
            .guide_for(lesson.id, Platform::Web)
            .unwrap_or_else(|| panic!("the catalog has no lesson {}", lesson.id));
        let problems = web_text_problems(&guide, lesson.needs_library);
        assert!(problems.is_empty(), "{problems:#?}");
    }
}

#[test]
fn the_desktop_guides_still_name_the_desktop_places() {
    // The phrases are real: the catalogue's own lessons do contain them.
    let catalogue = GuideCatalog::new();
    let tour = catalogue.get("welcome-tour").expect("the tour exists");
    assert_ne!(web_text_problems(tour, true), [] as [String; 0]);
}

#[test]
fn a_step_can_be_omitted_and_a_lesson_keeps_the_rest() {
    let catalogue = GuideCatalog::new();
    let desktop = catalogue.get("welcome-tour").expect("the tour exists");
    let web = catalogue
        .guide_for("welcome-tour", Platform::Web)
        .expect("the tour exists");
    assert_eq!(desktop.steps.len(), 8);
    assert_eq!(web.steps.len(), 6);
    for gone in ["The library", "Simple and Advanced"] {
        assert!(
            web.steps.iter().all(|step| step.title != gone),
            "{gone} stayed"
        );
    }
    assert!(
        web.steps
            .iter()
            .any(|step| step.title == "Help and shortcuts")
    );
}

#[test]
fn an_impossible_goal_is_replaced_and_next_follows_the_new_goal() {
    let catalogue = GuideCatalog::new();
    let desktop = catalogue
        .get("viewing-solid-picking")
        .expect("the lesson exists");
    let web = catalogue
        .guide_for("viewing-solid-picking", Platform::Web)
        .expect("the lesson exists");
    let step = |guide: &crate::guide::Guide| {
        guide
            .steps
            .iter()
            .find(|step| step.title == "Pick in another view")
            .expect("the step exists")
            .clone()
    };
    assert!(matches!(step(desktop).goal, Goal::ViewMode(2)));
    let replaced = step(&web);
    assert!(matches!(replaced.goal, Goal::ViewMode(3)));
    assert!(replaced.perform.is_some(), "Next has nothing to do");
}

#[test]
fn a_highlight_target_can_be_overridden() {
    let catalogue = GuideCatalog::new();
    let targets = |guide: &crate::guide::Guide| -> Vec<String> {
        guide
            .steps
            .iter()
            .map(|step| step.highlight_target.clone())
            .collect()
    };
    let desktop = catalogue
        .get("viewing-custom-material")
        .expect("the lesson exists");
    let web = catalogue
        .guide_for("viewing-custom-material", Platform::Web)
        .expect("the lesson exists");
    assert!(targets(desktop).iter().any(|target| target == "stone_tab"));
    assert_eq!(targets(&web), targets(desktop));
    assert!(targets(&web).iter().any(|target| target == "stone_tab"));

    let sheet = catalogue
        .guide_for("output-cutting-sheet", Platform::Web)
        .expect("the lesson exists");
    assert!(
        targets(&sheet)
            .iter()
            .any(|target| target == "schedule_cutting_sheet")
    );
    let png = catalogue
        .guide_for("output-diagram-png", Platform::Web)
        .expect("the lesson exists");
    assert!(
        targets(&png)
            .iter()
            .any(|target| target == "schedule_diagram")
    );
}

/// The step titled `title` in the catalogue's own (desktop) copy of lesson `id`.
fn desktop_step(id: &str, title: &str) -> crate::guide::GuideStep {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .get(id)
        .unwrap_or_else(|| panic!("the catalogue has no lesson {id}"));
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .cloned()
        .unwrap_or_else(|| panic!("{id} has no step titled {title:?}"))
}

/// The step titled `title` in the web view of lesson `id`.
fn web_step(id: &str, title: &str) -> crate::guide::GuideStep {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .guide_for(id, Platform::Web)
        .unwrap_or_else(|| panic!("the catalogue has no lesson {id}"));
    guide
        .steps
        .into_iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("{id} has no step titled {title:?}"))
}

#[test]
fn the_web_view_keeps_the_lock_groups_of_a_step_without_a_group_edit() {
    let desktop = desktop_step("viewing-solid-picking", "A Ray-Traced picture");
    let web = web_step("viewing-solid-picking", "A Ray-Traced picture");
    assert_eq!(web.allow, desktop.allow);
    assert!(!desktop.allow.contains(&Group::ViewTabs));
}

#[test]
fn the_render_tab_steps_accept_either_renderer_and_next_opens_the_tab() {
    for id in ["viewing-live-render", "app-keyboard-shortcuts"] {
        let step = web_step(id, "Open the Render tab");
        let modes: Vec<i32> = match &step.goal {
            Goal::Any(goals) => goals
                .iter()
                .map(|goal| match goal {
                    Goal::ViewMode(mode) => *mode,
                    other => panic!("unexpected goal {other:?}"),
                })
                .collect(),
            other => panic!("expected the Render view's modes, got {other:?}"),
        };
        assert_eq!(modes, [1, 4], "{id}");
        assert_eq!(step.perform, Some(Perform::ViewMode(1)), "{id}");
    }
}

#[test]
fn the_diagram_lesson_drops_the_handle_step() {
    let catalogue = GuideCatalog::new();
    let desktop = catalogue.get("viewing-diagram").expect("the lesson exists");
    let web = catalogue
        .guide_for("viewing-diagram", Platform::Web)
        .expect("the lesson exists");
    assert_eq!(desktop.steps.len(), web.steps.len() + 1);
    assert!(
        web.steps
            .iter()
            .all(|step| step.title != "Drag a handle on the diagram")
    );
}

mod angle_sweep;
mod axis_curves;
mod baseline;
mod color_pattern;
mod color_variants;
mod design_lighting;
mod desktop_only;
mod figure_texts;
mod high_contrast;
mod interface_mode;
mod labradorite;
mod material_editor;
mod more_views;
mod opal;
mod orientation;
mod paths;
mod pick_corner;
mod planner;
mod planner_lessons;
mod planner_model;
mod raw_text;
mod samples;
mod stone_tab;
mod structure_card;
mod surface_finish;
mod trials;
mod tune;
mod two_tiers;
mod variants;
mod zone_colors;
