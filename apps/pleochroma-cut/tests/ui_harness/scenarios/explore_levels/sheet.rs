//! A real index list on the page of a path, in the pop-out window at its smallest and in a wide
//! one, with the real font, which wraps.

use super::{Scenario, existing_install, open_in_window, open_staged, pop_out};
use crate::support::{Ctx, ElementHandle, SecondaryWindow, WindowView, app::pump, driving};
use pleochroma_cut::{PathsModel, PathsSheetRow, PathsWindow, harness_routes::control::Control};
use slint::{ComponentHandle, LogicalSize, ModelRc, VecModel};
use uiprobe::{AccessibleRole, view::geometry::Rect};

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "every_index_of_a_changed_tier_is_on_screen",
        seed: existing_install,
        run: every_index_is_on_screen,
    }]
}

/// Sixteen indices as the page gets them, with a break point after each hyphen.
fn indices(angle: &str) -> String {
    // Three digits each, so that the list is wider than the narrowest window in any font.
    let list: Vec<String> = (0..16).map(|step| (100 + step * 6).to_string()).collect();
    format!("{angle}\u{b0} {}", list.join("-\u{200b}"))
}

fn rect(element: &ElementHandle) -> Rect {
    let at = element.absolute_position();
    let size = element.size();
    Rect::new(at.x, at.y, size.width, size.height)
}

fn sheet_lines(window: &PathsWindow, label: &str) -> Option<(Rect, [Rect; 3])> {
    let view = WindowView::of("PathsWindow", window);
    let body = view.root.query_descendants().match_id("PathDetail::body").find_first()?;
    let row = Control::named(label)
        .role(AccessibleRole::Text)
        .inside_component("PathDetail")
        .find_all(&view)
        .into_iter()
        .next()?;
    let notes: Vec<_> = row
        .query_descendants()
        .match_id("WrapNote::note_text")
        .find_all()
        .into_iter()
        .map(|note| rect(&note))
        .collect();
    Some((rect(&body), notes.try_into().ok()?))
}

fn check_width(ctx: &mut Ctx<'_>, window: &PathsWindow, label: &str, width: f32, wraps: bool) {
    window.window().set_size(LogicalSize::new(width, 480.0));
    pump(300);
    let row = Control::named(label)
        .role(AccessibleRole::Text)
        .inside_component("PathDetail")
        .in_window(SecondaryWindow::Paths);
    if let Err(why) = driving::scroll_to(ctx.app, "PathDetail", row) {
        ctx.expect(false, "sheet-row-visible", format!("at {width}: {why}"));
        return;
    }
    let view = WindowView::of("PathsWindow", window);
    let bounds = Rect::new(0.0, 0.0, view.size.0, view.size.1);
    let measured = sheet_lines(window, label);
    ctx.expect(
        (view.size.0 - width).abs() <= 0.5
            && measured.is_some_and(|(body, lines)| {
                lines.into_iter().all(|line| {
                    !line.is_empty()
                        && (line.h > 20.0) == wraps
                        && body.contains(&line, 0.5)
                        && bounds.contains(&line, 0.5)
                })
            }),
        "sheet-row-wraps",
        format!("requested {width}, window {bounds:?}, body and From/To/Meets lines {measured:?}"),
    );
}

fn every_index_is_on_screen(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let Some(window) = pop_out(ctx, &ui) else {
        return;
    };
    // Finish the real page measurement before supplying the deliberately long row, so a worker
    // cannot overwrite this fixture with the shorter sheet it measured for the staged card.
    if !open_in_window(ctx, &window) {
        return;
    }
    let model = window.global::<PathsModel>();
    let (from, to) = (indices("41.00"), indices("42.00"));
    let meets = "Meet P1, P2, P3 and the girdle at the corner of the main facet";
    let label = format!("Changed tier P4 Pavilion Main: {from} to {to}. {meets}");
    model.set_detail_figures_open(false);
    model.set_detail_regions_open(false);
    model.set_detail_maps_open(false);
    model.set_detail_sheet_open(true);
    model.set_detail_sheet(ModelRc::new(VecModel::from(vec![PathsSheetRow {
        tag: "Changed".into(),
        order: 4,
        code: "P4".into(),
        name: "Pavilion Main".into(),
        from: from.into(),
        to: to.into(),
        meets: meets.into(),
    }])));

    // The pop-out window's minimum is one 340 px card and 38 px of gallery chrome.
    check_width(ctx, &window, &label, 378.0, true);
    check_width(ctx, &window, &label, 1100.0, false);
    ctx.check_health("Paths sheet rows at two widths");
}
