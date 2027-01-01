//! The planner's catalogue design meshes: a bounded cache of solved design meshes and
//! their placements, read from the library.
//!
//! The mesh itself is built by `pleochroma_editor::rough_planner::view::design_mesh`; this
//! module reads the design record from the library, resolves its planes, solves the mesh and
//! keeps it with the placement it was solved with until the design's library row changes.

use crate::gui::editor::{GeometryFidelity, resolve_catalogue_planes};
use glam::DVec3;
use pleochroma::geometry::GpuFacetPlane;
use pleochroma_cut_core::rough_plan::DesignPlacement;
use pleochroma_editor::rough_planner::view::design_mesh::{
    DesignMesh, MeshMiss, MeshSource, solve_design,
};
use pleochroma_vault::db::sqlite::Database;
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError},
};
use tracing::warn;

/// Room for this many designs, or for those of the plan on screen when they are more.
///
/// It bounds the memory a long session of browsing designs and plans keeps, and going back to
/// an earlier plan stays quick.
pub(super) const USUAL_ROOM: usize = 64;

/// The plan on screen, as the workers need it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct PlanStamp {
    /// Counts the lists of layouts; the design meshes are checked against the library once for each.
    pub(super) epoch: u64,
    /// How many different designs its layouts use.
    pub(super) designs: usize,
}

/// One design's slot contents: not loaded yet, loaded with its mesh, or loaded and known
/// to have none.
enum SlotContent {
    /// No load has finished yet.
    Unloaded,
    /// Loaded: the design is gone or has no solid.
    Gone,
    /// Loaded: the design's mesh and the placement solved with it.
    Mesh(Solved),
}

/// A design's mesh with the placement and the library revision of the same read.
///
/// They live in one slot, so no eviction or reload can pair them across revisions.
#[derive(Clone)]
pub(super) struct Solved {
    /// The solved mesh, in the caliper frame.
    pub(super) mesh: Arc<DesignMesh>,
    /// Where the design sits in that frame.
    pub(super) placement: DesignPlacement,
    /// The revision stamp (`diagram_entries.updated_at`) the design was read at.
    pub(super) stamp: Option<i64>,
}

/// One design's slot: [`SlotContent::Unloaded`] until it is loaded, then the mesh, or
/// [`SlotContent::Gone`] for a design that is gone or has no solid.
type Slot = Arc<Mutex<SlotContent>>;

/// The slots of the cache and their access order, least recently used first.
struct CacheState {
    slots: HashMap<i64, Slot>,
    order: VecDeque<i64>,
    /// The most designs kept.
    room: usize,
}

impl Default for CacheState {
    fn default() -> Self {
        Self {
            slots: HashMap::new(),
            order: VecDeque::new(),
            room: USUAL_ROOM,
        }
    }
}

impl CacheState {
    /// Records that design `id` was used just now: the newest end of the access order.
    fn touch(&mut self, id: i64) {
        if let Some(at) = self.order.iter().position(|&known| known == id) {
            self.order.remove(at);
        }
        self.order.push_back(id);
    }

    /// Drops the least recently used designs until at most `room` remain, skipping `pinned`
    /// and every design another thread is loading right now (its slot is locked).
    ///
    /// Returns the evicted ids, oldest first.
    fn evict_to_cap(&mut self, pinned: Option<i64>) -> Vec<i64> {
        let mut evicted = Vec::new();
        if self.slots.len() <= self.room {
            return evicted;
        }
        let oldest_first: Vec<i64> = self.order.iter().copied().collect();
        for id in oldest_first {
            if self.slots.len() <= self.room {
                break;
            }
            if Some(id) == pinned {
                continue;
            }
            let Some(slot) = self.slots.get(&id) else {
                continue;
            };
            // A slot locked by another thread is being loaded for it: never evict it. A slot
            // whose loader panicked is not being loaded and goes like any other.
            if matches!(slot.try_lock(), Err(TryLockError::WouldBlock)) {
                continue;
            }
            self.slots.remove(&id);
            if let Some(at) = self.order.iter().position(|&known| known == id) {
                self.order.remove(at);
            }
            evicted.push(id);
        }
        evicted
    }
}

