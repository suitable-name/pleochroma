//! Scenarios of the way from the command palette into Design Paths, and of what the menu of a
//! card offers in each interface.

use super::{
    super::{Scenario, aset_figures::set_interface, existing_install},
    open_staged, open_staged_gallery,
};
use crate::support::{Ctx, app::pump, driving};
use pleochroma_cut::{CommandModel, EditorModel, PathsModel, harness_routes::control::Control};
use pleochroma_editor::guide::InspectorTab;
use slint::{ComponentHandle, Model};

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "every_way_into_paths_opens_the_optimize_tab",
            seed: existing_install,
            run: palette_opens_the_tab,
        },
        Scenario {
            name: "the_card_menu_in_simple_offers_nothing_it_cannot_show",
            seed: existing_install,
            run: menu_per_interface,
        },
    ]
}

/// The palette's "Explore Paths" opens the Optimize tab's Paths view and asks for the pane once.
fn palette_opens_the_tab(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let paths = ui.global::<PathsModel>();
    editor.set_inspector_tab(0);
    editor.set_inspector_collapsed(true);
    paths.set_active(false);
    pump(300);
    let before = editor.get_pane_pulse();
    ui.global::<CommandModel>()
        .invoke_run("solve.explore_paths".into());
    pump(500);
    ctx.expect(
        editor.get_inspector_tab() == InspectorTab::Optimize.index()
            && !editor.get_inspector_collapsed()
            && paths.get_active()
            && editor.get_pane_pulse() == before + 1,
        "paths-way-in",
        format!(
            "tab {}, folded {}, Paths {}, pane asked {} time(s)",
            editor.get_inspector_tab(),
            editor.get_inspector_collapsed(),
            paths.get_active(),
            editor.get_pane_pulse() - before
        ),
    );
    ctx.check_health("Paths opened from the palette");
}

/// The menu of the first card: two entries in Simple, four in Advanced.
fn menu_per_interface(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged_gallery(ctx, 2) else {
        return;
    };
    let model = ui.global::<PathsModel>();
    for (simple, expected) in [(true, 2), (false, 4)] {
        set_interface(ctx, simple);
        pump(300);
        let title = model
            .get_cards()
            .row_data(0)
            .map_or_else(String::new, |card| card.title.to_string());
        let label = format!("More actions for {title}");
        let more = Control::named(&label).inside_component("GridCard");
        let pressed = driving::scroll_to(ctx.app, "PathsGallery", more)
            .and_then(|()| driving::press(ctx.app, more));
        pump(300);
        let view = ctx.app.main_view();
        let offered = [
            format!("Save as Variant {title}"),
            format!("Keep as Trial {title}"),
            format!("Explore Further from {title}"),
            format!("Dismiss {title}"),
        ]
        .iter()
        .filter(|label| !view.by_label(label).is_empty())
        .count();
        let opened = view.has(&format!("Dismiss {title}"));
        let why = pressed.as_ref().err().cloned();
        ctx.expect(
            why.is_none() && opened && offered == expected,
            "paths-card-menu",
            format!(
                "simple {simple}: opened {opened} ({why:?}), {offered} entries, expected {expected}"
            ),
        );
        if let Ok(credit) = pressed {
            credit.judge(opened);
        }
        ctx.press("Escape");
        if !ctx.expect(
            !ctx.app.main_view().has(&format!("Dismiss {title}")),
            "paths-card-menu-escape",
            format!("Escape did not close the actions menu for {title:?}"),
        ) {
            return;
        }
    }
    ctx.check_health("Paths card menu per interface");
}
