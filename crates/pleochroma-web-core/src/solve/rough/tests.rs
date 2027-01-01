//! Tests of the Rough Planner jobs: a plan measures its files, streams progress and answers
//! the core job's layouts; a cancelled plan says it stopped; the Worker plans what the core
//! job plans on one lane; and the jobs round-trip through postcard under their job keys.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
};

use glam::DVec3;
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Design, PreformSpec,
    design::{ConcaveTier, ConcaveTool, ToolMotion},
    rough_plan::{
        Axis, CandidateDesign, DesignHull, PlacedStone, PlanHooks, PlanProgress, PlanSettings,
        RoughBase, RoughModel,
        fit::StonePose,
        job::{self, DesignKit, DesignStore, PlanJob, StoredMeasures, owned_measures},
        measure::DesignMeasure,
        mesh_io::{MeshUnit, ScanVerdict, fixtures::CUBE_OBJ},
        orientation::PlanSettingsOverrides,
        readout::ReadoutRequest,
    },
};
use pleochroma_vault::{
    model::{file::AttachedFile, solid_extents::StoredSolidExtents, solid_hull::SolidHull},
    test_designs::{self, TestDesign},
};

use super::*;
use crate::solve::{JobProgress, SolveHooks, SolveRequest, SolveResponse, handle_solve_with};

mod fill;
mod refit;

/// The two published test designs of the plan tests, each as the one `.asc` attachment of
/// its entry; `None` (skip) without the design library.
fn test_design_files() -> Option<Vec<Vec<AttachedFile>>> {
    let designs = [TestDesign::Octahedron, TestDesign::MiniSquareBarion4];
    let texts = test_designs::all(&designs)?;
    Some(
        designs
            .into_iter()
            .zip(texts)
            .map(|(design, text)| {
                vec![AttachedFile {
                    name: design.file_name().to_owned(),
                    url: String::new(),
                    content: text.into_bytes(),
                }]
            })
            .collect(),
    )
}

/// The 20 x 15 x 10 mm block every plan test plans.
fn block_model() -> RoughModel {
    RoughModel::new(
        RoughBase::Block {
            x_mm: 20.0,
            y_mm: 15.0,
            z_mm: 10.0,
        },
        Vec::new(),
    )
}

/// A core plan job over the block for the candidate `ids`, up to three designs.
fn plan_job(ids: Vec<i64>) -> PlanJob {
    PlanJob {
        ids,
        model: block_model(),
        settings: PlanSettings {
            max_designs: 3,
            ..PlanSettings::default()
        },
        material_name: String::new(),
        overrides: PlanSettingsOverrides::default(),
        locked: Vec::new(),
    }
}

/// The designs of the plan tests, by id 1, 2, ..., as file sources.
fn design_sources(files: Vec<Vec<AttachedFile>>) -> Vec<(i64, DesignSource)> {
    files
        .into_iter()
        .enumerate()
        .map(|(index, files)| {
            (
                i64::try_from(index).expect("a small count") + 1,
                DesignSource::Files(files),
            )
        })
        .collect()
}

/// A plan request over the block for `designs`.
fn plan_request(designs: Vec<(i64, DesignSource)>) -> SolveRequest {
    let ids: Vec<i64> = designs.iter().map(|(id, _)| *id).collect();
    SolveRequest::RoughPlanner(RoughJob::Plan(Box::new(PlanRequest {
        job: plan_job(ids),
        designs,
        material: None,
        time_limit_secs: None,
    })))
}

