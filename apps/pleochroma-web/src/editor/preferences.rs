//! Applies the stored Preferences dialog choices when the page starts, and stores every
//! change of them.
//!
//! It handles the interface mode (the header's Simple | Advanced pill and the dialog's
//! Interface section), Larger Handles (the dialog's Direct Manipulation switch), Interface
//! Scale (the dialog's Appearance combo), which applies at once so the window's scale factor
//! follows every pick, and High Contrast (the dialog's Appearance switch), which applies at
//! once: the kit `Theme.high-contrast` switches the palette of every component and the Solid
//! picture is replanned in it. Leaving Advanced puts the History tab back on
//! its Steps view, as the desktop does when it hides the tab's segment.
//!
//! The choices live in `pleochroma_web_core::settings::WebPreferences`, inside the settings
//! payload restored by [`crate::app::persist::restore_preferences`]. The dialog itself is
//! `ui/components/preferences_dialog.slint` and the pill `ui/components/mode_switch.slint`;
//! the Snap choice is stored where it changes (`views/manip/place.rs`).

use crate::{
    AppWindow, InspectorModel, ManipulateModel, OptimizeModel, PreferencesModel, Theme,
    app::{Ctx, persist},
    editor::guide,
};
use pleochroma_editor::{
    guide::{
        Interface,
        viewing_events::{HIGH_CONTRAST_CHANGED, INTERFACE_MODE_CHANGED, UI_SCALE_CHANGED},
    },
    preferences::{
        handle_scale, ui_scale_index_for_percent, ui_scale_labels, ui_scale_percent_for_index,
    },
};
use pleochroma_web_core::settings::keep_look_default;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

/// Applies the stored Preferences choices to the window, and wires the interface mode, Larger
/// Handles, Interface Scale and High Contrast choices. Called once from [`super::wire`].
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let preferences = ctx.state.borrow().preferences.clone();
    ui.global::<ManipulateModel>()
        .set_snap_off(preferences.snap_off);
    ui.global::<ManipulateModel>()
        .set_handle_scale(handle_scale(preferences.large_handles));
    ui.global::<Theme>()
        .set_high_contrast(preferences.high_contrast);
    let mode = preferences.interface;
    // Optimize keeps the design's look from the start in Simple and not in Advanced. Set once
    // here; switching modes later leaves the session's choice alone.
    ui.global::<OptimizeModel>()
        .set_keep_look(keep_look_default(mode));
    let model = ui.global::<PreferencesModel>();
    model.set_simple_mode(mode == Interface::Simple);
    model.set_large_handles(preferences.large_handles);
    model.set_high_contrast(preferences.high_contrast);
    model.set_ui_scale_labels(ModelRc::new(VecModel::from(
        ui_scale_labels()
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    )));
    model.set_ui_scale_index(ui_scale_index_for_percent(preferences.ui_scale_percent));
    let c = ctx.clone();
    model.on_simple_mode_picked(move |simple: bool| {
        let picked = if simple {
            Interface::Simple
        } else {
            Interface::Advanced
        };
        let changed = c.state.borrow_mut().preferences.set_interface(picked);
        if changed {
            if let Some(ui) = c.ui.upgrade() {
                ui.global::<PreferencesModel>().set_simple_mode(simple);
                if simple {
                    // Leaving Advanced hides the History tab's segment: the view falls back
                    // to Steps.
                    ui.global::<InspectorModel>().set_history_view(0);
                }
            }
            persist::schedule_save(&c);
            guide::raise(&c, INTERFACE_MODE_CHANGED);
        }
    });
    let c = ctx.clone();
    model.on_large_handles_changed(move |on: bool| {
        c.state.borrow_mut().preferences.large_handles = on;
        if let Some(ui) = c.ui.upgrade() {
            ui.global::<PreferencesModel>().set_large_handles(on);
            ui.global::<ManipulateModel>()
                .set_handle_scale(handle_scale(on));
        }
        // The selection hint belongs to Larger Handles: it comes and goes with the switch,
        // which draws no new frame.
        crate::views::handles_resized(&c);
        persist::schedule_save(&c);
        crate::views::request_refresh(&c);
        guide::check_progress(&c);
    });
    let c = ctx.clone();
    model.on_ui_scale_chosen(move |index: i32| {
        let percent = ui_scale_percent_for_index(index);
        let changed = c
            .state
            .borrow_mut()
            .preferences
            .set_ui_scale_percent(percent);
        if changed {
            persist::schedule_save(&c);
            if let Some(ui) = c.ui.upgrade() {
                crate::render::viewport::apply_viewport(&ui, percent);
            }
            guide::raise(&c, UI_SCALE_CHANGED);
        }
    });
    let c = ctx.clone();
    model.on_high_contrast_changed(move |on: bool| {
        c.state.borrow_mut().preferences.high_contrast = on;
        persist::schedule_save(&c);
        if let Some(ui) = c.ui.upgrade() {
            ui.global::<PreferencesModel>().set_high_contrast(on);
            ui.global::<Theme>().set_high_contrast(on);
        }
        // An open comparison shows the other pattern maps and draws its pictures again.
        crate::editor::compare::palette_changed(&c);
        // The Solid and Diagram views replan in the new palette: a theme change is a replan.
        crate::views::request_refresh(&c);
        guide::raise(&c, HIGH_CONTRAST_CHANGED);
    });
}
