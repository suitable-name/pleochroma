//! The result thumbnails: each layout of a finished plan drawn small, in rank order, on a
//! thread of its own.
//!
//! Unlike the view's mailbox, this queue never drops a thumbnail of the batch it draws: every
//! thumbnail of the current batch, which holds the layouts that are due, is drawn and handed to
//! the UI thread as soon as it is ready.
//! Only the next batch or a cancel stops a batch, checked between two thumbnails. A batch that
//! a newer one superseded while it waited is dropped unread: the worker holds at most the
//! newest batch and never refreshes the library for a superseded one. A thumbnail that fails to
//! draw is replaced by a placeholder and the batch goes on.

use super::{
    mesh_library::{MeshLibrary, PlanStamp},
    render::{Pixels, to_pixels},
};
use crate::{
    RoughPlannerWindow,
    gui::{latest_worker::LatestWorker, rough_plan::host::on_host},
};
use pleochroma_cut_core::rough_plan::RoughLayout;
use pleochroma_editor::rough_planner::view::{
    design_mesh::MeshSource,
    renderer::{RenderOptions, RenderRequest, ViewRenderer, reset_pose},
    scene::{FitInputs, RoughMesh, Scene, SceneKind, StoneDraw, build_fit_scene},
};
use slint::Weak;
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// The size of a result thumbnail in pixels.
pub(super) const THUMBNAIL_SIZE: (u32, u32) = (176, 132);

/// The color of the placeholder that stands in for a thumbnail that could not be drawn.
const PLACEHOLDER: [u8; 4] = [0x2a, 0x2e, 0x3a, 0xff];

/// One result to draw.
pub(super) struct ThumbnailItem {
    /// The layout's place in the list.
    pub(super) index: usize,
    /// The layout.
    pub(super) layout: RoughLayout,
    /// For a stone's entry id, how its design is drawn.
    pub(super) mesh_ids: BTreeMap<i64, StoneDraw>,
    /// The plan's rough color, when it has one. The layout above already has its poses.
    pub(super) colour: Option<super::zoning_view::ColourJob>,
}

/// All the thumbnails of one set of results.
pub(super) struct ThumbnailBatch {
    /// Identifies the batch; the UI ignores thumbnails of any other.
    pub(super) generation: u64,
    /// The plan of the results; design meshes are checked against the library once per plan.
    pub(super) plan: PlanStamp,
    /// The rough the layouts were planned for, with its world mesh.
    pub(super) rough: Arc<RoughMesh>,
    /// Design titles by entry id.
    pub(super) titles: BTreeMap<i64, String>,
    /// The layouts to draw, in rank order.
    pub(super) items: Vec<ThumbnailItem>,
}

/// The thumbnail thread and the way to stop its current batch.
pub(super) struct ThumbnailWorker {
    worker: LatestWorker<ThumbnailBatch>,
}

impl ThumbnailWorker {
    /// Finished thumbnails go to the UI thread of `window`. The thread starts with the first
    /// batch.
    #[must_use]
    pub(super) fn spawn(window: Weak<RoughPlannerWindow>, meshes: Arc<MeshLibrary>) -> Self {
        // The renderer may be in any state after a panic: it is built again for the next batch.
        let broken = Arc::new(AtomicBool::new(false));
        let raised = Arc::clone(&broken);
        let failures = window.clone();
        let mut renderer = ViewRenderer::default();
        let worker = LatestWorker::new(
            "rough-view-thumbnails",
            |batch: &ThumbnailBatch| batch.generation,
            move |batch: ThumbnailBatch, turn| {
                if broken.swap(false, Ordering::AcqRel) {
                    renderer = ViewRenderer::default();
                }
                let generation = batch.generation;
                let post = |index: usize, pixels: Pixels| {
                    let _ = window.upgrade_in_event_loop(move |_window| {
                        on_host(|host| {
                            super::thumbnail_ready(host, generation, index, pixels);
                        });
                    });
                };
                draw_batch(&batch, &mut renderer, meshes.as_ref(), turn.flag(), &post);
            },
            move |generation, _text| {
                raised.store(true, Ordering::Release);
                report_failure(&failures, generation);
            },
        );
        Self { worker }
    }