/// A cache of design meshes with one slot per design, so a design is loaded once even
/// when two threads ask for it at the same time, and single designs can be dropped.
///
/// Only as many designs as the cache has room for are kept: a new one evicts the least
/// recently used designs.
#[derive(Default)]
struct MeshCache {
    state: Mutex<CacheState>,
}

impl MeshCache {
    /// The mesh of design `id`: the cached one, or what `load` builds, once per design.
    ///
    /// A second asker waits for a running load. An `Err` from `load` is not remembered and
    /// reads as unreadable this time; `Ok(None)` is remembered as gone.
    #[cfg(test)]
    fn get_or_load<E>(
        &self,
        id: i64,
        load: impl FnOnce() -> Result<Option<DesignMesh>, E>,
    ) -> Result<Arc<DesignMesh>, MeshMiss> {
        self.get_or_load_with(id, || {
            load().map(|mesh| {
                mesh.map(|mesh| LoadedDesign {
                    mesh,
                    placement: DesignPlacement::IDENTITY,
                    stamp: None,
                })
            })
        })
        .map(|solved| solved.mesh)
    }

    /// The design `id` with everything of its read: the cached one, or what `load` reads,
    /// once per design, keeping the cache within its room.
    fn get_or_load_with<E>(
        &self,
        id: i64,
        load: impl FnOnce() -> Result<Option<LoadedDesign>, E>,
    ) -> Result<Solved, MeshMiss> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(slot) = state.slots.get(&id) {
            let slot = Arc::clone(slot);
            state.touch(id);
            drop(state);
            return Self::load_into(&slot, load);
        }
        // A new slot: lock it before it enters the map, so no other request takes it for
        // an idle slot and evicts it before this one loads it.
        let slot: Slot = Arc::new(Mutex::new(SlotContent::Unloaded));
        let held = slot.lock().unwrap_or_else(PoisonError::into_inner);
        state.slots.insert(id, Arc::clone(&slot));
        state.touch(id);
        state.evict_to_cap(Some(id));
        drop(state);
        Self::load_into_locked(held, load)
    }

    /// Loads design `id` into its slot if it is not loaded yet.
    fn load_into<E>(
        slot: &Slot,
        load: impl FnOnce() -> Result<Option<LoadedDesign>, E>,
    ) -> Result<Solved, MeshMiss> {
        let held = slot.lock().unwrap_or_else(PoisonError::into_inner);
        Self::load_into_locked(held, load)
    }

    /// Fills `held` once: a slot already known keeps its answer, a failed load is not
    /// remembered, and `Ok(None)` is remembered as gone.
    fn load_into_locked<E>(
        mut held: MutexGuard<'_, SlotContent>,
        load: impl FnOnce() -> Result<Option<LoadedDesign>, E>,
    ) -> Result<Solved, MeshMiss> {
        if let SlotContent::Mesh(solved) = &*held {
            return Ok(solved.clone());
        }
        if matches!(&*held, SlotContent::Gone) {
            return Err(MeshMiss::Gone);
        }
        let Ok(loaded) = load() else {
            return Err(MeshMiss::Unreadable);
        };
        let built = loaded.map(|design| Solved {
            mesh: Arc::new(design.mesh),
            placement: design.placement,
            stamp: design.stamp,
        });
        *held = built.clone().map_or(SlotContent::Gone, SlotContent::Mesh);
        built.ok_or(MeshMiss::Gone)
    }

    /// Keeps at most `room` designs from now on, dropping the least recently used beyond it.
    fn set_room(&self, room: usize) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.room = room;
        state.evict_to_cap(None);
        drop(state);
    }

    /// The designs that have a slot.
    fn ids(&self) -> Vec<i64> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .slots
            .keys()
            .copied()
            .collect()
    }

    /// The revision each loaded design was read at. A design without a mesh (gone, not
    /// read yet, or being read right now) has no entry.
    fn loaded_revisions(&self) -> HashMap<i64, Option<i64>> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state
            .slots
            .iter()
            .filter_map(|(&id, slot)| {
                let held = match slot.try_lock() {
                    Ok(held) => held,
                    Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
                    Err(TryLockError::WouldBlock) => return None,
                };
                match &*held {
                    SlotContent::Mesh(solved) => Some((id, solved.stamp)),
                    SlotContent::Unloaded | SlotContent::Gone => None,
                }
            })
            .collect()
    }

    /// Forgets design `id`. A load that is under way finishes into a slot nobody reads
    /// any more, so it cannot bring an old design back.
    fn remove(&self, id: i64) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.slots.remove(&id);
        if let Some(at) = state.order.iter().position(|&known| known == id) {
            state.order.remove(at);
        }
        drop(state);
    }
}

