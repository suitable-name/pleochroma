//! An Export PNG or Add to Queue that waits for its design to be solved: it is for the design,
//! view and settings it was asked on, and for the dialog it was asked in.
//!
//! The solve answers whatever design is open by then, so the picture is taken only while all
//! of it still is as it was; otherwise the action is refused and nothing is captured.

use std::cell::Cell;

use pleochroma::optics::raytracer::surface::FacetingMachine;
use pleochroma_web_core::{
    scene::SceneSpec,
    settings::{SceneInputs, render_material, scene_spec},
};
use slint::ComponentHandle;

use crate::{
    RenderModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    render::still_run,
};

thread_local! {
    /// Which opening of the export dialog is the current one.
    static DIALOG: Cell<u64> = const { Cell::new(0) };
}

/// The dialog is being opened anew: what waits for an earlier opening is no longer its own.
pub(super) fn dialog_opened() {
    DIALOG.with(|dialog| dialog.set(dialog.get() + 1));
}

/// All a still takes from the page besides the dialog's choices and the solve.
#[derive(PartialEq)]
struct Conditions {
    /// `WebApp::design_epoch` and the session's generation.
    design: (u64, Option<u64>),
    title: String,
    /// The material, camera, light and bounces, without the solve's planes.
    scene: Result<SceneSpec, String>,
    machine: FacetingMachine,
    /// The loaded map that lights the view, by its buffer and name.
    map: Option<(usize, usize, String)>,
}

impl Conditions {
    fn read(ctx: &Ctx) -> Self {
        let title = still_run::design_title(ctx);
        let app = ctx.state.borrow();
        let design = app.design.as_ref().map(|state| &state.session.design);
        let scene = render_material(&app.settings, design, &app.custom_materials).map(|material| {
            scene_spec(
                &app.settings,
                &SceneInputs {
                    planes: &[],
                    material: &material,
                    custom_materials: &app.custom_materials,
                    library: &app.custom_records,
                    width: 0,
                    height: 0,
                    hdr_id: None,
                },
            )
        });
        Self {
            design: (app.design_epoch, app.generation()),
            title,
            scene,
            machine: app.faceting_machine,
            map: app
                .hdr
                .as_ref()
                .filter(|_| app.settings.light.use_hdr)
                .map(|map| (map.bytes.as_ptr() as usize, map.bytes.len(), map.name.clone())),
        }
    }
}

/// What one press of Export or Add to Queue was asked for.
pub(in crate::render) struct Ticket {
    dialog: u64,
    conditions: Conditions,
}

impl Ticket {
    /// The design, view, settings and dialog as they are now.
    pub(in crate::render) fn take(ctx: &Ctx) -> Self {
        Self {
            dialog: DIALOG.with(Cell::get),
            conditions: Conditions::read(ctx),
        }
    }

    /// Whether the dialog that asked is still the open one.
    pub(in crate::render) fn owns_dialog(&self, ctx: &Ctx) -> bool {
        DIALOG.with(Cell::get) == self.dialog
            && ctx
                .ui
                .upgrade()
                .is_some_and(|ui| ui.global::<RenderModel>().get_export_open())
    }

    /// Why the picture asked for can no longer be taken, or `None` while it can.
    pub(in crate::render) fn changed(&self, ctx: &Ctx) -> Option<&'static str> {
        let now = Conditions::read(ctx);
        if now.design != self.conditions.design {
            Some("the design changed while it was being solved")
        } else if now != self.conditions {
            Some("the view or its settings changed while the design was being solved")
        } else {
            None
        }
    }

    /// Says why the action did not happen: in its own dialog, else as a message, so that
    /// another dialog is left as it is.
    pub(in crate::render) fn refuse(&self, ctx: &Ctx, text: &str) {
        if self.owns_dialog(ctx) {
            super::set_status(ctx, text, 0.0);
        } else {
            show_message(ctx, MessageKind::Warning, text);
        }
    }
}
