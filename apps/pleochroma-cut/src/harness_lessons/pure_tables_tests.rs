//! Unit tests of [`super::pure_tables`].
//!
//! The video harness (`tests/tutorial_videos/main.rs`) has `harness = false`, so its `#[test]`s
//! never run; the tables live in the app library, where these tests run.

#[cfg(feature = "ui-harness")]
use super::pure_tables::recipe_gap;
use super::{
    pure_tables::{
        MODULE_SCRIPTED, SCRIPTED, check_guide, clear_lesson_output, lesson_output,
        module_steps_match, output_path,
    },
    registered_step_title,
};
#[cfg(feature = "ui-harness")]
use crate::harness_routes::table::Step;
#[cfg(feature = "ui-harness")]
use pleochroma_editor::guide::Goal;
use pleochroma_editor::guide::GuideCatalog;
use std::path::Component;

#[test]
fn every_guide_passes_the_table_checks() {
    for guide in GuideCatalog::new().all() {
        if let Err(reason) = check_guide(guide) {
            panic!("{reason}");
        }
    }
    assert_eq!(
        registered_step_title("tiers-add-a-tier", 1),
        Some("Add the girdle")
    );
    assert_eq!(
        registered_step_title("tiers-index-shorthands", 1),
        Some("Count with start:step:stop")
    );
}

#[test]
fn every_scripted_guide_exists() {
    let catalog = GuideCatalog::new();
    for (id, _, _) in SCRIPTED {
        assert!(catalog.get(id).is_some(), "no guide {id:?}");
    }
}

#[test]
fn a_renamed_step_is_reported_by_index_and_title() {
    let catalog = GuideCatalog::new();
    let guide = catalog.get("viewing-slice").expect("the slice lesson");
    assert!(check_guide(guide).is_ok());
    let mut renamed = guide.clone();
    renamed.steps[3].title = "Cut it deeper".into();
    assert!(check_guide(&renamed).unwrap_err().contains("Cut it deeper"));
}

/// Coverage is the typed registries, checked against the catalogue step by
/// step: a scripted step that moved or was retitled fails by its index and title, and no row is
/// listed twice or in both registries. No source text of `scripts.rs` is read.
#[test]
fn lesson_coverage_is_the_typed_registry_not_source_text() {
    let catalog = GuideCatalog::new();
    for (id, index, title) in SCRIPTED {
        let guide = catalog.get(id).expect("a scripted guide exists");
        let found = guide.steps.get(*index).map(|step| step.title.as_str());
        assert_eq!(found, Some(*title), "{id} step {index}");
    }
    let mut keys: Vec<(&str, usize)> = SCRIPTED.iter().map(|(id, at, _)| (*id, *at)).collect();
    let listed = keys.len();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), listed, "a SCRIPTED row is listed twice");
    let mut modules: Vec<&str> = MODULE_SCRIPTED.iter().map(|(id, _)| *id).collect();
    let module_rows = modules.len();
    modules.sort_unstable();
    modules.dedup();
    assert_eq!(modules.len(), module_rows, "a module guide is listed twice");
    for id in modules {
        assert!(
            SCRIPTED.iter().all(|(scripted, _, _)| *scripted != id),
            "{id} is both module-scripted and scripted by arms"
        );
    }
}

/// A module-scripted lesson is covered step by step, by index and title: an
/// added, removed, reordered or retitled step fails although the count of steps is the same.
#[test]
fn module_scripted_steps_are_checked_by_identity_not_count() {
    let scripted = ["Open", "Choose", "Done"];
    assert!(module_steps_match("g", &scripted, &["Open", "Choose", "Done"]).is_ok());
    // Same count, reordered.
    let swapped = module_steps_match("g", &scripted, &["Open", "Done", "Choose"]);
    assert!(swapped.is_err_and(|why| why.contains("step 1") && why.contains("Choose")));
    // Same count, one step replaced by a new one.
    assert!(module_steps_match("g", &scripted, &["Open", "Choose", "Cut it"]).is_err());
    // A step added (the count changes too) and one removed.
    let added = module_steps_match("g", &scripted, &["Open", "Choose", "Done", "More"]);
    assert!(added.is_err_and(|why| why.contains("has no route")));
    let removed = module_steps_match("g", &scripted, &["Open", "Choose"]);
    assert!(removed.is_err_and(|why| why.contains("no longer has it")));
}

/// Every module guide of the registry names each step once as written in the
/// catalogue, so the registry cannot drift from the lessons.
#[test]
fn the_module_registry_matches_the_catalogue_step_by_step() {
    let catalog = GuideCatalog::new();
    for (id, titles) in MODULE_SCRIPTED {
        let guide = catalog
            .all()
            .iter()
            .find(|guide| guide.id.as_str() == *id)
            .unwrap_or_else(|| panic!("{id} is not in the lesson catalog"));
        if let Err(why) = check_guide(guide) {
            panic!("{why}");
        }
        assert_eq!(guide.steps.len(), titles.len(), "{id}");
    }
}

