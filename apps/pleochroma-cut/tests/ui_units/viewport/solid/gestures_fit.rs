//! Checks the measured clearance of the Gestures card inside the Design viewport.

use super::{BOTH, SOLID, card_rows, picture, settle};
use pleochroma_cut_ui_units::{
    AccessibleRole, ElementHandle, SolidPreviewModel, SolidViewportUnit, ViewportModel, click,
    exists, find, find_id,
};
use slint::ComponentHandle as _;
use uiprobe::view::geometry::Rect;

const GESTURES: &str = "Gestures";
const CARD: &str = "Mouse gestures";
const TOP_GAP: f32 = 8.0;
const BOTTOM_GAP: f32 = 20.0;
const CUT_SLOT: f32 = 52.0 + 12.0;

fn rect(element: &ElementHandle) -> Rect {
    let point = element.absolute_position();
    let size = element.size();
    Rect::new(point.x, point.y, size.width, size.height)
}

fn resize(ui: &SolidViewportUnit, height: f32) {
    ui.set_view_h(height);
    settle();
}

fn card_rect(ui: &SolidViewportUnit) -> Rect {
    rect(&find(ui, AccessibleRole::Groupbox, CARD))
}

fn check_bounds(ui: &SolidViewportUnit, mode: i32, has_cut: bool) {
    let full = Rect::new(0.0, 0.0, ui.get_view_w(), ui.get_view_h());
    let card = card_rect(ui);
    let floor = full.bottom() - if has_cut { CUT_SLOT } else { 0.0 };
    assert!(!card.is_empty() && full.contains(&card, 0.0), "{card:?} outside {full:?}");
    assert!(card.y >= TOP_GAP && card.bottom() <= floor - BOTTOM_GAP, "{card:?}, floor {floor}");
    let button = rect(&find(ui, AccessibleRole::Button, GESTURES));
    assert!(
        !button.is_empty() && full.contains(&button, 0.0) && button.bottom() <= floor,
        "{button:?}, floor {floor}"
    );

    let expected = if mode == 0 { SOLID } else { BOTH };
    let contents: Vec<_> = expected
        .iter()
        .map(|(key, action)| ((*key).to_owned(), (*action).to_owned()))
        .collect();
    assert_eq!(card_rows(ui), contents);
    let heading = rect(&find(ui, AccessibleRole::Text, "IN THE VIEW"));
    let dismiss = rect(&find(ui, AccessibleRole::Button, "Got It"));
    for part in [heading, dismiss] {
        assert!(!part.is_empty() && card.contains(&part, 0.0), "{part:?} outside {card:?}");
    }
    let element = find(ui, AccessibleRole::Groupbox, CARD);
    for text in element.query_descendants().match_accessible_role(AccessibleRole::Text).find_all() {
        if text.accessible_label().is_some_and(|label| !label.is_empty()) {
            let item = rect(&text);
            assert!(!item.is_empty() && card.contains(&item, 0.0), "{item:?} outside {card:?}");
        }
    }

    if mode == 2 {
        let pill = rect(&find_id(ui, "SolidViewportToolbar::status-pill"));
        assert!(!pill.is_empty() && card.intersect(&pill).is_none(), "{card:?} covers {pill:?}");
        assert!(button.intersect(&pill).is_none(), "{button:?} covers {pill:?}");
    }
    if has_cut {
        let slider = rect(&find(ui, AccessibleRole::Slider, "Cut To"));
        assert!(!slider.is_empty() && card.bottom() <= slider.y && button.bottom() <= slider.y);
    }
}

pub(super) fn check(mode: i32, cut_steps: i32) {
    let ui = picture(mode);
    ui.global::<ViewportModel>().set_figures_folded(true);
    let preview = ui.global::<SolidPreviewModel>();
    preview.set_has_solid(cut_steps > 0);
    preview.set_cut_step_count(cut_steps);
    let has_cut = cut_steps > 0;
    let inset = if has_cut { CUT_SLOT } else { 0.0 };

    resize(&ui, 480.0);
    click(&find(&ui, AccessibleRole::Button, GESTURES));
    let loose_height = card_rect(&ui).h;
    // Leave less room above the button than the measured loose card needs, with
    // room left for the compact card's bottom margin.
    resize(&ui, loose_height + inset + 40.0);
    check_bounds(&ui, mode, has_cut);
    let tight_height = card_rect(&ui).h;
    assert!(tight_height < loose_height, "compact {tight_height}, roomy {loose_height}");

    // The true height cutoff comes from the rendered compact card plus the space
    // it must leave clear above and below, measured before probing visibility.
    let cutoff = (tight_height + TOP_GAP + BOTTOM_GAP + inset).ceil();
    for height in [255.0, cutoff - 1.0, cutoff] {
        resize(&ui, height);
        let should_fit = height >= cutoff;
        let case = format!("mode {mode}, {cut_steps} steps, height {height}, cutoff {cutoff}");
        assert_eq!(exists(&ui, GESTURES), should_fit, "{case}");
        assert_eq!(exists(&ui, CARD), should_fit, "{case}");
        if should_fit {
            check_bounds(&ui, mode, has_cut);
        }
    }
    click(&find(&ui, AccessibleRole::Button, "Got It"));
    settle();
    assert!(!exists(&ui, CARD));
    assert!(exists(&ui, GESTURES));
}
