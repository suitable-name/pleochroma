//! What only the desktop has stays out of the browser's render jobs lessons.
//!
//! The lessons themselves are offered: the browser keeps and renders its own queue. It has no
//! other computer to render on, no job script and no tilt video job.

use super::{
    super::{WebClass, WebLibrary, web_lesson},
    words,
};
use crate::guide::{
    Goal, Group, Guide, GuideCatalog, GuideCategory,
    tutorials::viewing_events::{
        RENDER_EXPORT_OPENED, RENDER_JOB_ADDED, RENDER_JOB_RESUMED, RENDER_JOBS_OPENED,
        RENDER_QUEUE_PAUSED, RENDER_QUEUE_STARTED,
    },
};

const FIRST: &str = "output-render-jobs";
const SECOND: &str = "output-render-jobs-queue";

fn lesson(id: &str, library: WebLibrary) -> Guide {
    GuideCatalog::new()
        .web_guide(id, library)
        .unwrap_or_else(|| panic!("the browser offers no {id} with {library:?}"))
}

/// Each step's title and the one event it waits for, "" for a reading step.
fn path(guide: &Guide) -> Vec<(&str, &str)> {
    guide
        .steps
        .iter()
        .map(|step| {
            let event = match &step.goal {
                Goal::Event(name) => name.as_str(),
                Goal::Manual => "",
                other => panic!("{}: unexpected goal {other:?}", step.title),
            };
            (step.title.as_str(), event)
        })
        .collect()
}

/// Fails when a queue lesson is not offered
/// with or without the library, sits outside Rendering, loses a local step or its event, or
/// keeps a script step.
#[test]
fn both_queue_lessons_walk_the_local_queue_with_and_without_the_library() {
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        for id in [FIRST, SECOND] {
            let row = web_lesson(id).unwrap_or_else(|| panic!("{id} has no row"));
            assert_eq!((row.class, row.needs_library), (WebClass::D, false), "{id}");
            assert_eq!(lesson(id, library).category, GuideCategory::Rendering);
        }
        assert_eq!(
            path(&lesson(FIRST, library)),
            [
                ("Render now or render later", ""),
                ("Open the export dialog", RENDER_EXPORT_OPENED),
                ("Add it to the queue", RENDER_JOB_ADDED),
                ("Open the Render Jobs window", RENDER_JOBS_OPENED),
                ("Read the queue", ""),
            ]
        );
        assert_eq!(
            path(&lesson(SECOND, library)),
            [
                ("Queue a picture", RENDER_JOB_ADDED),
                ("Open the Render Jobs window", RENDER_JOBS_OPENED),
                ("Start the queue", RENDER_QUEUE_STARTED),
                ("Pause the queue", RENDER_QUEUE_PAUSED),
                ("Resume the job", RENDER_JOB_RESUMED),
                ("What pausing keeps", ""),
            ]
        );
    }
}

/// Fails when a browser lesson still sends the learner to a script,
/// another computer, the coordinator, a tilt video job or a control the desktop alone draws.
#[test]
fn no_queue_lesson_promises_what_only_the_desktop_has() {
    for id in [FIRST, SECOND] {
        let text = words(&lesson(id, WebLibrary::Unavailable));
        for gone in [
            "script",
            "Script",
            "Remote",
            "remote",
            "coordinator",
            "another computer",
            "Compute",
            "Tilt Video",
            "tilt video",
            "Start Export",
            "Picture...",
            "library",
        ] {
            assert!(!text.contains(gone), "{id} still says {gone:?}: {text}");
        }
    }
    // The control: the desktop lesson does say them.
    let catalogue = GuideCatalog::new();
    let desktop = catalogue.get(SECOND).expect("the desktop lesson");
    assert!(words(desktop).contains("Export Script"));
}

/// Fails when a step that sends the learner to the File menu or to
/// Add to Queue leaves the file operations locked.
#[test]
fn every_step_that_uses_the_file_menu_or_add_to_queue_unlocks_file_operations() {
    let mut checked = 0;
    for id in [FIRST, SECOND] {
        for step in lesson(id, WebLibrary::Unavailable).steps {
            let uses = step.actions.iter().any(|action| {
                ["File > ", "Click Add to Queue"]
                    .iter()
                    .any(|way| action.contains(way))
            });
            if uses {
                assert!(step.allow.contains(&Group::FileOps), "{id}, {}", step.title);
                checked += 1;
            }
        }
    }
    assert_eq!(
        checked, 5,
        "the export dialog, both adding steps and both Jobs window steps"
    );
}
