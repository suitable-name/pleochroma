//! The traced pictures of the Design Paths gallery: every requested still ends, traced or
//! failed, and lands on its own tile. The render Workers' chunks and pictures are answered by
//! the test, so no ray is traced: each scene (its stone, pose and light) gets a color of its
//! own, and the tiles are compared by color.

use std::{
    collections::{BTreeMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
};

use pleochroma_editor::explore_view::text::{PICTURE_FAILED_TAG, PICTURE_TRACING_TAG};
use pleochroma_web::{
    PathsModel, RenderModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::WorkerId,
    protocol::{FromWorker, PictureKind, ToWorker, WorkerRole},
};
use slint::{ComponentHandle, Image, Model};

use crate::{
    paths::{go_to_paths, picture_tags, press_button, rich_text},
    pictures::flat_chunk,
};

/// The pixels of one still (the editor's `TRACE_EDGE` squared).
const STILL_PIXELS: usize = 256 * 256;

/// The most messages a pump handles before it calls the queue stuck.
const PUMP_ROUNDS: usize = 40_000;

/// How one still is answered.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    Picture,
    /// The picture Worker refuses it.
    Refused,
    /// Fewer bytes than the picture has.
    Short,
    /// A render Worker cannot build its scene.
    SceneFailure,
    /// Not answered: the pump returns with the answer it would have sent.
    Hold,
}

/// What a pump answered.
struct Pumped {
    /// The color of every still's scene, in the order the stills were traced.
    colors: Vec<[u8; 3]>,
    /// The held answer of [`Answer::Hold`]: the picture Worker and its reply.
    held: Option<(WorkerId, FromWorker)>,
}

/// The color a scene's picture gets, from everything the scene says.
fn color_of(spec: &impl std::fmt::Debug) -> [u8; 3] {
    let mut hasher = DefaultHasher::new();
    format!("{spec:?}").hash(&mut hasher);
    let bytes = hasher.finish().to_le_bytes();
    [bytes[0], bytes[1], bytes[2]]
}

fn picture_reply(
    answer: Answer,
    color: [u8; 3],
    (scene_id, sample_count, kind): (u64, u32, PictureKind),
) -> FromWorker {
    if answer == Answer::Refused {
        return FromWorker::PictureFailed {
            scene_id,
            kind,
            message: "refused by the test".to_owned(),
        };
    }
    let pixels = if answer == Answer::Short {
        16
    } else {
        STILL_PIXELS
    };
    FromWorker::Picture {
        scene_id,
        sample_count,
        kind,
        bytes: [color[0], color[1], color[2], 255].repeat(pixels),
        elapsed_ms: 1.0,
    }
}

/// The oldest message of a render Worker that is not about cancelling, and the Worker.
pub fn next_render_message(page: &Page) -> Option<(WorkerId, ToWorker)> {
    let workers = page.workers();
    workers
        .alive()
        .into_iter()
        .filter(|worker| worker.role == Some(WorkerRole::Render))
        .find_map(|worker| {
            workers
                .inbox(worker.id)
                .into_iter()
                .find(|message| {
                    !matches!(
                        message,
                        ToWorker::WatchCancel { .. } | ToWorker::Cancel { .. }
                    )
                })
                .map(|message| (worker.id, message))
        })
}

/// Answers the render Workers until the still queue gives the pool back, or a still is held.
/// `answer` names the fate of the still with the given number, counting from 0.
fn pump_stills(page: &Page, answer: impl Fn(usize) -> Answer) -> Pumped {
    // Per scene id: the frame's pixels and the color of its picture.
    let mut scenes = BTreeMap::new();
    let mut pumped = Pumped {
        colors: Vec::new(),
        held: None,
    };
    for _ in 0..PUMP_ROUNDS {
        if !page.render_pool_leased() {
            return pumped;
        }
        let workers = page.workers();
        let _ = workers.boot();
        let Some((id, message)) = next_render_message(page) else {
            page.settle();
            continue;
        };
        match message {
            ToWorker::SetScene { scene_id, ref spec }
            | ToWorker::SetGeometryScene {
                scene_id, ref spec, ..
            } => {
                let pixels = spec.width * spec.height;
                let new = scenes.insert(scene_id, (pixels, color_of(spec))).is_none();
                let still = usize::try_from(pixels) == Ok(STILL_PIXELS);
                if new && still && answer(pumped.colors.len()) == Answer::SceneFailure {
                    pumped.colors.push(color_of(spec));
                    workers.answer(
                        id,
                        FromWorker::SceneError {
                            scene_id,
                            message: "the test fails the scene".to_owned(),
                        },
                    );
                } else {
                    let _ = workers.run_next(id);
                }
            }
            chunk @ ToWorker::TraceChunk { scene_id, .. } => match scenes.get(&scene_id) {
                Some(&(pixels, _)) => workers.answer(id, flat_chunk(&chunk, pixels)),
                None => {
                    let _ = workers.run_next(id);
                }
            },
            ToWorker::Picture {
                scene_id,
                sample_count,
                sums,
                kind,
            } if sums.len() == STILL_PIXELS => {
                let color = scenes.get(&scene_id).expect("the picture's scene").1;
                let fate = answer(pumped.colors.len());
                pumped.colors.push(color);
                let reply = picture_reply(fate, color, (scene_id, sample_count, kind));
                if fate == Answer::Hold {
                    pumped.held = Some((id, reply));
                    return pumped;
                }
                workers.answer(id, reply);
            }
            _ => {
                let _ = workers.run_next(id);
            }
        }
    }
    panic!("the still queue never gave the pool back");
}

