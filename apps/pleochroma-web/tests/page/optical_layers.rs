//! Optical Diagnostics over pictures with known tile answers: the shares and their words, a
//! reply of a superseded pass, the pass size of an odd picture, the ASET refusal and the
//! read-out of single rays.

use pleochroma_web::{
    AppModel, OpticalModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::{HeldReply, WorkerId},
    protocol::{
        ExtinctionReasonData, FromWorker, OpticalImageData, OpticalPixelData, RayDetailData,
        ToWorker,
    },
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points, center_points_design, open},
    optical::carved_with_an_unnamed_table,
    pictures::{Tracer, picture_size},
};

/// The shares of a pixel with one windowing, two extinction and one brilliance trace of four.
const SHARES: &str = "Visible-Area Shares: W\u{a0}25.0% \u{b7} E\u{a0}50.0% \u{b7} \
                      B\u{a0}25.0% \u{b7} Unknown\u{a0}0.0%";

fn diagnose(page: &Page, tracer: &mut Tracer) {
    page.click_control("Diagnostics");
    page.click_control("Enable Optical Diagnostics");
    tracer.picture(page);
    assert!(
        page.ui().global::<OpticalModel>().get_ready(),
        "the map is up"
    );
}

/// The first Worker with a diagnostic tile at the head of its queue, after running what is
/// queued before one.
fn next_tile(page: &Page, tracer: &Tracer) -> Option<(WorkerId, ToWorker)> {
    let workers = page.workers();
    for worker in workers.alive() {
        loop {
            let inbox = workers.inbox(worker.id);
            if !inbox
                .iter()
                .any(|message| matches!(message, ToWorker::OpticalTile { .. }))
            {
                break;
            }
            let head = inbox.into_iter().find(|message| {
                !matches!(
                    message,
                    ToWorker::WatchCancel { .. } | ToWorker::Cancel { .. }
                )
            });
            match head {
                Some(tile @ ToWorker::OpticalTile { .. }) => return Some((worker.id, tile)),
                Some(other) => tracer.pass_by(page, worker.id, &other),
                None => break,
            }
        }
    }
    None
}

/// The answer to `tile` with every pixel as [`SHARES`] says.
fn known_tile(tile: &ToWorker) -> FromWorker {
    tile_of(tile, |_, _| RayDetailData {
        entry_facet: None,
        exit_facet: None,
        bounces: 2,
        reason: ExtinctionReasonData::None,
    })
}

/// The answer to `tile` with the shares of [`SHARES`] in every pixel and the center ray
/// `centre` gives for a pixel of the whole pass and the size of that pass.
fn tile_of(
    tile: &ToWorker,
    centre: impl Fn([u32; 2], [u32; 2]) -> RayDetailData,
) -> FromWorker {
    let &ToWorker::OpticalTile {
        serial,
        tile: [x, y, width, height],
        projection,
        samples,
        want_fire,
        want_scintillation,
        ..
    } = tile
    else {
        panic!("a tile request, got {tile:?}");
    };
    let pixel = OpticalPixelData {
        hits: 4,
        classes: [1, 2, 1, 0],
        fire_sum_deg: 0.0,
        fire_qualified: 0,
        fire_rejected: 0,
        centre: RayDetailData::default(),
        mixed_facets: false,
        scint_swing: 0.0,
        scint_poses: 0,
        energy_brilliance: 0.0,
        energy_glare: 0.0,
    };
    let pixels = (y..y + height)
        .flat_map(|row| (x..x + width).map(move |column| [column, row]))
        .map(|at| OpticalPixelData {
            centre: centre(at, projection),
            ..pixel
        })
        .collect();
    FromWorker::OpticalTile {
        serial,
        image: OpticalImageData {
            width,
            height,
            samples,
            fire_computed: want_fire,
            scint_computed: want_scintillation,
            energy_computed: false,
            origin: [x, y],
            pixels,
            total: pixel,
        },
    }
}

/// Answers every tile, of the draft and of the refinement, with known pixels; returns the
/// requests as `(projection, samples)`.
fn answer_known(page: &Page, tracer: &Tracer) -> Vec<([u32; 2], u32)> {
    answer_tiles(page, tracer, known_tile)
}

/// [`answer_known`] with `answer` as the reply to each tile.
fn answer_tiles(
    page: &Page,
    tracer: &Tracer,
    answer: impl Fn(&ToWorker) -> FromWorker,
) -> Vec<([u32; 2], u32)> {
    let mut asked = Vec::new();
    for _ in 0..200 {
        page.wait_ms(20);
        let _ = page.workers().boot();
        let Some((worker, tile)) = next_tile(page, tracer) else {
            break;
        };
        if let ToWorker::OpticalTile {
            projection,
            samples,
            ..
        } = tile
        {
            asked.push((projection, samples));
        }
        page.workers().answer(worker, answer(&tile));
    }
    asked.dedup();
    asked
}

