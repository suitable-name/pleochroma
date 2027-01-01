//! The planner window's hooks on the core's pipeline: the [`Tracker`] changes nothing about the
//! layouts (it only follows the plan), and a panic in a lane reaches the caller. The pipeline's
//! own lane-count, stop and event tests live in the core (`rough_plan::pipeline`).

use super::{Reporter, tracker::Tracker};
use pleochroma_cut_core::rough_plan::{
    BoxFace, CandidateDesign, DesignHull, PlanHooks, PlanInput, PlanPath, PlanProgress,
    PlanSettings, RoughBase, RoughCut, RoughLayout, RoughModel, plan_with,
};
use slint::Weak;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, atomic::AtomicBool},
};

/// A hook that follows nothing and never stops.
struct Silent;

impl PlanHooks for Silent {
    fn event(&self, _event: PlanProgress) -> bool {
        true
    }

    fn should_stop(&self) -> bool {
        false
    }

    fn time_stopped(&self) -> bool {
        false
    }

    fn lane_spawn_failed(&self) -> bool {
        false
    }
}

/// A box design of `[width, height, length]` and its hull in the caliper frame.
fn box_design(entry_id: i64, [w, h, l]: [f64; 3]) -> (CandidateDesign, DesignHull) {
    let mut vertices = Vec::new();
    for sx in [-0.5, 0.5] {
        for sy in [-0.5, 0.5] {
            for sz in [-0.5, 0.5] {
                vertices.push([sx * w, sy * h, sz * l]);
            }
        }
    }
    let volume = w * h * l;
    (
        CandidateDesign {
            entry_id,
            width: w,
            length: l,
            height: h,
            volume,
            orientation: None,
        },
        DesignHull {
            entry_id,
            vertices,
            volume,
            width: w,
        },
    )
}

/// A plain block and a block with one chamfered edge (the shaped path), each with two designs.
fn models() -> [RoughModel; 2] {
    let block = |x_mm, y_mm, z_mm| RoughBase::Block { x_mm, y_mm, z_mm };
    let edge = RoughCut::Edge {
        faces: [BoxFace::Top, BoxFace::Front],
        setbacks_mm: [2.0, 2.0],
    };
    [
        RoughModel::new(block(9.0, 7.0, 5.0), Vec::new()),
        RoughModel::new(block(8.0, 6.0, 5.0), vec![edge]),
    ]
}

/// A plan followed by the window's [`Tracker`] on three lanes lists the layouts of a plan
/// with silent hooks on one lane, on the plain and on the shaped path.
#[test]
fn the_tracker_hooks_plan_like_silent_hooks() {
    let (designs, hulls): (Vec<CandidateDesign>, Vec<DesignHull>) = [
        box_design(1, [1.0, 0.5, 1.5]),
        box_design(2, [1.0, 0.7, 1.0]),
    ]
    .into_iter()
    .unzip();
    let settings = PlanSettings {
        max_designs: 1,
        ..PlanSettings::default()
    };
    let reporter = Reporter::new(Weak::default(), Arc::new(AtomicBool::new(false)));
    for model in models() {
        let input = PlanInput {
            model: &model,
            settings: &settings,
            designs: &designs,
            hulls: &hulls,
        };
        let tracker = Tracker::new(&reporter, 0.0, input.path());
        let followed: Vec<RoughLayout> =
            plan_with(&input, 3, &tracker).expect("the tracked plan finishes");
        let silent = plan_with(&input, 1, &Silent).expect("the silent plan finishes");
        assert!(
            !silent.is_empty(),
            "{:?}: the fixture must plan",
            input.path()
        );
        assert_eq!(followed, silent, "{:?}", input.path());
    }
    assert_eq!(
        PlanInput {
            model: &models()[0],
            settings: &settings,
            designs: &designs,
            hulls: &hulls,
        }
        .path(),
        PlanPath::PlainBlock
    );
}

/// A hook whose cut-order progress panics, as a bug inside one lane would.
struct PanicsInTheDp;

impl PlanHooks for PanicsInTheDp {
    fn event(&self, event: PlanProgress) -> bool {
        assert!(
            !matches!(event, PlanProgress::Dp { .. }),
            "a lane went wrong"
        );
        true
    }

    fn should_stop(&self) -> bool {
        false
    }

    fn time_stopped(&self) -> bool {
        false
    }

    fn lane_spawn_failed(&self) -> bool {
        false
    }
}

/// A panic in the plan reaches the caller (the worker thread catches exactly this and
/// reports an internal error), also with several lanes.
#[test]
fn a_panic_in_a_lane_reaches_the_caller() {
    let (design, hull) = box_design(1, [1.0, 0.5, 1.5]);
    let settings = PlanSettings::default();
    let [model, _] = models();
    let input = PlanInput {
        model: &model,
        settings: &settings,
        designs: &[design],
        hulls: &[hull],
    };
    let outcome = catch_unwind(AssertUnwindSafe(|| plan_with(&input, 3, &PanicsInTheDp)));
    assert!(outcome.is_err(), "the panic is not swallowed");
}
