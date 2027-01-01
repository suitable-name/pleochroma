//! Tests of the stage's preview material, outlines, Stone render and workers.

mod delivery;
mod pictures;
mod requests;

use super::super::{
    pictures::PictureWorker,
    render_caches::{RenderCaches, SharedStone, SolvedStone},
};
use super::*;
use pleochroma::{
    optics::{
        absorption::AbsorptionBand,
        fluorescence::{EmissionBand, Fluorescence, FluorescentEmitter},
        inclusions::bragg::StructureSpec,
        materials::AbsorptionUnit,
        raytracer::surface::FacetingMachine,
    },
    render_setup::Backdrop,
};
use pleochroma_cut_core::{
    StructureEffects,
    material::pattern::{PatternAxis, PatternColor, TemplateId, ZoneColor, template},
};
use pleochroma_editor::color_pattern::session::PatternAction;
use pleochroma_net::scene::effects::SceneEffects;
use crate::gui::{color_pattern::test_host, editor::StoneOnView};
use pleochroma_cut_core::Design;
use pleochroma_cut_ui_units::on_ui_thread;
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use super::design_render::{render_design, render_design_with};
use crate::bridge::{
    StopCheck,
    preview_render::{PoseScene, PreviewOptics},
};

/// A request on `design` in `base`, whose pattern is unsolved and so leaves the material alone.
fn request_of(design: Design, base: GemMaterial) -> Request {
    Request {
        ticket: 1,
        stone_id: 1,
        design: Arc::new(design),
        base: Arc::new(base),
        pattern: Arc::new(template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL)),
        width_mm: 7.0,
        physics_color: None,
        machine: FacetingMachine::DEFAULT,
        size: (8, 8),
        backdrop: Backdrop::Grey,
    }
}

fn block_brilliant() -> Design {
    Design::new(
        pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 4.0),
        pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
        pleochroma_cut_core::ConstraintTier::standard_round_brilliant(),
    )
}

fn watermelon_session() -> Session {
    Session::blank(
        solved_watermelon(),
        GemMaterial::diamond(),
        pleochroma_cut_core::material::pattern::OwnColor::single([50.0, 30.0, 100.0]),
    )
}

/// The Current Design preview draws the design's own finish: the scene
/// the render receives carries the design's frosted-girdle flag (it was always `false`) and the
/// stone's authored frosted facets.
#[test]
fn the_preview_scene_carries_the_designs_frosted_girdle() {
    let stone = pleochroma_solid::preview::StoneGeometryBuf::default();
    let material = GemMaterial::sapphire();
    let mut design = Design::fresh(
        pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
        96,
        4,
        1.62,
    );
    let effects = SceneEffects::default();
    design.render_effects.girdle_frosted = true;
    assert!(pose_scene(&design, &stone, &material, &effects, None).girdle_frosted);
    design.render_effects.girdle_frosted = false;
    assert!(!pose_scene(&design, &stone, &material, &effects, None).girdle_frosted);
}

