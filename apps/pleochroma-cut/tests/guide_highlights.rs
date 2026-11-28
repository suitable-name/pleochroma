//! Guards the on-screen hooks of the viewing, output, library and app tutorials
//! (`pleochroma_editor::guide::tutorials::viewing`):
//!
//! - every outline target those lessons name is drawn by some `.slint` component, which
//!   compares `GuideModel.highlight_target` with it. A target nobody draws would only mean "no
//!   outline", silently;
//! - every UI event those lessons wait for is raised by the desktop: a Rust call (the constant
//!   from `viewing_events` handed to `gui::tutorial_events::raise`) or a Slint call of
//!   `GuideModel.event("name")`. An event nobody raises is a step that never completes.
//!
//! It only reads the sources as text, like `theme_tokens.rs`.

use pleochroma_editor::guide::{EVENTS, HIGHLIGHT_TARGETS, viewing_events};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The outline targets the viewing, output, library and app lessons use (see
/// `guide/tutorials/viewing.rs`). The older targets (`tier_table`, `design_settings`,
/// `inspector_tier`, ...) belong to the lessons that introduced them.
const VIEWING_TARGETS: &[&str] = &[
    "solid_viewport",
    "view_modes",
    "cut_slider",
    "snap_pill",
    "slice_pill",
    "crystal_axis_toggle",
    "design_tab",
    "tiers_tab",
    "stone_tab",
    "pattern_add_button",
    "lighting_tab",
    "render_output_tab",
    "cutting_mode_button",
    "export_asc_button",
    "export_menu",
    "save_button",
    "open_button",
    "load_button",
    "library_search",
    "library_filters",
    "library_import",
    "mode_switch",
    "render_export_button",
    "add_to_queue_button",
    "render_jobs_chip",
    "start_queue_button",
    "pause_queue_button",
    "export_script_button",
    "job_resume_button",
];

/// The three events one Rust function reports for the Cut slider's position: the desktop never
/// names their constants, it calls `cut_slider_event` with the slider's value.
const CUT_SLIDER_EVENTS: &[&str] = &[
    viewing_events::CUT_SLIDER_ROUGH,
    viewing_events::CUT_SLIDER_STEP,
    viewing_events::CUT_SLIDER_FINISHED,
];

/// Every file under `dir` with the extension `extension`, appended to `found`.
fn collect(dir: &Path, extension: &str, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, extension, found);
        } else if path.extension().is_some_and(|ext| ext == extension) {
            found.push(path);
        }
    }
}

