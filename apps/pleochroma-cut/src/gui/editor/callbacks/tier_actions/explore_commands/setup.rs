//! Wires the four manual commands to `PathBuilderModel`'s callbacks.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

use slint::ComponentHandle;

use super::{
    facts::merge_reach_text,
    open::start_open,
    probe::start_probe,
    types::Command,
    update::{apply_now, start_update},
    window::{Services, close_session, install_services},
};
use crate::{
    MainWindow, PathBuilderModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{state::EditorState, view::SolidLastSolved},
        solid_preview::preview_state::SolidPreviewState,
    },
};

/// Sets up the callbacks of the four manual commands on `PathBuilderModel`.
pub(in crate::gui::editor) fn setup_explore_command_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    install_services(Services {
        state: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        solid_last_solved: Arc::clone(solid_last_solved),
    });
    let model = ui.global::<PathBuilderModel>();
    model.set_builder_merge_reach(merge_reach_text().into());
    let weak = ui.as_weak();
    model.on_builder_open({
        let weak = weak.clone();
        move |kind, tier| {
            if let (Some(ui), Some(command)) = (weak.upgrade(), Command::from_code(kind)) {
                start_open(&ui, command, tier);
            }
        }
    });
    model.on_builder_update({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                start_update(&ui);
            }
        }
    });
    model.on_builder_apply({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                apply_now(&ui);
            }
        }
    });
    model.on_builder_cancel({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                close_session(&ui, true);
            }
        }
    });
    model.on_builder_probe(move |tier| {
        if let Some(ui) = weak.upgrade() {
            start_probe(&ui, tier);
        }
    });
}