/// [`pump_stills`] with every picture traced.
pub fn pump_stills_with_good_pictures(page: &Page) {
    let _ = pump_stills(page, |_| Answer::Picture);
}

/// The color of a tile's picture, from its first pixel.
fn color_in(image: &Image) -> Option<[u8; 3]> {
    let buffer = image.to_rgba8()?;
    let bytes = buffer.as_bytes();
    Some([*bytes.first()?, *bytes.get(1)?, *bytes.get(2)?])
}

/// Every tile's picture colors in the order the stills are traced: the base's face-up and
/// rocked, then each card's face-up, rocked and the base at its rocked pose.
pub fn tile_colors(page: &Page) -> Vec<Option<[u8; 3]>> {
    let model = page.ui().global::<PathsModel>();
    let base = model.get_base_pictures();
    let mut colors = vec![color_in(&base.face), color_in(&base.rocked)];
    for card in model.get_card_pictures().iter() {
        colors.extend([
            color_in(&card.face),
            color_in(&card.rocked),
            color_in(&card.base_rocked),
        ]);
    }
    colors
}

/// Opens the rich design and runs a Quick run; the number of cards.
fn explore_rich(page: &Page) -> usize {
    go_to_paths(page);
    page.workers().finish_solves();
    press_button(page, "Explore Paths");
    page.workers().finish_solves();
    page.ui().global::<PathsModel>().get_cards().row_count()
}

/// Answers the render Workers until the still numbered `number` (from 0) asks for its
/// picture, and holds that answer back: the picture Worker and its reply.
pub fn hold_still(page: &Page, number: usize) -> (WorkerId, FromWorker) {
    pump_stills(page, |at| {
        if at == number {
            Answer::Hold
        } else {
            Answer::Picture
        }
    })
    .held
    .expect("the still's picture was held")
}

/// [`pump_stills_with_good_pictures`], and the color of every picture it traced, in order.
pub fn pump_stills_and_list_colors(page: &Page) -> Vec<[u8; 3]> {
    pump_stills(page, |_| Answer::Picture).colors
}

/// Opens the rich design, runs a Quick run and opens its gallery; the number of cards.
pub fn open_gallery_of_a_run(page: &Page) -> usize {
    page.open_design(&rich_text());
    page.workers().finish_solves();
    let cards = explore_rich(page);
    press_button(page, "Gallery");
    assert!(page.render_pool_leased(), "the stills hold the pool");
    cards
}

fn assert_all_traced(page: &Page) {
    let tags = picture_tags(page);
    assert!(
        tags.iter().all(String::is_empty),
        "{tags:?} {:?}",
        page.toasts()
    );
}

/// The control: every picture traced, each tile's own picture in its
/// own slot, the hover picture included, no tag left, the pool given back.
#[test]
fn every_traced_still_lands_on_its_own_tile() {
    Browser::new().page(|page| {
        let cards = open_gallery_of_a_run(page);
        assert!(cards >= 2, "two paths or more");
        assert_eq!(
            picture_tags(page).first().map(String::as_str),
            Some(PICTURE_TRACING_TAG)
        );

        let pumped = pump_stills(page, |_| Answer::Picture);

        assert_eq!(
            pumped.colors.len(),
            2 + 3 * cards,
            "base two, three of each card"
        );
        // Different stones or poses give different pictures: the base's and every card's
        // face-up picture, and each card's face-up and rocked one.
        let mut faces: Vec<[u8; 3]> = std::iter::once(0)
            .chain((0..cards).map(|card| 2 + 3 * card))
            .map(|at| pumped.colors[at])
            .collect();
        faces.sort_unstable();
        faces.dedup();
        assert_eq!(faces.len(), 1 + cards, "distinct face-up pictures");
        for card in 0..cards {
            assert_ne!(pumped.colors[2 + 3 * card], pumped.colors[3 + 3 * card]);
        }
        let expected: Vec<Option<[u8; 3]>> = pumped.colors.iter().copied().map(Some).collect();
        assert_eq!(tile_colors(page), expected);
        assert_all_traced(page);
        assert!(!page.render_pool_leased());
        assert!(!page.ui().global::<PathsModel>().get_can_refresh_pictures());
    });
}

