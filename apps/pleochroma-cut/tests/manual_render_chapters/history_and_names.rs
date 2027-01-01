//! Chapters 6 to 10 describe the program as it is, in the names of the screen.

use pleochroma_cut_test_support::{app_source::source, markdown::Page};
use pleochroma_render_jobs::JobStage;
use std::path::Path;

use super::{REMOTE, RENDERING};
use crate::{CLEARED, assert_absent, block_texts, listed_rows};

/// The lists of known breaches hold no line for chapters 6 to 10.
///
/// Fails on a row of one of the five chapters in a list.
#[test]
fn the_chapters_six_to_ten_have_no_known_breach() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR"));
    let pages: Vec<String> = CLEARED[..5]
        .iter()
        .map(|stem| format!("docs/manual/{stem}.md"))
        .collect();
    let pages: Vec<&str> = pages.iter().map(String::as_str).collect();
    for page in &pages {
        assert!(app.join(page).is_file(), "{page}");
    }
    assert_eq!(listed_rows(&pages), [] as [&str; 0]);
}

/// The chapters compare the program with no earlier one and quote no job format number.
#[test]
fn the_chapters_tell_no_history() {
    let stems: Vec<&str> = CLEARED
        .iter()
        .copied()
        .chain(["30-the-coordinator-window", "appendix-b-keyboard-shortcuts"])
        .collect();
    assert_absent(
        &stems,
        &[
            "as before",
            "any more",
            "older version",
            "older rule",
            "older program",
            "newer effects",
            "this version of the app",
            "saved before",
        ],
    );

    let rendering = Page::topic(RENDERING);
    for part in rendering.split("format ").skip(1) {
        assert!(
            !part.starts_with(|first: char| first.is_ascii_digit()),
            "{part}"
        );
    }
    let variants =
        Page::topic("06-materials-and-refractive-index#color-variants-and-pleochroism");
    assert!(
        variants.contains(
            "**A Single Color on a Pleochroic Stone.** A design can hold one color for all directions"
        ),
        "{variants}"
    );
    let run = Page::topic("08-deep-solve-optimize-adopt#run");
    assert!(run.contains("**No choice of precision.**"), "{run}");
    assert!(!run.contains("Fast/Full"), "{run}");
    let budget = Page::topic(&format!("{REMOTE}#denoise-and-sample-budget"));
    assert!(
        budget.contains("is the one target for the whole settled image."),
        "{budget}"
    );
}

/// A cutter meets no Rust name, no stored key and no source folder.
#[test]
fn the_chapters_name_no_program_internals() {
    assert_absent(
        CLEARED,
        &[
            "imported_meet",
            "optimize_hint",
            "stone_pose",
            "Design::",
            "docs/color_variants",
            "source tree",
            "generation-bound",
            "planar IDs",
            "row tiles",
            "profile paths",
            "nearest-neighbor",
        ],
    );

    let remote = Page::topic(REMOTE);
    let (before, _) = remote
        .split_once("## Running the Coordinator or a Render Computer as a Linux Service")
        .expect("the section for the operator");
    assert!(!before.contains("apps/"), "{before}");
    assert!(!before.contains("wire protocol"), "{before}");
    assert!(before.contains("The app and its workers must run the same release."));
}

/// The diagnostics text names the controls as drawn and the legend file as written.
#[test]
fn the_diagnostics_text_names_what_the_panel_shows() {
    let panel = "ui/components/gem_viewport/optical_panel.slint";
    let checks = block_texts(panel, &["OpticalCheck"], "caption");
    let actions = block_texts(panel, &["OpticalAction"], "caption");
    let section = Page::topic(&format!("{RENDERING}#optical-diagnostics"));
    for (name, captions) in [
        ("Enable Optical Diagnostics", &checks),
        ("Refresh Diagnostic Map", &actions),
        ("Windowing (/)", &checks),
        ("Extinction (X)", &checks),
        ("Brilliance (Dots)", &checks),
        ("Fire (Dispersion Potential)", &checks),
        ("Diagnostic Map on Neutral Stone", &checks),
    ] {
        assert!(captions.iter().any(|caption| caption == name), "{name}: {captions:?}");
        assert!(section.contains(&format!("**{name}**")), "{name}");
    }

    let endings = source("src/bridge/export_thread/publication.rs").literals();
    assert!(endings.iter().any(|literal| literal.text == "optical.txt"));
    let stage = JobStage::Diagnostics.label();
    for said in [
        "ends in `.optical.txt`",
        stage,
        "it follows the step of the **Cut To** slider",
        "At an edge one pixel can hold several facets.",
        "Persistent notices name what the analytical model does not reproduce: body absorption, color zoning, scattering and edge rounding.",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
    for gone in ["beauty", "HUD", "thumbnail", "substitute Diamond"] {
        assert!(!section.contains(gone), "{gone}");
    }
}

/// The chapters call the tabs what the tab row says.
#[test]
fn the_side_panel_tabs_are_named_as_drawn() {
    let labels = block_texts(
        "ui/components/design_panel.slint",
        &["KitFillSegments"],
        "labels",
    );
    assert_absent(
        &[RENDERING, REMOTE],
        &["Render & Output", "Environment tab", "Lighting & Environment"],
    );
    assert_eq!(labels, ["Tiers", "Stone", "Lighting", "Render"]);
    let rendering = Page::topic(RENDERING);
    assert!(rendering.contains("**Render** tab"));
    assert!(rendering.contains("**Lighting** tab"));
    assert!(Page::topic(REMOTE).contains("**Render** tab"));
}

/// The computer the app renders on has one name.
#[test]
fn the_render_chapters_call_the_coordinator_by_one_name() {
    assert_absent(
        &[RENDERING, REMOTE],
        &[
            "the remote ",
            "the remote,",
            "the remote.",
            "the remote:",
            "the remote's",
            "a remote ",
            "one remote",
            "that remote",
            "per remote",
            "every remote.",
            "your remote",
            "remote peers",
            "A peer",
            "plain worker",
            "Remote Worker",
        ],
    );
    let setup = Page::topic(REMOTE);
    for said in [
        "The app talks to exactly one coordinator.",
        "A single worker program that renders by itself can stand in for a coordinator",
        "| not offered (no coordinator) |",
    ] {
        assert!(setup.contains(said), "{said}: {setup}");
    }
    assert!(Page::topic("README").contains("[Remote Rendering Setup](10-remote-worker-setup.md)"));
}

/// A way through a menu is written with ">" inside one bold span.
#[test]
fn the_menu_paths_have_one_form() {
    assert_absent(
        CLEARED,
        &[
            "\u{2192}", "File ->", "Help ->", "Edit ->", "View ->", "Library ->",
        ],
    );
    assert!(Page::topic(RENDERING).contains("**File > Render Jobs...**"));
    let worked = Page::topic("07-new-design-worked-example");
    assert!(worked.contains("**File > New Design...**"));
    assert!(worked.contains("**Help > Tutorials...**"));
}
