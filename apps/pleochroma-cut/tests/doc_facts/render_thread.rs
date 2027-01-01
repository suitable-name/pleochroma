//! What the pages about the render thread's developer tools and the manifest's comment on
//! adaptive sampling state.

use pleochroma_cut_test_support::{app_source, markdown::Page};

/// The comment lines directly above the feature `adaptive-sampling`, joined without the `#`.
fn adaptive_sampling_comment() -> String {
    let lines: Vec<_> = include_str!("../../Cargo.toml").lines().collect();
    let at = lines
        .iter()
        .position(|line| *line == "adaptive-sampling = []")
        .expect("the manifest declares the feature");
    let start = lines[..at]
        .iter()
        .rposition(|line| !line.starts_with('#'))
        .map_or(0, |last| last + 1);
    lines[start..at]
        .iter()
        .map(|line| line.trim_start_matches('#').trim())
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn the_adaptive_sampling_feature_names_every_module_it_compiles() {
    let comment = adaptive_sampling_comment();
    for (path, module) in [
        ("src/bridge/mod.rs", "adaptive_tiles"),
        ("src/bridge/render_thread/mod.rs", "adaptive_view"),
        ("src/bridge/export_thread/remote/mod.rs", "live_pass"),
    ] {
        let code = app_source::source(path).code_and_strings();
        let lines: Vec<_> = code.lines().map(str::trim).collect();
        let declarations = [format!("mod {module};"), format!("pub mod {module};")];
        let at = lines
            .iter()
            .position(|line| declarations.iter().any(|wanted| line == wanted))
            .unwrap_or_else(|| panic!("{path} declares no module {module}"));
        assert!(
            at > 0 && lines[at - 1].contains("feature = \"adaptive-sampling\""),
            "{module} does not depend on the feature"
        );
        assert!(comment.contains(module), "the comment names no {module}");
    }
    for used_by in ["export", "tilt video", "viewport"] {
        assert!(comment.contains(used_by), "the comment does not name the {used_by}");
    }
}

/// The benchmark saves its report once, when every case has run; the unit test
/// `a_run_saves_the_report_once_after_the_last_stage` pins the code side.
#[test]
fn the_benchmark_page_says_when_the_report_is_written() {
    let page = Page::open("docs/live-render-benchmark.md");
    let text = page.flat();
    assert!(text.contains("The JSON report is written once, after the last case."));
    assert!(!text.contains("updated after each completed case"));
}