#[test]
fn a_plan_job_measures_its_files_streams_progress_and_answers_layouts() {
    let Some(files) = test_design_files() else {
        return;
    };
    let request = plan_request(design_sources(files));
    let cancel = AtomicBool::new(false);
    let reports = RefCell::new(Vec::new());
    let on_job = |report: JobProgress| reports.borrow_mut().push(report);
    let hooks = SolveHooks {
        on_job: &on_job,
        ..SolveHooks::quiet(&cancel)
    };
    let response = handle_solve_with("", &request, &hooks);
    let SolveResponse::RoughPlanner(RoughAnswer::Planned { run, fresh, .. }) = response else {
        panic!("expected a plan answer, got {response:?}");
    };
    let run = run.expect("the block plans");
    assert!(
        !run.layouts.is_empty(),
        "the block fits stones of the measured designs"
    );
    assert_eq!(fresh.len(), 2, "each file design is measured once");
    let mut fresh_ids: Vec<i64> = fresh.iter().map(|(id, _)| *id).collect();
    fresh_ids.sort_unstable();
    assert_eq!(
        fresh_ids,
        vec![1, 2],
        "the fresh measures name the files sent"
    );
    assert!(
        fresh
            .iter()
            .any(|(_, measure)| measure.stored.extents.is_some() && measure.hull.is_some()),
        "the designs measure under the design-file rule"
    );
    let reports = reports.into_inner();
    let fractions: Vec<f32> = reports
        .iter()
        .filter_map(|report| report.fraction)
        .collect();
    assert!(
        fractions.windows(2).all(|pair| pair[0] <= pair[1]),
        "the fractions never fall: {fractions:?}"
    );
    assert!(
        fractions.last() > fractions.first(),
        "the fractions rise: {fractions:?}"
    );
    assert!(
        reports
            .iter()
            .any(|report| report.message.starts_with("Measuring designs")),
        "measuring reports its progress"
    );
}

/// A plan of the cube written here, so it runs without the design library: it measures both
/// files, reports the measuring, and answers the layouts the core job finds on one lane.
/// Fails when the Worker measures nothing, reports nothing or plans differently.
#[test]
fn a_plan_of_the_cube_streams_progress_and_answers_the_core_layouts() {
    let cube = psdd_files(&cube_design());
    let designs = design_sources(vec![cube.clone(), cube]);
    let job = plan_job(vec![1, 2]);
    let request = plan_request(designs);
    let cancel = AtomicBool::new(false);
    let reports = RefCell::new(Vec::new());
    let on_job = |report: JobProgress| reports.borrow_mut().push(report.message);
    let hooks = SolveHooks {
        on_job: &on_job,
        ..SolveHooks::quiet(&cancel)
    };
    let response = handle_solve_with("", &request, &hooks);
    let SolveResponse::RoughPlanner(RoughAnswer::Planned { run, fresh, .. }) = response else {
        panic!("expected a plan answer, got {response:?}");
    };
    let through_worker = run.expect("the block plans");
    let fresh_ids: Vec<i64> = fresh.iter().map(|(id, _)| *id).collect();
    assert_eq!(fresh_ids, [1, 2]);
    let reports = reports.into_inner();
    assert!(
        reports
            .iter()
            .any(|message| message.starts_with("Measuring designs")),
        "measuring reports its progress: {reports:?}"
    );
    let store = MeasuredStore::of(&fresh);
    let direct = job::run_job(&job, &store, 1, &SilentHooks).expect("the core job plans");
    assert!(!direct.layouts.is_empty(), "the block fits the cube");
    assert_eq!(
        through_worker.layouts, direct.layouts,
        "the Worker answers the layouts the core job found on one lane"
    );
}

#[test]
fn a_cancelled_plan_answers_stopped() {
    let Some(files) = test_design_files() else {
        return;
    };
    let request = plan_request(design_sources(files));
    let cancel = AtomicBool::new(true);
    let response = handle_solve_with("", &request, &SolveHooks::quiet(&cancel));
    let SolveResponse::RoughPlanner(RoughAnswer::Planned { run, .. }) = response else {
        panic!("expected a plan answer, got {response:?}");
    };
    assert!(
        run.expect("a stopped plan is not an error").stopped,
        "the plan says it was stopped"
    );
}

/// A cube of side 2 written here: four girdle faces, the table at y = 1 and a culet at
/// y = -1, every depth pinned as written.
fn cube_design() -> Design {
    const ASC: &str = "GemCad 5.0\n\
         g 96 0.0\n\
         y 4 n\n\
         I 1.54\n\
         a 90.000000 1.00000000 0 24 48 72 G Set girdle thickness\n\
         a 0.000000 1.00000000 0 G Set stone size\n\
         a -0.000000 1.00000000 0 G Set stone size\n";
    let schedule = pleochroma_formats::asc::parse_asc(ASC).expect("the cube parses");
    Design::from_asc_schedule(PreformSpec::block(4.0, 2.0, 4.0), &schedule)
}

