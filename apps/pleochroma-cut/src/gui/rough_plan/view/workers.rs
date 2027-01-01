//! The threads of the view, except the thumbnails (`thumbnails`): the table in the module doc of
//! the parent names them and says which answer is taken.
//!
//! Each is a one-slot mailbox where the latest request wins. The UI thread only sends
//! requests and applies what comes back; a stale answer is dropped there by its
//! generation or ticket. A request that panics does not end its thread: the UI thread is
//! told, so it stops waiting for the answer, and the thread takes the next request.

use super::{
    axis_gizmo::{StoneAxes, stone_axes},
    mesh_library::{MeshLibrary, PlanStamp},
    render::{FrameRequest, render_frame},
};
use crate::{
    RoughPlannerWindow,
    gui::{latest_worker::LatestWorker, rough_plan::host::on_host},
};
use pleochroma::geometry::stone_metrics::SolidMesh;
use pleochroma_cut_core::rough_plan::{
    DesignPlacement, RoughBase, RoughLayout, RoughModel,
    mesh_io::{ImportReport, ScanLayers},
};
use pleochroma_editor::rough_planner::view::{
    renderer::ViewRenderer,
    scene::{FitInputs, ModelScene, RoughMesh, Scene, SceneKind, StoneDraw, build_fit_scene},
};
use slint::Weak;
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// A fit scene to build for one result.
pub(super) struct BuildRequest {
    /// Increases with every request; only the newest answer is used.
    pub(super) ticket: u64,
    /// The plan the result belongs to; design meshes are checked against the library once
    /// per plan.
    pub(super) plan: PlanStamp,
    /// The layout to draw.
    pub(super) layout: RoughLayout,
    /// The rough the layout was planned for, with its world mesh.
    pub(super) rough: Arc<RoughMesh>,
    /// Design titles by entry id.
    pub(super) titles: BTreeMap<i64, String>,
    /// For a stone's entry id, how its design is drawn.
    pub(super) mesh_ids: BTreeMap<i64, StoneDraw>,
    /// The plan's rough color, when it has one. The layout above already has its poses.
    pub(super) colour: Option<super::zoning_view::ColourJob>,
}

/// A finished scene of a layout and where its designs sit, by the entry id the layout uses.
pub(super) struct BuiltFit {
    /// The scene.
    pub(super) scene: Arc<Scene>,
    /// The placement of the design each stone is drawn with, `None` when there is none.
    pub(super) placements: BTreeMap<i64, Option<DesignPlacement>>,
    /// The axis lines through the stones, when the rough has a crystal axis.
    pub(super) axes: Option<Arc<StoneAxes>>,
}

/// Builds the scene of `request`. Reads the library: only the scene thread calls it.
pub(super) fn build_fit(request: &BuildRequest, meshes: &MeshLibrary) -> BuiltFit {
    meshes.refresh(request.plan);
    // The layout has its poses; the stones take the plan's rough color.
    let colours =
        super::zoning_view::stone_colours_of(&request.layout, request.colour.as_ref(), meshes);
    let mut fit = build_fit_scene(
        &FitInputs {
            layout: &request.layout,
            rough: &request.rough,
            titles: &request.titles,
            mesh_ids: &request.mesh_ids,
        },
        meshes,
    );
    fit.apply_stone_colours(&colours);
    let scene = Arc::new(Scene::new(SceneKind::Fit(Box::new(fit))));
    // The scene build has just loaded these designs, so they come from the cache.
    let placements = request
        .mesh_ids
        .iter()
        .map(|(&entry_id, draw)| {
            let placement = match *draw {
                StoneDraw::Design(id) | StoneDraw::Changed(id) | StoneDraw::Matched(id) => meshes
                    .solved(id)
                    .ok()
                    .and_then(|solved| super::design_info::info_of(&solved))
                    .map(|info| info.placement),
                StoneDraw::Deleted => None,
            };
            (entry_id, placement)
        })
        .collect();
    let model = request.rough.model();
    let axes = model
        .orientation
        .as_ref()
        .map(|orientation| Arc::new(stone_axes(&request.layout, orientation, model.base)));
    BuiltFit {
        scene,
        placements,
        axes,
    }
}

