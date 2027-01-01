//! A refused photo read ends the reading, and of two reads for one view the later pick stays.

use super::planner_window;
use super::super::{CAUSE, STEP_BOUND};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{LocateWindow, RoughPlanModel, harness_support};
use slint::{ComponentHandle, Model};
use std::path::{Path, PathBuf};

pub(super) fn a_refused_photo_read_ends_the_reading(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let Some(planner) = planner_window(ctx, &ui) else {
        return;
    };
    planner.global::<RoughPlanModel>().invoke_locate_inclusion();
    if !ctx.wait_for("the Locate window opens", STEP_BOUND, || {
        harness_support::locate_window().is_some()
    }) {
        return;
    }
    let Some(locate) = harness_support::locate_window() else {
        ctx.expect(false, "locate-fixture", "the Locate window disappeared");
        return;
    };
    let (Some(small), Some(large), Some(second)) = (
        photo(ctx, "small.png", [40, 30]),
        photo(ctx, "large.png", [4000, 3000]),
        photo(ctx, "second.png", [40, 30]),
    ) else {
        return;
    };

    let fault = harness_support::refuse_next_thread("locate-photo");
    load(&locate, &small);
    let told = ctx.wait_for("the refused photo read is told", STEP_BOUND, || {
        let error = locate.get_error_text();
        error.starts_with("The photo could not be read") && error.contains(CAUSE)
    });
    ctx.expect(
        told && fault.reached(),
        "refused-thread-taken",
        "locate-photo: the refusal was not taken",
    );
    ctx.expect(
        locate.get_status_text().is_empty(),
        "refused-thread-free",
        "the refused photo read left the reading on screen",
    );

    load(&locate, &small);
    if !ctx.wait_for("the next photo read works", STEP_BOUND, || {
        locate.get_status_text().starts_with("Loaded small.png")
    }) {
        return;
    }

    load(&locate, &large);
    load(&locate, &second);
    if !ctx.wait_for("the photo picked last is shown", STEP_BOUND, || {
        file_of_first_view(&locate) == "second.png"
    }) {
        return;
    }
    // The large photo may still be read; its answer must change nothing.
    pump(3000);
    ctx.expect(
        file_of_first_view(&locate) == "second.png",
        "locate-last-pick-stays",
        "a photo picked earlier replaced the one picked last",
    );
    ctx.check_health("photo reads of the Locate window");
}

/// A black photo of `size` pixels in the scenario's scratch folder.
fn photo(ctx: &mut Ctx<'_>, name: &str, size: [u32; 2]) -> Option<PathBuf> {
    let path = ctx.scratch_file(name);
    if let Err(error) = image::RgbImage::new(size[0], size[1]).save(&path) {
        ctx.expect(false, "photo-fixture", format!("Could not write {name}: {error}"));
        return None;
    }
    Some(path)
}

/// Picks `path` for the first view.
fn load(locate: &LocateWindow, path: &Path) {
    harness_support::queue_picker_path(path.to_path_buf());
    locate.invoke_load_photo(0);
}

fn file_of_first_view(locate: &LocateWindow) -> String {
    locate
        .get_slots()
        .row_data(0)
        .map_or_default(|row| row.file.to_string())
}
