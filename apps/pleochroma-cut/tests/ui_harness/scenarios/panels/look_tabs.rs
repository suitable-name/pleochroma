//! The end of each look tab of the side panel, with the real font, which wraps the notes.

use super::super::{
    editor::{Card, show_edit_tab, template_design},
    main_window::select_top_tab_model,
};
use crate::support::{Ctx, app::pump, library_designs};
use pleochroma_cut::{
    EditorModel, LibraryModel, MainWindow, ParametersModel, PreferencesModel, SettingsModel,
    ViewportModel,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle};

/// The least window height.
const LEAST_HEIGHT: u32 = 480;

/// Whether the rectangle of `outer` holds the one of `inner`.
fn holds(outer: &ElementHandle, inner: &ElementHandle) -> bool {
    let (a, b) = (outer.absolute_position(), inner.absolute_position());
    let (s, t) = (outer.size(), inner.size());
    a.x <= b.x + 0.5
        && a.y <= b.y + 0.5
        && a.x + s.width + 0.5 >= b.x + t.width
        && a.y + s.height + 0.5 >= b.y + t.height
}

/// Whether two texts cover common ground: a row that starts inside the text above it.
fn collide(first: &ElementHandle, second: &ElementHandle) -> bool {
    let (a, b) = (first.absolute_position(), second.absolute_position());
    let (s, t) = (first.size(), second.size());
    a.x + 1.0 < b.x + t.width
        && b.x + 1.0 < a.x + s.width
        && a.y + 1.0 < b.y + t.height
        && b.y + 1.0 < a.y + s.height
        && !holds(first, second)
        && !holds(second, first)
}

/// Mounts the tab `panel` of the side panel, opens the cards of the Render tab, scrolls to the
/// end and checks the tab `name`.
fn check_tab(ctx: &mut Ctx<'_>, ui: &MainWindow, panel: i32, name: &str) {
    let model = ui.global::<ParametersModel>();
    model.invoke_show_panel(0);
    pump(100);
    model.invoke_show_panel(panel);
    pump(300);
    if panel == 3
        && let Some(header) = ctx
            .app
            .main_view()
            .by_label("Compute")
            .into_iter()
            .find(|e| e.accessible_role() == Some(AccessibleRole::Button))
    {
        header.invoke_accessible_default_action();
        pump(300);
    }
    let area = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("ParametersPanel")
        .find_first()
        .and_then(|shown| {
            shown
                .query_descendants()
                .match_inherits("ScrollView")
                .find_all()
                .into_iter()
                .max_by(|a, b| a.size().height.total_cmp(&b.size().height))
        });
    let Some(area) = area else {
        ctx.expect(false, "scroll-area", format!("{name}: the panel does not scroll"));
        return;
    };
    area.scroll(0.0, -10_000.0);
    pump(400);
    let Some(tab) = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits(name)
        .find_first()
    else {
        ctx.expect(false, "tab", format!("{name} is not on screen"));
        return;
    };
    let parts: Vec<ElementHandle> = tab
        .query_descendants()
        .find_all()
        .into_iter()
        .filter(|e| e.size().width > 0.0 && e.size().height > 0.0)
        .collect();
    let lowest = parts
        .iter()
        .map(|e| e.absolute_position().y + e.size().height)
        .fold(f32::MIN, f32::max);
    let room = area.absolute_position().y + area.size().height - lowest;
    ctx.expect(
        (8.0..=24.0).contains(&room),
        "end-of-tab",
        format!("{name}: {room} px after the last row"),
    );
    let texts: Vec<&ElementHandle> = parts
        .iter()
        .filter(|e| e.accessible_role() == Some(AccessibleRole::Text))
        .collect();
    for (index, first) in texts.iter().enumerate() {
        for second in &texts[index + 1..] {
            ctx.expect(
                !collide(first, second),
                "row-inside-a-text",
                format!(
                    "{name}: {:?} and {:?} overlap",
                    first.accessible_label(),
                    second.accessible_label()
                ),
            );
        }
    }
}

/// The three look tabs end just after their last row, also with a library design.
pub(super) fn each_look_tab_ends_where_its_content_ends(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ctx.wait_for("the first solve ends", Duration::from_secs(30), || {
        !ui.global::<EditorModel>().get_solve_running()
    });
    select_top_tab_model(ctx.app, 0);
    ctx.app.set_size(1100, LEAST_HEIGHT);
    ui.global::<PreferencesModel>().set_simple_mode(false);
    ui.global::<ParametersModel>().set_stone_folds(15);
    ui.global::<SettingsModel>().set_surface_glare_pct(50.0);
    pump(300);
    check_tab(ctx, &ui, 1, "StoneTab");
    check_tab(ctx, &ui, 2, "LightingTab");
    check_tab(ctx, &ui, 3, "RenderOutputTab");

    let library = ui.global::<LibraryModel>();
    let listed = ctx.wait_for(
        "the seeded library lists designs",
        Duration::from_secs(20),
        || library.get_diagram_list().row_count() > 0,
    );
    let Some(first) = library.get_diagram_list().row_data(0).filter(|_| listed) else {
        return;
    };
    library.invoke_select_diagram(first.id);
    let viewport = ui.global::<ViewportModel>();
    if !ctx.wait_for(
        "the library design is on the viewport",
        Duration::from_secs(30),
        || !viewport.get_shows_editor_design(),
    ) {
        return;
    }
    check_tab(ctx, &ui, 1, "StoneTab");
    ctx.check_health("the end of the look tabs");
}
