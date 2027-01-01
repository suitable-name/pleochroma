//! The controller of the render queue does not look at the design editor: a stored job is
//! frozen.

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};

use super::hits;

/// What names the editor or one of its settle steps.
const FORMS: &[&str] = &[
    "gui::editor",
    "drain_queued_edits(",
    "drain_pending_edits(",
    "settle_edits(",
];

#[test]
fn the_queue_does_not_look_at_the_editor() {
    let files: Vec<_> = production_sources()
        .into_iter()
        .filter(|source| {
            let path = source.path();
            path == "src/gui/render_jobs/controller.rs"
                || path.starts_with("src/gui/render_jobs/controller/")
        })
        .collect();
    assert!(files.len() >= 5, "only {} files were read", files.len());
    let found: Vec<String> = files
        .iter()
        .flat_map(|source| hits("render_queue", &source.without_test_items(&[]), FORMS))
        .map(|hit| format!("{}: {}", hit.path, hit.text))
        .collect();
    assert_eq!(found, [] as [String; 0]);
}

/// The names of the parameters in the signatures of `code` that say they are not used.
fn ignored_parameters(code: &str) -> Vec<String> {
    code.match_indices("fn ")
        .flat_map(|(at, _)| {
            let rest = &code[at + "fn ".len()..];
            let signature = &rest[..rest.find(['{', ';']).unwrap_or(rest.len())];
            signature
                .split(['(', ','])
                .skip(1)
                .filter_map(|part| {
                    let part = part.trim_start();
                    let part = part.strip_prefix("mut ").unwrap_or(part);
                    let (name, _) = part.split_once(':')?;
                    name.starts_with('_').then(|| name.trim_end().to_owned())
                })
        })
        .collect()
}

#[test]
fn the_queue_takes_no_argument_it_ignores() {
    assert_eq!(
        ignored_parameters("fn a(_db: &Db, id: i64) {} fn b(mut _n: u8, m: u8);"),
        ["_db", "_n"]
    );
    let files: Vec<_> = production_sources()
        .into_iter()
        .filter(|source| {
            let path = source.path();
            path == "src/gui/render_jobs/check_set.rs"
                || path == "src/gui/render_jobs/controller.rs"
                || path.starts_with("src/gui/render_jobs/controller/")
        })
        .collect();
    assert!(files.len() >= 6, "only {} files were read", files.len());
    let mut found = Vec::new();
    for source in &files {
        for name in ignored_parameters(&source.code()) {
            found.push(format!("{}: {name}", source.path()));
        }
    }
    assert_eq!(found, [] as [String; 0]);
}

/// The detail line of a job is worded in the shared crate and nowhere in the queue.
#[test]
fn the_word_bounces_is_built_once() {
    let files: Vec<_> = production_sources()
        .into_iter()
        .filter(|source| source.path().starts_with("src/gui/render_jobs/"))
        .collect();
    assert!(files.len() >= 20, "only {} files were read", files.len());
    let mut found = Vec::new();
    for source in &files {
        for literal in source.without_test_items(&[]).literals() {
            if literal.text.contains(" bounces ") {
                found.push(format!("{}:{}", source.path(), literal.line));
            }
        }
    }
    assert_eq!(found, [] as [String; 0]);
}

/// Whether Update is possible follows events: nothing polls it.
#[test]
fn the_job_view_has_no_timer() {
    let update = source("src/gui/render_jobs/view/update.rs").code();
    for form in ["Timer", "REFRESH_"] {
        assert!(!update.contains(form), "update.rs holds {form}");
    }
    let callbacks = source("src/gui/main_window/callbacks.rs").code();
    assert!(callbacks.contains("render_jobs::view::update::setup(ui);"));
}

/// The callbacks raise only the event of opening the window: the controller knows whether a
/// command took effect.
#[test]
fn the_queue_callbacks_only_forward() {
    let code = source("src/gui/render_jobs/wiring.rs")
        .without_test_items(&[])
        .code();
    let mut raised = Vec::new();
    for call in ["raise(", "raise_weak("] {
        for (at, _) in code.match_indices(call) {
            let rest = &code[at + call.len()..];
            let arguments = &rest[..rest.find(')').unwrap_or(rest.len())];
            raised.extend(
                arguments
                    .split(|ch: char| !ch.is_alphanumeric() && ch != '_')
                    .filter(|name| name.starts_with("RENDER_")),
            );
        }
    }
    assert_eq!(raised, ["RENDER_JOBS_OPENED"]);
}

/// The Jobs window has one status text, and whoever ends the pick mode writes the property.
#[test]
fn the_removed_names_of_the_jobs_window_are_gone() {
    let names = [
        concat!("queue_status", "_tooltip"),
        concat!("cancel_pick", "_view"),
    ];
    let mut files = sources("ui", "slint");
    files.extend(sources("src", "rs"));
    files.extend(sources("tests", "rs"));
    let mut found = Vec::new();
    for file in &files {
        let code = file.code().replace('-', "_");
        for name in names {
            if code.contains(name) {
                found.push(format!("{}: {name}", file.path()));
            }
        }
    }
    assert_eq!(found, [] as [String; 0]);
}

/// The measurement of the curves says nothing itself: its caller tells the person, once.
#[test]
fn the_measurement_shows_no_message_itself() {
    let curves = source("src/gui/render_jobs/edit/video_curves.rs")
        .without_test_items(&[])
        .code();
    for form in ["show_toast", "tell_in"] {
        assert!(!curves.contains(form), "video_curves.rs holds {form}");
    }
}

/// A job becomes a scene and a video request through the owners of each rule.
#[test]
fn the_job_conversion_repeats_no_rule() {
    let converter = source("src/gui/render_jobs/convert.rs").code();
    for form in [
        "girdle_facet_finishes",
        "facet_finishes_with_frosted",
        "max_spp",
    ] {
        assert!(!converter.contains(form), "convert.rs holds {form}");
    }
    let executor = source("src/gui/render_jobs/execute.rs");
    let body = crate::settle::body(&executor, "fn load_scene(").expect("fn load_scene is there");
    assert!(!body.contains("optical_diagnostics ="), "{body}");
}