/// `design` as the one design file of a library entry.
fn psdd_files(design: &Design) -> Vec<AttachedFile> {
    vec![AttachedFile {
        name: "cube.psdd".to_owned(),
        url: String::new(),
        content: crate::solve::design_to_toml(design)
            .expect("the design encodes")
            .into_bytes(),
    }]
}

/// A plan cancelled before it starts decodes no file, one
/// cancelled in the first measuring report decodes one, and an uncancelled one decodes all
/// three. Without the poll between files every run decodes all three.
#[test]
fn a_cancelled_plan_measures_no_further_file() {
    let cube = psdd_files(&cube_design());
    let ids = [1, 2, 3];
    let request = PlanRequest {
        job: plan_job(ids.to_vec()),
        designs: ids
            .iter()
            .map(|&id| (id, DesignSource::Files(cube.clone())))
            .collect(),
        material: None,
        time_limit_secs: None,
    };
    // `cancel_at` cancels before the run (0), at that measuring report, or never.
    let run = |cancel_at: Option<usize>| {
        let cancel = AtomicBool::new(cancel_at == Some(0));
        let reports = Cell::new(0_usize);
        let on_job = |report: JobProgress| {
            if report.message.starts_with("Measuring designs") {
                reports.set(reports.get() + 1);
                if cancel_at == Some(reports.get()) {
                    cancel.store(true, Ordering::Relaxed);
                }
            }
        };
        let hooks = SolveHooks {
            on_job: &on_job,
            ..SolveHooks::quiet(&cancel)
        };
        let decodes = Cell::new(0_usize);
        let decode = |files: &[AttachedFile]| {
            decodes.set(decodes.get() + 1);
            handle::measure_files(files)
        };
        let (run, _, fresh) = handle::plan_decoding(&request, &hooks, &decode);
        let run = run.expect("neither a finished nor a cancelled plan is an error");
        assert!(
            fresh
                .iter()
                .all(|(_, measure)| measure.stored.extents.is_some()),
            "the cube measures"
        );
        let fresh: Vec<i64> = fresh.iter().map(|(id, _)| *id).collect();
        (decodes.get(), reports.get(), fresh, run)
    };

    let (decodes, reports, fresh, finished) = run(None);
    assert_eq!((decodes, reports), (3, 3));
    assert_eq!(fresh, [1, 2, 3]);
    assert!(!finished.stopped);

    let (decodes, reports, fresh, stopped) = run(Some(0));
    assert_eq!((decodes, reports), (0, 0));
    assert_eq!(fresh, [] as [i64; 0]);
    assert!(stopped.stopped);
    assert_eq!(stopped.layouts.len(), 0);

    let (decodes, reports, fresh, stopped) = run(Some(1));
    assert_eq!((decodes, reports), (1, 1));
    assert_eq!(fresh, [1]);
    assert!(stopped.stopped);
    assert_eq!(stopped.layouts.len(), 0);

    // The same through the Worker's own entry.
    let cancel = AtomicBool::new(false);
    let on_job = |_report: JobProgress| cancel.store(true, Ordering::Relaxed);
    let hooks = SolveHooks {
        on_job: &on_job,
        ..SolveHooks::quiet(&cancel)
    };
    let request = SolveRequest::RoughPlanner(RoughJob::Plan(Box::new(request)));
    let response = handle_solve_with("", &request, &hooks);
    let SolveResponse::RoughPlanner(RoughAnswer::Planned { run, fresh, .. }) = response else {
        panic!("expected a plan answer, got {response:?}");
    };
    assert!(run.expect("a stopped plan is not an error").stopped);
    assert_eq!(fresh.len(), 1);
}

/// Whether `point` lies inside the closed `mesh`: a ray from it crosses the surface an odd
/// number of times.
fn inside(mesh: &SolidMesh, point: DVec3) -> bool {
    let direction = DVec3::new(0.3141, 0.8273, 0.4657);
    let crossings = mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|triangle| {
            let [corner, second, third] =
                triangle.map(|index| mesh.positions[usize::try_from(index).expect("a small mesh")]);
            let (edge_1, edge_2) = (second - corner, third - corner);
            let across = direction.cross(edge_2);
            let det = edge_1.dot(across);
            if det.abs() < 1e-12 {
                return false;
            }
            let from_corner = point - corner;
            let u = from_corner.dot(across) / det;
            let turned = from_corner.cross(edge_1);
            let v = direction.dot(turned) / det;
            u >= 0.0 && v >= 0.0 && u + v <= 1.0 && edge_2.dot(turned) / det > 0.0
        })
        .count();
    crossings % 2 == 1
}

