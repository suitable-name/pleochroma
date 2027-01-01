//! Scenarios: a tooltip opens over the control it explains, one at a time.
//!
//! Slint shows a tooltip only where a move of the pointer reaches it: a click area declared
//! after it takes the move first. A tooltip is a popup of its own kind outside the window's
//! element tree, so the open ones are counted, not read.

use super::{
    Scenario, dialogs,
    editor::{Card, show_edit_tab, template_design},
    existing_install, keyboard_home::start_locking_lesson,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{
    CommandModel, EditorModel, GuideModel, MainWindow, harness_support::popups::popup_offset,
};
use pleochroma_editor::commands::rules::LOCKED_BY_GUIDE;
use slint::{
    ComponentHandle, LogicalPosition,
    platform::WindowEvent,
    private_unstable_api::re_exports::{WindowInner, WindowKind},
};
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle};

/// Longer than a tooltip waits before it opens.
const DELAY_MS: u64 = 900;

/// Controls of the Design place with a tooltip and a click area of their own: a text field, a
/// switch half, the two parts of the Solve button and a tab.
const CONTROLS: [(&str, AccessibleRole); 5] = [
    ("Search the Library", AccessibleRole::TextInput),
    ("Advanced Interface", AccessibleRole::RadioButton),
    ("Solve", AccessibleRole::Button),
    ("Auto-Solve", AccessibleRole::Button),
    ("History", AccessibleRole::Tab),
];

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_tooltip_opens_over_every_kind_of_control",
            seed: existing_install,
            run: controls,
        },
        Scenario {
            name: "the_places_switch_has_one_tooltip_free_and_locked",
            seed: existing_install,
            run: places,
        },
    ]
}

/// A lesson that locks Cutting Instructions and Files from its first step.
const PLACES_LOCKED: &str = "viewing-live-render";

/// The Files segment of the places switch says what it does, and why not while a lesson locks
/// it, in one tooltip.
fn places(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    // The File menu of the design's command bar is out of the window at this size, so the
    // design is made first.
    ctx.app.set_size(1000, 700);
    let ui = ctx.app.ui().clone_strong();
    pump(300);
    over_files(ctx, "The files attached to this design, and the files you can make from it.");
    if !ctx.expect(
        dialogs::nudge_first_tier(&ui),
        "places-dirty-design",
        "the tier nudge did not change the design before the lesson",
    ) || !start_locking_lesson(ctx, &ui, PLACES_LOCKED) {
        return;
    }
    let guide = ui.global::<GuideModel>();
    let why = ui.global::<CommandModel>().invoke_why_not("view.tab_files".into());
    let places_locked = !guide.invoke_allows_view_tabs();
    if ctx.expect(
        places_locked && why.as_str() == format!("{LOCKED_BY_GUIDE}."),
        "places-lesson-lock",
        format!("the active lesson locks the places: {places_locked}, Files says {why:?}"),
    ) {
        over_files(ctx, why.as_str());
    }
}

/// Rests the pointer on the Files segment: one tooltip, and `said` as its text.
fn over_files(ctx: &mut Ctx<'_>, said: &str) {
    let ui = ctx.app.ui().clone_strong();
    let segment = ctx
        .app
        .main_view()
        .by_label("Files & Downloads")
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::Tab));
    let text = segment.as_ref().and_then(ElementHandle::accessible_description);
    let enabled = segment.as_ref().and_then(ElementHandle::accessible_enabled);
    let expected_enabled = said != format!("{LOCKED_BY_GUIDE}.");
    let shown = segment.map(|element| opened_over(&ui, &element));
    ctx.expect(
        shown == Some(1) && text.as_deref() == Some(said) && enabled == Some(expected_enabled),
        "places-tooltip",
        format!("Files is enabled {enabled:?}, opens {shown:?} tooltips and says {text:?}, expected {said:?}"),
    );
    leave(&ui);
}

/// The number of tooltips that are open in the main window.
fn open(ui: &MainWindow) -> usize {
    WindowInner::from_pub(ui.window())
        .active_popups()
        .iter()
        .filter(|popup| matches!(popup.window_kind, WindowKind::ToolTip))
        .count()
}

/// Rests the pointer on the middle of `element` and counts the tooltips that open.
pub(super) fn opened_over(ui: &MainWindow, element: &ElementHandle) -> usize {
    leave(ui);
    let (at, size) = (element.absolute_position(), element.size());
    let center = (at.x + size.width / 2.0, at.y + size.height / 2.0);
    // An element of an open popup reports its position inside the popup.
    let type_name = element.type_name().unwrap_or_default();
    let id = element.id().unwrap_or_default();
    let (dx, dy) = popup_offset(ui.window(), &type_name, &id, center);
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(center.0 + dx, center.1 + dy),
    });
    pump(DELAY_MS);
    open(ui)
}

/// Takes the pointer out of the window, which closes an open tooltip.
pub(super) fn leave(ui: &MainWindow) {
    ui.window().dispatch_event(WindowEvent::PointerExited);
    pump(100);
}

/// Fails when a control's click area hides its tooltip, when a second tooltip opens with it, or
/// when the tooltip stays after the pointer has left.
fn controls(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    pump(300);
    for (label, role) in CONTROLS {
        let element = ctx
            .app
            .main_view()
            .by_label(label)
            .into_iter()
            .find(|element| element.accessible_role() == Some(role));
        let shown = element.map(|element| opened_over(&ui, &element));
        ctx.expect(
            shown == Some(1),
            "tooltip-over-control",
            format!("{label:?} opens {shown:?} tooltips, not one"),
        );
        leave(&ui);
        ctx.expect(
            open(&ui) == 0,
            "tooltip-closes",
            format!("the tooltip of {label:?} stays when the pointer has left"),
        );
    }
}
