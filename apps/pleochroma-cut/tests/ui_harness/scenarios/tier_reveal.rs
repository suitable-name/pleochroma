//! Scenario: a warning in Details brings its tier up, from the side panel on Stone, from the
//! folded panel and while a library design is on the picture.

use super::{
    Scenario, dialogs,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    library::{ensure_library_open, select_row},
};
use crate::support::{
    Ctx, ElementHandle, HarnessApp,
    app::{pump, wait_until},
    driving, effects::Credit, library_designs, settle_solid_view,
};
use pleochroma_cut::{
    EditorModel, MainWindow, ParametersModel, ViewportModel, harness_routes::control::Control,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::time::Duration;
use uiprobe::{
    AccessibleRole,
    view::geometry::{Rect, click_point, clip_all},
};

const WARNING: &str = "tier 3: check it";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_warning_in_details_brings_its_tier_up",
            seed: existing_install,
            run: warning_from_a_hidden_panel,
        },
        Scenario {
            name: "a_warning_in_details_takes_the_picture_back",
            seed: existing_install,
            run: warning_over_a_library_design,
        },
    ]
}

fn bounds(element: &ElementHandle) -> Rect {
    let at = element.absolute_position();
    let size = element.size();
    Rect::new(at.x, at.y, size.width, size.height)
}

#[derive(Debug)]
struct TierVisibility {
    window: Rect,
    dock: Option<Rect>,
    list: Option<Rect>,
    row: Option<Rect>,
    selected: bool,
}

impl TierVisibility {
    fn read(app: &HarnessApp) -> Self {
        let view = app.main_view();
        let dock = view
            .root
            .query_descendants()
            .match_id("EditorView::dock-scroll")
            .find_first();
        let list = view
            .by_label("Tiers")
            .into_iter()
            .find(|element| element.accessible_role() == Some(AccessibleRole::List));
        let row = list.as_ref().and_then(|list| {
            list.query_descendants()
                .match_inherits("TierTableRow")
                .find_all()
                .into_iter()
                .find(|row| {
                    row.accessible_role() == Some(AccessibleRole::ListItem)
                        && row.accessible_label().is_some_and(|label| label.starts_with("Tier 3,"))
                })
        });
        let window = app.ui().window();
        let size = window.size().to_logical(window.scale_factor());
        Self {
            window: Rect::new(0.0, 0.0, size.width, size.height),
            dock: dock.as_ref().map(bounds),
            list: list.as_ref().map(bounds),
            row: row.as_ref().map(bounds),
            selected: row.and_then(|row| row.accessible_item_selected()) == Some(true),
        }
    }

    fn shown_and_selected(&self) -> bool {
        let (Some(row), Some(list), Some(dock)) = (self.row, self.list, self.dock) else {
            return false;
        };
        let visible = clip_all(row, [list, dock, self.window]);
        self.selected && click_point(&row, visible.as_ref()).is_some()
    }
}

/// Gives the design one warning about its third tier, opens Details and presses the line.
///
/// The press of the line is returned, to be judged by what it brings up.
fn press_warning(ctx: &mut Ctx<'_>, ui: &MainWindow, picture_owner: i32) -> Option<Credit> {
    let model = ui.global::<EditorModel>();
    model.set_manufacturability_warnings(ModelRc::new(VecModel::from(vec![SharedString::from(
        WARNING,
    )])));
    model.set_manufacturability_warning_tiers(ModelRc::new(VecModel::from(vec![2])));
    pump(200);
    let opened = driving::pointer_press(ctx.app, Control::named("Details"));
    pump(600);
    let pressed = opened.and_then(|credit| {
        credit.judge(ctx.app.main_view().has(WARNING));
        let owner = ui.global::<ViewportModel>().get_view_owner();
        let selected = model.get_selected_tier_index();
        if owner != picture_owner || selected == 2 {
            return Err(format!(
                "before the warning press, picture owner {owner}, selected row {selected}"
            ));
        }
        driving::pointer_press(ctx.app, Control::named(WARNING))
    });
    pump(600);
    match pressed {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(
                false,
                "warning-line",
                format!("the warning could not be pressed in Details: {why}"),
            );
            None
        }
    }
}

