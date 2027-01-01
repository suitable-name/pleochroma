//! The command palette: a chosen command runs after the palette has closed, once, and only
//! while it may still run.

use pleochroma_web::{
    AppModel, CommandPaletteModel, GuideModel, TierTableModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, Model};

use crate::designs::{center_points, open};

/// `AppModel.view-tab` of the Diagram tab (Alt+3).
const DIAGRAM: i32 = 2;

/// The toast of a locked "Duplicate Selected Tier".
const LOCKED: &str = "Duplicate Selected Tier is not available right now. Locked by the guide.";

fn tiers(page: &Page) -> usize {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.design.tiers.len()
}

fn palette_open(page: &Page) -> bool {
    page.ui().global::<CommandPaletteModel>().get_open()
}

/// The title and the refusal of the highlighted row.
fn highlighted(page: &Page) -> (String, String) {
    let model = page.ui().global::<CommandPaletteModel>();
    let at = usize::try_from(model.get_selected()).expect("a row is highlighted");
    let row = model.get_rows().row_data(at).expect("the row is listed");
    (row.title.to_string(), row.reason.to_string())
}

/// Opens the design, picks the first pavilion tier and opens the palette with `query`.
fn search(page: &Page, query: &str) {
    page.ui().global::<TierTableModel>().invoke_select_tier(1);
    page.settle();
    page.press("Ctrl+K");
    page.type_text(query);
}

/// A lesson on the open design whose first step leaves only Undo and Redo open.
fn start_locking_lesson(page: &Page) {
    page.ui()
        .global::<GuideModel>()
        .invoke_start_guide("app-help-viewer".into());
    page.settle();
    assert!(page.ui().global::<GuideModel>().get_open());
    assert!(!page.ui().global::<GuideModel>().invoke_allows_tier_table());
}

fn said_locked(page: &Page) -> bool {
    page.toasts().iter().any(|toast| toast.message == LOCKED)
}

/// Fails when the chosen command runs inside the palette's own handlers, never runs,
/// or runs another action (Diagram and Solid swapped).
#[test]
fn the_diagram_tab_is_shown_after_the_palette_closed() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        assert_ne!(page.ui().global::<AppModel>().get_view_tab(), DIAGRAM);

        page.press("Ctrl+K");
        page.type_text("diag");
        assert_eq!(highlighted(page).0, "Diagram Tab");
        page.press("Return");
        assert!(!palette_open(page));
        assert_ne!(page.ui().global::<AppModel>().get_view_tab(), DIAGRAM);

        page.wait_ms(50);
        assert_eq!(page.ui().global::<AppModel>().get_view_tab(), DIAGRAM);
    });
}

/// The passing control: fails when an allowed command is delivered twice or not at
/// all.
#[test]
fn an_allowed_command_is_delivered_once() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        search(page, "duplicate");
        assert_eq!(highlighted(page).0, "Duplicate Selected Tier");
        page.press("Return");
        assert_eq!(tiers(page), 5);

        page.wait_ms(50);
        assert_eq!(tiers(page), 6);
        page.wait_ms(500);
        assert_eq!(tiers(page), 6);
        assert!(!said_locked(page));
    });
}

/// Fails when a command whose permission is withdrawn while it waits still edits the
/// design (the second availability check removed).
#[test]
fn a_command_locked_while_it_waits_does_not_run() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        search(page, "duplicate");
        page.press("Return");
        assert!(!palette_open(page));
        start_locking_lesson(page);

        page.wait_ms(50);
        assert_eq!(tiers(page), 5);
        assert!(!page.ui().global::<AppModel>().get_can_undo());
        assert!(said_locked(page), "{:?}", page.toasts());
    });
}

/// Fails when a click on a locked row closes the palette or edits the design.
#[test]
fn a_click_on_a_locked_command_keeps_the_palette_open() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        start_locking_lesson(page);
        search(page, "duplicate");
        assert!(page.lesson_events().contains(&"palette_opened".to_owned()));
        assert_eq!(highlighted(page).1, "Locked by the guide");

        page.click("Duplicate Selected Tier. Not available: Locked by the guide");
        page.wait_ms(50);
        assert!(palette_open(page));
        assert_eq!(tiers(page), 5);
        assert!(said_locked(page), "{:?}", page.toasts());
    });
}