    /// Queues `batch`; the batch being drawn stops after its current thumbnail. Returns
    /// false when the thread cannot start, so nothing will be drawn and the caller must not
    /// wait for thumbnails. The next batch asks for a thread again.
    #[must_use]
    pub(super) fn start(&self, batch: ThumbnailBatch) -> bool {
        match self.worker.submit(batch) {
            Ok(_) => true,
            Err(refused) => {
                tracing::warn!("Could not start the thumbnail thread: {}", refused.error);
                false
            }
        }
    }

    /// Stops the batch being drawn (after its current thumbnail) and drops the waiting one.
    pub(super) fn cancel(&self) {
        drop(self.worker.cancel());
    }
}

/// Tells the UI thread that drawing batch `generation` failed, so the skeletons stop.
fn report_failure(window: &Weak<RoughPlannerWindow>, generation: u64) {
    tracing::warn!("Drawing the result thumbnails failed");
    let _ = window.upgrade_in_event_loop(move |_window| {
        on_host(|host| super::thumbnails_failed(host, generation));
    });
}

/// The design mesh library as drawing a batch uses it.
///
/// Production passes the [`MeshLibrary`]; a test passes a probe that counts the refreshes, so
/// the check before a refresh is testable without a catalogue.
trait BatchMeshes: MeshSource {
    /// Drops the meshes whose library row changed before `plan`, and makes room for its designs.
    fn refresh(&self, plan: PlanStamp);
    /// The color of each stone of a result for `job`.
    fn stone_colours(
        &self,
        layout: &RoughLayout,
        job: Option<&super::zoning_view::ColourJob>,
    ) -> Vec<Option<[u8; 3]>>;
}

impl BatchMeshes for MeshLibrary {
    fn refresh(&self, plan: PlanStamp) {
        Self::refresh(self, plan);
    }

    fn stone_colours(
        &self,
        layout: &RoughLayout,
        job: Option<&super::zoning_view::ColourJob>,
    ) -> Vec<Option<[u8; 3]>> {
        super::zoning_view::stone_colours_of(layout, job, self)
    }
}

/// Draws every item of `batch` and hands each to `post` (the layout's place, its picture)
/// until `overtaken` is raised.
fn draw_batch<M: BatchMeshes>(
    batch: &ThumbnailBatch,
    renderer: &mut ViewRenderer,
    meshes: &M,
    overtaken: &AtomicBool,
    post: &impl Fn(usize, Pixels),
) {
    // A batch that was superseded before it started reads nothing from the library.
    if overtaken.load(Ordering::Acquire) {
        return;
    }
    meshes.refresh(batch.plan);
    for item in &batch.items {
        if overtaken.load(Ordering::Acquire) {
            return;
        }
        let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            thumbnail(renderer, batch, item, meshes)
        }));
        let pixels = drawn.unwrap_or_else(|_| {
            tracing::warn!("Drawing the thumbnail of result {} failed", item.index + 1);
            // The renderer may be in any state after a panic.
            *renderer = ViewRenderer::default();
            placeholder()
        });
        post(item.index, pixels);
    }
}

/// The neutral picture a thumbnail that could not be drawn is shown as.
fn placeholder() -> Pixels {
    let mut pixels = Pixels::new(THUMBNAIL_SIZE.0, THUMBNAIL_SIZE.1);
    for pixel in pixels.make_mut_bytes().as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&PLACEHOLDER);
    }
    pixels
}