/// The scene of the rough being modelled to build: the geometry is
/// rebuilt on the thread "rough-view-model", not on the event loop.
pub(super) struct ModelBuild {
    /// Increases with every request; only the newest answer is used.
    pub(super) ticket: u64,
    /// The model's centred mesh.
    pub(super) mesh: Arc<SolidMesh>,
    /// The centred shells of the model's inclusions.
    pub(super) inclusions: Arc<SolidMesh>,
    /// The model the meshes were made for.
    pub(super) model: RoughModel,
}

/// The saved-plan scan report of hull `id` to build for `base`.
///
/// The hull's mesh and its cavity count are read on the scan thread, not on the event loop.
pub(super) struct ScanBuild {
    /// Increases with every request; it names the wait that the answer ends.
    pub(super) ticket: u64,
    /// The hull rough whose report is wanted.
    pub(super) base: RoughBase,
    /// The hull id of `base`.
    pub(super) id: u64,
}

/// What a worker reports after a panic: which request was being handled, so the UI thread fails
/// only that request's wait and never a newer one's.
#[derive(Debug, PartialEq, Eq)]
enum Failed {
    /// The frame of this render generation.
    Frame(u64),
    /// The scene of this build ticket.
    Scene(u64),
    /// The model scene of this build ticket.
    Model(u64),
    /// The saved-plan scan report of this build ticket.
    Scan(u64),
}

/// Tells the UI thread that the drawing of a result failed, so it stops waiting for it.
fn report_failure(window: &Weak<RoughPlannerWindow>, failed: Failed) {
    let _ = window.upgrade_in_event_loop(move |_window| {
        on_host(|host| match failed {
            Failed::Frame(generation) => super::frame_failed(host, generation),
            Failed::Scene(ticket) => super::scene_failed(host, ticket),
            Failed::Model(ticket) => super::model_scene_failed(host, ticket),
            Failed::Scan(ticket) => super::scan::report_failed(host, ticket),
        });
    });
}

/// Starts the render thread. Every finished frame is handed to the UI thread with the
/// generation of the request it answers. After a panic the renderer is rebuilt before it
/// draws again, because it may have been left in any state.
#[must_use]
pub(super) fn spawn_render_worker(window: Weak<RoughPlannerWindow>) -> LatestWorker<FrameRequest> {
    let frames = window.clone();
    render_worker_with(
        ViewRenderer::default,
        move |renderer: &mut ViewRenderer, request: FrameRequest| {
            let frame = render_frame(renderer, &request);
            let _ = frames.upgrade_in_event_loop(move |_window| {
                on_host(|host| super::frame_ready(host, frame));
            });
        },
        move |failed| report_failure(&window, failed),
    )
}

/// [`spawn_render_worker`] with the renderer and the drawing given; `make` builds the
/// renderer, again after a panic.
fn render_worker_with<R: Send + 'static>(
    make: impl Fn() -> R + Send + 'static,
    mut draw: impl FnMut(&mut R, FrameRequest) + Send + 'static,
    tell: impl Fn(Failed) + Send + 'static,
) -> LatestWorker<FrameRequest> {
    let mut renderer = make();
    let rebuild = Arc::new(AtomicBool::new(false));
    let panicked = Arc::clone(&rebuild);
    LatestWorker::new(
        "rough-view",
        |request: &FrameRequest| request.render.generation,
        move |request, _| {
            if rebuild.swap(false, Ordering::AcqRel) {
                renderer = make();
            }
            draw(&mut renderer, request);
        },
        move |generation, _| {
            panicked.store(true, Ordering::Release);
            tell(Failed::Frame(generation));
        },
    )
}

/// Starts the thread that builds the model scene (the rough's faces and inclusion shells).
#[must_use]
pub(super) fn spawn_model_worker(window: Weak<RoughPlannerWindow>) -> LatestWorker<ModelBuild> {
    let scenes = window.clone();
    model_worker_with(
        move |request: ModelBuild| {
            let scene = Arc::new(Scene::new(SceneKind::Model(Box::new(
                ModelScene::new(&request.mesh, &request.model)
                    .with_inclusions(&request.inclusions, &request.model),
            ))));
            let ticket = request.ticket;
            let _ = scenes.upgrade_in_event_loop(move |_window| {
                on_host(|host| super::model_scene_ready(host, ticket, scene));
            });
        },
        move |failed| report_failure(&window, failed),
    )
}