/// Expects the third tier's row on screen and selected, and returns whether it is so.
fn expect_tier_up(ctx: &mut Ctx<'_>, ui: &MainWindow, from: &str) -> bool {
    let panel = ui.global::<ParametersModel>();
    let editor = ui.global::<EditorModel>();
    // When the library gives back the picture, the editor dock is mounted afresh. Its mount timer
    // positions the virtual tier list after owner and selection have already changed.
    let up = wait_until(Duration::from_secs(10), || {
        panel.get_open()
            && panel.get_panel_tab() == 0
            && editor.get_selected_tier_index() == 2
            && TierVisibility::read(ctx.app).shown_and_selected()
    });
    let selected = editor.get_selected_tier_index();
    let open = panel.get_open();
    let tab = panel.get_panel_tab();
    let visibility = TierVisibility::read(ctx.app);
    ctx.expect(
        up,
        "tier-brought-up",
        format!("{from}: panel open {open}, tab {tab}, selected row {selected}, tier 3 {visibility:?}"),
    )
}

fn warning_from_a_hidden_panel(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let panel = ui.global::<ParametersModel>();
    for folded in [false, true] {
        ui.global::<EditorModel>().set_selected_tier_index(0);
        if folded {
            panel.invoke_collapse();
        } else {
            panel.invoke_show_panel(1);
        }
        pump(400);
        let Some(credit) = press_warning(ctx, &ui, 1) else {
            return;
        };
        let from = if folded {
            "from the folded panel"
        } else {
            "from the Stone tab"
        };
        let up = expect_tier_up(ctx, &ui, from);
        credit.judge(up);
    }
    ctx.check_health("a warning brings its tier up");
}

fn warning_over_a_library_design(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    ensure_library_open(ctx);
    let ui = ctx.app.ui().clone_strong();
    let viewport = ui.global::<ViewportModel>();
    let editor = ui.global::<EditorModel>();
    if select_row(ctx, 0).is_none() {
        ctx.expect(false, "library-select", "the library list is empty");
        return;
    }
    if !ctx.wait_for(
        "the clicked design opens in the editor",
        Duration::from_secs(30),
        || viewport.get_view_owner() == 1 && editor.get_tiers().row_count() > 2,
    ) {
        return;
    }
    if !ctx.expect(
        dialogs::nudge_first_tier(&ui),
        "edit-design",
        "nudging tier 0 did not change the design",
    ) || select_row(ctx, 1).is_none()
    {
        return;
    }
    if !ctx.wait_for(
        "the second row takes the picture",
        Duration::from_secs(10),
        || viewport.get_view_owner() == 2,
    ) {
        return;
    }
    // The solve of the nudge writes the warnings too: it has to be over before the test's own
    // warning is put there.
    if !ctx.expect(
        settle_solid_view(&ui).is_ok(),
        "solid-view",
        "the picture did not settle",
    ) || !ctx.wait_for(
        "the solve of the nudge is over",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    ) {
        return;
    }
    pump(400);
    let Some(credit) = press_warning(ctx, &ui, 2) else {
        return;
    };
    let back = ctx.wait_for(
        "the picture is back with the editor's design",
        Duration::from_secs(10),
        || viewport.get_view_owner() == 1,
    );
    let picture = back
        && match settle_solid_view(&ui) {
            Ok(()) => ctx.expect(
                viewport.get_view_owner() == 1,
                "editor-picture",
                "the editor lost ownership while its picture was settling",
            ),
            Err(why) => ctx.expect(false, "editor-picture", why),
        };
    let up = expect_tier_up(ctx, &ui, "over a library design");
    credit.judge(picture && up);
    ctx.check_health("a warning takes the picture back");
}
