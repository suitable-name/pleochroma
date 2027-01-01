//! Who sets the render pool's scene, read from what the render
//! Workers are given: an Export PNG over the still pictures, and both back to the live view.

use std::collections::BTreeMap;

use pleochroma_editor::explore_view::text::PICTURE_TRACING_TAG;
use pleochroma_web::{
    AppModel, PathsModel, RenderModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::protocol::{FromWorker, ToWorker, WorkerRole};
use slint::ComponentHandle;

use crate::{
    paths::picture_tags,
    paths_stills::{
        hold_still, next_render_message, open_gallery_of_a_run, pump_stills_and_list_colors,
        tile_colors,
    },
    pictures::flat_chunk,
};

/// The frame of a still.
const STILL: (u32, u32) = (256, 256);
/// The long edge the test's export is rendered at.
const EXPORT_EDGE: u32 = 320;
/// The most messages handled before the export counts as stuck.
const ROUNDS: usize = 4_000;

/// The frame size of every scene message waiting in a Worker, by scene id.
fn scenes(page: &Page) -> BTreeMap<u64, (u32, u32)> {
    let workers = page.workers();
    let _ = workers.boot();
    workers
        .alive()
        .into_iter()
        .flat_map(|worker| workers.inbox(worker.id))
        .filter_map(|message| match message {
            ToWorker::SetScene { scene_id, spec }
            | ToWorker::SetGeometryScene { scene_id, spec, .. } => {
                Some((scene_id, (spec.width, spec.height)))
            }
            _ => None,
        })
        .collect()
}

/// The newest of those scenes.
pub fn newest_scene(page: &Page) -> (u64, (u32, u32)) {
    scenes(page).pop_last().expect("a scene waits in a Worker")
}

fn exporting(page: &Page) -> bool {
    page.ui().global::<RenderModel>().get_export_running()
}

/// Starts an Export PNG through the callbacks of its dialog's controls, which may lie under
/// the gallery; returns the export's scene.
pub fn start_export(page: &Page) -> (u64, (u32, u32)) {
    page.ui().global::<AppModel>().invoke_export_png();
    page.settle();
    let render = page.ui().global::<RenderModel>();
    render.set_export_long_edge(i32::try_from(EXPORT_EDGE).expect("a small edge"));
    render.set_export_spp(16);
    render.set_export_denoise(false);
    render.set_export_color_space(0);
    render.invoke_export_edited();
    render.invoke_export_start();
    page.settle();
    assert!(exporting(page));
    let scene = newest_scene(page);
    assert_eq!(scene.1.0.max(scene.1.1), EXPORT_EDGE, "{scene:?}");
    scene
}

/// Traces and encodes the export until its file is downloaded.
pub fn finish_export(page: &Page) {
    let mut pixels = BTreeMap::new();
    for _ in 0..ROUNDS {
        if !page.downloads().is_empty() {
            assert!(!exporting(page));
            return;
        }
        for (scene_id, (width, height)) in scenes(page) {
            pixels.insert(scene_id, width * height);
        }
        let Some((id, message)) = next_render_message(page) else {
            page.wait_ms(20);
            continue;
        };
        match message {
            chunk @ ToWorker::TraceChunk { scene_id, .. } if pixels.contains_key(&scene_id) => {
                page.workers()
                    .answer(id, flat_chunk(&chunk, pixels[&scene_id]));
            }
            _ => {
                let _ = page.workers().run_next(id);
            }
        }
    }
    panic!("the export never finished");
}

/// Pumps the stills to the end: every tile has its own picture and no tag.
fn finish_stills(page: &Page, cards: usize) {
    let traced = pump_stills_and_list_colors(page);
    assert_eq!(
        traced.len(),
        2 + 3 * cards,
        "every still, the preempted one too"
    );
    let expected: Vec<Option<[u8; 3]>> = traced.into_iter().map(Some).collect();
    assert_eq!(tile_colors(page), expected);
    assert!(picture_tags(page).iter().all(String::is_empty));
    assert!(!page.render_pool_leased());
}

/// The live view has the pool again: its own scene, of its own size.
pub fn assert_live_again(page: &Page, after: u64, export: (u32, u32)) {
    page.wait_ms(100);
    let (scene_id, size) = newest_scene(page);
    assert!(scene_id > after, "a new scene");
    assert!(size != STILL && size != export, "{size:?}");
}

/// An export takes the pool from a still whose picture is on its way: the late picture sets no
/// scene and lands nowhere, the still starts again after the export and the live view renders
/// after the stills. Fails when the preempted queue still writes the pool or takes the stale
/// picture.
#[test]
fn a_preempted_still_leaves_the_export_scene_and_resumes_after_it() {
    Browser::new().page(|page| {
        let cards = open_gallery_of_a_run(page);
        let (picture_worker, late) = hold_still(page, 0);
        let tiles = tile_colors(page);

        let (export_scene, export_size) = start_export(page);
        page.workers().answer(picture_worker, late);
        assert_eq!(
            newest_scene(page).0,
            export_scene,
            "no scene over the export's"
        );
        assert_eq!(tile_colors(page), tiles);
        assert!(exporting(page));

        finish_export(page);
        assert_eq!(page.downloads().len(), 1);
        assert!(page.render_pool_leased(), "the stills have the pool back");
        let (resumed, size) = newest_scene(page);
        assert!(resumed > export_scene);
        assert_eq!(size, STILL);

        finish_stills(page, cards);
        assert_live_again(page, resumed, export_size);
    });
}

/// An export whose scene a Worker cannot build gives the pool back: the stills resume, the
/// picture of the preempted still that arrives only then changes nothing, and the live view
/// follows. Fails when a failed export keeps the pool or the stale picture is taken.
#[test]
fn a_failed_export_gives_the_pool_back_to_the_stills_and_then_the_live_view() {
    Browser::new().page(|page| {
        let cards = open_gallery_of_a_run(page);
        let (picture_worker, late) = hold_still(page, 0);
        let tiles = tile_colors(page);

        let (export_scene, export_size) = start_export(page);
        let workers = page.workers();
        let tracer = workers
            .alive()
            .into_iter()
            .filter(|worker| worker.role == Some(WorkerRole::Render) && worker.id != picture_worker)
            .find(|worker| {
                workers.inbox(worker.id).iter().any(|message| {
                    matches!(
                        message,
                        ToWorker::SetScene { scene_id, .. }
                        | ToWorker::SetGeometryScene { scene_id, .. }
                            if *scene_id == export_scene
                    )
                })
            })
            .expect("a render Worker was given the export's scene");
        workers.answer(
            tracer.id,
            FromWorker::SceneError {
                scene_id: export_scene,
                message: "the test fails the export's scene".to_owned(),
            },
        );

        assert!(!exporting(page));
        assert_eq!(page.downloads().len(), 0);
        assert!(page.render_pool_leased(), "the stills have the pool back");
        let (resumed, size) = newest_scene(page);
        assert_eq!(size, STILL);

        workers.answer(picture_worker, late);
        assert_eq!(newest_scene(page).0, resumed);
        assert_eq!(tile_colors(page), tiles);
        assert_eq!(picture_tags(page)[0], PICTURE_TRACING_TAG);

        finish_stills(page, cards);
        assert_live_again(page, resumed, export_size);
    });
}

/// Stills asked for while an export renders wait: no scene of theirs reaches the pool until
/// the export is done. Fails when the queue sets its scene without owning the pool.
#[test]
fn stills_asked_for_during_an_export_wait_for_the_pool() {
    Browser::new().page(|page| {
        let cards = open_gallery_of_a_run(page);
        let paths = page.ui().global::<PathsModel>();
        paths.invoke_close_gallery();
        page.settle();
        assert!(!page.render_pool_leased());

        let (export_scene, _) = start_export(page);
        paths.set_gallery_open(true);
        paths.invoke_open_gallery();
        page.settle();
        assert_eq!(newest_scene(page).0, export_scene);
        assert!(exporting(page));
        assert_eq!(picture_tags(page)[0], PICTURE_TRACING_TAG);

        finish_export(page);
        assert_eq!(newest_scene(page).1, STILL);
        finish_stills(page, cards);
    });
}
