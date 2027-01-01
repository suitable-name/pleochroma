//! Scenarios: what lies over the picture of the wired window, measured with the real font.

use super::{
    Scenario,
    dialogs::nudge_first_tier,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    main_window::select_top_tab_model,
};
use crate::support::{
    Ctx, ElementHandle, WindowView,
    app::{pump, wait_until},
    driving,
};
use pleochroma_cut::{
    CommandModel, EditorModel, GuideModel, MainWindow, OpticalModel,
    SolidPreviewModel, VerdictModel, VerdictReasonData, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_diagnostics_panel_ends_above_the_strip_and_the_pill",
            seed: existing_install,
            run: panel_above_the_bottom_row,
        },
        Scenario {
            name: "the_gestures_card_lists_every_gesture_of_the_view",
            seed: existing_install,
            run: gestures_of_every_view,
        },
        Scenario {
            name: "both_design_banners_show_their_whole_message_in_a_narrow_view",
            seed: existing_install,
            run: banners_in_a_narrow_view,
        },
        Scenario {
            name: "the_banners_undo_follows_the_guides_lock",
            seed: existing_install,
            run: banner_undo_under_the_guide,
        },
    ]
}

/// A template design whose solve and verdict have landed, on the Design place.
fn settled_design(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    select_top_tab_model(ctx.app, 0);
    settle(ctx, &ui);
    Some(ui)
}

fn settle(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let verdict = ui.global::<VerdictModel>();
    ctx.wait_for("the solve ends", Duration::from_secs(30), || {
        !editor.get_solve_running()
    });
    pump(400);
    ctx.wait_for("the solve and the verdict come to rest", Duration::from_secs(30), || {
        !editor.get_solve_running() && !verdict.get_busy() && !verdict.get_stale()
    });
    pump(200);
}

/// Shows the vanished-facet notice as the verdict presenter does.
fn raise_notice(ui: &MainWindow) {
    let verdict = ui.global::<VerdictModel>();
    verdict.invoke_problem_banner_dismiss();
    verdict.set_vanish_notice_text(
        "This cut away Pavilion Main and Pavilion Break: all 32 facets.".into(),
    );
    verdict.set_vanish_notice_tier(0);
    verdict.set_vanish_notice_tier_label("Pavilion Main".into());
    verdict.set_vanish_notice_shown(true);
    pump(300);
}

/// Shows the problem banner as the verdict presenter does.
fn raise_problem(ui: &MainWindow) {
    let verdict = ui.global::<VerdictModel>();
    let reason = VerdictReasonData {
        level: 2,
        tier: 0,
        text: "This stone leaks 67 % of its light through the pavilion.".into(),
        ..VerdictReasonData::default()
    };
    verdict.set_vanish_notice_shown(false);
    verdict.set_problem_banner_hidden(false);
    verdict.set_stale(false);
    verdict.set_reasons(ModelRc::new(VecModel::from(vec![reason])));
    verdict.set_level(2);
    pump(300);
}

/// The shown element with the qualified id `id`.
fn by_id(ctx: &Ctx<'_>, id: &str) -> Option<ElementHandle> {
    ctx.app
        .main_view()
        .root
        .query_descendants()
        .match_id(id)
        .find_first()
}

/// The left and the right edge of the picture.
fn picture_sides(ctx: &Ctx<'_>) -> Option<(f32, f32)> {
    ctx.app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("SolidViewportView")
        .find_first()
        .map(|view| {
            let left = view.absolute_position().x;
            (left, left + view.size().width)
        })
}

/// Drags the panel so that the picture is `wanted` px wide.
fn set_picture_width(ctx: &Ctx<'_>, ui: &MainWindow, wanted: f32) -> Option<f32> {
    let width = || picture_sides(ctx).map(|(left, right)| right - left);
    let editor = ui.global::<EditorModel>();
    editor.set_dock_width(editor.get_dock_width() + width()? - wanted);
    pump(400);
    width()
}

