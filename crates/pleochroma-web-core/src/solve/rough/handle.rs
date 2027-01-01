//! The handlers of the Rough Planner jobs: each job runs the shared core step on the planner
//! Worker.
//!
//! A plan measures the file designs first (reporting `Measuring designs n of m` inside the
//! scan band of the bar), then runs the core plan job on one lane with hooks over the
//! Worker's clock; its progress events go out through `on_job` after the scan band. A cancel
//! is polled before every file: the plan then answers a stopped run with the measurements it
//! finished. Design meshes are drawn from design files only. The other jobs are single core
//! calls: `readout::evaluate`, `mesh_io::import_scan`,
//! `readout::scaled_model`, the editor's `view::design_mesh` and `job::refit`.

use std::{
    cell::Cell,
    collections::BTreeMap,
    sync::{
        Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use glam::DVec3;
use pleochroma::{
    geometry::{GpuFacetPlane, stone_metrics::SolidMesh},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::rough_plan::{
    MAX_MESH_TRIANGLES, PlacedStone, PlanHint, PlanHooks, PlanPath, PlanProgress as PlanEvent,
    PlanSettings, RoughModel,
    job::{self, DesignKit, DesignStore, JobRun, StoredMeasures, owned_measures},
    measure::{self, DesignMeasure},
    mesh_io::{
        self, InclusionKind, MeshUnit, ReadObserver, ScanImport, add_inclusion,
        inclusion_with_source_frame, parse_mesh_progress, primitive_in_rough, remove_inclusion,
        size_refusal,
    },
    readout,
};
use pleochroma_editor::rough_planner::{
    axis::landing::Refitted,
    metrics::measure_rough,
    progress::{PlanProgress, SCAN_BAND},
    view::design_mesh::{DesignMesh, design_mesh_from_planes},
};
use pleochroma_vault::model::{
    file::AttachedFile,
    solid_extents::{SolidExtentsSource, StoredSolidExtents},
};

use super::{DesignSource, InclusionEdit, PlanRequest, RoughAnswer, RoughJob};
use crate::{
    library_measure,
    solve::{JobProgress, SolveHooks},
};

/// The status line of every mesh read.
const READ_MESH_MESSAGE: &str = "Reading the mesh file...";

/// Runs one Rough Planner job and answers it.
#[must_use]
pub fn handle(job: RoughJob, hooks: &SolveHooks<'_>) -> RoughAnswer {
    match job {
        RoughJob::Readout(request) => RoughAnswer::Readout(
            readout::evaluate(&request, None).map_err(|error| error.to_string()),
        ),
        RoughJob::ImportMesh {
            bytes,
            unit,
            inclusion_of,
        } => RoughAnswer::Imported(import_mesh(&bytes, unit, inclusion_of.as_ref(), hooks)),
        RoughJob::Scale { model, factor } => {
            RoughAnswer::Scaled(readout::scaled_model(&model, factor))
        }
        RoughJob::Plan(request) => {
            let (run, elapsed_ms, fresh) = plan(&request, hooks);
            RoughAnswer::Planned {
                run,
                elapsed_ms,
                fresh,
            }
        }
        RoughJob::DesignMeshes { designs } => RoughAnswer::Meshes(design_meshes(&designs, hooks)),
        RoughJob::EditInclusion { model, edit } => {
            RoughAnswer::InclusionEdited(edit_inclusion(&model, &edit, hooks))
        }
        RoughJob::Refit {
            kit,
            model,
            settings,
            stone,
            orient,
            ..
        } => RoughAnswer::Refitted(refit_and_measure(&kit, &model, &settings, &stone, orient)),
        RoughJob::Measure { designs } => RoughAnswer::Measured(measure_sent(&designs, hooks)),
        RoughJob::MeasureRough { model, pieces } => {
            RoughAnswer::RoughMeasured(measure_rough(&model, &pieces))
        }
    }
}

/// Fits the piece again and, when a stone was found, measures the rough it is cut from.
fn refit_and_measure(
    kit: &DesignKit,
    model: &RoughModel,
    settings: &PlanSettings,
    stone: &PlacedStone,
    orient: Option<usize>,
) -> Option<Refitted> {
    let stone = job::refit(kit, model, settings, stone, orient)?;
    let rough_volume_mm3 = model.measure().ok().map(|measure| measure.volume_mm3);
    Some(Refitted {
        stone,
        rough_volume_mm3,
    })
}

/// Runs one Rough Planner job by reference and answers it, without cloning the job.
#[must_use]
pub fn handle_ref(job: &RoughJob, hooks: &SolveHooks<'_>) -> RoughAnswer {
    match job {
        RoughJob::Readout(request) => RoughAnswer::Readout(
            readout::evaluate(request, None).map_err(|error| error.to_string()),
        ),
        RoughJob::ImportMesh {
            bytes,
            unit,
            inclusion_of,
        } => RoughAnswer::Imported(import_mesh(bytes, *unit, inclusion_of.as_ref(), hooks)),
        RoughJob::Scale { model, factor } => {
            RoughAnswer::Scaled(readout::scaled_model(model, *factor))
        }
        RoughJob::Plan(request) => {
            let (run, elapsed_ms, fresh) = plan(request, hooks);
            RoughAnswer::Planned {
                run,
                elapsed_ms,
                fresh,
            }
        }
        RoughJob::DesignMeshes { designs } => RoughAnswer::Meshes(design_meshes(designs, hooks)),
        RoughJob::EditInclusion { model, edit } => {
            RoughAnswer::InclusionEdited(edit_inclusion(model, edit, hooks))
        }
        RoughJob::Refit {
            kit,
            model,
            settings,
            stone,
            orient,
            ..
        } => RoughAnswer::Refitted(refit_and_measure(kit, model, settings, stone, *orient)),
        RoughJob::Measure { designs } => RoughAnswer::Measured(measure_sent(designs, hooks)),
        RoughJob::MeasureRough { model, pieces } => {
            RoughAnswer::RoughMeasured(measure_rough(model, pieces))
        }
    }
}

/// Reports the triangles a mesh parser reads through `hooks.on_job`: the share read so far
/// against the count the parser announced.
struct ReadReporting<'a, 'b> {
    hooks: &'a SolveHooks<'b>,
    expected: Cell<usize>,
    parsed: Cell<usize>,
}

impl ReadReporting<'_, '_> {
    /// Reports the share read so far, `None` while the parser has not announced its count.
    fn report(&self) {
        let expected = self.expected.get();
        let fraction = (expected > 0).then(|| {
            let parsed = self.parsed.get().min(expected);
            (parsed as f32 / expected as f32).clamp(0.0, 1.0)
        });
        (self.hooks.on_job)(JobProgress {
            message: READ_MESH_MESSAGE.to_string(),
            fraction,
            stage: 0,
        });
    }
}

impl ReadObserver for ReadReporting<'_, '_> {
    fn expect_triangles(&self, total: usize) {
        self.expected.set(total);
        self.report();
    }

    fn add_triangles(&self, count: usize) {
        self.parsed.set(self.parsed.get().saturating_add(count));
        self.report();
    }
}

/// Reads the mesh file `bytes` in `unit`: a rough scan of its own, or with `inclusion_of`
/// the inclusion mesh of that rough, moved into the rough's frame. The triangles read are
/// reported through `hooks.on_job`.
fn import_mesh(
    bytes: &[u8],
    unit: MeshUnit,
    inclusion_of: Option<&RoughModel>,
    hooks: &SolveHooks<'_>,
) -> Result<ScanImport, String> {
    let progress = ReadReporting {
        hooks,
        expected: Cell::new(0),
        parsed: Cell::new(0),
    };
    let (mut points, triangles, split_note) = parse_mesh_progress(bytes, None, &progress)?;
    if unit != MeshUnit::Millimetre {
        let factor = unit.factor_to_mm();
        for point in &mut points {
            *point *= factor;
        }
    }
    if let Some(model) = inclusion_of {
        if triangles.is_empty() {
            return Err(format!(
                "the file has no usable faces. An inclusion must be a closed mesh of triangles, \
                 at most {MAX_MESH_TRIANGLES} of them"
            ));
        }
        let mesh = inclusion_with_source_frame(&model.base, &points, &triangles, [None; 3], None)?;
        mesh_io::import_scan(mesh.vertices(), mesh.triangles(), None, |_| None)
    } else {
        mesh_io::import_scan(&points, &triangles, split_note, |base| {
            size_refusal(base, unit)
        })
    }
}

/// Makes one inclusion edit on `model`: reads and places a mesh file (reporting the triangles
/// read through `hooks.on_job`), builds a typed shape, adds it with `margin_mm`, or removes one.
fn edit_inclusion(
    model: &RoughModel,
    edit: &InclusionEdit,
    hooks: &SolveHooks<'_>,
) -> Result<RoughModel, String> {
    match edit {
        InclusionEdit::AddMesh {
            bytes,
            unit,
            placement,
            margin_mm,
        } => {
            let progress = ReadReporting {
                hooks,
                expected: Cell::new(0),
                parsed: Cell::new(0),
            };
            let (mut points, triangles, _note) = parse_mesh_progress(bytes, None, &progress)?;
            if triangles.is_empty() {
                return Err(format!(
                    "the file has no usable faces. An inclusion must be a closed mesh of triangles, \
                     at most {MAX_MESH_TRIANGLES} of them"
                ));
            }
            if *unit != MeshUnit::Millimetre {
                let factor = unit.factor_to_mm();
                for point in &mut points {
                    *point *= factor;
                }
            }
            let mesh =
                inclusion_with_source_frame(&model.base, &points, &triangles, *placement, None)?;
            add_inclusion(model, &mesh, *margin_mm)
        }
        InclusionEdit::AddPrimitive {
            kind,
            sizes,
            placement,
            margin_mm,
        } => {
            let mesh = primitive_in_rough(
                InclusionKind::from_index(*kind),
                [sizes[0].as_str(), sizes[1].as_str(), sizes[2].as_str()],
                *placement,
                &model.base,
            )?;
            add_inclusion(model, &mesh, *margin_mm)
        }
        InclusionEdit::Remove { index } => remove_inclusion(model, *index),
    }
}

/// The "measured, unusable" row a failed measurement answers with, as the desktop stores a
/// design whose measurement fails.
const fn unmeasured() -> DesignMeasure {
    DesignMeasure {
        stored: StoredSolidExtents {
            extents: None,
            source: SolidExtentsSource::Unbounded,
        },
        hull: None,
    }
}

/// Measures the design the `files` describe under the design-file rule; a design that
/// cannot be read, does not solve, has unresolved concave tiers or does not close answers
/// [`unmeasured`].
#[must_use]
pub fn measure_files(files: &[AttachedFile]) -> DesignMeasure {
    let Ok(design) = library_measure::design_of_attachments(files) else {
        return unmeasured();
    };
    let Ok(measuring) = measure::measuring_planes(&design) else {
        return unmeasured();
    };
    if measuring.concave_error.is_some() {
        return unmeasured();
    }
    measure::measure_planes(
        SolidExtentsSource::DesignFile,
        measuring.preform_plane_count,
        &measuring.planes,
        &measuring.tools,
    )
    .unwrap_or_else(|_| unmeasured())
}

/// Measures the sent `designs` in order, reporting `Measuring designs n of m`; a set cancel
/// flag stops before the next one.
fn measure_sent(
    designs: &[(i64, Vec<AttachedFile>)],
    hooks: &SolveHooks<'_>,
) -> Vec<(i64, DesignMeasure)> {
    let total = designs.len();
    let mut measured = Vec::new();
    for (id, files) in designs {
        if hooks.cancel.load(Ordering::Relaxed) {
            break;
        }
        measured.push((*id, measure_files(files)));
        let done = measured.len();
        (hooks.on_job)(JobProgress {
            message: format!("Measuring designs {done} of {total}"),
            fraction: Some(done as f32 / total.max(1) as f32),
            stage: 0,
        });
    }
    measured
}

/// The measures of `designs` by id and the fresh ones measured here from files with `decode`,
/// in the order sent. Each measured file reports `Measuring designs n of m` inside the scan
/// band of the bar. A set cancel flag stops before the next design, so no file is decoded
/// after it; the answer then holds only what was finished.
fn measure_designs(
    designs: &[(i64, DesignSource)],
    hooks: &SolveHooks<'_>,
    decode: &dyn Fn(&[AttachedFile]) -> DesignMeasure,
) -> (BTreeMap<i64, DesignMeasure>, Vec<(i64, DesignMeasure)>) {
    let total = designs
        .iter()
        .filter(|(_, source)| matches!(source, DesignSource::Files(_)))
        .count();
    let mut measures = BTreeMap::new();
    let mut fresh = Vec::new();
    let mut done = 0_usize;
    for (id, source) in designs {
        if hooks.cancel.load(Ordering::Relaxed) {
            break;
        }
        match source {
            DesignSource::Measured(measure) => {
                measures.insert(*id, measure.clone());
            }
            DesignSource::Files(files) => {
                let measure = decode(files);
                measures.insert(*id, measure.clone());
                fresh.push((*id, measure));
                done += 1;
                let fraction = SCAN_BAND * (done as f32 / total.max(1) as f32);
                (hooks.on_job)(JobProgress {
                    message: format!("Measuring designs {done} of {total}"),
                    fraction: Some(fraction),
                    stage: 0,
                });
            }
        }
    }
    (measures, fresh)
}

/// The plan job's store over the measurements the Worker measured or was given, and the
/// material the page picked.
struct WorkerStore {
    measures: BTreeMap<i64, DesignMeasure>,
    material: Option<GemMaterial>,
}

impl DesignStore for WorkerStore {
    fn measures(&self, ids: &[i64]) -> Result<StoredMeasures<'_>, String> {
        let mut stored = BTreeMap::new();
        let mut hulls = BTreeMap::new();
        for &id in ids {
            let Some(measure) = self.measures.get(&id) else {
                continue;
            };
            stored.insert(id, measure.stored);
            if let Some(hull) = &measure.hull {
                hulls.insert(id, hull.clone());
            }
        }
        Ok(owned_measures(stored, hulls))
    }

    fn measure_now(&self, _id: i64) -> Option<StoredMeasures<'static>> {
        None
    }

    fn material(&self, _name: &str) -> Option<GemMaterial> {
        self.material.clone()
    }
}

/// The plan's hooks over the Worker's solve hooks: the stage line and fraction go out as
/// `on_job` reports after the scan band, the cancel flag stops the plan, and the time limit
/// runs on the Worker's clock.
struct PlanRunHooks<'a, 'b> {
    hooks: &'a SolveHooks<'b>,
    progress: Mutex<PlanProgress>,
    /// The time limit in milliseconds, `None` for none.
    limit_ms: Option<f64>,
    /// The time limit's deadline on the Worker's clock, set by `arm_deadline`.
    deadline: OnceLock<f64>,
    /// Set when the deadline passed; every later event is refused.
    stopped: AtomicBool,
}

// SAFETY: the plan runs `run_job` on one lane, which runs the whole plan on the calling thread
// and starts no thread, so the plan hooks' methods and the callbacks they hold are reached
// only on the thread that created this struct.
unsafe impl Sync for PlanRunHooks<'_, '_> {}

impl<'a, 'b> PlanRunHooks<'a, 'b> {
    /// Hooks over `hooks` for a plan of `path` with the time limit `time_limit_secs`
    /// (`None`, or not a positive finite number, for none).
    fn new(hooks: &'a SolveHooks<'b>, path: PlanPath, time_limit_secs: Option<f64>) -> Self {
        let limit_ms = time_limit_secs
            .filter(|secs| secs.is_finite() && *secs > 0.0)
            .map(|secs| secs * 1000.0);
        Self {
            hooks,
            progress: Mutex::new(PlanProgress::new(path)),
            limit_ms,
            deadline: OnceLock::new(),
            stopped: AtomicBool::new(false),
        }
    }

    /// Whether the deadline passed on the Worker's clock; records the stop when it did.
    fn expired(&self) -> bool {
        let expired = self
            .deadline
            .get()
            .is_some_and(|&deadline| (self.hooks.now_ms)() >= deadline);
        if expired {
            self.stopped.store(true, Ordering::Relaxed);
        }
        expired
    }

    /// The seconds left before the deadline on the Worker's clock, `None` when no deadline
    /// is armed; records the stop when none is left.
    fn left_secs(&self) -> Option<f64> {
        let deadline = *self.deadline.get()?;
        let left = ((deadline - (self.hooks.now_ms)()) / 1000.0).max(0.0);
        if left <= 0.0 {
            self.stopped.store(true, Ordering::Relaxed);
        }
        Some(left)
    }
}

impl PlanHooks for PlanRunHooks<'_, '_> {
    fn event(&self, event: PlanEvent) -> bool {
        let mut progress = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
        progress.on_event(&event);
        let within = progress.fraction();
        let message = progress.line(self.left_secs());
        let stage = progress.stage();
        drop(progress);
        let fraction = (1.0 - SCAN_BAND).mul_add(within, SCAN_BAND);
        (self.hooks.on_job)(JobProgress {
            message,
            fraction: Some(fraction.clamp(0.0, 1.0)),
            stage,
        });
        !self.hooks.cancel.load(Ordering::Relaxed) && !self.stopped.load(Ordering::Relaxed)
    }

    fn hint(&self, hint: PlanHint) {
        self.progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .on_hint(&hint);
    }

    fn should_stop(&self) -> bool {
        self.hooks.cancel.load(Ordering::Relaxed)
            || self.stopped.load(Ordering::Relaxed)
            || self.expired()
    }

    fn arm_deadline(&self) {
        if let Some(limit_ms) = self.limit_ms {
            let _ = self.deadline.set((self.hooks.now_ms)() + limit_ms);
        }
    }

    fn time_stopped(&self) -> bool {
        (self.stopped.load(Ordering::Relaxed) || self.expired())
            && !self.hooks.cancel.load(Ordering::Relaxed)
    }

    /// The Worker plans on one lane, so it starts no planner thread.
    fn lane_spawn_failed(&self) -> bool {
        false
    }
}

/// Runs a plan job: measures the file designs, runs the core plan job on one lane with the
/// hooks over the Worker's clock, and answers the run with its elapsed time and the fresh
/// measures.
fn plan(
    request: &PlanRequest,
    hooks: &SolveHooks<'_>,
) -> (Result<JobRun, String>, f64, Vec<(i64, DesignMeasure)>) {
    plan_decoding(request, hooks, &measure_files)
}

/// The run of a plan cancelled while its designs were still being measured: stopped, with no
/// layout and no count of a batch that was never finished.
fn cancelled_run() -> JobRun {
    JobRun {
        stopped: true,
        ..JobRun::default()
    }
}

/// [`plan`] with the file measurement given as `decode`.
pub(super) fn plan_decoding(
    request: &PlanRequest,
    hooks: &SolveHooks<'_>,
    decode: &dyn Fn(&[AttachedFile]) -> DesignMeasure,
) -> (Result<JobRun, String>, f64, Vec<(i64, DesignMeasure)>) {
    let started = (hooks.now_ms)();
    let (measures, fresh) = measure_designs(&request.designs, hooks, decode);
    if hooks.cancel.load(Ordering::Relaxed) {
        return (Ok(cancelled_run()), (hooks.now_ms)() - started, fresh);
    }
    let store = WorkerStore {
        measures,
        material: request.material.clone(),
    };
    let path = if request.job.locked.is_empty()
        && job::is_plain_block(&request.job.model, &request.job.settings)
    {
        PlanPath::PlainBlock
    } else {
        PlanPath::Shaped
    };
    let run_hooks = PlanRunHooks::new(hooks, path, request.time_limit_secs);
    let run = job::run_job(&request.job, &store, 1, &run_hooks);
    let elapsed_ms = (hooks.now_ms)() - started;
    (run, elapsed_ms, fresh)
}

/// The mesh of each design in `designs`, in the order given; a design with no readable
/// solid gives `None`. Progress reports each design as it finishes.
///
/// Only design files give a mesh. A cached measurement holds the convex hull the planner
/// fits, which is not the stone: a carved recess is gone from it. So a `Measured` source
/// answers `None` (unavailable geometry) and the sender has to send the files.
fn design_meshes(
    designs: &[(i64, DesignSource)],
    hooks: &SolveHooks<'_>,
) -> Vec<(i64, Option<SolidMesh>)> {
    let total = designs.len();
    let mut meshes = Vec::with_capacity(total);
    for (index, (id, source)) in designs.iter().enumerate() {
        let mesh = match source {
            DesignSource::Measured(_) => None,
            DesignSource::Files(files) => files_mesh(files),
        };
        meshes.push((*id, mesh));
        let done = index + 1;
        (hooks.on_job)(JobProgress {
            message: format!("Building design meshes {done} of {total}"),
            fraction: Some(done as f32 / total.max(1) as f32),
            stage: 0,
        });
    }
    meshes
}

/// The caliper-frame mesh of the design the `files` describe, `None` when the files do not
/// read, the design does not solve, its concave tiers cannot be resolved or its planes do
/// not close.
fn files_mesh(files: &[AttachedFile]) -> Option<SolidMesh> {
    let design = library_measure::design_of_attachments(files).ok()?;
    let measuring = measure::measuring_planes(&design).ok()?;
    if measuring.concave_error.is_some() {
        return None;
    }
    let halfspaces: Vec<(DVec3, f64)> = measuring
        .planes
        .iter()
        .copied()
        .map(GpuFacetPlane::to_halfspace_f64)
        .collect();
    let start = measuring.preform_plane_count.min(halfspaces.len());
    let mesh = design_mesh_from_planes(&halfspaces[start..], &measuring.tools)?;
    Some(solid_mesh_of(&mesh))
}

/// `mesh` as a [`SolidMesh`]: one triangle fan and ring per facet, with the facet's normal
/// as its piece normal and its drawn edges.
fn solid_mesh_of(mesh: &DesignMesh) -> SolidMesh {
    let mut solid = SolidMesh::default();
    let mut piece_normals = Vec::with_capacity(mesh.facets.len());
    let mut edge_visible = Vec::with_capacity(mesh.facets.len());
    let mut any_flags = false;
    for (id, facet) in mesh.facets.iter().enumerate() {
        let Ok(first) = u32::try_from(solid.positions.len()) else {
            break;
        };
        for &corner in &facet.ring {
            solid.positions.push(corner);
            solid.normals.push(facet.normal);
            solid.facet_id.push(id);
        }
        let fan = facet.ring.len().saturating_sub(1);
        for k in 1..fan {
            let next = u32::try_from(k).unwrap_or(u32::MAX);
            let after = u32::try_from(k + 1).unwrap_or(u32::MAX);
            solid.indices.extend([
                first,
                first.saturating_add(next),
                first.saturating_add(after),
            ]);
        }
        solid.rings.push((id, facet.ring.clone()));
        piece_normals.push(facet.normal);
        let flags = facet.edge_drawn.clone();
        any_flags |= flags.is_some();
        edge_visible.push(flags.unwrap_or_else(|| vec![true; facet.ring.len()]));
    }
    solid.piece_normals = Some(piece_normals);
    if any_flags {
        solid.edge_visible = Some(edge_visible);
    }
    solid
}