/// The Current Design preview draws the design's render effects and the
/// material's physics color data. Fails when the request's color data or the design's effects
/// do not reach the picture.
#[test]
fn the_preview_picture_draws_effects_and_physics_color_data() {
    let design = Design::new(
        pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 4.0),
        pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
        pleochroma_cut_core::ConstraintTier::standard_round_brilliant(),
    );
    let glow = Arc::new(Fluorescence::new(vec![FluorescentEmitter {
        excitation: vec![AbsorptionBand::new(420.0, 40.0, 0.3)],
        emission: vec![EmissionBand::new(615.0, 25.0, 1.0)],
        quantum_yield: 0.9,
    }]));
    // Absorption per millimetre, as a physics recipe leaves it (the tracer draws the color
    // data of no other sized stone), under the name of a species with a play-of-color
    // structure (the design's structure choice applies by that name alone).
    let mut material = GemMaterial::diamond().with_absorption_unit(AbsorptionUnit::PerMm);
    material.name = "Labradorite".into();
    let picture = |design: &Design, physics_color: Option<Arc<Fluorescence>>| {
        let request = Request {
            ticket: 0,
            physics_color,
            size: (24, 24),
            ..request_of(design.clone(), material.clone())
        };
        let mut last = None;
        render_design(
            &request,
            &AtomicU64::new(0),
            &SharedStone::default(),
            &mut RenderCaches::new(),
            &mut |result| last = Some(result.expect("the preview renders").image),
        );
        last.expect("a frame").as_bytes().to_vec()
    };
    let plain = picture(&design, None);
    assert!(
        plain == picture(&design, None),
        "control: the picture repeats"
    );
    assert!(
        plain != picture(&design, Some(glow)),
        "the color data is drawn"
    );
    let mut finished = design.clone();
    finished.render_effects.structure = Some(StructureEffects::from_spec(
        &StructureSpec::default_for("Labradorite").expect("Labradorite has a default"),
    ));
    assert!(plain != picture(&finished, None), "the structure is drawn");
    let mut hazy = design;
    hazy.render_effects.inclusion_sigma_s = 0.4;
    assert!(plain != picture(&hazy, None), "the haze is drawn");
}

/// A preview that a newer ticket supersedes hands the tracer a stop that
/// answers true from then on and emits nothing; the newer preview is delivered. Fails when the
/// call passes a stop that does not read the newest ticket.
#[test]
fn a_superseded_preview_stops_its_tracer_and_the_newer_preview_is_delivered() {
    use crate::bridge::preview_render::PoseRenderError;

    let request = |ticket| Request {
        ticket,
        ..request_of(block_brilliant(), GemMaterial::diamond())
    };
    let stone = SharedStone::default().of(1, &block_brilliant());
    let latest = AtomicU64::new(1);
    let answers = std::cell::RefCell::new(Vec::new());
    let mut emitted = 0;
    render_design_with(
        &request(1),
        &latest,
        &stone,
        &mut RenderCaches::new(),
        &mut |_| emitted += 1,
        &|_, _, _, _, _, stop| {
            let before = stop();
            latest.store(2, Ordering::SeqCst);
            answers.borrow_mut().push((before, stop()));
            Err(PoseRenderError::Cancelled)
        },
    );
    assert_eq!(*answers.borrow(), [(false, true)], "one trace, then none");
    assert_eq!(emitted, 0);

    let mut done = Vec::new();
    render_design(
        &request(2),
        &latest,
        &SharedStone::default(),
        &mut RenderCaches::new(),
        &mut |result| done.push(result.expect("the preview renders").done),
    );
    assert_eq!(done, [false, true], "the quick frame, then the refined one");
}

/// The quick and the refined frame are traced on the backdrop of the request.
#[test]
fn both_frames_of_a_pattern_preview_stand_on_one_backdrop() {
    use pleochroma::optics::raytracer::FrameSolveReport;

    let request = Request {
        backdrop: Backdrop::White,
        ..request_of(block_brilliant(), GemMaterial::diamond())
    };
    let stone = SharedStone::default().of(1, &request.design);
    let traced = std::cell::RefCell::new(Vec::new());
    let mut emitted = 0;
    render_design_with(
        &request,
        &AtomicU64::new(1),
        &stone,
        &mut RenderCaches::new(),
        &mut |_| emitted += 1,
        &|_, _, _, spp, optics, _| {
            traced.borrow_mut().push((spp, optics));
            Ok((vec![0; 8 * 8 * 4], FrameSolveReport::default()))
        },
    );
    let white = PreviewOptics::of(Backdrop::White);
    assert_eq!(*traced.borrow(), [(6, white), (32, white)]);
    assert_eq!(emitted, 2);
}

