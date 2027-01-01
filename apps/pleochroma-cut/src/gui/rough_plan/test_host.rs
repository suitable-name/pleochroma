//! What a unit test does to the planner of `host_for_test`: pick a material, type a block, set
//! the axis and show a planned layout. No window is built here.

use super::{
    axis,
    format::to_i32,
    host::{Host, apply_choices},
    saved::fixtures::sample_layout,
};
use crate::{RoughPlanModel, RoughPlanResult, RoughPlanStoneGroup};
use pleochroma_cut_core::crystal_axis::CrystalOrientation;
use pleochroma_editor::rough_planner::inputs::built_in_choices;
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{collections::BTreeMap, rc::Rc};

/// The built-in materials with Sapphire picked, and the whole library as candidates.
pub(super) fn sapphire(host: &Rc<Host>) {
    apply_choices(host, built_in_choices());
    host.window.global::<RoughPlanModel>().set_use_filter(false);
    material(host, "Sapphire");
}

/// Picks the material called `name` as the cutter does in the list.
pub(super) fn material(host: &Rc<Host>, name: &str) {
    let index = {
        let session = host.session.borrow();
        session
            .choices
            .iter()
            .position(|choice| choice.name == name)
            .or_else(|| {
                session
                    .choices
                    .iter()
                    .position(|choice| choice.name.contains(name))
            })
            .expect("the material is built in")
    };
    let model = host.window.global::<RoughPlanModel>();
    model.set_material_index(to_i32(index));
    model.invoke_base_field_committed();
}

/// Types a block of `size` and commits it.
pub(super) fn block(host: &Rc<Host>, size: [&str; 3]) {
    let model = host.window.global::<RoughPlanModel>();
    model.set_rough_x(size[0].into());
    model.set_rough_y(size[1].into());
    model.set_rough_z(size[2].into());
    model.invoke_base_field_committed();
}

/// Sets the crystal axis, without a note.
pub(super) fn axis(host: &Rc<Host>, tilt: f64, turn: f64) {
    axis::apply_orientation(
        host,
        Some(CrystalOrientation::from_angles(tilt, turn, None)),
        None,
    );
}

/// Shows the sample layout (three stones of the designs 1 and 2) as the one planned result,
/// selected with its first design.
pub(super) fn layout(host: &Rc<Host>) {
    {
        let mut session = host.session.borrow_mut();
        let planned = session.history.model.clone();
        let index = usize::try_from(
            host.window
                .global::<RoughPlanModel>()
                .get_material_index(),
        )
        .expect("a material is picked");
        let material_name = session.choices[index].name.clone();
        session.run.shown.layouts = vec![sample_layout()];
        session.run.shown.base = vec![sample_layout()];
        session.run.shown.plan_model = Some(planned);
        session.run.shown.material_name = material_name;
        session.run.shown.titles =
            BTreeMap::from([(1, "Barion Oval".to_owned()), (2, "Emerald".to_owned())]);
    }
    host.result_rows.push(RoughPlanResult {
        groups: ModelRc::new(VecModel::from(vec![RoughPlanStoneGroup::default(); 2])),
        ..RoughPlanResult::default()
    });
    let model = host.window.global::<RoughPlanModel>();
    model.set_selected_result(0);
    model.set_selected_group(0);
    axis::sync(host);
}