/// With the real font both banners wrap in the narrowest view and are one row in a wide one.
fn banners_in_a_narrow_view(ctx: &mut Ctx<'_>) {
    let Some(ui) = settled_design(ctx) else {
        return;
    };
    for (window, wanted) in [(1366_u32, 380.0_f32), (1920, 900.0)] {
        ctx.app.set_size(window, 900);
        pump(400);
        let width = set_picture_width(ctx, &ui, wanted);
        ctx.expect(
            width.is_some_and(|width| (width - wanted).abs() < 2.0),
            "banner-picture-width",
            format!("the picture is {width:?} px wide, not {wanted}"),
        );
        for (name, raise) in [
            ("notice", raise_notice as fn(&MainWindow)),
            ("problem", raise_problem),
        ] {
            raise(&ui);
            let case = format!("{name} in a {wanted} px view");
            let found = (
                by_id(ctx, "DesignBanner::msg"),
                by_id(ctx, "DesignBanner::undo"),
                edges(ctx, "DesignBanner"),
                edges(ctx, "SolidViewportView"),
            );
            let (Some(message), Some(undo), Some(banner), Some(view)) = found else {
                ctx.expect(false, "banner-shown", case);
                continue;
            };
            let (width, height) = (message.size().width, message.size().height);
            if wanted < 600.0 {
                let above = message.absolute_position().y + height;
                let left = message.absolute_position().x;
                let across = picture_sides(ctx)
                    .is_some_and(|sides| left >= sides.0 && left + width <= sides.1 + 0.5);
                ctx.expect(
                    width >= 290.0
                        && height > 20.0
                        && above <= undo.absolute_position().y + 0.5
                        && across
                        && banner.0 >= view.0
                        && banner.1 <= view.1 + 0.5,
                    "banner-wraps",
                    format!("{case}: {width} x {height}, banner {banner:?} in {view:?}"),
                );
            } else {
                ctx.expect(
                    (banner.1 - banner.0 - 44.0).abs() < 0.5,
                    "banner-one-row",
                    format!("{case}: {banner:?}"),
                );
            }
        }
    }
    ctx.check_health("design banners in a narrow view");
}

