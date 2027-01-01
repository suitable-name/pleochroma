//! What the Color Pattern window's workers keep between requests.
//!
//! A slider drag asks for a new render many times a second, and a step of the slice rail for a
//! new outline, though the design did not change. A design that was taken never changes, so its
//! solved stone is kept under its number and shared by both threads ([`SharedStone`]); the
//! render thread keeps the mesh by the mesh cache's own key and the width by the plane
//! arrangement.

use crate::{
    bridge::frame_cache::stone_width::StoneWidthCache,
    gui::solid_preview::{
        cut_slider::cut_geometry_no_solve,
        mesh_cache::{CachedMesh, MeshCache},
    },
};
use pleochroma::geometry::{meet_solver::SolvedTier, plane::GpuFacetPlane};
use pleochroma_cut_core::Design;
use pleochroma_solid::preview::StoneGeometryBuf;
#[cfg(test)]
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// A design solved for the window's pictures.
pub(super) struct SolvedStone {
    /// The planes, tools and placements of the stone.
    pub geometry: StoneGeometryBuf,
    /// The solved tiers, `None` for a design that does not solve.
    pub tiers: Option<Vec<SolvedTier>>,
}

/// The number of a design and its solved stone, once there is one.
type SolvedSlot = Option<(u64, Arc<SolvedStone>)>;

/// The stone of the design on view, solved once for every worker.
#[derive(Clone, Default)]
pub(super) struct SharedStone {
    slot: Arc<Mutex<SolvedSlot>>,
    #[cfg(test)]
    solves: Arc<AtomicU32>,
}

/// The solve and the cut of `design`. A design that does not solve is not solved a second time.
fn solved_stone(design: &Design) -> SolvedStone {
    let tiers = design.solve().ok();
    let geometry = cut_geometry_no_solve(design, tiers.as_deref(), None);
    SolvedStone { geometry, tiers }
}

impl SharedStone {
    /// The stone of `design`, which has the number `id`: solved once per number.
    pub(super) fn of(&self, id: u64, design: &Design) -> Arc<SolvedStone> {
        self.of_with(id, || solved_stone(design))
    }

    /// [`Self::of`] with the solve. The lock is held while it runs: a second thread waits for
    /// the first one's stone. A poisoned lock is read through, because the slot is only written
    /// with a finished stone.
    fn of_with(&self, id: u64, solve: impl FnOnce() -> SolvedStone) -> Arc<SolvedStone> {
        let mut slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((kept, stone)) = slot.as_ref()
            && *kept == id
        {
            return Arc::clone(stone);
        }
        #[cfg(test)]
        self.solves.fetch_add(1, Ordering::SeqCst);
        let stone = Arc::new(solve());
        *slot = Some((id, Arc::clone(&stone)));
        drop(slot);
        stone
    }

    /// How many solves ran.
    #[cfg(test)]
    pub(super) fn solves(&self) -> u32 {
        self.solves.load(Ordering::SeqCst)
    }
}

/// The mesh and the width of the stone, kept for the next request.
pub(super) struct RenderCaches {
    widths: StoneWidthCache,
    meshes: MeshCache,
}

impl RenderCaches {
    /// Empty caches.
    pub(super) fn new() -> Self {
        Self {
            widths: StoneWidthCache::new(),
            meshes: MeshCache::default(),
        }
    }

    /// The bounding radius of the mesh of `stone` (1 when it has none); built once per stone.
    pub(super) fn radius(&mut self, stone: &StoneGeometryBuf) -> f64 {
        self.meshes
            .get_or_build_geometry(stone)
            .map_or(1.0, CachedMesh::bounding_radius)
    }

    /// The model width of the stone bounded by `planes` (measured once per arrangement).
    pub(super) fn width(&mut self, planes: &[GpuFacetPlane]) -> Option<f64> {
        self.widths.ensure(planes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::PreformSpec;
    use std::{
        panic::{AssertUnwindSafe, catch_unwind},
        sync::{Barrier, mpsc},
    };

    fn block() -> Design {
        let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
        design.girdle_diameter_mm = Some(9.0);
        design
    }

    /// A second request of the same stone builds no mesh.
    #[test]
    fn the_mesh_of_one_stone_is_built_once() {
        let design = block();
        let shared = SharedStone::default();
        let stone = shared.of(1, &design);
        let mut caches = RenderCaches::new();
        let radius = caches.radius(&stone.geometry);
        assert!((caches.radius(&stone.geometry) - radius).abs() < f64::EPSILON);
        assert_eq!(caches.meshes.build_count(), 1);
    }

    #[test]
    fn two_workers_solve_one_design_once() {
        let design = block();
        let shared = SharedStone::default();
        let barrier = Barrier::new(2);
        let (inside_tx, inside_rx) = mpsc::channel();
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let gate_rx = Mutex::new(gate_rx);
        let ask = |inside: mpsc::Sender<()>| {
            barrier.wait();
            shared.of_with(1, || {
                inside.send(()).expect("the test listens");
                gate_rx
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .recv()
                    .expect("the gate opens");
                solved_stone(&design)
            })
        };
        let (first, second) = std::thread::scope(|scope| {
            let second_tx = inside_tx.clone();
            let first = scope.spawn(|| ask(inside_tx));
            let second = scope.spawn(|| ask(second_tx));
            inside_rx.recv().expect("one thread solves");
            gate_tx.send(()).expect("the solving thread waits");
            (
                first.join().expect("the first ends"),
                second.join().expect("the second ends"),
            )
        });
        assert_eq!(shared.solves(), 1);
        assert!(Arc::ptr_eq(&first, &second));
        assert!(inside_rx.try_recv().is_err());
    }

    #[test]
    fn another_design_is_solved_again_and_a_poisoned_slot_still_works() {
        let design = block();
        let shared = SharedStone::default();
        for (id, solves) in [(1, 1), (1, 1), (2, 2), (1, 3)] {
            shared.of(id, &design);
            assert_eq!(shared.solves(), solves, "{id}");
        }
        let panicked = catch_unwind(AssertUnwindSafe(|| {
            shared.of_with(3, || panic!("wanted"))
        }));
        assert!(panicked.is_err());
        assert_ne!(shared.of(3, &design).geometry.planes, [] as [pleochroma::geometry::GpuFacetPlane; 0]);

        let mut unsolvable = Design::new(
            PreformSpec::block(2.0, 1.0, 4.0),
            pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
            pleochroma_cut_core::ConstraintTier::standard_round_brilliant(),
        );
        // Without a scale reference in any block there is nothing to solve from.
        for tier in &mut unsolvable.tiers {
            tier.constraint = MeetConstraint::MeetExisting;
        }
        let fresh = SharedStone::default();
        assert!(fresh.of(1, &unsolvable).tiers.is_none());
        assert_eq!(fresh.solves(), 1);
    }
}