#[test]
fn a_step_with_an_unknown_target_is_refused() {
    let catalog = GuideCatalog::new();
    for id in ["viewing-slice", "viewing-optical-diagnostics"] {
        let mut guide = catalog.get(id).expect("the lesson").clone();
        guide.steps[1].highlight_target = "no_such_target".into();
        assert_eq!(
            check_guide(&guide),
            Err(format!(
                "{id}: step 1 points at \"no_such_target\", which has no row in harness_lessons/targets.rs"
            ))
        );
        guide.steps[1].highlight_target = String::new();
        assert_eq!(check_guide(&guide), Ok(()), "{id}");
    }
}

#[test]
fn output_folders_are_per_guide_and_relative() {
    let first = output_path("guide-a", "edited.asc");
    let second = output_path("guide-b", "edited.asc");
    assert_ne!(first, second);
    for path in [first, second] {
        assert!(path.is_relative());
        assert!(
            path.components()
                .all(|part| matches!(part, Component::Normal(_))),
            "{path:?}"
        );
    }
}

#[test]
fn two_lessons_with_one_file_name_get_two_paths() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = dir.path();
    let first = lesson_output(root, "output-save", "tutorial-design.psdd").expect("first path");
    let second = lesson_output(root, "output-open", "tutorial-design.psdd").expect("second path");
    let below = root.join("tutorial-output");
    assert_eq!(
        first,
        below.join("output-save").join("tutorial-design.psdd")
    );
    assert_eq!(
        second,
        below.join("output-open").join("tutorial-design.psdd")
    );
    assert!(below.join("output-save").is_dir() && below.join("output-open").is_dir());
    assert!(!first.exists() && !second.exists());
    std::fs::write(&first, "one").expect("write the first file");
    std::fs::write(&second, "two").expect("write the second file");

    let again = lesson_output(root, "output-save", "tutorial-design.psdd");
    assert_eq!(again, Ok(first.clone()));
    assert_eq!(std::fs::read_to_string(&first).ok().as_deref(), Some("one"));

    assert_eq!(clear_lesson_output(root, "output-save"), Ok(()));
    assert!(!first.exists());
    assert_eq!(
        std::fs::read_to_string(&second).ok().as_deref(),
        Some("two")
    );
    assert_eq!(clear_lesson_output(root, "output-save"), Ok(()));

    assert_eq!(
        clear_lesson_output(root, ""),
        Err("an output folder needs a lesson id".to_owned())
    );
    assert!(second.exists());
}

#[test]
fn an_output_folder_that_cannot_be_made_or_emptied_is_an_error() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    std::fs::write(dir.path().join("tutorial-output"), "in the way").expect("write a file");
    let made = lesson_output(dir.path(), "output-save", "a.asc");
    assert!(
        made.as_ref()
            .is_err_and(|why| why.starts_with("create the output folder of output-save: ")),
        "{made:?}"
    );

    let other = tempfile::tempdir().expect("a temporary folder");
    let below = other.path().join("tutorial-output");
    std::fs::create_dir(&below).expect("make the folder of all lessons");
    std::fs::write(below.join("output-save"), "a file").expect("write a file");
    let cleared = clear_lesson_output(other.path(), "output-save");
    assert!(
        cleared
            .as_ref()
            .is_err_and(|why| why.starts_with("empty the output folder of output-save: ")),
        "{cleared:?}"
    );
    assert!(below.join("output-save").is_file());
}

#[cfg(feature = "ui-harness")]
#[test]
fn goals_without_a_recipe_are_judged_by_their_route() {
    let any = Step {
        lesson: "x",
        title: "y",
    };
    let palette = Step {
        lesson: "app-command-palette",
        title: "Run a command",
    };
    assert_eq!(recipe_gap(any, &Goal::Manual), None);
    assert_eq!(recipe_gap(any, &Goal::SolvedClosed), None);
    assert_eq!(recipe_gap(any, &Goal::YieldApplied), None);
    // No step without a recipe waits for these, so they have no route.
    assert!(recipe_gap(any, &Goal::Event("snap_toggled".into())).is_some());
    assert!(recipe_gap(any, &Goal::GearIndexOffset(1.0)).is_some());
    let all = Goal::All(vec![
        Goal::Event("preferences_closed".into()),
        Goal::ViewMode(3),
    ]);
    assert_eq!(recipe_gap(palette, &all), None);
    // The view mode route serves the command palette's step only.
    assert!(recipe_gap(any, &Goal::ViewMode(3)).is_some_and(|why| why.contains("ViewMode")));
    let with_unrouted = Goal::All(vec![Goal::ViewMode(3), Goal::GearIndexOffset(1.0)]);
    assert!(recipe_gap(palette, &with_unrouted).is_some_and(|why| why.contains("GearIndexOffset")));
}
