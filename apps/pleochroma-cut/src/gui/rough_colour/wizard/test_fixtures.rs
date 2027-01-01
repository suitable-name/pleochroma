//! What the tests of the wizard share: a rough, the states a cutter reaches, and the window over
//! a planner and a Locate window that a test fills in.

use super::{
    compare::fixtures::sample_fit,
    context::{AlignmentSnapshot, PlannerContext, PlannerLink},
    fitwork::FitOutput,
    host::{self, Host},
    picture_jobs::PictureJobs,
    state::{ShownFit, State},
    steps::Step,
    work::{BacklightChoice, CameraChoice, PreparedView, build_calibration},
    zone_rows::{ShapeKind, default_shape, placeholder_zone},
};
use crate::gui::vault_desk::Vault;
use glam::DVec3;
use pleochroma::{color::led::LedKind, optics::zoning::ZonedAbsorption};
use pleochroma_cut_core::rough_plan::{
    colour_fit::{
        forward::{ViewPrediction, WhiteFrame},
        zones::{ZoneEdit, apply},
    },
    locate::{Projection, RigProfile, Rigid, ViewPose},
    photometry::{PixelMask, ResampledImage, WorkingGrid},
    shape::RoughMesh,
};
use pleochroma_vault::db::sqlite::Database;
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// A closed cube of 10 mm.
#[must_use]
pub fn cube() -> Arc<RoughMesh> {
    cube_at(5.0, DVec3::ZERO)
}

/// A closed axis-aligned cube of half side `half` around `center`, two triangles per face, wound
/// outward.
#[must_use]
pub fn cube_at(half: f64, center: DVec3) -> Arc<RoughMesh> {
    let points: Vec<DVec3> = (0..8)
        .map(|i| {
            center
                + DVec3::new(
                    if i & 1 == 0 { -half } else { half },
                    if i & 2 == 0 { -half } else { half },
                    if i & 4 == 0 { -half } else { half },
                )
        })
        .collect();
    let quads: [[u32; 4]; 6] = [
        [1, 3, 7, 5],
        [0, 4, 6, 2],
        [2, 6, 7, 3],
        [0, 1, 5, 4],
        [4, 5, 7, 6],
        [0, 2, 3, 1],
    ];
    let tris: Vec<[u32; 3]> = quads
        .iter()
        .flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]])
        .collect();
    Arc::new(RoughMesh::new(&points, &tris).expect("a closed cube"))
}

/// What the planner holds: the cube as rough `mesh_id` of the saved plan `plan_id`.
#[must_use]
pub fn context(mesh_id: u64, plan_id: Option<i64>) -> PlannerContext {
    PlannerContext {
        mesh_id,
        mesh: cube(),
        rough_name: "Rough".to_owned(),
        plan_id,
        host_material: String::new(),
        axis: None,
    }
}

/// What the Rough Planner and the Locate window show; a test changes it while the wizard is open.
#[derive(Clone, Default)]
pub struct Planner {
    pub context: Rc<RefCell<Option<PlannerContext>>>,
    pub alignment: Rc<RefCell<Option<AlignmentSnapshot>>>,
}

/// The wizard of this test's thread: the real window with all callbacks, over a library in
/// memory, with `state`.
///
/// Nothing is pushed: a test that reads the window calls `view_model::push_all` first. The window
/// is not shown; a test that needs a visible window calls `host.window.show()`.
#[must_use]
pub fn wizard(planner: &Planner, state: State) -> Rc<Host> {
    let context = Rc::clone(&planner.context);
    let alignment = Rc::clone(&planner.alignment);
    let db = Database::new(Some(":memory:")).expect("an in-memory library");
    let link = PlannerLink {
        main: slint::Weak::default(),
        vault: Vault::for_test(Arc::new(Mutex::new(db)), None),
        context: Rc::new(move || context.borrow().clone()),
        alignment: Rc::new(move || alignment.borrow().clone()),
        open_locate: Rc::new(|| {}),
    };
    let host = host::create(&link).expect("the wizard window");
    *host.state.borrow_mut() = state;
    *host.pictures.borrow_mut() = PictureJobs::recorded();
    host
}

/// A working-resolution picture with no flag set.
#[must_use]
pub fn image(width: usize, height: usize) -> ResampledImage {
    let grid = WorkingGrid::fit([0, 0, width, height], width).expect("a small grid");
    let n = grid.width * grid.height;
    ResampledImage {
        grid,
        values: vec![[0.4; 3]; n],
        variance: vec![[0.01; 3]; n],
        coverage: vec![1.0; n],
        mask: PixelMask::new(grid.width, grid.height).expect("a small mask"),
    }
}

/// The base zone and one cylinder.
#[must_use]
pub fn one_zone() -> ZonedAbsorption {
    let empty = State::new().geometry_or_empty();
    apply(
        &empty,
        &ZoneEdit::Add {
            zone: placeholder_zone(default_shape(ShapeKind::Cylinder, DVec3::ZERO, 12.0)),
            position: None,
        },
    )
    .expect("a cylinder fits")
}

/// An orthographic view from `z` on the axis, towards the origin: 10 px per mm, 200 x 200 px.
fn view_from(name: &str, z: f64) -> ViewPose {
    ViewPose::look_at(
        name,
        DVec3::new(0.0, 0.0, z),
        DVec3::ZERO,
        DVec3::Y,
        Projection::Orthographic { px_per_mm: 10.0 },
        [200, 200],
    )
}

