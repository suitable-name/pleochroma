//! Scenarios: Escape in the wired window goes back one step at a time, wherever the keyboard is
//! on the Design place.

use super::{
    Scenario, editor::solved_template, existing_install, meet_pick::prepare_tier,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    driving, library_designs,
};
use pleochroma_cut::{
    EditorModel, KeyboardModel, LibraryModel, MainWindow, ManipulateModel, SolidPreviewModel,
    TierDraft, ViewportModel, harness_support,
};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "escape_ends_one_thing_at_a_time_wherever_the_keyboard_is",
            seed: existing_install,
            run: one_thing_at_a_time,
        },
        Scenario {
            name: "the_figures_popover_closes_before_slice_ends",
            seed: existing_install,
            run: popover_before_slice,
        },
        Scenario {
            name: "escape_in_an_idle_picture_reaches_the_window",
            seed: existing_install,
            run: idle_picture,
        },
        Scenario {
            name: "escape_over_a_library_design_keeps_the_editors_selection",
            seed: existing_install,
            run: library_design,
        },
    ]
}

/// Where the keyboard is for a row of the journey.
#[derive(Clone, Copy, Debug)]
enum Place {
    Picture,
    TierTable,
    BaseScope,
}

fn escape(ui: &MainWindow) {
    driving::stroke(ui.window(), Key::Escape);
    pump(200);
}

fn click_at(ui: &MainWindow, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        ui.window().dispatch_event(event);
    }
    pump(600);
}

/// Gives the keyboard to `place`. The clicks may change the selection, so the caller sets it
/// afterwards.
fn focus(ctx: &mut Ctx<'_>, ui: &MainWindow, place: Place) -> bool {
    let found = match place {
        Place::BaseScope => {
            ui.global::<KeyboardModel>().invoke_call_home();
            pump(200);
            return true;
        }
        Place::Picture => ctx
            .app
            .main_view()
            .root
            .query_descendants()
            .match_inherits("SolidViewportView")
            .find_first()
            .map(|view| {
                let (at, size) = (view.absolute_position(), view.size());
                (at.x + 30.0, at.y + size.height - 100.0)
            }),
        Place::TierTable => ctx
            .app
            .main_view()
            .elements()
            .into_iter()
            .find(|element| {
                element.accessible_role() == Some(AccessibleRole::ListItem)
                    && element
                        .accessible_label()
                        .is_some_and(|label| label.starts_with("Tier 1,"))
            })
            .map(|row| {
                let (at, size) = (row.absolute_position(), row.size());
                (at.x + size.width / 2.0, at.y + size.height / 2.0)
            }),
    };
    let Some((x, y)) = found else {
        return ctx.expect(false, "escape-place", format!("{place:?} is not on screen"));
    };
    click_at(ui, x, y);
    true
}

/// A solved template design, wide enough for the picture and the tier table.
fn design(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    ctx.app.set_size(1920, 1200);
    let ui = solved_template(ctx)?;
    ui.global::<EditorModel>().set_tier_table_collapsed(false);
    pump(300);
    Some(ui)
}

/// The panel, the popover and the selection, in this order, from all three places.
fn one_thing_at_a_time(ctx: &mut Ctx<'_>) {
    let Some(ui) = design(ctx) else {
        return;
    };
    let solid = ui.global::<SolidPreviewModel>();
    let viewport = ui.global::<ViewportModel>();
    let editor = ui.global::<EditorModel>();
    solid.set_view_mode(3);
    pump(600);
    for place in [Place::BaseScope, Place::Picture, Place::TierTable] {
        if !focus(ctx, &ui, place) {
            return;
        }
        editor.set_selected_tier_index(0);
        solid.set_diagram_enlarged_panel(1);
        viewport.set_figures_help_open(true);
        pump(200);
        let state = || {
            (
                solid.get_diagram_enlarged_panel(),
                viewport.get_figures_help_open(),
                editor.get_selected_tier_index(),
            )
        };
        for (press, wanted) in [(-1, true, 0), (-1, false, 0), (-1, false, -1)]
            .into_iter()
            .enumerate()
        {
            escape(&ui);
            ctx.expect(
                state() == wanted,
                "escape-order",
                format!("{place:?}, press {press}: {:?}", state()),
            );
        }
    }
    ctx.check_health("Escape from three places");
}

