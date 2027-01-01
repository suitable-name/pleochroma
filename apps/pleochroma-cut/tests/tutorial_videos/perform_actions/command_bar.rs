//! Filming a command: the click on the visible toolbar, menu or row control that runs it.

use super::AUTO_SOLVE_SETTLE;
use crate::{
    debug_log,
    director::Film,
    pacing,
    settle_rules::SettleNeed,
    support::app::pump,
    targets::{self, Query},
};
use pleochroma_cut::{
    EditorModel,
    harness_lessons::film_command::{FilmCommand, FilmRoute},
};
use slint::ComponentHandle;
use std::time::Duration;

impl Film<'_> {
    /// Films clicking the visible toolbar/row button for a command and executing it.
    pub(crate) fn film_command(&mut self, command: FilmCommand) -> Result<(), String> {
        debug_log::route_command(command.id());
        if let Some(label) = command.row_menu_label() {
            return self.click_selected_row_item(label);
        }
        if command.route() == FilmRoute::Palette {
            return self.film_palette_command(command);
        }
        if command == FilmCommand::Solve {
            // An edit made just before arms the app's auto-solve, which starts a background
            // solve once its debounce has run out on mock time. While that solve runs the Solve
            // button reads "Solving..." and takes no click, and the cursor's glide to the button
            // is long enough for the debounce to end under it: the click would then do nothing
            // and the step would wait for a solve nobody asked for. So the debounce is let run
            // out here, and whatever it started is waited for, before the cursor sets off.
            self.hold(AUTO_SOLVE_SETTLE)?;
            let ui = self.ui;
            if !pacing::wait_real(Duration::from_secs(10), || {
                !ui.global::<EditorModel>().get_solve_running()
            }) {
                return Err("a solve was still running when the Solve click was due".to_owned());
            }
        }
        // Snap and Slice are toggles of the Solid view's toolbar; a narrow view folds them into
        // its Show menu, which opens first and closes after the click.
        let solid_toggle = match command {
            FilmCommand::Snap => Some("Snap"),
            FilmCommand::Slice => Some("Slice"),
            _ => None,
        };
        if let Some(label) = solid_toggle {
            self.click_solid_toggle(label)?;
            pump(60);
            return self.hold(Duration::from_millis(500));
        }
        // Adopt All is an item of the "Tier Table Menu" above the tier table, which opens first.
        if command == FilmCommand::AdoptAll {
            // The bar above the tier table scrolls with the editor dock.
            let menu = targets::role_label(
                &self.view(),
                "Tier Table Menu",
                uiprobe::AccessibleRole::Button,
                None,
            );
            if menu.is_none() {
                self.scroll_dock_to_top()?;
            }
            let item = self.tier_list_menu_item("Adopt All")?;
            self.click_and_invoke(&item)?;
            pump(60);
            return self.hold(Duration::from_millis(500));
        }
        // Set as Baseline and Compare are items of the command bar's Baseline menu: press the menu
        // button first, unless the menu is already open.
        if matches!(command, FilmCommand::SetBaseline | FilmCommand::Compare) {
            let item = if command == FilmCommand::Compare {
                "Compare to Baseline"
            } else {
                "Set as Baseline"
            };
            if targets::role_label(&self.view(), item, uiprobe::AccessibleRole::Button, None)
                .is_none()
            {
                let menu = targets::role_label(
                    &self.view(),
                    "Baseline",
                    uiprobe::AccessibleRole::Button,
                    None,
                )
                .ok_or("the Baseline menu button is missing")?;
                self.click_and_invoke(&menu)?;
                pump(80);
            }
        }
        let mut spot = self.command_spot(command);
        // The command bar scrolls with the editor dock: a tall tab (Optimize grows the dock)
        // can leave it above the dock's top edge, so scroll the dock back up, as a user would.
        let in_command_bar = matches!(
            command,
            FilmCommand::Solve
                | FilmCommand::Undo
                | FilmCommand::SetBaseline
                | FilmCommand::Compare
        );
        if spot.is_none() && in_command_bar {
            self.scroll_dock_to_top()?;
            spot = self.command_spot(command);
        }
        let spot = spot.ok_or_else(|| {
            format!("command {:?}: required visible control missing", command.id())
        })?;
        let solve = (command == FilmCommand::Solve).then(|| self.settlement_start());
        self.click_and_invoke(&spot)?;
        pump(60);
        self.hold(Duration::from_millis(500))?;
        if let Some(before) = solve {
            self.settle_solve_and_render(before, SettleNeed::Solve)?;
            // The Solve button's tooltip is a long line under the cursor that covers the guide's
            // subtitle and the verdict banner: rest the cursor off the button.
            self.glide_to(crate::config::WINDOW_CENTER)?;
        }
        Ok(())
    }

    /// Wheels the editor dock back to its top, where the command bar sits.
    pub(crate) fn scroll_dock_to_top(&mut self) -> Result<(), String> {
        let view = self.view();
        let dock = targets::run(&view, &Query::Id("EditorView::dock_scroll"))
            .ok_or("editor dock scroll area is missing")?;
        let target = crate::perform_inputs::dock_wheel_target(&dock, view.size);
        drop(view);
        self.wheel_over(&target, 3000.0)?;
        pump(100);
        self.hold(Duration::from_millis(180))
    }

    /// Films an item of the "Actions for Tier N" menu of the selected row. The caller checks what
    /// it did.
    fn click_selected_row_item(&mut self, label: &str) -> Result<(), String> {
        let selected = self.ui.global::<EditorModel>().get_selected_tier_index();
        if selected < 0 {
            return Err(format!("{label:?}: no tier row is selected"));
        }
        let item = self
            .tier_row_menu_item(selected, label)
            .map_err(|why| format!("{label:?} on the selected tier row: {why}"))?;
        self.click_and_invoke(&item)?;
        pump(60);
        self.hold(Duration::from_millis(500))
    }
}
