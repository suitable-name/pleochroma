//! The second half of the registry of explicit scripts (see `script_table.rs`): the keyboard,
//! picking, diagram, drag handle, Slice, file, rough color and render jobs lessons.

use super::Row;
use crate::pacing;
use pleochroma_cut::{
    harness_lessons::film_command::FilmCommand,
    harness_routes::{
        cutting::{self, Gesture},
        preferences::{open_context_help, open_manual, show_shortcuts},
    },
};
use std::time::Duration;

/// Every scripted step of the viewing, output and render jobs lessons.
pub(super) const MORE_ACTIONS: &[Row] = &[
    // The keyboard, picking, diagram, drag handle and Slice lessons, and opening a file.
    Row::new(
        "viewing-diagram",
        5,
        act!(|f| f.film_diagram_return_and_undo()?;),
    ),
    Row::new(
        "viewing-live-render",
        1,
        act!(|f| f.film_traced_mouse_controls()?;),
    ),
    // The lesson teaches the keys themselves (`key_routes.rs`), not the pills, the palette command
    // or the Help menu that reach the same views.
    Row::new(
        "app-keyboard-shortcuts",
        1,
        act!(|f| f.press_view_key("4", 3)?;),
    ),
    Row::new(
        "app-keyboard-shortcuts",
        2,
        act!(|f| f.press_view_key("1", 0)?;),
    ),
    Row::new(
        "app-keyboard-shortcuts",
        3,
        act!(|f| f.fold_panel_with_keys()?;),
    ),
    Row::new("app-keyboard-shortcuts", 4, act!(|f| show_shortcuts(f)?;)),
    Row::new(
        "viewing-solid-picking",
        1,
        act!(|f| f.hover_crown_facet()?;),
    ),
    Row::new(
        "viewing-solid-picking",
        4,
        act!(|f| {
            f.frame_for_pick()?;
            cutting::pick_other_tier_facet(f, "Crown Main")?;
        }),
    ),
    // The step says to click a row of the tier list; a click on a facet raises the same event,
    // but it is the other route.
    Row::new(
        "viewing-solid-picking",
        5,
        act!(|f| cutting::select_unselected_row(f)?;),
    ),
    Row::new(
        "viewing-live-render",
        5,
        act!(|f| f.return_to_tiers_tab()?;),
    ),
    Row::new(
        "viewing-custom-material",
        2,
        act!(|f| f.film_material("Tutorial glass")?;),
    ),
    Row::new(
        "output-cutting-sheet",
        2,
        act!(|f| f.film_external_follow_up(
            "cutting-sheet-printing",
            "Next: open and print outside this recording",
            "Next, open the exported HTML in a browser and print it, or keep it as a record of the cut. That browser step is outside this recording.",
        )?;),
    ),
    Row::new("app-help-viewer", 1, act!(|f| open_manual(f)?;)),
    Row::new(
        "app-help-viewer",
        2,
        act!(|f| {
            open_context_help(f)?;
            f.hold(Duration::from_secs(3))?;
        }),
    ),
    Row::new("app-help-viewer", 3, act!(|f| f.film_manual_search()?;)),
    // The step's own action: File > Open on the file the lesson saved, not Load Selected.
    Row::new("output-open", 1, act!(|f| f.open_saved_design()?;)),
    Row::new(
        "viewing-diagram",
        3,
        act!(|f| cutting::change_angle(f, true)?;),
    ),
    Row::new(
        "viewing-drag-handles",
        0,
        act!(|f| {
            f.frame_for_pick()?;
            cutting::pick_crown_facet(f)?;
        }),
    ),
    Row::new(
        "viewing-drag-handles",
        1,
        act!(|f| cutting::change_angle(f, false)?;),
    ),
    Row::new(
        "viewing-drag-handles",
        2,
        act!(|f| f.film_command(FilmCommand::Undo)?;),
    ),
    Row::new(
        "viewing-drag-handles",
        3,
        act!(|f| cutting::change_depth(f)?;),
    ),
    Row::new(
        "viewing-drag-handles",
        4,
        act!(|f| cutting::change_indices(f)?;),
    ),
    Row::new(
        "viewing-drag-handles",
        5,
        act!(|f| {
            f.film_command(FilmCommand::Snap)?;
            cutting::drag_handle(f, cutting::ANGLE, 30.0, Gesture::Fine)?;
        }),
    ),
    Row::new(
        "viewing-drag-handles",
        6,
        act!(|f| f.film_command(FilmCommand::Snap)?;),
    ),
    Row::new(
        "viewing-drag-handles",
        7,
        act!(|f| {
            cutting::drag_handle(f, cutting::ANGLE, 40.0, Gesture::Cancelled)?;
            // The drag was cancelled with Escape while it was held. This second Escape is the
            // lesson's "Escape with nothing being dragged clears the selection".
            f.key("Escape")?;
            for _ in 0..3 {
                f.film_command(FilmCommand::Undo)?;
            }
        }),
    ),
    Row::new(
        "viewing-slice",
        0,
        act!(|f| {
            f.film_view_mode(0)?;
            f.film_command(FilmCommand::Slice)?;
        }),
    ),
    Row::new("viewing-slice", 1, act!(|f| cutting::draw_slice(f)?;)),
    Row::new("viewing-slice", 2, act!(|f| cutting::cut_slice_in(f)?;)),
    Row::new("viewing-slice", 3, act!(|f| cutting::flip_slice(f)?;)),
    Row::new("viewing-slice", 4, act!(|f| f.film_symmetric_toggle()?;)),
    Row::new("viewing-slice", 5, act!(|f| cutting::keep_slice(f)?;)),
    Row::new("viewing-slice", 6, act!(|f| f.film_command(FilmCommand::Undo)?;)),
    Row::new("viewing-slice", 7, act!(|f| f.hold(pacing::RESULT_HOLD)?;)),
    // The render jobs lessons (`render_jobs_routes.rs`).
    Row::new(
        "output-render-jobs",
        1,
        act!(|f| f.film_render_export_open()?;),
    ),
    Row::new("output-render-jobs", 2, act!(|f| f.film_render_job_add()?;)),
    Row::new(
        "output-render-jobs",
        3,
        act!(|f| f.film_render_jobs_open()?;),
    ),
    Row::new(
        "output-render-jobs-queue",
        0,
        act!(|f| f.film_render_job_queue_picture()?;),
    ),
    Row::new(
        "output-render-jobs-queue",
        1,
        act!(|f| f.film_render_jobs_open()?;),
    ),
    Row::new(
        "output-render-jobs-queue",
        2,
        act!(|f| f.film_render_queue_start()?;),
    ),
    Row::new(
        "output-render-jobs-queue",
        3,
        act!(|f| f.film_render_queue_pause()?;),
    ),
    Row::new(
        "output-render-jobs-queue",
        4,
        act!(|f| f.film_render_job_resume()?;),
    ),
    Row::new(
        "output-render-jobs-queue",
        6,
        act!(|f| f.film_render_script_export()?;),
    ),
];
