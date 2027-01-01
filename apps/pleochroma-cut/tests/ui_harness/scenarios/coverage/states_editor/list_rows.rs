//! The states of the library list's rows: the hover menu and the tag chips.

use super::super::{
    overlay_states::{Base, Scope, State, state, field, press_until, shows, to_mark},
    overlays,
    states_reach::library_list_open,
};
use super::DENY_KEBAB;
use crate::support::{HarnessApp, app::pump, reach};
use pleochroma_cut::{LibraryModel, harness_routes::control::Control};
use slint::{ComponentHandle, Model, platform::WindowEvent};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// Moves the pointer to the middle of the first library list row, so the row's hover-only
/// controls show, and returns that row's title. The list is unfolded first: at the passes'
/// 1366 px width the window folds the library onto its rail, and the rail has no rows.
///
/// # Errors
///
/// The library lists no design, or the pointer did not show the row's button.
fn hover_first_row(app: &HarnessApp) -> Result<String, String> {
    library_list_open(app)?;
    let library = app.ui().global::<LibraryModel>();
    let first = library
        .get_diagram_list()
        .row_data(0)
        .ok_or("the library lists no design")?;
    let title = first.title.to_string();
    // The selected row shows its "more actions" button without a pointer (the keyboard path);
    // the hover below is only the fallback.
    if library.get_selected_entry_id() != first.id {
        library.invoke_select_diagram(first.id);
        pump(300);
    }
    let button = format!("More Actions for {title}");
    if app.main_view().has(&button) {
        return Ok(title);
    }
    // The row is looked up inside the list (another list-item of the same title would take the
    // pointer elsewhere) and located by its element's window position.
    let view = overlays::find_scope(app, "DiagramListView").unwrap_or_else(|| app.main_view());
    let row = view
        .controls()
        .into_iter()
        .find(|c| c.role == AccessibleRole::ListItem && c.label.starts_with(&title))
        .ok_or_else(|| format!("the list shows no row {title:?}"))?;
    let origin = row.handle.absolute_position();
    let size = row.handle.size();
    let window = app.ui().window();
    // The pointer leaves the window first (so no earlier hover or a tooltip's popup state is
    // left over), then visits points of the row, each reached by two moves a pixel apart (a
    // `TouchArea` sets `has-hover` on any move inside it; the second move covers a first one
    // that only registered the pointer), with mock time advancing so the `if` that shows the
    // button is instantiated.
    window.dispatch_event(WindowEvent::PointerExited);
    pump(50);
    let points = [
        (size.width * 0.5, size.height * 0.5),
        (size.width * 0.9, 12.0),
        (size.width * 0.5, 8.0),
        (size.width * 0.25, size.height * 0.75),
    ];
    for (x, y) in points {
        for step in [0.0, 1.0] {
            let at = slint::LogicalPosition::new(origin.x + x + step, origin.y + y);
            window.dispatch_event(WindowEvent::PointerMoved { position: at });
            pump(120);
        }
        if app.main_view().has(&button) {
            return Ok(title);
        }
    }
    Err(format!(
        "library row {title:?}: the pointer at ({}, {}) size ({}, {}) did not show {button:?}; window {:?}, covering the row's middle: {:?}",
        origin.x,
        origin.y,
        size.width,
        size.height,
        window.size().to_logical(window.scale_factor()),
        elements_at(
            &app.main_view().root,
            size.width.mul_add(0.5, origin.x),
            size.height.mul_add(0.5, origin.y)
        )
    ))
}

/// The elements of `root` whose rectangle holds the point `(x, y)` and that can take the pointer
/// or hold a popup (type name `#id`), front-most last: what a failed hover reports, so the next
/// run names whatever sits over the row.
fn elements_at(root: &uiprobe::ElementHandle, x: f32, y: f32) -> Vec<String> {
    let mut found = Vec::new();
    let _: Option<()> = root.visit_descendants(|element| {
        let p = element.absolute_position();
        let s = element.size();
        let inside = x >= p.x && y >= p.y && x <= p.x + s.width && y <= p.y + s.height;
        let name = element.type_name().map_or_default(|n| n.to_string());
        let takes_pointer = [
            "TouchArea",
            "FocusScope",
            "PopupWindow",
            "Flickable",
            "Menu",
        ]
        .iter()
        .any(|kind| name.contains(kind))
            || element
                .bases()
                .is_some_and(|mut bases| bases.any(|b| b.contains("TouchArea")));
        if inside && takes_pointer && s.width > 0.0 && s.height > 0.0 {
            let id = element.id().map_or_default(|i| i.to_string());
            found.push(format!("{name} #{id} {}x{}", s.width, s.height));
        }
        std::ops::ControlFlow::Continue(())
    });
    found.truncate(25);
    found
}

/// Hovers the first row and presses its "more actions" button; `mark` is in the menu that opens.
fn row_menu(a: &HarnessApp, mark: Control<'_>) -> Result<(), String> {
    let title = hover_first_row(a)?;
    let button = format!("More Actions for {title}");
    press_until(a, Control::named(&button), "the row menu is open", || {
        shows(a, mark)
    })
}

/// The row menu's "Add Tag" after the first row has a tag, so the chips and the New Tag field
/// show.
fn tag_chips(a: &HarnessApp) -> Result<(), String> {
    let library = a.ui().global::<LibraryModel>();
    let row = library
        .get_diagram_list()
        .row_data(0)
        .ok_or("the library lists no design")?;
    library.invoke_add_tag_to_entry(row.id, "harness".into());
    reach("the tag is on the row", Duration::from_secs(8), || {
        library
            .get_diagram_list()
            .row_data(0)
            .is_some_and(|row| row.tags.row_count() > 0)
    })?;
    pump(300);
    let add = Control::named("Add Tag");
    row_menu(a, add)?;
    press_until(a, add, "the New Tag field is open", || {
        shows(a, field("New Tag"))
    })
}

/// The hover-only controls of a library list row: the "more actions" button and its menu, then the
/// tag chips and the New Tag field (reached through the menu's Add Tag).
pub(super) fn list_row_states() -> Vec<State> {
    let scope = Scope::Component("DiagramListView");
    vec![
        state(
            "Library row, more-actions menu",
            Base::Library,
            // The menu is a popup, so no component's scope holds it.
            Scope::Popup("DesignActionsMenuPopup"),
            DENY_KEBAB,
            |a| {
                let compute = Control::named("Compute Tilt Curves");
                to_mark(a, compute, |a| row_menu(a, compute))
            },
        ),
        state(
            "Library row, tag chips and the New Tag field",
            Base::Library,
            scope,
            DENY_KEBAB,
            |a| to_mark(a, field("New Tag"), tag_chips),
        ),
    ]
}