fn solved_watermelon() -> ColorPattern {
    let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    pattern.base.color = PatternColor::Single(ZoneColor::solved(
        [55.0, 35.0, 140.0],
        vec![[600.0, 40.0, 0.5]],
    ));
    pattern.zones[0].color = PatternColor::Single(ZoneColor::solved(
        [60.0, 35.0, 0.0],
        vec![[520.0, 40.0, 0.5]],
    ));
    pattern
}

/// The preview sizes the stone from the width the worker carries (`StoneWidthCache`
/// between requests), not by measuring the planes again: the passed width scales the
/// material, and the same width as the planes' own gives the planes entry's result.
#[test]
fn the_design_preview_is_sized_by_the_width_it_is_given() {
    use pleochroma::render_setup::{material_for_stone, measure_model_width};
    let planes = pleochroma::geometry::cuts::StandardGemCuts::standard_round_brilliant();
    let mut design = Design::fresh(
        pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
        96,
        4,
        1.62,
    );
    design.girdle_diameter_mm = Some(9.0);
    let request = request_of(design, GemMaterial::sapphire());
    let width = measure_model_width(&planes);
    let given = sized_design_material(&request, GemMaterial::sapphire(), width);
    let direct = material_for_stone(GemMaterial::sapphire(), 9.0, &planes);
    assert_eq!(
        given.absorption_path_scale.to_bits(),
        direct.absorption_path_scale.to_bits()
    );
    let doubled =
        sized_design_material(&request, GemMaterial::sapphire(), width.map(|w| w * 2.0));
    assert_ne!(
        doubled.absorption_path_scale.to_bits(),
        given.absorption_path_scale.to_bits(),
        "the passed width, not a measurement, sizes the material"
    );
}

#[test]
fn the_preview_material_carries_the_zones_of_a_pattern() {
    let base = GemMaterial::diamond();
    let material = preview_material(&base, &solved_watermelon(), 7.0);
    let zoning = material.zoning.expect("a watermelon is zoned");
    assert_eq!(zoning.zones.len(), 1);
    assert_eq!(material.absorption_unit, AbsorptionUnit::PerMm);
}

/// The desktop's outline worker cuts a square preform block of 4
/// model units through its middle to the square of an 8 mm stone: four corners 4 mm from the
/// center. Fails when the worker stops handing the design's facet planes to the shared
/// outline.
#[test]
fn the_outline_worker_cuts_a_block_stone_to_its_known_square() {
    let (sender, receiver) = std::sync::mpsc::channel::<OutlineMm>();
    let sender = std::sync::Mutex::new(sender);
    let worker = PreviewWorker::new(
        Arc::new(|_, _| {}),
        Arc::new(move |_, outline| {
            let _ = sender
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .send(outline);
        }),
        Arc::new(|_, _| {}),
        Arc::new(|_, _, _| {}),
        Arc::new(|_| {}),
    );
    let session = Session::blank(
        solved_watermelon(),
        GemMaterial::diamond(),
        pleochroma_cut_core::material::pattern::OwnColor::single([50.0, 30.0, 100.0]),
    );
    let (visible, _) = session.core.visible();
    assert!(worker.outlines.submit(OutlineJob {
        key: outline_key(&session, &visible),
        design: Arc::new(Design::fresh(
            pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
            96,
            4,
            1.62,
        )),
        pattern: Arc::new(visible),
        width_mm: 8.0,
        slice_pos: 0.5,
        c_axis: None,
    }).is_ok());
    let outline = receiver
        .recv()
        .expect("an outline is posted")
        .expect("the middle is cut");
    assert_eq!(outline.len(), 4, "{outline:?}");
    for (x, z) in outline {
        assert!(
            (x.abs() - 4.0).abs() < 1e-3 && (z.abs() - 4.0).abs() < 1e-3,
            "{x} {z}"
        );
    }
}