/// The real guide greys the banner's Undo, and the real design stays as it is until it closes.
fn banner_undo_under_the_guide(ctx: &mut Ctx<'_>) {
    let Some(ui) = settled_design(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let original = harness_support::editor_design_dump();
    if !ctx.expect(nudge_first_tier(&ui), "banner-edit", "no movable tier changed") {
        return;
    }
    if !ctx.wait_for("the nudged angle can be undone", Duration::from_secs(10), || {
        editor.get_can_undo()
    }) {
        return;
    }
    settle(ctx, &ui);
    let edited = harness_support::editor_design_dump();
    let guide = ui.global::<GuideModel>();
    guide.set_open(true);
    pump(300);
    raise_notice(&ui);
    let Some(undo) = by_id(ctx, "DesignBanner::undo") else {
        ctx.expect(false, "banner-undo-shown", "no Undo in the notice");
        return;
    };
    let why = ui.global::<CommandModel>().invoke_why_not("edit.undo".into());
    let said = undo.accessible_description();
    undo.invoke_accessible_default_action();
    pump(400);
    ctx.expect(
        !why.is_empty()
            && said.as_deref() == Some(why.as_str())
            && harness_support::editor_design_dump() == edited,
        "banner-undo-locked",
        format!("the command says {why:?}, the button {said:?}"),
    );

    guide.set_open(false);
    pump(300);
    raise_notice(&ui);
    if let Some(undo) = by_id(ctx, "DesignBanner::undo") {
        undo.invoke_accessible_default_action();
    }
    let undone = wait_until(Duration::from_secs(10), || {
        harness_support::editor_design_dump() == original
    });
    ctx.expect(
        undone,
        "banner-undo-runs",
        "Undo did not restore the original design after the guide closed",
    );
    ctx.check_health("banner Undo under the guide");
}

/// The top and the bottom edge of the shown element of component `name`.
fn edges(ctx: &Ctx<'_>, name: &str) -> Option<(f32, f32)> {
    ctx.app
        .main_view()
        .root
        .query_descendants()
        .match_inherits(name)
        .find_first()
        .filter(|element| element.size().height > 0.0)
        .map(|element| {
            let top = element.absolute_position().y;
            (top, top + element.size().height)
        })
}

const ORBIT: &str = "Drag: Orbit the stone";
const LIGHT: &str = "Right drag: Move the light";
const CTRL_PAN: &str = "Ctrl + drag: Pan";
const MIDDLE_PAN: &str = "Middle drag: Pan";
const SCROLL: &str = "Scroll: Zoom";
const CLICK_FACET: &str = "Click a facet: Select its tier";
const HANDLE: &str = "Drag a handle: Change the facet";

const SOLID: &[&str] = &[ORBIT, CTRL_PAN, MIDDLE_PAN, SCROLL, CLICK_FACET, HANDLE];
const TRACED: &[&str] = &[ORBIT, LIGHT, CTRL_PAN, MIDDLE_PAN, SCROLL, CLICK_FACET];
const BOTH: &[&str] = &[
    ORBIT,
    LIGHT,
    CTRL_PAN,
    MIDDLE_PAN,
    SCROLL,
    CLICK_FACET,
    HANDLE,
];
const DIAGRAM: &[&str] = &[
    "Drag: Pan the picture",
    MIDDLE_PAN,
    SCROLL,
    "Double-click: Enlarge a panel",
    CLICK_FACET,
    HANDLE,
];
const LIBRARY_SOLID: &[&str] = &[ORBIT, CTRL_PAN, MIDDLE_PAN, SCROLL];
const LIBRARY_TRACED: &[&str] = &[ORBIT, LIGHT, CTRL_PAN, MIDDLE_PAN, SCROLL];

/// The open gestures card, after pressing the mouse button when it is closed.
fn gestures_card(ctx: &Ctx<'_>) -> Result<ElementHandle, String> {
    let find = || {
        ctx.app
            .main_view()
            .root
            .query_descendants()
            .match_predicate(|element| {
                element.accessible_label().as_deref() == Some("Mouse gestures")
            })
            .find_first()
    };
    if let Some(card) = find() {
        return Ok(card);
    }
    let credit = driving::press(ctx.app, Control::named("Gestures"))?;
    let card = find();
    credit.judge(card.is_some());
    card.ok_or_else(|| "the press opened no card".to_owned())
}

/// The rows of the card from the top, each as "key: meaning".
fn card_rows(card: &ElementHandle) -> Vec<String> {
    let labeled = |wanted: &'static str| {
        card.query_descendants()
            .match_predicate(move |element| element.accessible_label().as_deref() == Some(wanted))
            .find_first()
            .map(|element| element.absolute_position().y)
    };
    let (Some(top), Some(bottom)) = (labeled("IN THE VIEW"), labeled("Got It")) else {
        return Vec::new();
    };
    let mut texts: Vec<(f32, f32, String)> = card
        .query_descendants()
        .match_accessible_role(AccessibleRole::Text)
        .find_all()
        .iter()
        .filter_map(|text| {
            let place = text.absolute_position();
            let middle = (place.y + text.size().height / 2.0).round();
            let label = text.accessible_label()?.to_string();
            // The line under the rows is not one of them.
            let row = place.y > top && middle < bottom && !label.starts_with("Alt+drag");
            row.then_some((middle, place.x, label))
        })
        .collect();
    texts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    texts
        .chunks(2)
        .map(|pair| {
            let words: Vec<&str> = pair.iter().map(|text| text.2.as_str()).collect();
            words.join(": ")
        })
        .collect()
}

