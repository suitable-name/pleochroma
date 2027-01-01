//! The screens that show their controls once they hold something: the Library with a
//! design, a Paths run, Cutting Mode with a step, the empty state and the Slice tool's strip.

use pleochroma_web::{
    DesignSettingsModel, GalleryModel, LibraryModel, OptimizeModel, PathsModel, PreferencesModel,
    harness::Page,
};
use slint::ComponentHandle;

use super::{
    Group, Surface,
    data::{dismiss, press, press_starting, run_jobs, shows},
    group, nothing, prepare, show_tab, show_view, surface, unfolded,
};
use crate::{
    designs::{center_points, open},
    drags::{slice_a_line, solid_tab},
    library::fill_library,
    paths_stills::open_gallery_of_a_run,
};

fn library(page: &Page) {
    open(page, &center_points(41.0));
    fill_library(page);
    page.click_control("First");
    page.settle();
    shows(page, "Open Design");
    page.ui().global::<LibraryModel>().set_open(false);
    page.settle();
}

const LIBRARY: &[Surface] = &[surface(
    "Library with a design",
    |page| page.ui().global::<LibraryModel>().invoke_open_library(),
    |page| page.ui().global::<LibraryModel>().set_open(false),
)];

fn paths_view(page: &Page) {
    show_tab(page, 2);
    page.ui().global::<OptimizeModel>().invoke_view_picked(2);
    page.settle();
}

fn paths(page: &Page) {
    prepare(page);
    open_gallery_of_a_run(page);
    // A card's buttons stand at its bottom edge, below the fold of the default window. The
    // width stays, so the gallery still covers the view and a preview shows it alone.
    page.resize(1280, 2400);
    run_jobs(page);
    shows(page, "More actions for ");
}

const PATHS: &[Surface] = &[
    surface("Paths gallery", paths_view, nothing),
    unfolded(
        "Paths: card menu",
        |page| {
            paths_view(page);
            press_starting(page, "More actions for ");
        },
        |page| page.press("Escape"),
    ),
    unfolded(
        "Paths: detail",
        |page| {
            paths_view(page);
            press_starting(page, "More about ");
            shows(page, "All Paths");
        },
        |page| dismiss(page, "All Paths"),
    ),
    unfolded(
        "Paths: previewed design",
        |page| {
            paths_view(page);
            press_starting(page, "Preview ");
            run_jobs(page);
            shows(page, "Back to Paths");
        },
        |page| dismiss(page, "Back to Paths"),
    ),
];

/// The Paths view before anything was run: it offers to look at the design.
fn unexplored(page: &Page) {
    prepare(page);
    // The button stands under the texts, out of view in a small window.
    page.resize(1600, 2400);
    run_jobs(page);
}

/// Opened before the step is entered: the time its jobs take would let a step whose tier the
/// design already has finish, and the lesson would go on.
const UNEXPLORED: &[Surface] = &[unfolded(
    "Paths view before a run",
    |page| {
        paths_view(page);
        run_jobs(page);
        page.scroll_into_view("Look at This Design");
        let model = page.ui().global::<PathsModel>();
        assert_eq!(
            page.control_enabled("Look at This Design"),
            Some(true),
            "can explore: {}, hint {:?}, running: {}, looking: {}",
            model.get_can_explore(),
            model.get_explore_hint(),
            model.get_running(),
            model.get_looking()
        );
    },
    nothing,
)];

/// The lower parts of three dialogs that are taller than their frames.
const SCROLLED: &[Surface] = &[
    surface(
        "New Design dialog: the last card",
        |page| {
            page.ui().global::<GalleryModel>().set_open(true);
            page.settle();
            page.scroll_into_view("Empty");
        },
        |page| page.ui().global::<GalleryModel>().set_open(false),
    ),
    surface(
        "Design Settings: printed proportions",
        |page| {
            page.ui().global::<DesignSettingsModel>().set_open(true);
            page.settle();
            page.scroll_into_view("Apply Printed");
        },
        |page| page.ui().global::<DesignSettingsModel>().set_open(false),
    ),
    surface(
        "Preferences: faceting machine",
        |page| {
            page.ui().global::<PreferencesModel>().set_dialog_open(true);
            page.settle();
            page.scroll_into_view("Reset to the Plain Machine");
        },
        |page| {
            page.ui()
                .global::<PreferencesModel>()
                .set_dialog_open(false);
        },
    ),
];

/// Opens the command palette and narrows it to `query`, so the row is in view.
fn palette(page: &Page, query: &str) {
    page.press("Ctrl+K");
    page.type_text(query);
    page.settle();
}

fn close_palette(page: &Page) {
    page.press("Escape");
}

const PALETTE: &[Surface] = &[
    surface(
        "Command Palette: in Simple",
        |page| {
            page.ui().global::<PreferencesModel>().set_simple_mode(true);
            page.settle();
            palette(page, "Use the Advanced");
        },
        |page| {
            close_palette(page);
            page.ui()
                .global::<PreferencesModel>()
                .set_simple_mode(false);
        },
    ),
    surface(
        "Command Palette: the diagram",
        |page| palette(page, "Diagram Tab"),
        close_palette,
    ),
    // Slicing is offered on the Solid tab only.
    surface(
        "Command Palette: slicing",
        |page| {
            show_view(page, 1);
            palette(page, "Toggle Slice");
        },
        close_palette,
    ),
];

/// Cutting Mode on the design with one step marked done, then closed.
fn cutting(page: &Page) {
    prepare(page);
    page.press("Alt+C");
    run_jobs(page);
    press(page, "Mark Step Done");
    shows(page, "Reset Progress");
    page.press("Escape");
}

const CUTTING: &[Surface] = &[
    surface(
        "Cutting Mode with a done step",
        |page| page.press("Alt+C"),
        |page| page.press("Escape"),
    ),
    unfolded(
        "Cutting Mode: reset question",
        |page| {
            page.press("Alt+C");
            run_jobs(page);
            press(page, "Reset Progress");
            shows(page, "Reset");
        },
        |page| {
            page.press("Escape");
            page.press("Escape");
        },
    ),
];

/// No design is open.
fn empty(page: &Page) {
    page.ui()
        .global::<PreferencesModel>()
        .set_simple_mode(false);
    page.settle();
    shows(page, "Open File...");
}

const EMPTY: &[Surface] = &[surface("Empty state", nothing, nothing)];

/// A slice drawn across the stone and not yet kept.
fn sliced(page: &Page) {
    open(page, &center_points(41.0));
    solid_tab(page);
    page.click_control("Top");
    slice_a_line(page);
    shows(page, "Flip");
}

const SLICED: &[Surface] = &[surface("Solid view: provisional slice", nothing, nothing)];

pub(super) const GROUPS: &[Group] = &[
    group(library, true, LIBRARY),
    group(paths, false, PATHS),
    group(unexplored, false, UNEXPLORED),
    group(prepare, true, SCROLLED),
    group(prepare, true, PALETTE),
    group(cutting, true, CUTTING),
    group(empty, false, EMPTY),
    group(sliced, false, SLICED),
];
