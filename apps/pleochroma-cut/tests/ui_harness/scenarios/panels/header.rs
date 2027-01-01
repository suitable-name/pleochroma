//! Scenarios: the one-line header of a selected design in the real window.

use super::sized;
use crate::support::{Ctx, app::pump, library_designs};
use pleochroma_cut::{EditorModel, LibraryModel, MainWindow};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The chips of the one-line header, in the order they stand.
const CHIPS: [&str; 6] = [
    "Shape: Round",
    "Gear: 96",
    "Facets: 57",
    "L/W: 1.000",
    "R.I.: 1.76",
    "Material: Sapphire?",
];

/// The app over the seeded library with the list folded and the first design in the header,
/// collapsed to one line by the height of the window. Returns the design's id.
fn selected_design(ctx: &mut Ctx<'_>) -> Option<(MainWindow, i32)> {
    if !ctx.relaunch_with_library(&library_designs()) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let listed = ctx.wait_for(
        "the seeded library lists designs",
        Duration::from_secs(20),
        || library.get_diagram_list().row_count() > 0,
    );
    let first = library.get_diagram_list().row_data(0).filter(|_| listed)?;
    ctx.app.set_size(1600, 800);
    library.invoke_select_diagram(first.id);
    let arrived = ctx.wait_for(
        "the library detail shows its title",
        Duration::from_secs(30),
        || library.get_current_detail().title == first.title,
    );
    if !arrived {
        return None;
    }
    library.set_panel_collapsed(true);
    pump(400);
    Some((ui.clone_strong(), first.id))
}

/// Which of the six chips are drawn at each width of the real window.
pub(super) fn the_one_line_header_drops_its_chips_in_the_window(ctx: &mut Ctx<'_>) {
    let Some((ui, _)) = selected_design(ctx) else {
        return;
    };
    let library = ui.global::<LibraryModel>();
    let mut detail = library.get_current_detail();
    detail.shape = "Round".into();
    detail.gear = "96".into();
    detail.facets = "57".into();
    detail.lw_ratio = "1.000".into();
    detail.ri = "1.76".into();
    detail.material_guess = "Sapphire?".into();
    library.set_current_detail(detail);
    for (width, wanted) in [(1600_u32, 6_usize), (1400, 4), (1050, 1), (990, 0)] {
        ctx.app.set_size(width, 800);
        pump(400);
        let drawn = CHIPS
            .iter()
            .filter(|chip| sized(ctx.app, chip).is_some())
            .count();
        ctx.expect(
            drawn == wanted,
            "one-line-header-chips",
            format!("{drawn} chips at {width} px, expected {wanted}"),
        );
    }
}

/// "Delete This Design" closes the menu and asks in a dialog; Escape keeps the design.
pub(super) fn delete_in_the_header_asks_in_a_dialog(ctx: &mut Ctx<'_>) {
    let Some((ui, id)) = selected_design(ctx) else {
        return;
    };
    for label in ["More Actions", "Delete This Design"] {
        let Some(button) = sized(ctx.app, label) else {
            ctx.expect(false, "header-delete", format!("no {label:?} button"));
            return;
        };
        button.invoke_accessible_default_action();
        pump(400);
    }
    let editor = ui.global::<EditorModel>();
    ctx.wait_for("the delete question opens", Duration::from_secs(15), || {
        editor.get_write_confirm_open()
    });
    ctx.expect(
        editor.get_write_confirm_open() && editor.get_write_confirm_heading() == "Delete Design?",
        "header-delete-asks",
        "no dialog headed \"Delete Design?\" is up",
    );
    ctx.expect(
        !ctx.app.main_view().has("Design Actions Menu"),
        "header-delete-closes-the-menu",
        "the menu is still open beside the question",
    );
    ctx.press("Escape");
    pump(400);
    ctx.expect(
        !editor.get_write_confirm_open()
            && ui
                .global::<LibraryModel>()
                .get_diagram_list()
                .iter()
                .any(|row| row.id == id),
        "header-delete-escape",
        "Escape did not close the question, or the design is no longer listed",
    );
    ctx.check_health("delete from the header");
}
