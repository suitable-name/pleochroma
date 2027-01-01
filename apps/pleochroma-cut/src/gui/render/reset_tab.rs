//! The side panel's "Reset this tab": `ParametersModel.reset_tab(tab)`.
//!
//! The panel assigns no default in Slint; every default comes from Rust
//! (`settings::model::reset_tab` and the `Default` impls behind it). One dispatch covers the
//! three tabs:
//!
//! - **Stone (0):** the per-design render effects, applied to the open design as one undoable
//!   edit. That needs the editor, so this arm only fires `ParametersModel.reset_stone_effects`,
//!   which the editor's Stone-tab callbacks handle (in `gui::editor::callbacks`). The material
//!   and the geometry are never touched.
//! - **Lighting (1):** `ViewportModel.reset_lighting_tab`, handled in
//!   `camera_lighting`. The panel calls it directly; this arm makes the same call, so a
//!   Rust-side caller reaches it through this dispatch too.
//! - **Render (2):** the settings reset ([`reset_tab`]) persisted, then the render
//!   context, the controls and the dialogs' remembered values re-pushed
//!   ([`apply_render_output_settings`]).
//!
//! A number that names no tab does nothing.

use crate::gui::messages::MessageKind;
use crate::{
    MainWindow, ParametersModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        batch::preview::redraw_on_new_backdrop, optics::draft_session::DraftSession, show_toast,
        startup_settings::apply_render_output_settings,
    },
    settings::{
        SettingsPersister,
        model::{ParameterTab, reset_tab},
    },
};
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

/// Wires `ParametersModel.reset_tab`.
pub(in crate::gui) fn setup_reset_tab_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    drafts: &DraftSession,
) {
    let render_ctx = Arc::clone(render_ctx);
    let settings_store = Arc::clone(settings_store);
    let drafts = drafts.clone();
    let ui_weak = ui.as_weak();
    ui.global::<ParametersModel>().on_reset_tab(move |index| {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let Some(tab) = ParameterTab::from_index(index) else {
            tracing::debug!("Reset was asked for tab {index}, which does not exist.");
            return;
        };
        match tab {
            ParameterTab::Stone => ui.global::<ParametersModel>().invoke_reset_stone_effects(),
            ParameterTab::Lighting => ui.global::<ViewportModel>().invoke_reset_lighting_tab(),
            ParameterTab::RenderOutput => {
                // The same function on the persisted copy and on a copy to push: the settings
                // writer is debounced, and the push must not wait for it.
                let mut settings = settings_store.snapshot().settings;
                let _ = reset_tab(&mut settings, ParameterTab::RenderOutput);
                settings_store.update(|s| {
                    let _ = reset_tab(&mut s.settings, ParameterTab::RenderOutput);
                });
                apply_render_output_settings(&ui, &render_ctx, &settings);
                redraw_on_new_backdrop(&drafts);
                show_toast(
                    &ui,
                    "Render & Output settings are back to their defaults.",
                    MessageKind::Info,
                );
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::model::AppSettings;
    use pleochroma_cut_ui_units::{Calls, on_ui_thread};

    #[test]
    fn a_reset_of_no_tab_calls_nothing() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a scratch directory");
            let path = folder.path().join("settings.toml");
            std::fs::write(&path, "[settings]\nmax_bounces = 64\n").expect("the settings file");
            let (store, _) = SettingsPersister::load(path).expect("the settings open");
            let store = Arc::new(store);
            let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
            let ui = MainWindow::new().expect("the window builds");
            setup_reset_tab_callback(&ui, &render_ctx, &store, &DraftSession::default());

            let stone_resets = Calls::<()>::default();
            let sink = stone_resets.sink();
            ui.global::<ParametersModel>()
                .on_reset_stone_effects(move || sink(()));
            let lighting_resets = Calls::<()>::default();
            let sink = lighting_resets.sink();
            ui.global::<ViewportModel>()
                .on_reset_lighting_tab(move || sink(()));
            let reset = |index| ui.global::<ParametersModel>().invoke_reset_tab(index);

            for index in [-1, 3] {
                reset(index);
                assert!(stone_resets.take().is_empty(), "tab {index}");
                assert!(lighting_resets.take().is_empty(), "tab {index}");
                assert_eq!(store.snapshot().settings.max_bounces, 64, "tab {index}");
                assert!(ui.get_toast_message().is_empty(), "tab {index}");
            }
            reset(0);
            assert_eq!((stone_resets.take().len(), lighting_resets.take().len()), (1, 0));
            reset(1);
            assert_eq!((stone_resets.take().len(), lighting_resets.take().len()), (0, 1));
            reset(2);
            assert_eq!((stone_resets.take().len(), lighting_resets.take().len()), (0, 0));
            assert_eq!(
                store.snapshot().settings.max_bounces,
                AppSettings::default().max_bounces
            );
            assert_eq!(
                ui.get_toast_message(),
                "Render & Output settings are back to their defaults."
            );
        });
    }
}
