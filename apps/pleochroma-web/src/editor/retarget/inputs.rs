//! What a Retarget proposal was built from. A held or pending answer only stands while the
//! dialog and the design still say the same.

use crate::{RetargetModel, app::Ctx, editor::optimize};
use pleochroma_web_core::{solve::OptimizeParams, typed_forms::same_number_text};
use slint::{ComponentHandle, Model};

/// The design and every control of the dialog a check or search reads.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Inputs {
    design_epoch: u64,
    generation: u64,
    /// The picked material's name and the typed index, normalized.
    material: String,
    index: String,
    mode: i32,
    /// The crown fraction's bits, Scale Crown by Ratio, Crown Follows the Pavilion.
    crown: (u32, bool, bool),
    /// The Optimize tab's settings, which the Optimize mode searches with.
    optimize: OptimizeParams,
}

/// The inputs as the dialog and the design stand now; `None` without a window or a design.
pub(super) fn current(ctx: &Ctx) -> Option<Inputs> {
    let ui = ctx.ui.upgrade()?;
    let model = ui.global::<RetargetModel>();
    let optimize = optimize::params_or_default(&ui);
    let app = ctx.state.borrow();
    let design = app.design.as_ref()?;
    let material = usize::try_from(model.get_target_material_index())
        .ok()
        .and_then(|row| model.get_material_options().row_data(row))
        .map_or_else(String::new, Into::into);
    Some(Inputs {
        design_epoch: app.design_epoch,
        generation: design.session.current_generation(),
        material,
        index: same_number_text(&model.get_target_ri_override_text()),
        mode: model.get_mode_index(),
        crown: (
            model.get_crown_fraction().to_bits(),
            model.get_scale_crown_by_ratio(),
            model.get_crown_follows_pavilion(),
        ),
        optimize,
    })
}
