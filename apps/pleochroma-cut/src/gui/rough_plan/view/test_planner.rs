//! A planner with a picture for the unit tests of the view.

use super::scene::{ModelScene, Scene, SceneKind};
use crate::{
    MainWindow, RoughPlanModel,
    gui::rough_plan::{
        editor_link::tests::memory_db,
        host::{Host, host_for_test},
    },
};
use pleochroma_cut_core::rough_plan::{RoughModel, readout::centred_mesh};
use pleochroma_editor::rough_planner::view::{
    camera::preset_pose,
    renderer::{FrameMeta, PickSnapshot, reset_pose},
};
use pleochroma_solid::preview::CameraPose;
use slint::ComponentHandle;
use std::{rc::Rc, sync::Arc};

/// The image area of [`planner`].
const AREA: (f32, f32) = (800.0, 600.0);

/// The model scene of `model`, as the thread "rough-view-model" builds it.
pub(super) fn rough_scene(model: &RoughModel) -> Arc<Scene> {
    let mesh = centred_mesh(model).expect("a valid block");
    Arc::new(Scene::new(SceneKind::Model(Box::new(ModelScene::new(
        &mesh, model,
    )))))
}

/// What a frame of `scene` was drawn for, with `entry` in the whole pick buffer (a facet plus 1;
/// 0 is the background).
pub(super) fn frame_of(scene: &Scene, pose: CameraPose, area: (f32, f32), entry: u32) -> FrameMeta {
    let pick = PickSnapshot {
        serial: scene.serial,
        width: 2,
        height: 2,
        pick: Arc::new(vec![entry; 4]),
    };
    FrameMeta { pose, area, pick }
}

/// A planner on a 40 x 30 x 25 mm block with its crystal axis along Y, seen from above in
/// 800 x 600. Call it inside `on_ui_thread` and end the test with `close_planner_window()`.
pub(super) fn planner() -> (MainWindow, Rc<Host>) {
    let (main, host) = host_for_test(&memory_db());
    let model = host.window.global::<RoughPlanModel>();
    model.invoke_set_base(0);
    model.set_rough_x("40".into());
    model.set_rough_y("30".into());
    model.set_rough_z("25".into());
    model.invoke_base_field_committed();
    model.invoke_axis_make_set();
    {
        let mut guard = host.session.borrow_mut();
        let session = &mut *guard;
        let aspect = AREA.0 / AREA.1;
        session.view.scene = Some(rough_scene(&session.history.model));
        session.view.view_size = AREA;
        session.view.pose = preset_pose(1, reset_pose(aspect), aspect);
    }
    (main, host)
}