/// The text of every file with `extension` under `folder` of this crate.
fn sources(folder: &str, extension: &str) -> Vec<String> {
    let mut paths = Vec::new();
    collect(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join(folder),
        extension,
        &mut paths,
    );
    assert!(!paths.is_empty(), "no .{extension} files under {folder}/");
    paths
        .iter()
        .map(|path| {
            fs::read_to_string(path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
        })
        .collect()
}

/// Whether some component compares the open step's highlight target with `target`.
fn is_drawn(target: &str, slint: &[String]) -> bool {
    let check = format!("highlight_target == \"{target}\"");
    // The Show menu's toggles share one component: each is outlined through its entry in
    // `ShowState.targets` (`show_menu.slint`), which the toolbar compares with the open step
    // (`highlight_target == ShowState.targets[kind]`).
    let listed = format!("\"{target}\"");
    let in_list = slint
        .iter()
        .any(|source| source.contains("property <[string]> targets:") && source.contains(&listed));
    let compared = slint
        .iter()
        .any(|source| source.contains("highlight_target == ShowState.targets["));
    slint.iter().any(|source| source.contains(&check)) || (in_list && compared)
}

/// The constant that `name` is the value of: the event names are `lower_snake_case`, the
/// constants the same words in `UPPER_SNAKE_CASE`.
fn constant_for(name: &str) -> String {
    name.to_ascii_uppercase()
}

/// Whether `name` is raised: Rust code uses its constant, or a Slint file calls
/// `GuideModel.event` with it, or it is one of the Cut slider events and Rust calls
/// `cut_slider_event`.
fn is_raised(name: &str, rust: &[String], slint: &[String]) -> bool {
    let constant = constant_for(name);
    let in_rust = rust.iter().any(|source| source.contains(&constant));
    let in_slint = slint
        .iter()
        .any(|source| source.contains(&format!("event(\"{name}\")")));
    let by_cut_slider = CUT_SLIDER_EVENTS.contains(&name)
        && rust
            .iter()
            .any(|source| source.contains("cut_slider_event("));
    in_rust || in_slint || by_cut_slider
}

#[test]
fn every_outline_target_of_the_viewing_lessons_is_registered_and_drawn() {
    let slint = sources("ui", "slint");
    for target in VIEWING_TARGETS {
        assert!(
            HIGHLIGHT_TARGETS.contains(target),
            "{target} is missing from catalog::HIGHLIGHT_TARGETS"
        );
        assert!(
            is_drawn(target, &slint),
            "no component draws an outline for {target}: add `GuideModel.highlight_target == \"{target}\"`"
        );
    }
}

#[test]
fn every_event_of_the_viewing_lessons_is_registered_and_raised() {
    let rust = sources("src", "rs");
    let slint = sources("ui", "slint");
    for name in viewing_events::ALL {
        assert!(
            EVENTS.contains(name),
            "{name} is missing from catalog::EVENTS"
        );
        assert!(
            is_raised(name, &rust, &slint),
            "nothing raises {name}: call `tutorial_events::raise` with `viewing_events::{}`",
            constant_for(name)
        );
    }
}

#[test]
fn the_helpers_find_what_they_look_for() {
    let slint = [
        "if GuideModel.highlight_target == \"save_button\": Rectangle { }".to_string(),
        "GuideModel.event(\"shortcuts_opened\");".to_string(),
    ];
    assert!(is_drawn("save_button", &slint));
    assert!(!is_drawn("open_button", &slint));

    let rust = ["raise(&ui, events::SNAP_TOGGLED);".to_string()];
    assert!(is_raised("snap_toggled", &rust, &slint));
    assert!(is_raised("shortcuts_opened", &rust, &slint));
    assert!(!is_raised("slice_started", &rust, &slint));
    assert!(!is_raised("cut_slider_rough", &rust, &slint));

    let cut_slider = ["raise(&ui, cut_slider_event(count));".to_string()];
    assert!(is_raised("cut_slider_rough", &cut_slider, &slint));
    assert!(is_raised("cut_slider_finished", &cut_slider, &slint));
    assert!(!is_raised("slice_started", &cut_slider, &slint));
    assert_eq!(constant_for("tier_selected"), "TIER_SELECTED");
}

#[test]
fn ray_traced_guide_target_has_a_real_viewport_pill_and_video_route() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let toolbar = fs::read_to_string(root.join("ui/components/solid_viewport/toolbar.slint"))
        .expect("viewport toolbar source");
    let targets = fs::read_to_string(root.join("tests/tutorial_videos/targets.rs"))
        .expect("video target registry source");
    // The pill reads "Ray" on a narrow toolbar; its accessible label stays "Ray-Traced".
    assert!(toolbar.contains("label: \"Ray-Traced\";"));
    assert!(toolbar.contains("SolidPreviewModel.toggle_ray();"));
    assert!(targets.contains("4 => \"Ray-Traced\""));
}

#[test]
fn the_new_render_job_layout_keeps_the_outlines_of_the_jobs_lessons() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/components/render_jobs");
    let read = |name: &str| {
        fs::read_to_string(root.join(name))
            .unwrap_or_else(|error| panic!("cannot read {name}: {error}"))
    };
    let row = read("job_row.slint");
    let panel = read("jobs_panel.slint");
    // The row's Resume button stays on the row (not in the "..." menu), so the lesson can point
    // at it, and the panel keeps the queue buttons the lessons name.
    assert!(is_drawn("job_resume_button", &[row]));
    for target in [
        "start_queue_button",
        "pause_queue_button",
        "export_script_button",
    ] {
        assert!(
            is_drawn(target, std::slice::from_ref(&panel)),
            "jobs_panel.slint no longer draws an outline for {target}"
        );
    }
    // The menu and the dialogs are new surfaces that no lesson outlines; they must not claim a
    // target the catalog does not list.
    for name in [
        "job_row_menu.slint",
        "job_edit_dialog.slint",
        "copy_materials.slint",
        "job_view_banner.slint",
    ] {
        let source = read(name);
        for line in source.lines().filter(|l| l.contains("highlight_target ==")) {
            let target = line
                .split("highlight_target == \"")
                .nth(1)
                .and_then(|rest| rest.split('"').next())
                .unwrap_or_default();
            assert!(
                HIGHLIGHT_TARGETS.contains(&target),
                "{name} draws an outline for {target}, which is not in HIGHLIGHT_TARGETS"
            );
        }
    }
}