/// The points 0.1 inside each face of the cube at its four corners of height `y`.
fn corner_probes(y: f64) -> [DVec3; 4] {
    [(-0.9, -0.9), (-0.9, 0.9), (0.9, -0.9), (0.9, 0.9)].map(|(x, z)| DVec3::new(x, y, z))
}

/// The picture of a carved design keeps its recess, and a cached
/// measurement draws nothing instead of the convex hull, which has no recess.
///
/// The tool is a ball of diameter 0.4 times the stone width 2, centred (no displacement) on
/// the corner of the cube furthest along a 45 degree crown normal, which is one top corner.
/// A probe 0.1 inside the faces at that corner is 0.17 from it, so inside the ball of
/// radius 0.4; every other probe is far from it.
#[test]
fn a_design_mesh_keeps_a_carved_recess_and_a_cached_measurement_draws_none() {
    let plain = cube_design();
    let mut carved = cube_design();
    carved.concave_tiers.push(ConcaveTier {
        name: "Dimple".to_owned(),
        angle_deg: 45.0,
        indices: vec![0.0],
        instructions: String::new(),
        tool: ConcaveTool::Sphere,
        tool_azimuth_deg: 0.0,
        displacement: [0.0; 3],
        diameter_ratio: 0.4,
        tool_angle_deg: None,
        motion: ToolMotion::Plunge,
    });
    carved.ensure_concave_tier_ids();
    let cached = handle::measure_files(&psdd_files(&carved));
    assert!(cached.hull.is_some(), "the cached measurement has a hull");

    let cancel = AtomicBool::new(false);
    let job = RoughJob::DesignMeshes {
        designs: vec![
            (1, DesignSource::Files(psdd_files(&plain))),
            (2, DesignSource::Files(psdd_files(&carved))),
            (3, DesignSource::Measured(cached)),
        ],
    };
    let RoughAnswer::Meshes(meshes) = handle(job, &SolveHooks::quiet(&cancel)) else {
        panic!("expected the design meshes");
    };
    let [(1, Some(plain)), (2, Some(carved)), (3, None)] = meshes.as_slice() else {
        panic!("files give meshes and a cached measurement none: {meshes:?}");
    };

    for (mesh, carved_corners) in [(plain, 0), (carved, 1)] {
        // Both are the same cube in the same place and the same way up.
        let low = mesh.positions.iter().fold(DVec3::MAX, |low, &p| low.min(p));
        let high = mesh
            .positions
            .iter()
            .fold(DVec3::MIN, |high, &p| high.max(p));
        assert!((low + DVec3::ONE).abs().max_element() < 1e-5, "{low}");
        assert!((high - DVec3::ONE).abs().max_element() < 1e-5, "{high}");
        assert!(inside(mesh, DVec3::ZERO));
        assert!(corner_probes(-0.9).iter().all(|&probe| inside(mesh, probe)));
        let outside = corner_probes(0.9)
            .iter()
            .filter(|&&probe| !inside(mesh, probe))
            .count();
        assert_eq!(outside, carved_corners);
    }
}

/// A store over cached measures, as the page's store is, for the direct core plan.
struct MeasuredStore {
    stored: BTreeMap<i64, StoredSolidExtents>,
    hulls: BTreeMap<i64, SolidHull>,
}

impl MeasuredStore {
    /// A store holding the measures `measures` by id.
    fn of(measures: &[(i64, DesignMeasure)]) -> Self {
        let mut store = Self {
            stored: BTreeMap::new(),
            hulls: BTreeMap::new(),
        };
        for (id, measure) in measures {
            store.stored.insert(*id, measure.stored);
            if let Some(hull) = &measure.hull {
                store.hulls.insert(*id, hull.clone());
            }
        }
        store
    }
}