/// A refused picture and too few bytes settle their tiles as failed,
/// the queue goes on, and the pictures can be tried again. Fails when both tiles keep
/// "Tracing..." after the queue is empty.
#[test]
fn a_refused_and_a_short_still_settle_their_tiles() {
    Browser::new().page(|page| {
        let cards = open_gallery_of_a_run(page);
        let stand_ins = tile_colors(page);
        // The base's face-up picture is refused; the first card's face-up picture is short.
        let pumped = pump_stills(page, |number| match number {
            0 => Answer::Refused,
            2 => Answer::Short,
            _ => Answer::Picture,
        });

        assert_eq!(
            pumped.colors.len(),
            2 + 3 * cards,
            "the other stills were traced"
        );
        let tags = picture_tags(page);
        assert_eq!(tags[0], PICTURE_FAILED_TAG, "the base tile");
        assert_eq!(tags[1], PICTURE_FAILED_TAG, "the first card");
        assert!(tags[2..].iter().all(String::is_empty), "{tags:?}");
        let shown = tile_colors(page);
        assert_eq!(shown[0], stand_ins[0], "the base keeps its stand-in");
        assert_eq!(shown[2], stand_ins[2], "the card keeps its stand-in");
        assert!(!page.render_pool_leased());

        let model = page.ui().global::<PathsModel>();
        assert!(model.get_can_refresh_pictures(), "a way to try again");
        model.invoke_refresh_pictures();
        page.settle();
        assert_eq!(picture_tags(page)[0], PICTURE_TRACING_TAG);
        assert!(page.render_pool_leased());
        pump_stills_with_good_pictures(page);
        assert_all_traced(page);
    });
}

/// A scene a render Worker cannot build fails its own still alone.
/// Fails while every waiting still is failed with it.
#[test]
fn a_scene_error_fails_only_the_still_of_that_scene() {
    Browser::new().page(|page| {
        let cards = open_gallery_of_a_run(page);

        let pumped = pump_stills(page, |number| match number {
            2 => Answer::SceneFailure,
            _ => Answer::Picture,
        });

        assert_eq!(pumped.colors.len(), 2 + 3 * cards, "the queue went on");
        let tags = picture_tags(page);
        assert_eq!(tags[1], PICTURE_FAILED_TAG, "the first card");
        assert!(
            tags.iter()
                .enumerate()
                .all(|(tile, tag)| tile == 1 || tag.is_empty()),
            "{tags:?}"
        );
        assert!(!page.render_pool_leased());
    });
}

/// Render Workers that keep crashing fail every waiting tile and give
/// the pool back. Fails when the queue is emptied without a word and every tag stays.
#[test]
fn failed_render_workers_settle_every_tile() {
    Browser::new().page(|page| {
        open_gallery_of_a_run(page);
        for _ in 0..40 {
            if !page.render_pool_leased() {
                break;
            }
            let workers = page.workers();
            let _ = workers.boot();
            for worker in workers.alive() {
                if worker.role == Some(WorkerRole::Render) {
                    workers.crash(worker.id, "the test crashes it");
                }
            }
        }

        let tags = picture_tags(page);
        assert!(tags.iter().all(|tag| tag == PICTURE_FAILED_TAG), "{tags:?}");
        assert!(!page.render_pool_leased());
    });
}