fn text_of(page: &Page) -> (String, String) {
    let model = page.ui().global::<OpticalModel>();
    (
        model.get_summary().to_string(),
        model.get_status_text().to_string(),
    )
}

/// A pass size worked out by hand: the longer edge becomes `edge`, never larger than it is.
fn extent(frame: u32, edge: u32, longest: u32) -> u32 {
    let scale = (f64::from(edge) / f64::from(longest)).min(1.0);
    let rounded = (f64::from(frame) * scale).round().max(1.0);
    (1..=frame)
        .find(|&value| (f64::from(value) - rounded).abs() < 0.5)
        .expect("within the frame")
}

/// Where the picture lies in the Render view as `[left, top, width, height]`: its own shape,
/// as large as fits, in the middle.
fn letterbox(page: &Page) -> [f32; 4] {
    let (x, y, view_width, view_height) = page.rect_of_id("MainArea::render-view");
    let (width, height) = picture_size(page);
    let aspect = width as f32 / height as f32;
    let shown_width = view_width.min(view_height * aspect);
    let shown_height = shown_width / aspect;
    [
        x + (view_width - shown_width) / 2.0,
        y + (view_height - shown_height) / 2.0,
        shown_width,
        shown_height,
    ]
}

/// Two single rays are read out exactly, each at the place on screen its pixel of the pass
/// has in the letterboxed picture, with the pixel beside it and the bar above the picture
/// silent about them; a new design forgets them before and after an old reply. Fails when the
/// hover reads a neighboring pixel, maps another projection, names another exit or drops the
/// reflection count.
#[test]
fn the_read_out_is_the_ray_of_the_pixel_under_the_pointer() {
    /// The facets of the center-point design: G1 16, P1 8, P2 8, C1 8 and the table, after
    /// the planes of its preform.
    const FACETS: u32 = 41;
    let planes = center_points_design(41.0)
        .planes()
        .expect("the design solves")
        .len();
    let planes = u32::try_from(planes).expect("a small design");
    let first = planes - FACETS;
    let (table, first_p1, first_p2) = (planes - 1, first + 16, first + 24);
    // The first pixel of each ray in a pass of `[width, height]`.
    let left = |[width, height]: [u32; 2]| [width * 2 / 5, height / 2];
    let right = |[width, height]: [u32; 2]| [width * 3 / 5, height / 2];
    let ray = |entry: u32, exit: u32, bounces: u32| RayDetailData {
        entry_facet: Some(entry),
        exit_facet: Some(exit),
        bounces,
        reason: ExtinctionReasonData::None,
    };
    let centre = |at: [u32; 2], projection: [u32; 2]| {
        if at == left(projection) {
            ray(table, first_p1, 3)
        } else if at == right(projection) {
            // The only tool surface follows the last plane.
            ray(planes, first_p2, 7)
        } else {
            RayDetailData::default()
        }
    };
    Browser::new().page(|page| {
        let mut tracer = Tracer::default();
        open(page, &carved_with_an_unnamed_table());
        diagnose(page, &mut tracer);
        page.click_control("Diagnostics");
        // Narrower than tall, so the picture is letterboxed.
        page.resize(600, 1100);
        tracer.picture(page);
        let model = page.ui().global::<OpticalModel>();
        model.invoke_refresh();
        page.settle();
        let asked = answer_tiles(page, &tracer, |tile| tile_of(tile, centre));
        let projection = asked.last().expect("a refined pass").0;

        let [shown_left, shown_top, shown_width, shown_height] = letterbox(page);
        let read_at = |[column, row]: [u32; 2]| {
            let u = (column as f32 + 0.5) / projection[0] as f32;
            let v = (row as f32 + 0.5) / projection[1] as f32;
            page.pointer_move(
                u.mul_add(shown_width, shown_left),
                v.mul_add(shown_height, shown_top),
            );
            model.get_hover_text().to_string()
        };

        let text = read_at(left(projection));
        assert!(
            text.contains("| T (Center Ray) | Exit P1 96 \u{b7} 3 Reflections \u{b7} "),
            "{text}"
        );
        let [column, row] = left(projection);
        let beside = read_at([column + 1, row]);
        assert!(
            beside.contains(
                "| No Center-Ray Hit (Center Ray) | Exit No Exit \u{b7} 0 Reflections \u{b7} "
            ),
            "{beside}"
        );
        let tool = read_at(right(projection));
        assert!(
            tool.contains(
                "| Concave Tool Surface 1 (Tier Label Unavailable) (Center Ray) | Exit P2 6 \
                 \u{b7} 7 Reflections \u{b7} "
            ),
            "{tool}"
        );

        let (_, view_top, _, _) = page.rect_of_id("MainArea::render-view");
        assert!(shown_top - view_top > 4.0, "there is a bar above the picture");
        page.pointer_move(shown_width.mul_add(0.5, shown_left), shown_top - 3.0);
        assert_eq!(model.get_hover_text(), "", "in the bar");

        // A reply of the old geometry arrives after another design is open.
        assert_ne!(read_at(left(projection)), "");
        model.invoke_refresh();
        page.settle();
        // Every tile of the pass, so that the old pass would be complete if it were taken.
        let mut late: Vec<HeldReply> = Vec::new();
        for _ in 0..50 {
            let Some((worker, _)) = next_tile(page, &tracer) else {
                break;
            };
            late.extend(page.workers().compute_next(worker));
        }
        assert!(!late.is_empty(), "the pass is under way");
        page.pointer_move(2.0, 2.0);
        open(page, &center_points(43.0));
        assert_eq!(read_at(left(projection)), "", "the new design has no map yet");
        for reply in late {
            page.workers().deliver(reply);
        }
        page.wait_ms(100);
        page.pointer_move(2.0, 2.0);
        assert_eq!(read_at(left(projection)), "", "after the old reply");
    });
}