/// [`spawn_model_worker`] with the building work given.
fn model_worker_with(
    mut work: impl FnMut(ModelBuild) + Send + 'static,
    tell: impl Fn(Failed) + Send + 'static,
) -> LatestWorker<ModelBuild> {
    LatestWorker::new(
        "rough-view-model",
        |request: &ModelBuild| request.ticket,
        move |request, _| work(request),
        move |ticket, _| tell(Failed::Model(ticket)),
    )
}

/// Starts the thread that builds the saved-plan scan report of a hull rough.
///
/// The report is the hull's mesh (built again from its recipe when no one holds it) and its
/// cavity count.
#[must_use]
pub(super) fn spawn_scan_worker(window: Weak<RoughPlannerWindow>) -> LatestWorker<ScanBuild> {
    let failed_window = window.clone();
    spawn_scan_worker_with(window, super::scan::saved_report, move |failed| {
        report_failure(&failed_window, failed);
    })
}

/// [`spawn_scan_worker`] with the report work `report` given.
///
/// The production thread builds [`super::scan::saved_report`]; a test drives the same queue
/// with a counting probe.
fn spawn_scan_worker_with(
    window: Weak<RoughPlannerWindow>,
    report: impl Fn(RoughBase, u64) -> (ImportReport, ScanLayers) + Send + Sync + 'static,
    tell: impl Fn(Failed) + Send + 'static,
) -> LatestWorker<ScanBuild> {
    LatestWorker::new(
        "rough-view-scan",
        |request: &ScanBuild| request.ticket,
        move |request: ScanBuild, _| {
            let (report, layers) = report(request.base, request.id);
            let ticket = request.ticket;
            let _ = window.upgrade_in_event_loop(move |_window| {
                on_host(|host| super::scan::report_ready(host, ticket, report, layers));
            });
        },
        move |ticket, _| tell(Failed::Scan(ticket)),
    )
}

/// Starts the scene builder thread, which reads design meshes through `meshes`.
#[must_use]
pub(super) fn spawn_build_worker(
    window: Weak<RoughPlannerWindow>,
    meshes: Arc<MeshLibrary>,
) -> LatestWorker<BuildRequest> {
    let scenes = window.clone();
    build_worker_with(
        move |request: BuildRequest| {
            let built = build_fit(&request, &meshes);
            let (ticket, epoch) = (request.ticket, request.plan.epoch);
            let _ = scenes.upgrade_in_event_loop(move |_window| {
                on_host(|host| super::scene_ready(host, ticket, epoch, built));
            });
        },
        move |failed| report_failure(&window, failed),
    )
}