/// One crashed render Worker is replaced and the pool traces the
/// scene again under a new id; the stills go on. Fails while the queue waits for the old id.
#[test]
fn a_restarted_render_worker_does_not_stall_the_stills() {
    Browser::new().page(|page| {
        open_gallery_of_a_run(page);
        // The page's watchdog counts silences as crashes while no render Worker is run, and a
        // delivered chunk clears the count: trace one still before the crash of this test.
        let (worker, reply) = hold_still(page, 0);
        page.workers().answer(worker, reply);
        let mut crashed = false;
        for _ in 0..PUMP_ROUNDS {
            let _ = page.workers().boot();
            let Some((id, message)) = next_render_message(page) else {
                page.settle();
                continue;
            };
            if matches!(message, ToWorker::TraceChunk { .. }) {
                page.workers().crash(id, "the test crashes it");
                crashed = true;
                break;
            }
            let _ = page.workers().run_next(id);
        }
        assert!(crashed, "a render Worker had a chunk to trace");

        pump_stills_with_good_pictures(page);

        assert_all_traced(page);
        assert!(!page.render_pool_leased());
    });
}

/// A picture that arrives after another run is shown changes
/// nothing of the newer gallery.
#[test]
fn a_late_picture_of_an_earlier_run_changes_nothing() {
    Browser::new().page(|page| {
        open_gallery_of_a_run(page);
        let (worker, reply) = pump_stills(page, |_| Answer::Hold)
            .held
            .expect("a picture was held");

        page.ui().global::<PathsModel>().invoke_explore_further(0);
        page.settle();
        page.workers().finish_solves();
        let tags = picture_tags(page);
        let colors = tile_colors(page);
        assert_eq!(tags.first().map(String::as_str), Some(PICTURE_TRACING_TAG));

        page.workers().answer(worker, reply);

        assert_eq!(picture_tags(page), tags);
        assert_eq!(tile_colors(page), colors);
    });
}

/// A tiny valid Radiance file (flat scanlines).
fn tiny_hdr() -> Vec<u8> {
    let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 4\n".to_vec();
    for _ in 0..8 {
        bytes.extend_from_slice(&[128, 128, 128, 129]);
    }
    bytes
}

/// A run lit by an HDR map, with its gallery closed and nothing queued.
fn closed_gallery_of_an_hdr_run(page: &Page) {
    page.open_design(&rich_text());
    page.workers().finish_solves();
    page.drop_file("studio.hdr", tiny_hdr());
    explore_rich(page);
    page.ui().global::<PathsModel>().invoke_close_gallery();
    page.settle();
    assert!(!page.render_pool_leased());
}

/// The run's HDR map is gone when the gallery opens: nothing can be
/// traced, so the tiles say so and "Refresh Pictures" is offered. Fails when they say
/// "Tracing..." for ever.
#[test]
fn a_removed_hdr_map_settles_the_tiles() {
    Browser::new().page(|page| {
        closed_gallery_of_an_hdr_run(page);
        let render = page.ui().global::<RenderModel>();
        render.set_use_hdr(false);
        render.invoke_settings_edited();
        page.settle();

        press_button(page, "Gallery");

        let tags = picture_tags(page);
        assert!(tags.iter().all(|tag| tag == PICTURE_FAILED_TAG), "{tags:?}");
        assert!(!page.render_pool_leased());
        let model = page.ui().global::<PathsModel>();
        assert!(model.get_can_refresh_pictures());
        model.invoke_refresh_pictures();
        page.settle();
        pump_stills_with_good_pictures(page);
        assert_all_traced(page);
    });
}

/// The gallery opens while the state is lent out, so the light
/// cannot be checked: the pictures wait and start by themselves.
#[test]
fn pictures_that_wait_for_the_light_start_by_themselves() {
    Browser::new().page(|page| {
        closed_gallery_of_an_hdr_run(page);
        let model = page.ui().global::<PathsModel>();
        page.with_state_lent(|| {
            model.set_gallery_open(true);
            model.invoke_open_gallery();
        });
        assert!(!page.render_pool_leased(), "nothing is queued yet");
        assert_eq!(
            picture_tags(page).first().map(String::as_str),
            Some(PICTURE_TRACING_TAG)
        );

        page.wait_ms(600);

        assert!(page.render_pool_leased(), "the light watch started them");
        pump_stills_with_good_pictures(page);
        assert_all_traced(page);
    });
}

/// Closing the gallery abandons the stills without calling them
/// failed, and opening it again traces them.
#[test]
fn closing_the_gallery_is_no_failure() {
    Browser::new().page(|page| {
        open_gallery_of_a_run(page);
        page.ui().global::<PathsModel>().invoke_close_gallery();
        page.settle();
        assert!(!page.render_pool_leased());
        let tags = picture_tags(page);
        assert!(
            !tags.iter().any(|tag| tag == PICTURE_FAILED_TAG),
            "{tags:?}"
        );

        press_button(page, "Gallery");
        pump_stills_with_good_pictures(page);
        assert_all_traced(page);
    });
}