/// One design read for the cache: its mesh, the placement solved with it and the library
/// revision it was read at.
struct LoadedDesign {
    mesh: DesignMesh,
    placement: DesignPlacement,
    stamp: Option<i64>,
}

/// Reads design `entry_id` from the catalogue.
type DesignLoader = dyn Fn(i64) -> Result<Option<LoadedDesign>, ()> + Send + Sync;

/// The design meshes of the session, kept across plans until a design's library row changes.
///
/// A design is read from the catalogue and solved once, whichever thread asks first.
pub(super) struct MeshLibrary {
    db: Arc<Mutex<Database>>,
    cache: MeshCache,
    /// The newest plan epoch whose designs were checked against the library.
    checked: Mutex<u64>,
    /// Reads a design from the catalogue.
    loader: Box<DesignLoader>,
}

impl MeshLibrary {
    /// An empty library reading designs from `db`.
    #[must_use]
    pub(super) fn new(db: Arc<Mutex<Database>>) -> Self {
        let source = Arc::clone(&db);
        Self {
            db,
            cache: MeshCache::default(),
            checked: Mutex::default(),
            loader: Box::new(move |entry_id| load_design(&source, entry_id)),
        }
    }

    /// An empty library whose designs come from `loader` instead of the catalogue.
    #[cfg(test)]
    fn with_loader(
        db: Arc<Mutex<Database>>,
        loader: impl Fn(i64) -> Result<Option<LoadedDesign>, ()> + Send + Sync + 'static,
    ) -> Self {
        Self {
            db,
            cache: MeshCache::default(),
            checked: Mutex::default(),
            loader: Box::new(loader),
        }
    }

    /// An empty library whose designs are solved from the planes and the revision stamp that
    /// `planes_of` names.
    #[cfg(test)]
    pub(super) fn from_planes(
        db: Arc<Mutex<Database>>,
        planes_of: impl Fn(i64) -> Result<(Vec<(DVec3, f64)>, i64), ()> + Send + Sync + 'static,
    ) -> Self {
        Self::with_loader(db, move |entry_id| {
            let (planes, stamp) = planes_of(entry_id)?;
            let (mesh, placement) = solve_design(&planes, &[]).ok_or(())?;
            Ok(Some(LoadedDesign {
                mesh,
                placement,
                stamp: Some(stamp),
            }))
        })
    }

    /// Puts a solved design into the cache as if it had been read at `stamp`.
    #[cfg(test)]
    pub(super) fn preload(&self, entry_id: i64, mesh: DesignMesh, placement: DesignPlacement, stamp: i64) {
        let loaded = self.cache.get_or_load_with(entry_id, || {
            Ok::<_, ()>(Some(LoadedDesign {
                mesh,
                placement,
                stamp: Some(stamp),
            }))
        });
        assert!(loaded.is_ok(), "the preloaded design is cached");
    }

    /// Drops the meshes of designs whose library row changed or vanished since they were read,
    /// and makes room for the designs of `plan`.
    ///
    /// Runs once per epoch: the first thread to ask checks, the others wait for it and return.
    pub(super) fn refresh(&self, plan: PlanStamp) {
        crate::gui::window_thread::note_blocking("a design mesh");
        let mut checked = self.checked.lock().unwrap_or_else(PoisonError::into_inner);
        if *checked >= plan.epoch {
            return;
        }
        self.drop_stale_meshes();
        self.cache.set_room(plan.designs.max(USUAL_ROOM));
        *checked = plan.epoch;
    }

    /// Removes every cached mesh whose library row changed or vanished since it was read.
    fn drop_stale_meshes(&self) {
        let ids = self.cache.ids();
        if ids.is_empty() {
            return;
        }
        // One statement for the whole batch; a failed read leaves every design stale.
        let now = {
            let db = self.db.lock().unwrap_or_else(PoisonError::into_inner);
            db.entries_updated_at(&ids).unwrap_or_default()
        };
        let known = self.cache.loaded_revisions();
        for id in ids {
            if known
                .get(&id)
                .is_none_or(|known| now.get(&id) != Some(known))
            {
                self.cache.remove(id);
            }
        }
    }

