//! The Rough Color wizard's compare pane: a click arrives with the pane size, four floats,
//! reaches the Rust handler through the compiled callback and centers the zoomed pictures on the
//! point under the pointer. The seeded plan's stored color brings the photos it needs.

use super::{
    super::{Piece, existing_install, rough_color_fit::open_seeded_plan},
    overlays,
};
use crate::support::{self, Ctx, SecondaryWindow, app::pump, effects::Credit};
use pleochroma_cut::{Zoning, harness_support, harness_support::rough_color};
use slint::ComponentHandle;
use std::time::Duration;

pub(super) fn pieces() -> Vec<Piece> {
    vec![
        Piece::new(
            "rough_color_compare_click_centers_the_pictures",
            existing_install,
            compare_click,
        ),
        Piece::new(
            "rough_colour_led_choice_stays",
            existing_install,
            led_choice_stays,
        ),
    ]
}

/// Opens the planner and the wizard from it; `None` after a finding.
fn opened_wizard(ctx: &mut Ctx<'_>) -> Option<pleochroma_cut::RoughColourWindow> {
    if let Err(why) = overlays::open_planner(ctx.app) {
        ctx.expect(false, "compare-click", why);
        return None;
    }
    pump(300);
    if let Some(window) = harness_support::rough_planner_window() {
        window.global::<Zoning>().invoke_open_rough_colour();
    }
    if !ctx.expect(
        overlays::wait_open(SecondaryWindow::RoughColor),
        "compare-click",
        "The wizard did not open.",
    ) {
        return None;
    }
    let window = harness_support::rough_color_window();
    if window.is_none() {
        ctx.expect(false, "compare-click", "The wizard window is missing.");
    }
    window
}

/// The LED kind picked in the list is still picked after a step change.
fn led_choice_stays(ctx: &mut Ctx<'_>) {
    let Some(w) = opened_wizard(ctx) else {
        return;
    };
    let other = i32::from(w.get_led_index() == 0);
    let credit = Credit::callback("RoughColourWindow.led_selected");
    w.invoke_led_selected(other);
    pump(50);
    w.invoke_go_step(0);
    pump(50);
    credit.judge(w.get_led_index() == other);
}

/// The wizard on the seeded saved plan, once the photos of its stored color are on the Compare
/// pane; `None` after a finding.
fn wizard_with_photos(ctx: &mut Ctx<'_>) -> Option<pleochroma_cut::RoughColourWindow> {
    if !ctx.relaunch_with_library_seeded(&support::library_designs(), true) {
        return None;
    }
    let planner = open_seeded_plan(ctx)?;
    pump(200);
    planner.global::<Zoning>().invoke_open_rough_colour();
    if !ctx.expect(
        overlays::wait_open(SecondaryWindow::RoughColor),
        "compare-click",
        "The wizard did not open.",
    ) {
        return None;
    }
    let restored = ctx.wait_for("compare-photos", Duration::from_mins(5), || {
        rough_color::compare_center().is_some_and(|read| close(read, [0.5, 0.5]))
            && rough_color::read().is_some_and(|read| !read.busy)
    });
    restored.then(harness_support::rough_color_window).flatten()
}

/// Whether two centers agree within 0.001.
fn close(read: [f64; 2], expected: [f64; 2]) -> bool {
    (read[0] - expected[0]).abs() < 0.001 && (read[1] - expected[1]).abs() < 0.001
}

/// Records `callback` as covered when `action` leaves the center of the pictures at `expected`
/// and the wizard as it was.
fn leaves_the_wizard(
    ctx: &mut Ctx<'_>,
    callback: &str,
    expected: [f64; 2],
    action: impl FnOnce(),
) {
    let credit = Credit::callback(callback);
    let before = rough_color::read();
    action();
    pump(50);
    let after = rough_color::read();
    let center = rough_color::compare_center();
    let kept = before == after && center.is_some_and(|read| close(read, expected));
    credit.judge(ctx.expect(
        kept,
        "compare-click",
        format!("{callback} changed the wizard: {before:?} to {after:?}, center {center:?}"),
    ));
}

/// A click inside the picture centers the zoomed pictures on that point; one on the padding,
/// outside the pane or in an empty pane changes nothing.
fn compare_click(ctx: &mut Ctx<'_>) {
    let Some(w) = wizard_with_photos(ctx) else {
        return;
    };
    let credit = Credit::callback("RoughColourWindow.compare_clicked");
    let mut centered = true;
    // The pane is 400 x 200, so the 4:3 picture is drawn with 66.7 of padding on each side.
    for ((x, y), (width, height), expected) in [
        ((100.0, 50.0), (400.0, 200.0), [0.125, 0.25]),
        ((10.0, 100.0), (400.0, 200.0), [0.125, 0.25]),
        ((900.0, 900.0), (400.0, 200.0), [0.125, 0.25]),
        ((10.0, 10.0), (0.0, 0.0), [0.125, 0.25]),
        ((200.0, 100.0), (400.0, 200.0), [0.5, 0.5]),
    ] {
        w.invoke_compare_clicked(x, y, width, height);
        pump(50);
        let read = rough_color::compare_center();
        centered &= ctx.expect(
            read.is_some_and(|read| close(read, expected)),
            "compare-click",
            format!(
                "click ({x}, {y}) in {width} x {height}: expected {expected:?}, read {read:?}"
            ),
        );
    }
    credit.judge(centered);
    // There is no conflict with the stored color, so a reload leaves the wizard alone.
    w.invoke_compare_clicked(100.0, 50.0, 400.0, 200.0);
    pump(50);
    let center = [0.125, 0.25];
    leaves_the_wizard(ctx, "RoughColourWindow.reload_stored", center, || {
        w.invoke_reload_stored();
    });
    // No row is selected, nothing is typed, view -1 does not exist and no question is asked.
    leaves_the_wizard(ctx, "RoughColourWindow.param_edited", center, || {
        w.invoke_param_edited(-1, "1".into());
    });
    leaves_the_wizard(ctx, "RoughColourWindow.typed_committed", center, || {
        w.invoke_typed_committed();
    });
    leaves_the_wizard(ctx, "RoughColourWindow.clear_frames", center, || {
        w.invoke_clear_frames(-1, 1);
    });
    leaves_the_wizard(ctx, "RoughColourWindow.question_accepted", center, || {
        w.invoke_question_accepted();
    });
    leaves_the_wizard(ctx, "RoughColourWindow.question_kept", center, || {
        w.invoke_question_kept();
    });
    ctx.expect(
        overlays::wait_open(SecondaryWindow::RoughColor),
        "compare-click",
        "The wizard closed after a compare click.",
    );
}
