//! The Locate window on a scan: photos of a rig, the alignment, the marks, the solve, Accept and
//! Re-Open.

use super::{open_window, wait_open};
use crate::support::{
    Ctx, SecondaryWindow,
    app::{pump, wait_until},
    driving,
    effects::Credit,
};
use pleochroma_cut::{
    LocateWindow, RoughPlanModel, RoughPlannerWindow,
    harness_effects::judges::locate_marks::{
        INSIDE, PHOTO_PX, VIEWS, mark_of, outline_of, record_problem, rig_views,
    },
    harness_routes::control::Control,
    harness_support,
};
use slint::{ComponentHandle, LogicalSize, Model as _};
use std::time::Duration;

/// A cube of 20 mm with its corner at 0 and a shallow dimple in the bottom face.
///
/// The dimple makes the mesh smaller than its hull, so the planner keeps it as a mesh rough,
/// and it changes no outline and lies on no ray to the inclusion.
const DIMPLED_CUBE_OBJ: &str = "\
# cube with a dimple
v 0 0 0
v 20 0 0
v 20 20 0
v 0 20 0
v 0 0 20
v 20 0 20
v 20 20 20
v 0 20 20
v 10 10 1
f 1 4 9
f 4 3 9
f 3 2 9
f 2 1 9
f 5 6 7 8
f 1 2 6 5
f 2 3 7 6
f 3 4 8 7
f 4 1 5 8
";

/// How long a job on a worker may take.
const WORKER: Duration = Duration::from_secs(60);
/// Where the inclusion lies in the scan's frame, whose corner is at 0.
const IN_SCAN: (f64, f64, f64) = (10.8, 9.5, 10.3);

/// Makes `window` tall enough for every control of its columns to be on screen.
fn tall(window: &slint::Window) {
    window.set_size(LogicalSize::new(1260.0, 1600.0));
    pump(200);
}

/// Presses the control `label` of `which`; a finding when it is not there.
fn pressed(ctx: &mut Ctx<'_>, label: &str, which: SecondaryWindow) -> Option<Credit> {
    match driving::press(ctx.app, Control::named(label).in_window(which)) {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(false, "control-missing", why);
            None
        }
    }
}

/// Checks what the press behind `credit` had to do.
fn judged(ctx: &mut Ctx<'_>, credit: Credit, held: bool, check: &str, detail: String) -> bool {
    ctx.expect(held, check, detail);
    credit.judge(held);
    held
}

/// The planner with the dimpled cube imported as its rough.
fn planner_with_scan(ctx: &mut Ctx<'_>) -> Option<RoughPlannerWindow> {
    if let Err(why) = open_window(ctx.app, SecondaryWindow::RoughPlanner) {
        ctx.expect(false, "planner-opens", why);
        return None;
    }
    let planner = harness_support::rough_planner_window()?;
    tall(planner.window());
    let path = ctx.scratch_file("locate-scan.obj");
    if let Err(error) = std::fs::write(&path, DIMPLED_CUBE_OBJ) {
        ctx.expect(false, "locate-scan-fixture", format!("Could not write a mesh: {error}"));
        return None;
    }
    harness_support::queue_picker_path(path);
    let model = planner.global::<RoughPlanModel>();
    model.invoke_import_obj();
    if !ctx.wait_for("the scan is the rough", WORKER, || model.get_locate_possible()) {
        return None;
    }
    pump(300);
    Some(planner)
}

/// Opens the Locate window with the planner's button.
fn locate_window_of(ctx: &mut Ctx<'_>) -> Option<LocateWindow> {
    let button = pressed(
        ctx,
        "Locate Inclusion from Photos...",
        SecondaryWindow::RoughPlanner,
    )?;
    let opened = wait_open(SecondaryWindow::Locate, true, 10);
    let detail = "the planner's button did not open the Locate window".to_owned();
    if !judged(ctx, button, opened, "locate-opens", detail) {
        return None;
    }
    let locate = harness_support::locate_window()?;
    tall(locate.window());
    Some(locate)
}