/// The thumbnail of one result: the stones inside the glass rough, without the saw pieces.
fn thumbnail<M: BatchMeshes>(
    renderer: &mut ViewRenderer,
    batch: &ThumbnailBatch,
    item: &ThumbnailItem,
    meshes: &M,
) -> Pixels {
    // The layout has its poses; the stones take the plan's rough color.
    let colours = meshes.stone_colours(&item.layout, item.colour.as_ref());
    let mut fit = build_fit_scene(
        &FitInputs {
            layout: &item.layout,
            rough: &batch.rough,
            titles: &batch.titles,
            mesh_ids: &item.mesh_ids,
        },
        meshes,
    );
    fit.apply_stone_colours(&colours);
    let request = RenderRequest {
        generation: 0,
        scene: Arc::new(Scene::new(SceneKind::Fit(Box::new(fit)))),
        pose: reset_pose(THUMBNAIL_SIZE.0 as f32 / THUMBNAIL_SIZE.1 as f32),
        size: THUMBNAIL_SIZE,
        area: (THUMBNAIL_SIZE.0 as f32, THUMBNAIL_SIZE.1 as f32),
        options: RenderOptions {
            show_saw: false,
            ..RenderOptions::default()
        },
    };
    to_pixels(&renderer.render(&request))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{gui::rough_plan::view::scene::box_faces, harness_support::refuse_next_thread};
    use glam::DVec3;
    use pleochroma_cut_core::rough_plan::{
        Axis, BarCut, CutOrder, CutPlan, PlacedStone, RoughBase, RoughModel, SlabCut, StonePose,
    };
    use pleochroma_editor::rough_planner::view::design_mesh::{
        DesignFacet, DesignMesh, MeshMiss, MeshSource,
    };
    use pleochroma_vault::db::sqlite::Database;
    use std::{
        cell::RefCell,
        sync::{Mutex, atomic::AtomicUsize, mpsc},
        time::Duration,
    };

    /// A library of one cube design; `colours` are the stone colors it hands out, empty for a
    /// plan without a color.
    struct Cube {
        colours: Vec<Option<[u8; 3]>>,
    }

    impl BatchMeshes for Cube {
        fn refresh(&self, _plan: PlanStamp) {}

        fn stone_colours(
            &self,
            _layout: &RoughLayout,
            _job: Option<&super::super::zoning_view::ColourJob>,
        ) -> Vec<Option<[u8; 3]>> {
            self.colours.clone()
        }
    }

    impl MeshSource for Cube {
        fn mesh(&self, _entry_id: i64) -> Result<Arc<DesignMesh>, MeshMiss> {
            Ok(Arc::new(DesignMesh {
                facets: box_faces(DVec3::splat(-0.5), DVec3::splat(0.5))
                    .iter()
                    .map(|(normal, ring)| DesignFacet::new(*normal, ring.to_vec()))
                    .collect(),
            }))
        }
    }

    /// A design mesh library that counts the refreshes it is asked for and raises
    /// `overtaken` when the first thumbnail is prepared.
    struct CountingMeshes {
        refreshes: AtomicUsize,
        overtaken: Arc<AtomicBool>,
    }

    impl MeshSource for CountingMeshes {
        fn mesh(&self, _entry_id: i64) -> Result<Arc<DesignMesh>, MeshMiss> {
            Err(MeshMiss::Gone)
        }
    }

    impl BatchMeshes for CountingMeshes {
        fn refresh(&self, _plan: PlanStamp) {
            self.refreshes.fetch_add(1, Ordering::SeqCst);
        }

        fn stone_colours(
            &self,
            _layout: &RoughLayout,
            _job: Option<&super::super::zoning_view::ColourJob>,
        ) -> Vec<Option<[u8; 3]>> {
            self.overtaken.store(true, Ordering::SeqCst);
            Vec::new()
        }
    }

    /// The plan of every test batch.
    const PLAN: PlanStamp = PlanStamp {
        epoch: 1,
        designs: 1,
    };

    /// A thumbnail batch for a plain block with no results to draw.
    fn empty_batch(generation: u64, plan: PlanStamp) -> ThumbnailBatch {
        let model = RoughModel::new(
            RoughBase::Block {
                x_mm: 4.0,
                y_mm: 4.0,
                z_mm: 4.0,
            },
            Vec::new(),
        );
        ThumbnailBatch {
            generation,
            plan,
            rough: Arc::new(RoughMesh::new(model)),
            titles: BTreeMap::new(),
            items: Vec::new(),
        }
    }

    /// A batch overtaken while it is drawn stops between two thumbnails, and one overtaken
    /// before it starts reads nothing from the library.
    #[test]
    fn a_newer_batch_stops_the_one_being_drawn() {
        let overtaken = Arc::new(AtomicBool::new(false));
        let probe = CountingMeshes {
            refreshes: AtomicUsize::new(0),
            overtaken: Arc::clone(&overtaken),
        };
        let mut batch = empty_batch(1, PLAN);
        batch.items = (0..3)
            .map(|index| ThumbnailItem {
                index,
                layout: one_stone_layout(),
                mesh_ids: BTreeMap::new(),
                colour: None,
            })
            .collect();
        let posted = RefCell::new(Vec::new());
        let post = |index: usize, _: Pixels| posted.borrow_mut().push(index);
        let mut renderer = ViewRenderer::default();

        draw_batch(&batch, &mut renderer, &probe, &overtaken, &post);
        assert_eq!(*posted.borrow(), [0]);
        assert_eq!(probe.refreshes.load(Ordering::SeqCst), 1);

        posted.borrow_mut().clear();
        draw_batch(&batch, &mut renderer, &probe, &overtaken, &post);
        assert!(posted.borrow().is_empty(), "the flag is still up");
        assert_eq!(probe.refreshes.load(Ordering::SeqCst), 1);

        // With no newer batch every thumbnail is drawn.
        let never = AtomicBool::new(false);
        draw_batch(&batch, &mut renderer, &probe, &never, &post);
        assert_eq!(*posted.borrow(), [0, 1, 2]);
        assert_eq!(probe.refreshes.load(Ordering::SeqCst), 2);
    }

    /// A library whose design reads wait at a gate, so that the worker can be dropped while the
    /// first thumbnail is drawn.
    #[test]
    fn closing_the_planner_stops_the_thumbnails_after_the_one_being_drawn() {
        let db = Database::new(Some(":memory:")).expect("in-memory vault");
        let calls = Arc::new(AtomicUsize::new(0));
        let (started_tx, started) = mpsc::channel::<i64>();
        let (gate_tx, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let (alive_tx, alive) = mpsc::channel::<()>();
        let counted = Arc::clone(&calls);
        let kept = alive_tx.clone();
        let meshes = Arc::new(MeshLibrary::from_planes(
            Arc::new(Mutex::new(db)),
            move |id| {
                let _alive = &kept;
                counted.fetch_add(1, Ordering::SeqCst);
                let _ = started_tx.send(id);
                let _ = gate.lock().map(|gate| gate.recv());
                Ok((
                    vec![
                        (DVec3::X, 1.0),
                        (DVec3::NEG_X, 1.0),
                        (DVec3::Y, 1.5),
                        (DVec3::NEG_Y, 1.5),
                        (DVec3::Z, 3.0),
                        (DVec3::NEG_Z, 3.0),
                    ],
                    1,
                ))
            },
        ));
        let worker = ThumbnailWorker::spawn(Weak::default(), meshes);
        let mut batch = empty_batch(1, PLAN);
        batch.items = [1_i64, 2, 3]
            .into_iter()
            .enumerate()
            .map(|(index, entry_id)| {
                let mut layout = one_stone_layout();
                layout.stones[0].entry_id = entry_id;
                ThumbnailItem {
                    index,
                    layout,
                    mesh_ids: BTreeMap::from([(entry_id, StoneDraw::Design(entry_id))]),
                    colour: None,
                }
            })
            .collect();
        assert!(worker.start(batch));
        assert_eq!(started.recv_timeout(Duration::from_secs(10)), Ok(1));
        drop(worker);
        drop(alive_tx);
        drop(gate_tx);
        assert_eq!(
            alive.recv_timeout(Duration::from_secs(10)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    /// The question before the first library access.
    #[test]
    fn a_superseded_thumbnail_batch_returns_before_refreshing_the_library() {
        let probe = CountingMeshes {
            refreshes: AtomicUsize::new(0),
            overtaken: Arc::new(AtomicBool::new(false)),
        };
        let posted = AtomicUsize::new(0);
        let post = |_: usize, _: Pixels| {
            posted.fetch_add(1, Ordering::SeqCst);
        };
        let mut renderer = ViewRenderer::default();
        let batch = empty_batch(1, PLAN);
        draw_batch(&batch, &mut renderer, &probe, &AtomicBool::new(true), &post);
        assert_eq!(probe.refreshes.load(Ordering::SeqCst), 0);
        draw_batch(&batch, &mut renderer, &probe, &AtomicBool::new(false), &post);
        assert_eq!(probe.refreshes.load(Ordering::SeqCst), 1);
        assert_eq!(posted.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_refused_thumbnail_thread_is_asked_for_again() {
        let db = Database::new(Some(":memory:")).expect("in-memory vault");
        let meshes = Arc::new(MeshLibrary::new(Arc::new(Mutex::new(db))));
        let worker = ThumbnailWorker::spawn(Weak::default(), meshes);
        let fault = refuse_next_thread("rough-view-thumbnails");
        assert!(!worker.start(empty_batch(1, PLAN)));
        assert!(fault.reached());
        assert!(worker.start(empty_batch(1, PLAN)));
    }

    #[test]
    fn a_thumbnail_that_could_not_be_drawn_is_a_flat_neutral_picture_of_the_same_size() {
        let pixels = placeholder();
        assert_eq!((pixels.width(), pixels.height()), THUMBNAIL_SIZE);
        let (chunks, rest) = pixels.as_bytes().as_chunks::<4>();
        assert_eq!(rest.len(), 0);
        assert!(chunks.iter().all(|pixel| *pixel == PLACEHOLDER));

        // A design that breaks while it is drawn costs its own picture only.
        let mut batch = empty_batch(1, PLAN);
        batch.items = [(4, 1_i64), (7, 2)]
            .into_iter()
            .map(|(index, entry_id)| {
                let mut layout = one_stone_layout();
                layout.stones[0].entry_id = entry_id;
                ThumbnailItem {
                    index,
                    layout,
                    mesh_ids: BTreeMap::from([(entry_id, StoneDraw::Design(entry_id))]),
                    colour: None,
                }
            })
            .collect();
        let posted = RefCell::new(Vec::new());
        let post = |index: usize, pixels: Pixels| posted.borrow_mut().push((index, pixels));
        draw_batch(
            &batch,
            &mut ViewRenderer::default(),
            &Breaks(Cube {
                colours: Vec::new(),
            }),
            &AtomicBool::new(false),
            &post,
        );
        let posted = posted.into_inner();
        assert_eq!(
            posted.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
            [4, 7]
        );
        assert_eq!(posted[0].1.as_bytes(), placeholder().as_bytes());
        assert_ne!(middle_pixel(&posted[1].1), PLACEHOLDER);
    }

    /// [`Cube`] whose design 1 cannot be drawn.
    struct Breaks(Cube);

    impl MeshSource for Breaks {
        fn mesh(&self, entry_id: i64) -> Result<Arc<DesignMesh>, MeshMiss> {
            assert_ne!(entry_id, 1, "the design that breaks");
            self.0.mesh(entry_id)
        }
    }

    impl BatchMeshes for Breaks {
        fn refresh(&self, plan: PlanStamp) {
            self.0.refresh(plan);
        }

        fn stone_colours(
            &self,
            layout: &RoughLayout,
            job: Option<&super::super::zoning_view::ColourJob>,
        ) -> Vec<Option<[u8; 3]>> {
            self.0.stone_colours(layout, job)
        }
    }

    /// The pixel in the middle of a thumbnail.
    fn middle_pixel(pixels: &Pixels) -> [u8; 4] {
        let (chunks, _) = pixels.as_bytes().as_chunks::<4>();
        chunks[66 * 176 + 88]
    }

    /// A batch of one result with one stone, without a design of its own.
    fn one_item_batch() -> ThumbnailBatch {
        let mut batch = empty_batch(1, PLAN);
        batch.items = vec![ThumbnailItem {
            index: 0,
            layout: one_stone_layout(),
            mesh_ids: BTreeMap::new(),
            colour: None,
        }];
        batch
    }

    /// What [`thumbnail`] draws of that result with the stone colors `colours`.
    fn drawn(colours: Vec<Option<[u8; 3]>>) -> Pixels {
        let batch = one_item_batch();
        thumbnail(
            &mut ViewRenderer::default(),
            &batch,
            &batch.items[0],
            &Cube { colours },
        )
    }

    /// A plain block cut into one piece with one stone.
    fn one_stone_layout() -> RoughLayout {
        let stone = PlacedStone {
            entry_id: 1,
            piece_origin_mm: [0.0; 3],
            piece_size_mm: [4.0; 3],
            stone_size_mm: [3.0; 3],
            table_axis: Axis::Y,
            carat: 1.0,
            volume_mm3: 27.0,
            pose: StonePose {
                center_mm: [2.0; 3],
                axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                mm_per_unit: 3.0,
            },
        };
        RoughLayout {
            cut_order: CutOrder::Xyz,
            stones: vec![stone],
            cut_plan: CutPlan {
                slabs: vec![SlabCut {
                    thickness_mm: 4.0,
                    bars: vec![BarCut {
                        width_mm: 4.0,
                        pieces_mm: vec![4.0],
                    }],
                }],
            },
            total_carat: 1.0,
            total_volume_mm3: 27.0,
            yield_fraction: 0.4,
            exact_fit: false,
        }
    }

    #[test]
    fn a_thumbnail_is_176_by_132_and_shows_the_stone() {
        let pixels = drawn(Vec::new());
        assert_eq!((pixels.width(), pixels.height()), THUMBNAIL_SIZE);
        // The corner is background; the middle is lit stone, brighter than the background.
        assert_eq!(&pixels.as_bytes()[0..3], &[0x12, 0x14, 0x1c]);
        let middle = middle_pixel(&pixels);
        assert!(middle[2] > 0x50, "stone pixel {middle:?}");
    }

    #[test]
    fn a_thumbnail_takes_the_rough_color_and_leaves_the_saw_out() {
        let red = middle_pixel(&drawn(vec![Some([255, 0, 0])]));
        assert!(red[0] > red[2], "colored stone pixel {red:?}");
        let plain = drawn(vec![None]);
        let middle = middle_pixel(&plain);
        assert!(middle[0] <= middle[2], "palette stone pixel {middle:?}");

        // The same scene with the saw drawn is another picture.
        let batch = one_item_batch();
        let fit = build_fit_scene(
            &FitInputs {
                layout: &batch.items[0].layout,
                rough: &batch.rough,
                titles: &batch.titles,
                mesh_ids: &batch.items[0].mesh_ids,
            },
            &Cube {
                colours: Vec::new(),
            },
        );
        let request = RenderRequest {
            generation: 0,
            scene: Arc::new(Scene::new(SceneKind::Fit(Box::new(fit)))),
            pose: reset_pose(THUMBNAIL_SIZE.0 as f32 / THUMBNAIL_SIZE.1 as f32),
            size: THUMBNAIL_SIZE,
            area: (THUMBNAIL_SIZE.0 as f32, THUMBNAIL_SIZE.1 as f32),
            options: RenderOptions {
                show_saw: true,
                ..RenderOptions::default()
            },
        };
        let with_saw = to_pixels(&ViewRenderer::default().render(&request));
        assert_ne!(with_saw.as_bytes(), plain.as_bytes());
    }
}