/// The shares of known pixels are worded to one
/// decimal; a diamond without emission of its own says nothing of a glow; and the held replies
/// of a superseded pass change nothing. Fails when a late pass with an old serial is published.
#[test]
fn known_shares_are_shown_and_a_superseded_pass_is_not() {
    Browser::new().page(|page| {
        let mut tracer = Tracer::default();
        open(page, &center_points(41.0));
        diagnose(page, &mut tracer);
        let model = page.ui().global::<OpticalModel>();

        // The tiles of a refresh are computed and held back.
        model.invoke_refresh();
        page.settle();
        let mut held: Vec<HeldReply> = Vec::new();
        for _ in 0..50 {
            let Some((worker, _)) = next_tile(page, &tracer) else {
                break;
            };
            held.extend(page.workers().compute_next(worker));
        }
        assert!(!held.is_empty(), "the pass is under way");

        model.invoke_refresh();
        page.settle();
        answer_known(page, &tracer);
        let (summary, status) = text_of(page);
        assert!(summary.starts_with(SHARES), "{summary}");
        assert!(status.starts_with("Ready - "), "{status}");
        let limitations = model.get_limitations().to_string();
        assert!(
            limitations.starts_with("Branches below one thousandth stop.")
                && !limitations.contains("emission"),
            "{limitations}"
        );

        for reply in held {
            page.workers().deliver(reply);
        }
        page.wait_ms(100);
        assert_eq!(text_of(page), (summary, status), "the old pass");
    });
}

/// After the picture changes to an odd size, the
/// draft is asked at 128 and the refinement at 320 pixels of the longer edge in the picture's
/// shape, and the status says the refined size. Fails when the browser sizes a pass itself or
/// keeps the old size.
#[test]
fn an_odd_resized_picture_is_traced_in_its_own_shape() {
    Browser::new().page(|page| {
        let mut tracer = Tracer::default();
        open(page, &center_points(41.0));
        diagnose(page, &mut tracer);
        page.click_control("Diagnostics");
        let old = picture_size(page);
        page.resize(901, 1099);
        tracer.picture(page);
        let (width, height) = picture_size(page);
        assert_ne!((width, height), old, "another picture");
        assert_ne!(width, height, "not square");

        page.ui().global::<OpticalModel>().invoke_refresh();
        page.settle();
        let asked = answer_known(page, &tracer);
        let longest = width.max(height);
        let pass = |edge| [extent(width, edge, longest), extent(height, edge, longest)];
        assert_eq!(asked, [(pass(128), 1), (pass(320), 4)]);
        let [refined_width, refined_height] = pass(320);
        assert_eq!(
            text_of(page).1,
            format!("Ready - {refined_width} x {refined_height} - 4 Samples/Pixel")
        );
    });
}

/// Under the ASET lighting the overlay is unavailable with the
/// shared reason and shows no shares; the lighting before brings it back. Fails when the
/// browser traces it anyway or words its own reason.
#[test]
fn the_aset_lighting_is_refused() {
    Browser::new().page(|page| {
        let mut tracer = Tracer::default();
        open(page, &center_points(41.0));
        diagnose(page, &mut tracer);
        let app = page.ui().global::<AppModel>();
        let before = app.get_lighting_index();
        let aset = app
            .get_lighting_options()
            .iter()
            .position(|name| name == "Contrast View (ASET-Style)")
            .expect("ASET is offered");
        // The header's lighting list.
        let choose = |index: i32| {
            app.set_lighting_index(index);
            app.invoke_lighting_changed(index);
            page.settle();
        };
        choose(i32::try_from(aset).expect("a short list"));
        tracer.picture(page);
        let model = page.ui().global::<OpticalModel>();
        assert!(!model.get_ready());
        assert_eq!(model.get_status_text(), "Unavailable");
        assert_eq!(model.get_summary(), "");
        assert_eq!(
            model.get_limitations(),
            "ASET already uses diagnostic colors; select another lighting preset"
        );

        choose(before);
        tracer.picture(page);
        assert!(model.get_ready(), "the map is back");
    });
}