/// Makes and saves the rig of the photos in the rig window.
fn stored_rig(ctx: &mut Ctx<'_>, locate: &LocateWindow) -> bool {
    let Some(edit) = pressed(ctx, "Edit Rigs...", SecondaryWindow::Locate) else {
        return false;
    };
    let opened = wait_open(SecondaryWindow::Rig, true, 10);
    let detail = "Edit Rigs did not open the Rig window".to_owned();
    if !judged(ctx, edit, opened, "rig-opens", detail) {
        return false;
    }
    let Some(rig) = harness_support::rig_window() else {
        return false;
    };
    tall(rig.window());
    rig.invoke_new_rig();
    pump(200);
    rig.set_gen_scale("1600".into());
    rig.set_gen_width(PHOTO_PX[0].to_string().into());
    rig.set_gen_height(PHOTO_PX[1].to_string().into());
    rig.invoke_fill_layout();
    pump(200);
    rig.set_surround_n_text(rig.get_stone_n_text());
    pump(100);
    let Some(save) = pressed(ctx, "Save Rig", SecondaryWindow::Rig) else {
        return false;
    };
    let stored = wait_until(Duration::from_secs(10), || {
        locate.get_rig_names().row_count() == 1
            && locate.get_rig_index() == 0
            && locate.get_slots().row_count() == 8
    });
    let detail = format!("the Locate window shows: {}", rig.get_error_text());
    judged(ctx, save, stored, "locate-rig-stored", detail)
}

/// Loads a plain gray photo into each marked view.
fn photos_loaded(ctx: &mut Ctx<'_>, locate: &LocateWindow) -> bool {
    let photo = ctx.scratch_file("locate-scan.png");
    let gray = image::RgbImage::from_pixel(PHOTO_PX[0], PHOTO_PX[1], image::Rgb([128, 128, 128]));
    if let Err(error) = gray.save(&photo) {
        ctx.expect(false, "locate-photo-fixture", format!("Could not write a photo: {error}"));
        return false;
    }
    for view in VIEWS {
        harness_support::queue_picker_path(photo.clone());
        locate.invoke_load_photo(i32::try_from(view).unwrap_or(0));
        let loaded = ctx.wait_for("the photo is loaded", WORKER, || {
            locate.get_slots().row_data(view).is_some_and(|slot| slot.loaded)
        });
        if !loaded {
            return false;
        }
    }
    let error = locate.get_error_text();
    ctx.expect(
        error.is_empty(),
        "locate-photo-shown",
        format!("the photos left an error: {error}"),
    )
}

/// Clicks, in each marked view, the fractions that `points_of` gives for it.
fn click_views(locate: &LocateWindow, points_of: impl Fn(usize) -> Vec<[f32; 2]>) {
    for view in VIEWS {
        locate.invoke_select_view(i32::try_from(view).unwrap_or(0));
        pump(100);
        for [x, y] in points_of(view) {
            locate.invoke_canvas_clicked(x, y);
        }
        pump(100);
    }
}

/// Presses `label` while something is missing: the window says `refusal`.
fn refused(ctx: &mut Ctx<'_>, locate: &LocateWindow, label: &str, refusal: &str) -> bool {
    let Some(button) = pressed(ctx, label, SecondaryWindow::Locate) else {
        return false;
    };
    let error = locate.get_error_text();
    let detail = format!("{label} said {error:?}");
    judged(
        ctx,
        button,
        error.starts_with(refusal),
        "locate-refusal",
        detail,
    )
}

/// Refuses Solve and Align first, then outlines the cube and aligns.
fn aligned(ctx: &mut Ctx<'_>, locate: &LocateWindow) -> bool {
    if !refused(
        ctx,
        locate,
        "Solve",
        "Align the mesh to the rig first (step 2).",
    ) || !refused(
        ctx,
        locate,
        "Align Mesh to Rig",
        "Outline the stone in at least two photos first",
    ) {
        return false;
    }
    let Some(outline) = pressed(ctx, "Outline", SecondaryWindow::Locate) else {
        return false;
    };
    let chosen = locate.get_mode_index() == 3;
    let detail = "the pill Outline did not choose the tool".to_owned();
    if !judged(ctx, outline, chosen, "locate-tool-follows", detail) {
        return false;
    }
    let views = rig_views();
    click_views(locate, |view| outline_of(&views[view], 20.0));
    let Some(align) = pressed(ctx, "Align Mesh to Rig", SecondaryWindow::Locate) else {
        return false;
    };
    ctx.wait_for("the alignment lands", WORKER, || {
        !locate.get_busy() && !locate.get_align_text().is_empty()
    });
    let rows = locate.get_align_rows();
    let held = locate.get_error_text().is_empty()
        && rows.row_count() == 4
        && !rows.iter().any(|row| row.warn);
    let detail = format!(
        "{:?}, {} rows, error {:?}",
        locate.get_align_text(),
        rows.row_count(),
        locate.get_error_text()
    );
    let held = judged(ctx, align, held, "locate-aligned", detail);
    ctx.sweep_secondary(SecondaryWindow::Locate, "after the alignment");
    tall(locate.window());
    held
}