#[test]
fn a_pattern_with_its_zones_hidden_is_the_base_color_alone() {
    let mut session = Session::blank(
        solved_watermelon(),
        GemMaterial::diamond(),
        pleochroma_cut_core::material::pattern::OwnColor::single([50.0, 30.0, 100.0]),
    );
    // Row 0 is the top layer, stored zone 1.
    session.apply(PatternAction::ToggleHidden(0), 0.0);
    let (visible, kept) = session.core.visible();
    assert_eq!(kept, [0]);
    let material = preview_material(&GemMaterial::diamond(), &visible, 7.0);
    assert!(material.zoning.is_none());
}

/// A hidden layer has no handles, so a drag cannot hit what is not drawn, also not the
/// handles of a selected zone.
#[test]
fn a_hidden_layer_offers_no_handles() {
    let mut session = Session::blank(
        solved_watermelon(),
        GemMaterial::diamond(),
        pleochroma_cut_core::material::pattern::OwnColor::single([50.0, 30.0, 100.0]),
    );
    session.apply(PatternAction::SelectRow(0), 0.0);
    assert_ne!(current_handles(&session).len(), 0);
    session.apply(PatternAction::ToggleHidden(0), 0.0);
    assert_eq!(current_handles(&session).len(), 0);
}

/// The zone under the pointer is never a hidden layer (the hit test runs on the visible
/// pattern). Over a grid of points the shown layer is found somewhere, the hidden one nowhere.
#[test]
fn the_zone_under_the_pointer_is_never_a_hidden_layer() {
    let mut session = Session::blank(
        solved_watermelon(),
        GemMaterial::diamond(),
        pleochroma_cut_core::material::pattern::OwnColor::single([50.0, 30.0, 100.0]),
    );
    let view = View::new(64, 64, session.stone_width_mm);
    let found = |session: &Session| {
        (0..9)
            .flat_map(|x| (0..9).map(move |y| (x, y)))
            .filter_map(|(x, y)| {
                zone_under(
                    session,
                    view,
                    f64::from(x) / 8.0 * 0.99,
                    f64::from(y) / 8.0 * 0.99,
                )
            })
            .collect::<Vec<_>>()
    };
    assert!(
        found(&session).contains(&1),
        "the shown layer is hit somewhere"
    );
    session.apply(PatternAction::ToggleHidden(0), 0.0);
    assert!(!found(&session).contains(&1));
}

#[test]
fn a_uniform_pattern_is_the_base_color_alone() {
    let mut pattern = template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL);
    pattern.base.color = PatternColor::Single(ZoneColor::solved(
        [55.0, 35.0, 140.0],
        vec![[600.0, 40.0, 0.5]],
    ));
    let material = preview_material(&GemMaterial::diamond(), &pattern, 7.0);
    assert!(material.zoning.is_none());
    assert_eq!(material.absorption.o_ray.len(), 1);
}

#[test]
fn a_pattern_with_unsolved_colors_leaves_the_material_alone() {
    let pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    let base = GemMaterial::diamond();
    assert!(preview_material(&base, &pattern, 7.0).zoning.is_none());
}

#[test]
fn an_unsolved_uniform_pattern_keeps_the_original_spectrum() {
    let pattern = template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL);
    let base = GemMaterial::ametrine();
    assert_eq!(preview_material(&base, &pattern, 7.0), base);
}

#[test]
fn a_picture_keeps_the_aspect_and_stays_small() {
    assert_eq!(fit_size((720.0, 360.0), 360.0), (360, 180));
    assert_eq!(fit_size((200.0, 100.0), 360.0), (200, 100));
    assert_eq!(fit_size((0.0, 0.0), 360.0), (16, 16));
}

