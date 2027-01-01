use super::*;
use crate::{
    CuttingModeModel,
    gui::editor::cutting_mode::{
        deliver, io::Done, preparation::prepare_with_default, test_page, with_session,
    },
    harness_support::refuse_next_thread,
};
use pleochroma_cut_core::ScheduleMeta;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::cutting_mode::progress::Progress;
use pleochroma_solid::preview::PickBuffer;
use std::f32::consts::FRAC_PI_4;

/// The stone of `design`, solved as the preparation solves it.
fn stone(design: Design) -> Arc<StepStone> {
    let masts = design.solve().expect("the pinned tiers solve");
    Arc::new(StepStone::new(Arc::new(design), masts, &[]))
}

/// A block of no width, with no tiers: its planes close no stone.
fn flat_stone() -> Arc<StepStone> {
    let design = Design::new(
        PreformSpec::block(0.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        Vec::new(),
    );
    Arc::new(StepStone::new(Arc::new(design), Vec::new(), &[]))
}

/// A request seen from the reset pose, at scale 1, without tint and in normal contrast.
fn request(
    stone: &Arc<StepStone>,
    steps: Option<usize>,
    table_row: usize,
    size: (u32, u32),
) -> PictureRequest {
    PictureRequest {
        ticket: 1,
        stone: Arc::clone(stone),
        steps,
        table_row,
        angles: RESET_POSE,
        size,
        scale: 1.0,
        tint_preform: false,
        high_contrast: false,
    }
}

/// The request whose angles make no camera.
fn no_camera(stone: &Arc<StepStone>) -> PictureRequest {
    PictureRequest {
        angles: CameraPose {
            yaw: f32::NAN,
            ..RESET_POSE
        },
        ..request(stone, None, 0, (380, 540))
    }
}

fn pixels(drawn: Drawn) -> SharedPixelBuffer<Rgba8Pixel> {
    match drawn {
        Drawn::Stone(buffer) => buffer,
        Drawn::Nothing(reason) => panic!("no picture: {reason}"),
    }
}

fn reason(drawn: Drawn) -> String {
    match drawn {
        Drawn::Nothing(reason) => reason,
        Drawn::Stone(_) => panic!("a picture was handed out"),
    }
}

#[test]
fn the_radius_is_the_farthest_corner_of_the_rough() {
    let good = stone(test_page::round());
    assert!((good.radius - 3.0).abs() < 1e-9, "{}", good.radius);
    assert_eq!(
        good.n_d.to_bits(),
        test_page::round()
            .effective_refractive_index_with(&[])
            .to_bits()
    );
    let mut flat_design = test_page::round();
    flat_design.preform = PreformSpec::block(0.0, 1.0, 2.0);
    let flat = StepStone::new(Arc::new(flat_design), good.masts.clone(), &[]);
    assert_eq!(
        flat.radius.to_bits(),
        DEFAULT_MESH_BOUNDING_RADIUS.to_bits()
    );
}

#[test]
fn a_step_is_drawn_from_its_own_request() {
    let good = stone(test_page::round());
    let mut pipeline = PreviewPipeline::new();
    let mut picture = |steps, row| {
        let buffer = pixels(draw(&mut pipeline, &request(&good, steps, row, (380, 540))));
        assert_eq!((buffer.width(), buffer.height()), (380, 540));
        buffer.as_bytes().to_vec()
    };
    let first = picture(Some(1), 4);
    let third = picture(Some(3), 6);
    let finished = picture(None, 0);
    let other_tier = picture(Some(3), 5);
    let again = picture(Some(1), 4);
    assert!(
        first != third && third != finished && first != finished,
        "the steps differ"
    );
    assert!(third != other_tier, "another tier is highlighted");
    assert!(first == again, "the same request gives the same pixels");
}

#[test]
fn a_stone_that_cannot_be_drawn_says_why() {
    let good = stone(test_page::round());
    let flat = flat_stone();
    let drawn = draw(&mut PreviewPipeline::new(), &no_camera(&good));
    assert_eq!(reason(drawn), "The stone after this step cannot be drawn.");

    let flat_request = request(&flat, None, 0, (380, 540));
    let drawn = draw(&mut PreviewPipeline::new(), &flat_request);
    assert_ne!(reason(drawn), "");

    let mut pipeline = PreviewPipeline::new();
    pixels(draw(&mut pipeline, &request(&good, None, 0, (380, 540))));
    assert_ne!(reason(draw(&mut pipeline, &flat_request)), "");

    let mut pipeline = PreviewPipeline::new();
    pixels(draw(&mut pipeline, &request(&good, None, 0, (380, 540))));
    let text = reason(draw(
        &mut pipeline,
        &request(&good, None, 0, (20_000, 20_000)),
    ));
    assert!(text.contains("20000 x 20000"), "{text}");
}

#[test]
fn what_is_asked_for_follows_the_page_the_size_and_the_look() {
    let session = || {
        let prepared =
            prepare_with_default(
                &test_page::round(),
                &[],
                None,
                &std::sync::atomic::AtomicBool::new(false),
            )
            .expect("it solves");
        Session {
            ticket: 7,
            stone: Some(Arc::new(prepared.stone)),
            plan: Some(prepared.plan),
            picture_size: Some((380.0, 540.0)),
            position: 0,
            ..Session::default()
        }
    };
    let look = Look {
        angles: CameraPose {
            yaw: 0.3,
            pan: [0.2, 0.1],
            ..RESET_POSE
        },
        scale: 1.5,
        tint_preform: true,
        high_contrast: true,
    };
    let full = request_of(&session(), &look).expect("all is there");
    assert_eq!(full.ticket, 7);
    assert_eq!(full.steps, Some(1));
    assert_eq!(full.table_row, 4);
    assert_eq!(full.size, (570, 810));
    assert_eq!(full.scale.to_bits(), 1.5_f32.to_bits());
    assert!(full.tint_preform && full.high_contrast);
    assert_eq!(full.angles, look.angles);

    let mut last = session();
    last.position = 7;
    let request = request_of(&last, &look).expect("the last page");
    assert_eq!((request.steps, request.table_row), (None, 0));

    let mut small = session();
    small.picture_size = Some((8.0, 8.0));
    assert_eq!(request_of(&small, &look).map(|r| r.size), Some((12, 12)));

    let changes: [fn(&mut Session); 6] = [
        |s| s.position = 8,
        |s| s.stone = None,
        |s| s.plan = None,
        |s| s.picture_size = None,
        |s| s.picture_size = Some((7.9, 540.0)),
        |s| s.picture_size = Some((380.0, 7.9)),
    ];
    for (row, change) in changes.iter().enumerate() {
        let mut altered = session();
        change(&mut altered);
        assert!(request_of(&altered, &look).is_none(), "row {row}");
    }
}

#[test]
fn a_report_of_the_same_size_and_theme_asks_for_nothing() {
    let drawn = Some((380.0, 540.0, false));
    for (drawn_for, size, contrast, expected) in [
        (None, (380.0, 540.0), false, true),
        (drawn, (380.0, 540.0), false, false),
        (drawn, (381.0, 540.0), false, true),
        (drawn, (380.0, 541.0), false, true),
        (drawn, (380.0, 540.0), true, true),
    ] {
        assert_eq!(
            is_new(drawn_for, size, contrast),
            expected,
            "{drawn_for:?} {size:?} {contrast}"
        );
    }
}

#[test]
fn the_steps_of_a_picture_are_the_cuts_up_to_its_page() {
    for (position, count, expected) in [
        (0, 8, Some(1)),
        (3, 8, Some(4)),
        (6, 8, Some(7)),
        (7, 8, None),
        (0, 1, None),
        (50, 8, None),
        (usize::MAX, 8, None),
    ] {
        assert_eq!(steps_after(position, count), expected, "{position} of {count}");
    }
}

#[test]
fn an_answer_lands_only_on_the_page_it_was_drawn_for() {
    on_ui_thread(|| {
        let (ui, state) = test_page::open_page(test_page::round());
        let ticket = with_session(|session| session.ticket);
        let buffer = SharedPixelBuffer::<Rgba8Pixel>::new(4, 2);
        let model = ui.global::<CuttingModeModel>();
        let page = || {
            let size = model.get_stone_image().size();
            (
                model.get_stone_drawn(),
                model.get_stone_problem().to_string(),
                (size.width, size.height),
            )
        };
        let (none, empty) = ((0, 0), String::new());
        assert_eq!((page().0, page().1), (false, empty.clone()));
        landed(&ui, ticket, Drawn::Stone(buffer.clone()));
        assert_eq!(page(), (true, empty.clone(), (4, 2)));
        landed(&ui, ticket, Drawn::Nothing("No room.".into()));
        assert_eq!(page(), (false, "No room.".to_owned(), none));
        landed(&ui, ticket, Drawn::Stone(buffer.clone()));
        landed(&ui, ticket + 1, Drawn::Nothing("late".into()));
        assert_eq!(page(), (true, empty.clone(), (4, 2)));
        deliver::install(
            &ui,
            test_page::loading(&state),
            Done::Loaded(Ok(Progress::default())),
        );
        assert_eq!(page(), (false, empty.clone(), none));
        landed(&ui, ticket, Drawn::Stone(buffer));
        model.set_open(false);
        landed(&ui, ticket, Drawn::Nothing("closed".into()));
        assert_eq!((page().0, page().1), (true, empty));
    });
}

#[test]
fn a_refused_drawing_thread_says_why() {
    on_ui_thread(|| {
        let (ui, _state) = test_page::open_page(test_page::round());
        let model = ui.global::<CuttingModeModel>();
        let fault = refuse_next_thread("cutting-mode-picture");
        model.invoke_stone_resized(380.0, 540.0);
        let problem = model.get_stone_problem();
        assert!(
            problem.starts_with(
                "The picture of the stone could not be drawn: the worker thread could not be created ("
            ),
            "{problem}"
        );
        assert!(!model.get_stone_drawn());
        assert_eq!(model.get_heading(), "Step 1 of 8");
        assert!(fault.reached());
        with_session(|session| {
            assert_eq!(session.picture_size, Some((380.0, 540.0)));
            assert_eq!(session.drawn_for, Some((380.0, 540.0, false)));
        });
        let second = refuse_next_thread("cutting-mode-picture");
        model.invoke_stone_resized(380.0, 540.0);
        assert!(!second.reached(), "no thread was asked for");
    });
}

#[test]
fn a_broken_pipeline_is_replaced_before_the_next_picture() {
    let good = stone(test_page::round());
    let broken = Arc::new(AtomicBool::new(false));
    let mut painter = Painter {
        pipeline: PreviewPipeline::new(),
        broken: Arc::clone(&broken),
    };
    let bad = no_camera(&good);
    pixels(painter.paint(&request(&good, None, 0, (380, 540))));
    assert_eq!(painter.pipeline.size(), (380, 540));
    assert_eq!(reason(painter.paint(&bad)), NO_CAMERA);
    assert_eq!(painter.pipeline.size(), (380, 540), "the pipeline was kept");
    broken.store(true, Ordering::Relaxed);
    assert_eq!(reason(painter.paint(&bad)), NO_CAMERA);
    assert_eq!(painter.pipeline.size(), (1, 1), "a new pipeline");
    assert!(!broken.load(Ordering::Relaxed));
}

/// Whether a pixel of the first or last row or column of a picture of `size` shows a facet, and
/// whether any pixel does.
fn facets_shown(pick: &PickBuffer, size: (u32, u32)) -> (bool, bool) {
    let (width, height) = size;
    let mut edge = false;
    let mut any = false;
    for y in 0..height {
        for x in 0..width {
            if pick.facet_at(x, y).is_some() {
                any = true;
                edge |= x == 0 || y == 0 || x + 1 == width || y + 1 == height;
            }
        }
    }
    (edge, any)
}

#[test]
fn the_rough_is_whole_in_a_picture_of_any_shape() {
    let mut design = test_page::round();
    design.tiers.reverse();
    design.tier_ids.reverse();
    let reversed = stone(design);
    let mut pipeline = PreviewPipeline::new();
    for steps in [Some(1), Some(2)] {
        for size in [(380, 540), (800, 500), (260, 900)] {
            for (yaw, pitch) in [(0.0, 0.0), (FRAC_PI_4, 0.0), (FRAC_PI_4, 1.5)] {
                let mut wanted = request(&reversed, steps, 0, size);
                wanted.angles = CameraPose {
                    yaw,
                    pitch,
                    ..RESET_POSE
                };
                let drawn = frame(&mut pipeline, &wanted).expect("a camera");
                assert_eq!(
                    facets_shown(&drawn.pick, size),
                    (false, true),
                    "{steps:?} {size:?} {yaw} {pitch}"
                );
            }
        }
    }
    // The camera framed for a wide picture cuts the sides off a narrow one.
    let mut wanted = request(&reversed, Some(1), 0, (380, 540));
    wanted.angles = CameraPose {
        yaw: FRAC_PI_4,
        pitch: 0.0,
        ..RESET_POSE
    };
    let wide = picture_camera(wanted.angles, 3.0, (800, 500));
    let drawn = frame_from(&mut pipeline, &wanted, wide).expect("a camera");
    assert!(facets_shown(&drawn.pick, wanted.size).0);
}

#[test]
fn the_picture_is_framed_again_when_its_size_changes() {
    let angles = CameraPose {
        yaw: 0.3,
        pitch: 0.5,
        roll: 0.1,
        distance: 99.0,
        pan: [0.4, -0.2],
    };
    for (size, distance) in [((800, 500), 9.475_f32), ((380, 540), 13.119)] {
        let camera = picture_camera(angles, 3.0, size);
        assert!(
            (camera.distance - distance).abs() < 0.001,
            "{size:?}: {}",
            camera.distance
        );
        assert_eq!(camera.pan, [0.0, 0.0]);
        assert_eq!(
            (camera.yaw, camera.pitch, camera.roll),
            (angles.yaw, angles.pitch, angles.roll)
        );
    }
}