/// Marks the point in each view and solves.
fn solved(ctx: &mut Ctx<'_>, locate: &LocateWindow) -> bool {
    let Some(point) = pressed(ctx, "Point", SecondaryWindow::Locate) else {
        return false;
    };
    let chosen = locate.get_mode_index() == 0;
    let detail = "the pill Point did not choose the tool".to_owned();
    if !judged(ctx, point, chosen, "locate-tool-follows", detail) {
        return false;
    }
    let views = rig_views();
    click_views(locate, |view| {
        mark_of(&views[view], INSIDE).into_iter().collect()
    });
    let Some(solve) = pressed(ctx, "Solve", SecondaryWindow::Locate) else {
        return false;
    };
    ctx.wait_for("the solution lands", WORKER, || {
        !locate.get_busy() && locate.get_can_accept()
    });
    let detail = format!("the solve said {:?}", locate.get_error_text());
    judged(ctx, solve, locate.get_can_accept(), "locate-solved", detail)
}

/// Accepts the solution: one record at the right place and one inclusion in the planner.
fn accepted(ctx: &mut Ctx<'_>, locate: &LocateWindow, planner: &RoughPlannerWindow) -> bool {
    let Some(accept) = pressed(ctx, "Accept", SecondaryWindow::Locate) else {
        return false;
    };
    let model = planner.global::<RoughPlanModel>();
    let added = wait_until(WORKER, || {
        locate.get_records().row_count() == 1 && model.get_inclusion_rows().row_count() == 1
    });
    let detail = format!(
        "{} records, {} inclusions, error {:?}",
        locate.get_records().row_count(),
        model.get_inclusion_rows().row_count(),
        locate.get_error_text()
    );
    if !judged(ctx, accept, added, "locate-accepted", detail) {
        return false;
    }
    let row = locate.get_records().row_data(0).unwrap_or_default();
    let (x, y, z) = IN_SCAN;
    let problem = record_problem(&row, glam::DVec3::new(x, y, z));
    ctx.expect(
        problem.is_none(),
        "located-place",
        problem.unwrap_or_default(),
    )
}

/// Clears the mark of the first view and brings it back with Re-Open.
fn reopened(ctx: &mut Ctx<'_>, locate: &LocateWindow) {
    let status = || {
        locate
            .get_slots()
            .row_data(0)
            .map(|slot| slot.status.to_string())
    };
    locate.invoke_select_view(0);
    pump(100);
    let marked = status();
    locate.invoke_clear_view();
    pump(200);
    ctx.expect(
        status() != marked,
        "locate-mark-cleared",
        format!("Clear left the first view at {marked:?}"),
    );
    let Some(reopen) = pressed(ctx, "Re-Open", SecondaryWindow::Locate) else {
        return;
    };
    pump(200);
    let held = status() == marked;
    let detail = format!("the first view reads {:?}, it read {marked:?}", status());
    judged(ctx, reopen, held, "locate-reopened", detail);
}

/// The Locate window from the photos of a scan to an accepted inclusion.
pub(super) fn locate_inclusion_on_a_scan(ctx: &mut Ctx<'_>) {
    let Some(planner) = planner_with_scan(ctx) else {
        return;
    };
    let Some(locate) = locate_window_of(ctx) else {
        return;
    };
    if !stored_rig(ctx, &locate)
        || !photos_loaded(ctx, &locate)
        || !aligned(ctx, &locate)
        || !solved(ctx, &locate)
        || !accepted(ctx, &locate, &planner)
    {
        return;
    }
    reopened(ctx, &locate);
    ctx.sweep_secondary(SecondaryWindow::Locate, "after Re-Open");
    ctx.check_health("Locate on a scan");
}