#[test]
fn the_outline_is_made_again_when_the_slice_or_the_axis_changes() {
    let mut session = Session::blank(
        solved_watermelon(),
        GemMaterial::diamond(),
        pleochroma_cut_core::material::pattern::OwnColor::single([50.0, 30.0, 100.0]),
    );
    let (visible, _) = session.core.visible();
    let first = outline_key(&session, &visible);
    assert!(first == outline_key(&session, &visible));
    session.apply(PatternAction::SliceChanged(0.25), 0.0);
    assert!(first != outline_key(&session, &visible));
    session.apply(PatternAction::SliceChanged(0.5), 0.0);
    let across = ColorPattern {
        axis: PatternAxis::ACROSS,
        ..visible
    };
    assert!(first != outline_key(&session, &across));
}

/// An outline is taken only for the design that is shown now, so a late reply cannot
/// reach a reopened window or a replaced design.
#[test]
fn an_outline_of_another_design_is_not_taken() {
    on_ui_thread(|| {
        let t = test_host::open(test_host::solved_session());
        let take = |viewed, design| {
            with_session(&t.host, |session| session.take_design(viewed, design));
        };
        let ask = || {
            with_session(&t.host, |session| {
                let (visible, _) = session.core.visible();
                let key = outline_key(session, &visible);
                session.outline_pending = Some(key);
                key
            })
            .expect("a session")
        };
        let square = vec![(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)];
        let held = || t.read(|session| session.outline.is_some());

        take(StoneOnView::Library(1), Some(block_brilliant()));
        let older = ask();
        take(StoneOnView::Library(2), Some(block_brilliant()));
        let now = ask();
        deliver_outline(&t.host, older, Some(square.clone()));
        assert!(!held());
        deliver_outline(&t.host, now, Some(square.clone()));
        assert!(held());
        take(StoneOnView::Nothing, None);
        deliver_outline(&t.host, now, Some(square));
        assert!(!held());
    });
}

/// Three slice positions and the render use one solve.
#[test]
fn moving_the_slice_solves_nothing() {
    use crate::bridge::preview_render::PoseRenderError;

    let shared = SharedStone::default();
    let (sender, receiver) = std::sync::mpsc::channel::<OutlineMm>();
    let sender = std::sync::Mutex::new(sender);
    let worker = PreviewWorker::with_stone(
        shared.clone(),
        Arc::new(|_, _| {}),
        Arc::new(move |_, outline| {
            let _ = sender
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .send(outline);
        }),
        Arc::new(|_, _| {}),
        PictureWorker::without_thread(),
    );
    let design = Arc::new(block_brilliant());
    let session = watermelon_session();
    let (visible, _) = session.core.visible();
    let visible = Arc::new(visible);
    for position in [0.25_f32, 0.5, 0.75] {
        let mut key = outline_key(&session, &visible);
        key.design = 1;
        key.slice_bits = position.to_bits();
        let job = OutlineJob {
            key,
            design: Arc::clone(&design),
            pattern: Arc::clone(&visible),
            width_mm: 7.0,
            slice_pos: f64::from(position),
            c_axis: None,
        };
        assert!(worker.outlines.submit(job).is_ok());
        assert!(receiver.recv_timeout(Duration::from_secs(60)).is_ok());
    }
    let request = request_of(block_brilliant(), GemMaterial::diamond());
    let trace = |_: &PoseScene<'_>,
                 _: (f32, f32, f32, f32),
                 _: (u32, u32),
                 _: u32,
                 _: PreviewOptics,
                 _: StopCheck<'_>| Err(PoseRenderError::Cancelled);
    render_design_with(
        &request,
        &AtomicU64::new(1),
        &shared.of(1, &design),
        &mut RenderCaches::new(),
        &mut |_| {},
        &trace,
    );
    assert_eq!(shared.solves(), 1);

    let empty = SolvedStone {
        geometry: pleochroma_solid::preview::StoneGeometryBuf::default(),
        tiers: None,
    };
    let mut said = None;
    render_design_with(
        &request,
        &AtomicU64::new(1),
        &empty,
        &mut RenderCaches::new(),
        &mut |result| said = result.err(),
        &trace,
    );
    assert_eq!(
        said.as_deref(),
        Some("The open design does not solve, so it cannot be drawn here.")
    );
}