/// The card lists the gestures of each picture and is as tall as its size says.
fn gestures_of_every_view(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_diagnostics(ctx) else {
        return;
    };
    ui.global::<OpticalModel>().set_panel_open(false);
    ui.global::<OpticalModel>().set_enabled(false);
    let viewport = ui.global::<ViewportModel>();
    viewport.set_gestures_seen(true);
    viewport.set_figures_folded(true);
    ctx.app.set_size(1366, 1000);
    let pictures = [
        (0, 1, SOLID),
        (1, 1, TRACED),
        (4, 1, TRACED),
        (2, 1, BOTH),
        (5, 1, BOTH),
        (3, 1, DIAGRAM),
        (0, 2, LIBRARY_SOLID),
        (1, 2, LIBRARY_TRACED),
    ];
    for (mode, owner, expected) in pictures {
        viewport.set_view_owner(owner);
        ui.global::<SolidPreviewModel>().set_view_mode(mode);
        pump(400);
        let case = format!("view mode {mode}, owner {owner}");
        let card = match gestures_card(ctx) {
            Ok(card) => card,
            Err(why) => {
                ctx.expect(false, "gestures-card-open", format!("{case}: {why}"));
                continue;
            }
        };
        let rows = card_rows(&card);
        ctx.expect(
            rows == expected,
            "gestures-card-rows",
            format!("{case}: {rows:?}"),
        );
        expect_card_content_fits(ctx, &card, mode != 3, &case);
    }
    viewport.set_view_owner(1);
    ui.global::<SolidPreviewModel>().set_view_mode(2);
    gestures_card_in_every_height(ctx);
    ctx.check_health("gestures card over the picture");
}

/// The heading, rows, optional note and button fit between the card's matching pads.
fn expect_card_content_fits(ctx: &mut Ctx<'_>, card: &ElementHandle, has_note: bool, case: &str) {
    const NOTE: &str = "Alt+drag or Ctrl+Shift+drag: turn the stone freely on the tray";
    let labelled = |wanted: &'static str| {
        card.query_descendants()
            .match_predicate(move |element| element.accessible_label().as_deref() == Some(wanted))
            .find_first()
    };
    let (Some(heading), Some(done)) = (labelled("IN THE VIEW"), labelled("Got It")) else {
        ctx.expect(false, "gestures-card-height", format!("{case}: no heading or close button"));
        return;
    };
    let (card_top, card_bottom) = vertical_edges(card);
    let (heading_top, heading_bottom) = vertical_edges(&heading);
    let (button_top, button_bottom) = vertical_edges(&done);
    let padding = heading_top - card_top;
    let end_padding = card_bottom - button_bottom;
    let fits = card.query_descendants().match_accessible_role(AccessibleRole::Text).find_all()
        .into_iter().all(|text| {
            let (top, bottom) = vertical_edges(&text);
            top >= heading_top - 0.5 && bottom <= button_bottom + 0.5
        });
    let note = labelled(NOTE);
    let note_fits = note.as_ref().is_none_or(|note| {
        let (top, bottom) = vertical_edges(note);
        top >= heading_bottom && bottom < button_top && bottom > top
    });
    ctx.expect(
        fits && note_fits && note.is_some() == has_note
            && ((padding - 8.0).abs() <= 0.5 || (padding - 12.0).abs() <= 0.5)
            && (padding - end_padding).abs() <= 0.5,
        "gestures-card-height",
        format!("{case}: top padding {padding}, bottom padding {end_padding}, note fits {note_fits}"),
    );
}

fn vertical_edges(element: &ElementHandle) -> (f32, f32) {
    let top = element.absolute_position().y;
    (top, top + element.size().height)
}

/// The card stays inside the view at each height from 330 to 700 px that shows the button.
fn gestures_card_in_every_height(ctx: &mut Ctx<'_>) {
    pump(400);
    let Some((top, bottom)) = edges(ctx, "SolidViewportView") else {
        ctx.expect(false, "gestures-card-view", "no picture");
        return;
    };
    // What the window has around the picture, in whole pixels.
    let around: u32 = format!("{:.0}", 1000.0 - (bottom - top))
        .parse()
        .unwrap_or(0);
    let mut shown = 0_u32;
    for height in (330_u16..=700).step_by(40) {
        ctx.app.set_size(1366, around + u32::from(height));
        pump(400);
        let card = match gestures_card(ctx) {
            Ok(card) => card,
            Err(why) => {
                // A low view has no button; one that is there has to open the card.
                if ctx.app.main_view().has("Gestures") {
                    ctx.expect(false, "gestures-card-open", format!("{height}: {why}"));
                }
                continue;
            }
        };
        shown += 1;
        let Some((view_top, view_bottom)) = edges(ctx, "SolidViewportView") else {
            continue;
        };
        let card_top = card.absolute_position().y;
        let card_bottom = card_top + card.size().height;
        ctx.expect(
            card_top + 0.5 >= view_top && card_bottom <= view_bottom + 0.5,
            "gestures-card-inside-the-view",
            format!("{height}: {card_top}..{card_bottom} in {view_top}..{view_bottom}"),
        );
    }
    ctx.expect(
        shown > 0,
        "gestures-card-in-a-tall-view",
        "no height showed the card",
    );
}

