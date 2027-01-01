//! The browser's preview candidates and the `PATHS_PREVIEWED` lesson event: only a Design Paths
//! preview raises it, on its first shown frame; a Trials row preview is quiet.
//!
//! The page is wasm32-only, so its call sites are checked as text here, as `tests/web_theme.rs`
//! does; the announcement rule itself is tested natively in `src/views_state/tests.rs`. The
//! checks skip when the web app is not next to this crate.

mod common;

use common::{sources, web_app};

/// `text` with every run of whitespace folded to one space.
fn folded(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text of `relative`, which `all` must contain.
fn source_of<'a>(all: &'a [(String, String)], relative: &str) -> &'a str {
    all.iter().find(|(path, _)| path == relative).map_or_else(
        || panic!("the web app has no {relative}"),
        |(_, text)| text.as_str(),
    )
}

/// A candidate carries its notice from `show_candidate` to the refresh: the views take a
/// `PreviewNotice` and store it on the candidate, and `replan_candidate` asks the notice
/// whether the shown frame raises `PATHS_PREVIEWED`. Only a Design Paths preview passes
/// `PreviewNotice::PathsPreviewed`; a Trials row preview passes `PreviewNotice::Quiet`.
///
/// Fails while `show_candidate` announces every candidate on its first frame, so a Trials row
/// preview raises `PATHS_PREVIEWED` too, or when a Design Paths preview stops announcing.
#[test]
fn only_a_paths_preview_raises_paths_previewed() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let state = folded(source_of(&rust, "src/views/state.rs"));
    assert!(
        state.contains("pub notice: PreviewNotice,"),
        "the candidate state carries no preview notice"
    );
    let views = folded(source_of(&rust, "src/views/mod.rs"));
    assert!(
        views.contains("notice: PreviewNotice,"),
        "show_candidate does not take a PreviewNotice"
    );
    assert!(
        views.contains("design, masts, notice, announced: false,"),
        "show_candidate does not store the notice on the candidate"
    );
    let refresh = folded(source_of(&rust, "src/views/refresh.rs"));
    assert!(
        !refresh.contains("let first = !candidate.announced"),
        "the refresh announces every candidate on its first frame"
    );
    assert!(
        refresh.contains("first_frame_raises(&mut candidate.announced)"),
        "replan_candidate does not ask the candidate's notice whether its frame announces the preview"
    );
    assert!(
        refresh.contains("if raises_paths_preview { return After::PathsPreviewed; }"),
        "replan_candidate does not return After::PathsPreviewed from the notice"
    );
    assert_eq!(
        refresh.matches("raise(ctx, PATHS_PREVIEWED)").count(),
        1,
        "PATHS_PREVIEWED is raised from the one After::PathsPreviewed arm"
    );
    let paths = folded(source_of(&rust, "src/editor/paths/actions.rs"));
    assert!(
        paths.contains("views::show_candidate(") && paths.contains("PreviewNotice::PathsPreviewed"),
        "editor::paths Preview no longer shows an announcing Design Paths candidate"
    );
    assert!(
        !paths.contains("PreviewNotice::Quiet"),
        "a Design Paths preview must not be quiet"
    );
    let trials = folded(source_of(&rust, "src/editor/trials/preview.rs"));
    assert!(
        trials.contains("views::show_candidate(") && trials.contains("PreviewNotice::Quiet"),
        "editor::trials preview no longer shows a quiet preview"
    );
    assert!(
        !trials.contains("PreviewNotice::PathsPreviewed"),
        "a Trials row preview must not raise PATHS_PREVIEWED"
    );
}