#[test]
fn an_outline_that_is_held_is_not_asked_again() {
    let mut session = watermelon_session();
    let visible = Arc::new(session.core.visible().0);
    session.take_design(StoneOnView::Library(1), Some(block_brilliant()));
    let design = Arc::clone(&session.shown.as_ref().expect("a design").design);
    let job = outline_request(&session, &visible).expect("nothing is held");
    assert!(Arc::ptr_eq(&job.design, &design));
    assert!(Arc::ptr_eq(&job.pattern, &visible));
    let key = job.key;
    drop(job);
    let count = Arc::strong_count(&design);

    session.outline = Some((key, None));
    assert!(outline_request(&session, &visible).is_none());
    session.outline = None;
    session.outline_pending = Some(key);
    assert!(outline_request(&session, &visible).is_none());
    assert_eq!(Arc::strong_count(&design), count);

    session.outline_pending = None;
    session.outline = Some((key, None));
    session.apply(PatternAction::SliceChanged(0.3), 0.0);
    assert!(outline_request(&session, &visible).is_some());
    session.take_design(StoneOnView::Nothing, None);
    assert!(outline_request(&session, &visible).is_none());
}

#[test]
fn the_render_thread_applies_the_pattern() {
    use crate::bridge::preview_render::PoseRenderError;
    use pleochroma_cut_core::material::pattern::follow_c_axis;

    let traced = |pattern: ColorPattern| {
        let request = Request {
            pattern: Arc::new(pattern),
            ..request_of(block_brilliant(), GemMaterial::sapphire())
        };
        let seen = std::cell::RefCell::new(None);
        render_design_with(
            &request,
            &AtomicU64::new(1),
            &SharedStone::default().of(1, &request.design),
            &mut RenderCaches::new(),
            &mut |_| {},
            &|scene, _, _, _, _, _| {
                *seen.borrow_mut() = scene.material.zoning.clone();
                Err(PoseRenderError::Cancelled)
            },
        );
        seen.into_inner()
    };
    let zoned = traced(solved_watermelon()).expect("a watermelon is zoned");
    assert_eq!(zoned.zones.len(), 1);
    assert!(traced(template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL)).is_none());

    let mut following = solved_watermelon();
    following.axis = PatternAxis::FollowsCrystalAxis;
    let base = GemMaterial::sapphire();
    let mut expected = preview_material(&base, &following, 7.0)
        .zoning
        .expect("zoned");
    follow_c_axis(&mut expected, base.c_axis);
    assert_eq!(traced(following).expect("zoned").frame, expected.frame);
}

#[test]
fn a_slice_is_cut_for_the_axis_of_the_stone_on_view() {
    let session_with = |axis| {
        let mut pattern = solved_watermelon();
        pattern.axis = axis;
        Session::blank(
            pattern,
            GemMaterial::sapphire(),
            pleochroma_cut_core::material::pattern::OwnColor::single([50.0, 30.0, 100.0]),
        )
    };
    let mut design = block_brilliant();
    design.render_effects.c_axis_override_enabled = true;
    design.render_effects.c_axis_tilt_deg = 90.0;
    design.render_effects.c_axis_azimuth_deg = 0.0;

    let mut session = session_with(PatternAxis::FollowsCrystalAxis);
    session.take_design(StoneOnView::Library(1), Some(design.clone()));
    let (visible, _) = session.core.visible();
    let shown = session.shown.as_ref().expect("a design").c_axis;
    assert_eq!(slice_c_axis(&session, &visible), Some(shown));
    assert_ne!(shown, session.base_material.c_axis);
    session.take_design(StoneOnView::Nothing, None);
    assert_eq!(
        slice_c_axis(&session, &visible),
        Some(session.base_material.c_axis)
    );

    let mut fixed = session_with(PatternAxis::TABLE_NORMAL);
    fixed.take_design(StoneOnView::Library(1), Some(design));
    let (visible, _) = fixed.core.visible();
    assert_eq!(slice_c_axis(&fixed, &visible), None);
}