/// [`spawn_build_worker`] with the building work given.
fn build_worker_with(
    mut work: impl FnMut(BuildRequest) + Send + 'static,
    tell: impl Fn(Failed) + Send + 'static,
) -> LatestWorker<BuildRequest> {
    LatestWorker::new(
        "rough-view-scene",
        |request: &BuildRequest| request.ticket,
        move |request, _| work(request),
        move |ticket, _| tell(Failed::Scene(ticket)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;
    use pleochroma_cut_core::rough_plan::{
        CutOrder, CutPlan, PlacedStone,
        mesh_io::{fixtures::C_SHAPE_OBJ, parse_obj_mesh},
        saved::fixtures::{plain_block, sample_layout},
    };
    use pleochroma_editor::rough_planner::view::renderer::{RenderOptions, RenderRequest};
    use pleochroma_solid::preview::CameraPose;
    use pleochroma_vault::db::sqlite::Database;
    use std::{
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
            mpsc,
        },
        time::Duration,
    };

    /// `build_fit` answers where each design of the layout sits, by the id the layout uses.
    #[test]
    fn the_scene_answer_brings_the_placement_of_every_design() {
        let db = Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("an in-memory vault"),
        ));
        // A box with the half sizes 1.0, 1.5 and 3.0, stamp 1.
        let library = MeshLibrary::from_planes(db, |id| match id {
            1 | 5 | 9 => Ok((
                vec![
                    (DVec3::X, 1.0),
                    (DVec3::NEG_X, 1.0),
                    (DVec3::Y, 1.5),
                    (DVec3::NEG_Y, 1.5),
                    (DVec3::Z, 3.0),
                    (DVec3::NEG_Z, 3.0),
                ],
                1,
            )),
            _ => Err(()),
        });
        let mut layout = sample_layout();
        let first = layout.stones[0];
        layout.stones = (1..=5)
            .map(|entry_id| PlacedStone { entry_id, ..first })
            .collect();
        let request = BuildRequest {
            ticket: 1,
            plan: PlanStamp {
                epoch: 1,
                designs: 5,
            },
            layout,
            rough: Arc::new(RoughMesh::new(plain_block())),
            titles: BTreeMap::new(),
            mesh_ids: BTreeMap::from([
                (1, StoneDraw::Design(1)),
                (2, StoneDraw::Design(2)),
                (3, StoneDraw::Deleted),
                (4, StoneDraw::Matched(9)),
                (5, StoneDraw::Changed(5)),
            ]),
            colour: None,
        };

        let built = build_fit(&request, &library);

        let keys: Vec<i64> = built.placements.keys().copied().collect();
        assert_eq!(keys, [1, 2, 3, 4, 5]);
        for (entry_id, design) in [(1, 1), (4, 9), (5, 5)] {
            let expected = library.placement(design);
            assert!(expected.is_some(), "design {design} is readable");
            assert_eq!(built.placements[&entry_id], expected, "entry {entry_id}");
        }
        assert_eq!(built.placements[&2], None, "unreadable");
        assert_eq!(built.placements[&3], None, "deleted");
        let SceneKind::Fit(fit) = &built.scene.kind else {
            panic!("a fit scene");
        };
        assert_eq!(fit.info.len(), 5);
    }

    /// The lines through the stones come with the scene, only for a rough with a crystal axis.
    #[test]
    fn the_scene_answer_brings_the_lines_of_its_layout() {
        let db = Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("an in-memory vault"),
        ));
        let library = MeshLibrary::from_planes(db, |_| Err(()));
        let mut layout = sample_layout();
        let first = layout.stones[0];
        layout.stones = (1..=5)
            .map(|entry_id| PlacedStone { entry_id, ..first })
            .collect();
        let mut with_axis = plain_block();
        with_axis.orientation = Some(
            pleochroma_cut_core::crystal_axis::CrystalOrientation::from_angles(0.0, 0.0, None),
        );
        for (model, expected) in [(with_axis, Some(5)), (plain_block(), None)] {
            let base = model.base;
            let request = BuildRequest {
                ticket: 1,
                plan: PlanStamp {
                    epoch: 1,
                    designs: 5,
                },
                layout: layout.clone(),
                rough: Arc::new(RoughMesh::new(model)),
                titles: BTreeMap::new(),
                mesh_ids: BTreeMap::new(),
                colour: None,
            };
            let built = build_fit(&request, &library);
            assert_eq!(built.axes.as_ref().map(|axes| axes.lines.len()), expected);
            if let Some(axes) = built.axes {
                assert_eq!(axes.base, base);
            }
        }
    }

    /// A non-convex imported rough whose hull has a mesh of its own, as a saved plan's scan
    /// has: the registry knows it and `saved_report` counts its cavities.
    fn imported_rough() -> RoughBase {
        let (points, triangles) = parse_obj_mesh(C_SHAPE_OBJ).expect("the fixture parses");
        let (base, note) = pleochroma_cut_core::rough_plan::import_mesh(&points, &triangles)
            .expect("the fixture imports");
        assert_eq!(note, None);
        base
    }

    /// The saved-plan scan report (hull mesh and cavity count) is
    /// built on the scan worker thread, never on the UI thread that asks for it. The probe
    /// wraps the production report work and records the thread it ran on.
    #[test]
    fn the_saved_plan_scan_report_is_counted_on_the_scan_thread_not_the_ui_thread() {
        let rough = imported_rough();
        let RoughBase::Hull { id, .. } = rough else {
            panic!("a non-convex mesh imports as a hull rough");
        };
        let counts = Arc::new(AtomicUsize::new(0));
        let (done_tx, done_rx) = mpsc::channel::<std::thread::ThreadId>();
        let probe_counts = Arc::clone(&counts);
        let worker = spawn_scan_worker_with(
            Weak::default(),
            move |base, hull| {
                let report = super::super::scan::saved_report(base, hull);
                probe_counts.fetch_add(1, Ordering::SeqCst);
                let _ = done_tx.send(std::thread::current().id());
                report
            },
            |_| {},
        );
        let ui = std::thread::current().id();
        assert!(worker.submit(ScanBuild {
            ticket: 1,
            base: rough,
            id,
        }).is_ok());
        let counted_on = done_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("the scan worker builds the report");
        assert_ne!(counted_on, ui, "the report ran on the UI thread");
        assert_eq!(counts.load(Ordering::SeqCst), 1);
    }

    const WAIT: Duration = Duration::from_secs(10);

    fn block() -> RoughModel {
        RoughModel::new(
            RoughBase::Block {
                x_mm: 4.0,
                y_mm: 4.0,
                z_mm: 4.0,
            },
            Vec::new(),
        )
    }

    fn frame_request(generation: u64) -> FrameRequest {
        let scene = Arc::new(Scene::new(SceneKind::Model(Box::new(ModelScene::new(
            &SolidMesh::default(),
            &block(),
        )))));
        FrameRequest {
            render: RenderRequest {
                generation,
                scene,
                pose: CameraPose {
                    roll: 0.0,
                    pan: [0.0, 0.0],
                    yaw: 0.6,
                    pitch: 0.45,
                    distance: 3.0,
                },
                size: (8, 8),
                area: (8.0, 8.0),
                options: RenderOptions::default(),
            },
            scan_overlay: None,
            stone_axes: None,
        }
    }

    fn model_build(ticket: u64) -> ModelBuild {
        ModelBuild {
            ticket,
            mesh: Arc::new(SolidMesh::default()),
            inclusions: Arc::new(SolidMesh::default()),
            model: block(),
        }
    }

    fn build_request(ticket: u64) -> BuildRequest {
        BuildRequest {
            ticket,
            plan: PlanStamp::default(),
            layout: RoughLayout {
                cut_order: CutOrder::Xyz,
                stones: Vec::new(),
                cut_plan: CutPlan { slabs: Vec::new() },
                total_carat: 0.0,
                total_volume_mm3: 0.0,
                yield_fraction: 0.0,
                exact_fit: false,
            },
            rough: Arc::new(RoughMesh::new(block())),
            titles: BTreeMap::new(),
            mesh_ids: BTreeMap::new(),
            colour: None,
        }
    }

    /// The first request of `worker` is refused and the second is taken.
    fn refused_then_taken<R: Send + 'static>(
        name: &'static str,
        worker: &LatestWorker<R>,
        make: impl Fn(u64) -> R,
    ) {
        let fault = crate::harness_support::refuse_next_thread(name);
        assert!(worker.submit(make(1)).is_err(), "{name}");
        assert!(fault.reached(), "{name}");
        assert!(worker.submit(make(2)).is_ok(), "{name}");
    }

    #[test]
    fn a_refused_thread_is_asked_for_again_by_the_next_request() {
        let (report_tx, handled) = mpsc::channel();

        let sender = report_tx.clone();
        let frames = render_worker_with(
            || (),
            move |(), request: FrameRequest| {
                let _ = sender.send(request.render.generation);
            },
            |_| {},
        );
        refused_then_taken("rough-view", &frames, frame_request);
        assert_eq!(handled.recv_timeout(WAIT), Ok(2));

        let sender = report_tx.clone();
        let models = model_worker_with(
            move |request| {
                let _ = sender.send(request.ticket);
            },
            |_| {},
        );
        refused_then_taken("rough-view-model", &models, model_build);
        assert_eq!(handled.recv_timeout(WAIT), Ok(2));

        let sender = report_tx.clone();
        let scenes = build_worker_with(
            move |request| {
                let _ = sender.send(request.ticket);
            },
            |_| {},
        );
        refused_then_taken("rough-view-scene", &scenes, build_request);
        assert_eq!(handled.recv_timeout(WAIT), Ok(2));

        let base = imported_rough();
        let RoughBase::Hull { id, .. } = base else {
            panic!("a non-convex mesh imports as a hull rough");
        };
        let scans = spawn_scan_worker_with(
            Weak::default(),
            |_, _| panic!("no scan"),
            move |failed| {
                let _ = report_tx.send(match failed {
                    Failed::Scan(ticket) => ticket,
                    _ => 0,
                });
            },
        );
        refused_then_taken("rough-view-scan", &scans, |ticket| ScanBuild { ticket, base, id });
        assert_eq!(handled.recv_timeout(WAIT), Ok(2));
    }

    #[test]
    fn a_view_request_that_breaks_fails_only_itself() {
        let (told_tx, told) = mpsc::channel();

        let tell = told_tx.clone();
        let models = model_worker_with(
            |_| panic!("boom"),
            move |failed| {
                let _ = tell.send(failed);
            },
        );
        assert!(models.submit(model_build(7)).is_ok());
        assert_eq!(told.recv_timeout(WAIT), Ok(Failed::Model(7)));

        let tell = told_tx.clone();
        let scenes = build_worker_with(
            |_| panic!("boom"),
            move |failed| {
                let _ = tell.send(failed);
            },
        );
        assert!(scenes.submit(build_request(7)).is_ok());
        assert_eq!(told.recv_timeout(WAIT), Ok(Failed::Scene(7)));

        let base = imported_rough();
        let RoughBase::Hull { id, .. } = base else {
            panic!("a non-convex mesh imports as a hull rough");
        };
        let (reported_tx, reported) = mpsc::channel();
        let calls = AtomicUsize::new(0);
        let tell = told_tx;
        let scans = spawn_scan_worker_with(
            Weak::default(),
            move |base, hull| {
                assert!(calls.fetch_add(1, Ordering::SeqCst) > 0, "boom");
                let report = super::super::scan::saved_report(base, hull);
                let _ = reported_tx.send(hull);
                report
            },
            move |failed| {
                let _ = tell.send(failed);
            },
        );
        assert!(scans.submit(ScanBuild { ticket: 7, base, id }).is_ok());
        assert_eq!(told.recv_timeout(WAIT), Ok(Failed::Scan(7)));
        assert!(scans.submit(ScanBuild { ticket: 8, base, id }).is_ok());
        assert_eq!(reported.recv_timeout(WAIT), Ok(id));
    }

    #[test]
    fn a_broken_frame_builds_the_renderer_again() {
        let made = Arc::new(AtomicUsize::new(0));
        let (drawn_tx, drawn) = mpsc::channel();
        let (told_tx, told) = mpsc::channel();
        let count = Arc::clone(&made);
        let send = drawn_tx.clone();
        let worker = render_worker_with(
            move || {
                count.fetch_add(1, Ordering::SeqCst);
            },
            move |(), request: FrameRequest| {
                assert_ne!(request.render.generation, 7, "boom");
                let _ = send.send(request.render.generation);
            },
            move |failed| {
                let _ = told_tx.send(failed);
            },
        );
        assert!(worker.submit(frame_request(7)).is_ok());
        assert_eq!(told.recv_timeout(WAIT), Ok(Failed::Frame(7)));
        assert!(worker.submit(frame_request(8)).is_ok());
        assert_eq!(drawn.recv_timeout(WAIT), Ok(8));
        assert_eq!(made.load(Ordering::SeqCst), 2);

        let kept = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&kept);
        let steady = render_worker_with(
            move || {
                count.fetch_add(1, Ordering::SeqCst);
            },
            move |(), request: FrameRequest| {
                let _ = drawn_tx.send(request.render.generation);
            },
            |_| {},
        );
        for generation in [1, 2] {
            assert!(steady.submit(frame_request(generation)).is_ok());
            assert_eq!(drawn.recv_timeout(WAIT), Ok(generation));
        }
        assert_eq!(kept.load(Ordering::SeqCst), 1);
    }
}