/// A design from a template with the diagnostics switched on and their panel open.
fn open_diagnostics(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    ctx.wait_for("the first solve ends", Duration::from_secs(30), || {
        !ui.global::<EditorModel>().get_solve_running()
    });
    select_top_tab_model(ctx.app, 0);
    let optical = ui.global::<OpticalModel>();
    optical.set_enabled(true);
    optical.set_panel_open(true);
    Some(ui)
}

/// The observed element bounds and visible clipping in main-window coordinates.
pub(super) fn diagnostic_geometry(view: &WindowView) -> String {
    let controls = [
        ("viewport", Control::component("SolidViewportView")),
        ("toolbar", Control::component("SolidViewportToolbar")),
        (
            "toolbar modes",
            Control::element("SolidViewportToolbar::modes"),
        ),
        (
            "bottom row",
            Control::element("SolidViewportToolbar::right-group"),
        ),
        ("panel", Control::component("OpticalPanel")),
        ("scroller", Control::element("OpticalPanel::controls-scroll")),
        (
            "first checkbox",
            Control::named("Enable Optical Diagnostics")
                .role(AccessibleRole::Checkbox)
                .inside_component("OpticalPanel"),
        ),
        ("strip", Control::component("OpticalStrip")),
        (
            "toolbar pill",
            Control::element("SolidViewportToolbar::status-pill"),
        ),
        ("status pills", Control::component("StatusPill")),
    ];
    let mut facts = vec![format!("actual window {:?}", view.size)];
    facts.extend(controls.into_iter().map(|(name, control)| {
        let bounds: Vec<_> = control
            .find_all(view)
            .iter()
            .map(|handle| {
                let spot = view.spot(handle);
                (spot.rect(), spot.visible_rect())
            })
            .collect();
        format!("{name} (bounds, visible) {bounds:?}")
    }));
    facts.join(", ")
}

/// The panel ends above the legend strip and the status pill at each size, and the strip shows
/// in a tall window and once the panel is closed.
fn panel_above_the_bottom_row(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_diagnostics(ctx) else {
        return;
    };
    for (width, height, mode) in [(1366, 768, 2), (1366, 1000, 2), (1100, 480, 1)] {
        ctx.app.set_size(width, height);
        ui.global::<SolidPreviewModel>().set_view_mode(mode);
        pump(400);
        let geometry = diagnostic_geometry(&ctx.app.main_view());
        let case = format!("{width} x {height}, view mode {mode}. {geometry}");
        let Some((_, bottom)) = edges(ctx, "OpticalPanel") else {
            ctx.expect(false, "diagnostics-panel-open", format!("{case}: no panel"));
            continue;
        };
        let strip = edges(ctx, "OpticalStrip");
        let pill = edges(ctx, "StatusPill");
        ctx.expect(
            strip.is_none_or(|(top, _)| bottom <= top + 0.5),
            "diagnostics-panel-above-the-strip",
            format!("{case}: the panel ends at {bottom}, the strip is at {strip:?}"),
        );
        ctx.expect(
            pill.is_some_and(|(top, _)| bottom <= top + 0.5),
            "diagnostics-panel-above-the-pill",
            format!("{case}: the panel ends at {bottom}, the pill is at {pill:?}"),
        );
        if height == 1000 {
            ctx.expect(
                strip.is_some(),
                "diagnostics-strip-in-a-tall-window",
                format!("{case}: no legend strip"),
            );
        }
    }
    ui.global::<OpticalModel>().set_panel_open(false);
    pump(300);
    ctx.expect(
        edges(ctx, "OpticalStrip").is_some(),
        "diagnostics-strip-without-the-panel",
        format!(
            "the legend strip did not come back after the panel closed. {}",
            diagnostic_geometry(&ctx.app.main_view()),
        ),
    );
    ctx.check_health("diagnostics panel over the picture");
}