/// An outline that panics is posted as missing under its own key, so the wait for it ends.
#[test]
fn a_panicking_outline_posts_a_missing_outline_for_its_key() {
    let (post, answer) = std::sync::mpsc::channel();
    let worker = outline_worker(
        Arc::new(move |key: OutlineKey, outline: OutlineMm| {
            let _ = post.send((key.design, outline.is_none()));
        }),
        |_| panic!("boom"),
    );
    let session = Session::blank(
        solved_watermelon(),
        GemMaterial::diamond(),
        pleochroma_cut_core::material::pattern::OwnColor::single([50.0, 30.0, 100.0]),
    );
    let (visible, _) = session.core.visible();
    assert!(worker.submit(square_outline_job(&session, visible)).is_ok());
    assert_eq!(
        answer.recv_timeout(Duration::from_secs(10)),
        Ok((0, true))
    );
}

/// A refused render or outline thread posts nothing and is started by the next request.
#[test]
fn a_refused_thread_is_asked_for_again_by_the_next_request() {
    use std::sync::mpsc;

    let (rendered, renders) = mpsc::channel();
    let (outline_tx, outline_log) = mpsc::channel();
    let worker = PreviewWorker::new(
        Arc::new(move |ticket, _| {
            let _ = rendered.send(ticket);
        }),
        Arc::new(move |_, _| {
            let _ = outline_tx.send(());
        }),
        Arc::new(|_, _| {}),
        Arc::new(|_, _, _| {}),
        Arc::new(|_| {}),
    );
    let ticket = worker.next_ticket();
    let request = || Request {
        ticket,
        ..request_of(block_brilliant(), GemMaterial::diamond())
    };
    let fault = crate::harness_support::refuse_next_thread("color-pattern-preview");
    assert!(worker.submit(request()).is_err());
    assert!(fault.reached());
    assert_eq!(renders.try_recv(), Err(mpsc::TryRecvError::Empty));
    assert!(worker.submit(request()).is_ok());
    assert_eq!(renders.recv_timeout(Duration::from_secs(60)), Ok(ticket));

    let session = Session::blank(
        solved_watermelon(),
        GemMaterial::diamond(),
        pleochroma_cut_core::material::pattern::OwnColor::single([50.0, 30.0, 100.0]),
    );
    let (visible, _) = session.core.visible();
    let fault = crate::harness_support::refuse_next_thread("color-pattern-outline");
    assert!(
        worker
            .outlines
            .submit(square_outline_job(&session, visible.clone()))
            .is_err()
    );
    assert!(fault.reached());
    assert_eq!(outline_log.try_recv(), Err(mpsc::TryRecvError::Empty));
    assert!(
        worker
            .outlines
            .submit(square_outline_job(&session, visible))
            .is_ok()
    );
    assert_eq!(outline_log.recv_timeout(Duration::from_secs(10)), Ok(()));
}

/// The outline job of a square preform block of 4 model units on an 8 mm stone.
fn square_outline_job(session: &Session, visible: ColorPattern) -> OutlineJob {
    OutlineJob {
        key: outline_key(session, &visible),
        design: Arc::new(Design::fresh(
            pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
            96,
            4,
            1.62,
        )),
        pattern: Arc::new(visible),
        width_mm: 8.0,
        slice_pos: 0.5,
        c_axis: None,
    }
}

/// The chip names the engine that traces this picture, which is the path tracer whatever the
/// viewport uses.
///
/// Fails when the preview's engine changes without the chip's name following it.
#[test]
fn the_status_chip_names_the_path_tracer() {
    assert_eq!(design_render::STAGE_ENGINE.label(), "Path-Traced");
}