fn popover_before_slice(ctx: &mut Ctx<'_>) {
    let Some(ui) = design(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    let model = ui.global::<ManipulateModel>();
    ui.global::<SolidPreviewModel>().set_view_mode(0);
    pump(600);
    // Give the picture the keyboard on its canvas, clear of the lower overlay cards.
    let view = ctx.app.main_view();
    let Some(picture) = view
        .root
        .query_descendants()
        .match_inherits("SolidViewportView")
        .find_first()
    else {
        ctx.expect(false, "slice-picture", "the Solid View is not on screen");
        return;
    };
    let (at, size) = (picture.absolute_position(), picture.size());
    click_at(
        &ui,
        size.width.mul_add(0.5, at.x),
        size.height.mul_add(0.5, at.y),
    );
    driving::stroke(ui.window(), "s");
    if !ctx.expect(
        model.get_slice_mode() && harness_support::focus_is_in(ui.window(), &picture),
        "picture-keys-start-slice",
        format!(
            "the picture key did not arm Slice, focus {:?}",
            harness_support::focus_path(ui.window()),
        ),
    ) {
        return;
    }
    viewport.set_figures_help_open(true);
    pump(200);
    let popover = |ctx: &Ctx<'_>| {
        !ctx.app.main_view().by_label("How the Figures Are Measured").is_empty()
    };
    if !ctx.expect(popover(ctx), "figures-help-shown", "the figures popover did not open") {
        return;
    }
    escape(&ui);
    ctx.expect(
        !viewport.get_figures_help_open() && !popover(ctx) && model.get_slice_mode()
            && harness_support::focus_is_in(ui.window(), &picture),
        "escape-popover-first",
        "the first Escape did not close the popover alone",
    );
    escape(&ui);
    ctx.expect(
        !model.get_slice_mode(),
        "escape-slice-second",
        format!(
            "the second Escape left Slice on, focus {:?}",
            harness_support::focus_path(ui.window()),
        ),
    );
    ctx.check_health("the popover over the Slice tool");
}

fn idle_picture(ctx: &mut Ctx<'_>) {
    let Some(ui) = design(ctx) else {
        return;
    };
    ui.global::<SolidPreviewModel>().set_view_mode(0);
    pump(600);
    if !focus(ctx, &ui, Place::Picture) {
        return;
    }
    ui.global::<EditorModel>().set_selected_tier_index(-1);
    harness_support::raise_message(&ui, "error", "A message to dismiss.");
    pump(200);
    let shown = ui.get_toast_visible();
    escape(&ui);
    ctx.expect(
        shown && !ui.get_toast_visible(),
        "escape-reaches-the-window",
        format!("message shown {shown}, still shown {}", ui.get_toast_visible()),
    );
    ctx.check_health("Escape in an idle picture");
}

/// A library design on the picture, with a typed change in the Tier form of the open design.
fn library_design(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(ui) = design(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    let library = ui.global::<LibraryModel>();
    // An edit of the open design: with unsaved changes a library row is only shown.
    if prepare_tier(ctx, &ui, "Table", 0, "").is_none() {
        return;
    }
    editor.set_inspector_collapsed(false);
    editor.set_inspector_tab(0);
    let own_title = "Escape's open design";
    let answer = editor.invoke_commit_design_title(own_title.into());
    editor.invoke_pick_tier(2);
    pump(600);
    if !ctx.expect(
        answer.is_empty()
            && editor.get_design_title() == own_title
            && editor.get_is_dirty()
            && editor.get_selected_tier_index() == 2,
        "escape-library-keeps-a-dirty-design",
        format!(
            "title {:?}, dirty {}, tier {}, edit answer {answer:?}",
            editor.get_design_title(),
            editor.get_is_dirty(),
            editor.get_selected_tier_index(),
        ),
    ) {
        return;
    }
    let draft = ui.global::<TierDraft>();
    draft.set_tier_angle("12.3".into());
    let ready = wait_until(Duration::from_secs(30), || {
        library.get_diagram_list().row_count() > 0
    });
    let row = library.get_diagram_list().row_data(0);
    let Some(row) = row.filter(|_| ready) else {
        ctx.expect(false, "library-row", "the library has no row");
        return;
    };
    library.invoke_select_diagram(row.id);
    if !ctx.wait_for(
        "the distinct library design is shown view-only",
        Duration::from_secs(30),
        || library.get_current_detail().id == row.id
            && library.get_detail_geometry_ready()
            && viewport.get_view_owner() == 2
            && viewport.get_view_only(),
    ) {
        return;
    }
    for place in [Place::Picture, Place::BaseScope] {
        if !focus(ctx, &ui, place) {
            return;
        }
        escape(&ui);
        let notice = !ctx.app.main_view().by_label("Keep Draft").is_empty();
        ctx.expect(
            editor.get_selected_tier_index() == 2
                && draft.get_tier_angle() == "12.3"
                && editor.get_is_dirty()
                && editor.get_design_title() == own_title
                && !notice,
            "escape-keeps-the-editors-selection",
            format!(
                "{place:?}: tier {}, draft {:?}, notice {notice}",
                editor.get_selected_tier_index(),
                draft.get_tier_angle(),
            ),
        );
    }
    ui.invoke_edit_view_entered();
    if !ctx.wait_for("the original design is back on the picture", Duration::from_secs(30), || {
        viewport.get_view_owner() == 1 && !viewport.get_view_only()
    }) {
        return;
    }
    if !focus(ctx, &ui, Place::BaseScope) {
        return;
    }
    escape(&ui);
    ctx.expect(
        editor.get_selected_tier_index() == -1,
        "escape-on-the-own-design",
        "the selection stayed on the own design",
    );
    ctx.check_health("Escape over a library design");
}