    /// Drops design `id` when its library row changed or vanished since it was read, so the
    /// next ask reads it again. A design not read yet (or being read) is left alone.
    pub(super) fn drop_if_changed(&self, id: i64) {
        crate::gui::window_thread::note_blocking("a design mesh");
        let Some(known) = self.cache.loaded_revisions().get(&id).copied() else {
            return;
        };
        let now = {
            let db = self.db.lock().unwrap_or_else(PoisonError::into_inner);
            db.entries_updated_at(&[id]).unwrap_or_default()
        };
        if now.get(&id) != Some(&known) {
            self.cache.remove(id);
        }
    }
}

/// Reads design `entry_id` from `db` and builds its mesh from the facet planes minus its
/// concave tools.
///
/// The preform's planes come first in a design file's list and are skipped. `Ok(None)`
/// means the library has no such design; `Err` means the read failed, the concave tiers
/// do not resolve or the planes do not close, so the answer must not be remembered.
fn load_design(db: &Mutex<Database>, entry_id: i64) -> Result<Option<LoadedDesign>, ()> {
    // The stamp is read in the same locked section as the record it describes.
    let (stamp, full) = {
        let db = db.lock().unwrap_or_else(PoisonError::into_inner);
        (
            db.entry_updated_at(entry_id).ok().flatten(),
            db.get_diagram_full(entry_id),
        )
    };
    let full = match full {
        Ok(Some(full)) => full,
        Ok(None) => return Ok(None),
        Err(error) => {
            warn!("Rough planner: could not read design #{entry_id}: {error}");
            return Err(());
        }
    };
    let resolved = resolve_catalogue_planes(&full);
    if let GeometryFidelity::Approximate(reason) = resolved.fidelity() {
        // Drawing it flat would show a stone the plan did not measure.
        warn!("Rough planner: design #{entry_id} has unresolved geometry ({reason})");
        return Err(());
    }
    let halfspaces: Vec<(DVec3, f64)> = resolved
        .planes
        .iter()
        .copied()
        .map(GpuFacetPlane::to_halfspace_f64)
        .collect();
    let start = resolved.preform_plane_count.min(halfspaces.len());
    let Some((mesh, placement)) = solve_design(&halfspaces[start..], &resolved.tools)
        .filter(|(mesh, _)| !mesh.facets.is_empty())
    else {
        warn!("Rough planner: design #{entry_id} has no closed solid to draw");
        return Err(());
    };
    Ok(Some(LoadedDesign {
        mesh,
        placement,
        stamp,
    }))
}

impl MeshLibrary {
    /// The placement of design `entry_id`, or `None` when it is gone, unreadable or has no solid.
    ///
    /// It is the placement of the mesh the view draws, from the same read and the same solve
    /// (one library lookup per design revision), so the editor handoff always matches the
    /// stone that is shown.
    pub(in crate::gui::rough_plan) fn placement(&self, entry_id: i64) -> Option<DesignPlacement> {
        Some(self.solved(entry_id).ok()?.placement)
    }

    /// The mesh of design `entry_id` with its placement and revision, all from one slot.
    ///
    /// Reads and solves the design on a miss.
    ///
    /// # Errors
    ///
    /// Why there is no mesh, as [`MeshSource::mesh`] says it.
    pub(super) fn solved(&self, entry_id: i64) -> Result<Solved, MeshMiss> {
        crate::gui::window_thread::note_blocking("a design mesh");
        self.cache
            .get_or_load_with(entry_id, || (self.loader)(entry_id))
    }

    /// The height of design `entry_id` from table to culet in model units, or `None` when it
    /// has no mesh or no measurable height. Millimetres per unit of a pose turn it into the
    /// stone's own height, which a freely tilted stone does not share with its bounding box.
    pub(in crate::gui::rough_plan) fn height_units(&self, entry_id: i64) -> Option<f64> {
        let height = self.mesh(entry_id).ok()?.caliper_height();
        (height.is_finite() && height > 0.0).then_some(height)
    }
}

impl MeshSource for MeshLibrary {
    fn mesh(&self, entry_id: i64) -> Result<Arc<DesignMesh>, MeshMiss> {
        self.solved(entry_id).map(|solved| solved.mesh)
    }
}

#[cfg(test)]
mod tests;