/// The rig "test" with the view "front" alone.
#[must_use]
pub fn one_view_rig() -> RigProfile {
    RigProfile::new("test", vec![view_from("front", 100.0)], 1.76)
}

/// The rig "test": two orthographic views, "front" and "back", 10 px per mm, 200 x 200 px.
#[must_use]
pub fn two_view_rig() -> RigProfile {
    let views = vec![view_from("front", 100.0), view_from("back", -100.0)];
    RigProfile::new("test", views, 1.76)
}

/// A state that can build a fit setup: a cube rough aligned to [`two_view_rig`] with a fallback
/// calibration and two prepared views with white frames.
///
/// No photo files are named, so the Surfaces and Fit steps open only when a test sets
/// `files[..].stone` and `.white`.
#[must_use]
pub fn ready_state() -> State {
    let picture = image(4, 3);
    let grid = picture.grid;
    let n = grid.width * grid.height;
    let white_frame = WhiteFrame::from_levels(
        [grid.width, grid.height],
        1.0,
        grid.width,
        grid.height,
        vec![[1.0; 3]; n],
    )
    .expect("a flat white frame");
    let view = |index: usize| {
        let mut prepared = PreparedView::from_cache(index, "view", picture.clone());
        prepared.white_frame = Some(white_frame.clone());
        prepared.white_rgb = Some([1.0; 3]);
        prepared
    };
    let mut state = State::new();
    state.rigs = vec![two_view_rig()];
    state.rig_index = Some(0);
    state.context = Some(context(1, None));
    state.alignment = Some(AlignmentSnapshot {
        rig_name: "test".to_owned(),
        transform: Rigid::IDENTITY,
        scan: pleochroma_cut_core::rough_plan::shape::hull::scan_of(1),
        photos: Vec::new(),
    });
    state.calibration = Some(
        build_calibration(
            &CameraChoice::Fallback,
            &BacklightChoice::Led(LedKind::B3),
            [1.0; 3],
            None,
        )
        .expect("the fallback calibration needs no file"),
    );
    state.prepared[0] = Some(Arc::new(view(0)));
    state.prepared[1] = Some(Arc::new(view(1)));
    state
}

/// One cylinder zone, zone 1 selected, in the Fit step.
#[must_use]
pub fn cylinder_state() -> State {
    let mut state = State::new();
    state.geometry = Some(one_zone());
    state.selected_zone = 1;
    state.step = Step::Fit;
    state
}

/// Everything done up to a shown fit: `ready_state()` with a stone photo and a white frame named
/// for the views 0 and 1, the cylinder of `cylinder_state()` selected on the Fit step, and the
/// fit of `fitted_state()`. Every step is open.
#[must_use]
pub fn shown_fit_state() -> State {
    let mut state = ready_state();
    for files in state.files.iter_mut().take(2) {
        files.stone = Some(PathBuf::from("stone.tif"));
        files.white = vec![PathBuf::from("white.tif")];
    }
    state.geometry = cylinder_state().geometry;
    state.selected_zone = 1;
    state.step = Step::Fit;
    state.fit = fitted_state().fit;
    state
}

/// View 0 prepared and a fit with its render, not accepted.
#[must_use]
pub fn fitted_state() -> State {
    let picture = image(4, 3);
    let n = picture.grid.width * picture.grid.height;
    let mut state = State::new();
    state.prepared[0] = Some(Arc::new(PreparedView::from_cache(0, "A", picture.clone())));
    state.fit = Some(ShownFit {
        output: Arc::new(FitOutput {
            fit: sample_fit(),
            zoned: one_zone(),
            predictions: vec![ViewPrediction {
                view: 0,
                grid: picture.grid,
                rgb: vec![[0.3; 3]; n],
                valid: vec![true; n],
            }],
            gains: vec![(0, 1.0)],
        }),
        accepted: false,
    });
    state
}

/// [`fitted_state`] with a second view and its render and a third view without one, on the
/// Compare step.
#[must_use]
pub fn compared_state() -> State {
    let mut state = fitted_state();
    let picture = image(4, 3);
    let n = picture.grid.width * picture.grid.height;
    state.prepared[1] = Some(Arc::new(PreparedView::from_cache(1, "B", picture.clone())));
    state.prepared[2] = Some(Arc::new(PreparedView::from_cache(2, "C", picture.clone())));
    let shown = state.fit.as_mut().expect("a fit");
    let output = Arc::make_mut(&mut shown.output);
    output.predictions.push(ViewPrediction {
        view: 1,
        grid: picture.grid,
        rgb: vec![[0.2; 3]; n],
        valid: vec![true; n],
    });
    output.gains.push((1, 1.0));
    state.step = Step::Compare;
    state
}

#[cfg(test)]
mod tests {
    use super::{cube, cube_at};
    use glam::DVec3;

    #[test]
    fn the_shared_cube_is_closed() {
        let mesh = cube();
        assert_eq!(mesh.vertices().len(), 8);
        assert_eq!(mesh.triangles().len(), 12);
        assert_eq!(mesh.bounds(), (DVec3::splat(-5.0), DVec3::splat(5.0)));
        assert!((mesh.volume() - 1000.0).abs() < 1e-9);

        let small = cube_at(2.0, DVec3::new(0.0, 0.0, 20.0));
        assert_eq!(
            small.bounds(),
            (DVec3::new(-2.0, -2.0, 18.0), DVec3::new(2.0, 2.0, 22.0))
        );
        assert!((small.volume() - 64.0).abs() < 1e-9);
    }
}