impl DesignStore for MeasuredStore {
    fn measures(&self, ids: &[i64]) -> Result<StoredMeasures<'_>, String> {
        let stored = ids
            .iter()
            .filter_map(|id| self.stored.get(id).map(|row| (*id, *row)))
            .collect();
        let hulls = ids
            .iter()
            .filter_map(|id| self.hulls.get(id).map(|hull| (*id, hull.clone())))
            .collect();
        Ok(owned_measures(stored, hulls))
    }

    fn measure_now(&self, _id: i64) -> Option<StoredMeasures<'static>> {
        None
    }

    fn material(&self, _name: &str) -> Option<GemMaterial> {
        None
    }
}

/// Hooks that never stop the plan and ignore every event.
struct SilentHooks;

impl PlanHooks for SilentHooks {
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

#[test]
fn the_worker_plans_what_cut_core_plans() {
    let Some(files) = test_design_files() else {
        return;
    };
    let designs = design_sources(files);
    let ids: Vec<i64> = designs.iter().map(|(id, _)| *id).collect();
    let job = plan_job(ids);
    let request = SolveRequest::RoughPlanner(RoughJob::Plan(Box::new(PlanRequest {
        job: job.clone(),
        designs,
        material: None,
        time_limit_secs: None,
    })));
    let cancel = AtomicBool::new(false);
    let response = handle_solve_with("", &request, &SolveHooks::quiet(&cancel));
    let SolveResponse::RoughPlanner(RoughAnswer::Planned { run, fresh, .. }) = response else {
        panic!("expected a plan answer, got {response:?}");
    };
    let through_worker = run.expect("the block plans");
    let store = MeasuredStore::of(&fresh);
    let direct = job::run_job(&job, &store, 1, &SilentHooks).expect("the core job plans");
    assert!(
        !direct.layouts.is_empty(),
        "the block fits stones of the measured designs"
    );
    assert_eq!(
        through_worker.layouts, direct.layouts,
        "the Worker answers the layouts the core job found on one lane"
    );
    assert_eq!(through_worker.labels, direct.labels);
    assert_eq!(through_worker.stopped, direct.stopped);
}

/// One stone for the re-fit job's key sample.
fn sample_stone() -> PlacedStone {
    PlacedStone {
        entry_id: 7,
        piece_origin_mm: [0.1, 0.2, 0.3],
        piece_size_mm: [4.5, 3.25, 3.0],
        stone_size_mm: [4.25, 3.0, 2.75],
        table_axis: Axis::Y,
        carat: 0.75,
        volume_mm3: 0.75 * 200.0 / 2.65,
        pose: StonePose {
            center_mm: [2.25, 1.5, 0.875],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            mm_per_unit: 0.5,
        },
    }
}

#[test]
fn a_rough_job_round_trips_and_names_its_key() {
    let plan = RoughJob::Plan(Box::new(PlanRequest {
        job: plan_job(vec![1, 2]),
        designs: vec![(1, DesignSource::Files(Vec::new()))],
        material: None,
        time_limit_secs: Some(30.0),
    }));
    assert_eq!(plan.key(), JobKey::RoughPlan);
    let bytes = postcard::to_allocvec(&plan).expect("encodes");
    let back: RoughJob = postcard::from_bytes(&bytes).expect("decodes");
    assert_eq!(back, plan, "a plan request crosses postcard unchanged");

    let readout = RoughJob::Readout(ReadoutRequest {
        model: block_model(),
        specific_gravity: 2.65,
        weighed_ct: Some(1.5),
        selected_cut: Some(0),
    });
    assert_eq!(readout.key(), JobKey::RoughReadout);

    let import = RoughJob::ImportMesh {
        bytes: Vec::new(),
        unit: MeshUnit::Millimetre,
        inclusion_of: None,
    };
    assert_eq!(import.key(), JobKey::RoughImport);
    let scale = RoughJob::Scale {
        model: block_model(),
        factor: 1.5,
    };
    assert_eq!(scale.key(), JobKey::RoughScale);
    let meshes = RoughJob::DesignMeshes {
        designs: Vec::new(),
    };
    assert_eq!(meshes.key(), JobKey::RoughMeshes);
    let measure = RoughJob::Measure {
        designs: Vec::new(),
    };
    assert_eq!(measure.key(), JobKey::RoughMeasure);
    let refit = RoughJob::Refit {
        kit: Box::new(DesignKit {
            design: CandidateDesign {
                entry_id: 7,
                width: 4.0,
                length: 6.0,
                height: 3.0,
                volume: 60.0,
                orientation: None,
            },
            hull: DesignHull {
                entry_id: 7,
                vertices: vec![
                    [-2.0, 0.0, -3.0],
                    [2.0, 0.0, -3.0],
                    [2.0, 0.0, 3.0],
                    [-2.0, 0.0, 3.0],
                    [0.0, 3.0, 0.0],
                ],
                volume: 60.0,
                width: 4.0,
            },
        }),
        model: block_model(),
        settings: PlanSettings::default(),
        stone: Box::new(sample_stone()),
        orient: None,
        place: StoneKey {
            result: 2,
            stone: 5,
        },
    };
    assert_eq!(
        refit.key(),
        JobKey::RoughRefit {
            stone: StoneKey {
                result: 2,
                stone: 5,
            },
        }
    );
    let bytes = postcard::to_allocvec(&refit).expect("encodes");
    let back: RoughJob = postcard::from_bytes(&bytes).expect("decodes");
    assert_eq!(back, refit, "a refit request crosses postcard unchanged");

    let inclusion = RoughJob::EditInclusion {
        model: block_model(),
        edit: InclusionEdit::Remove { index: 0 },
    };
    assert_eq!(inclusion.key(), JobKey::RoughImport);
    let bytes = postcard::to_allocvec(&inclusion).expect("encodes");
    let back: RoughJob = postcard::from_bytes(&bytes).expect("decodes");
    assert_eq!(
        back, inclusion,
        "an inclusion edit request crosses postcard unchanged"
    );
}

#[test]
fn an_obj_rough_imports_through_the_worker() {
    let job = RoughJob::ImportMesh {
        bytes: CUBE_OBJ.as_bytes().to_vec(),
        unit: MeshUnit::Millimetre,
        inclusion_of: None,
    };
    let cancel = AtomicBool::new(false);
    let answer = handle(job, &SolveHooks::quiet(&cancel));
    let RoughAnswer::Imported(result) = answer else {
        panic!("expected an import answer, got {answer:?}");
    };
    let scan = result.expect("the cube imports");
    assert_eq!(
        scan.report.verdict,
        ScanVerdict::ScanItself,
        "a closed mesh is planned on as it is"
    );
    assert_eq!(scan.note, None);
    assert_eq!(scan.report.triangles, 12);
    assert!(
        scan.report.findings.is_empty(),
        "{:?}",
        scan.report.findings
    );
    for side in scan.base.bounding_box_extents() {
        assert!((side - 20.0).abs() < 1e-9, "{side}");
    }
    let model = RoughModel::new(scan.base, Vec::new());
    let measure = model.measure().expect("the imported cube measures");
    assert!(
        (measure.volume_mm3 - 8000.0).abs() < 1e-6,
        "{}",
        measure.volume_mm3
    );
}

#[test]
fn an_inclusion_edit_on_the_worker_adds_and_removes_it() {
    let cancel = AtomicBool::new(false);
    let add = RoughJob::EditInclusion {
        model: block_model(),
        edit: InclusionEdit::AddPrimitive {
            kind: 3,
            sizes: ["4".to_string(), "4".to_string(), "4".to_string()],
            placement: [None; 3],
            margin_mm: 0.0,
        },
    };
    let RoughAnswer::InclusionEdited(result) = handle(add, &SolveHooks::quiet(&cancel)) else {
        panic!("expected an inclusion answer");
    };
    let added = result.expect("a 4 mm box fits the block");
    assert_eq!(added.inclusion_count(), 1);
    let infos = added.inclusion_infos();
    assert!(
        (infos[0].volume_mm3 - 64.0).abs() < 1e-9,
        "{}",
        infos[0].volume_mm3
    );

    let remove = RoughJob::EditInclusion {
        model: added,
        edit: InclusionEdit::Remove { index: 0 },
    };
    let RoughAnswer::InclusionEdited(result) = handle(remove, &SolveHooks::quiet(&cancel)) else {
        panic!("expected an inclusion answer");
    };
    assert_eq!(
        result.expect("the inclusion is removed").inclusion_count(),
        0
    );
}
