//! Tests of the card pictures: the scene a picture traces, the tags, and the worker's
//! `make_all` with counting and failing solve and trace seams.

use super::*;
use crate::gui::window_local;
use pleochroma::optics::fluorescence::Fluorescence;
use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};
use pleochroma_cut_test_support::markdown::Page;
use std::cell::{Cell, RefCell};

#[test]
fn base_tile_tag_clears_without_a_base_rocked_picture() {
    let mut set = PicSet::default();
    assert_eq!(set.model(true).tag.as_str(), PICTURE_TRACING_TAG);
    set.traced[Which::Face.index()] = true;
    set.traced[Which::Rocked.index()] = true;
    assert!(set.model(true).tag.is_empty());
}

/// The scene a Paths picture traces carries the design's frosted girdle (it was `false`
/// for every picture): the girdle band is `Frosted` with the flag and `Polished` without it.
#[test]
fn a_paths_picture_scene_frosts_the_girdle_of_its_design() {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let solved = design.solve().expect("every tier is pinned");
    let stone =
        crate::gui::solid_preview::cut_slider::cut_geometry_no_solve(&design, Some(&solved), None);
    let light = plain_light();
    let material = GemMaterial::diamond();
    let pose = (0.0, 0.5, 4.0);
    let shown = |girdle_frosted| PicturedStone {
        stone: stone.clone(),
        girdle_frosted,
        effects: SceneEffects::default(),
        render_effects: pleochroma_cut_core::StoneRenderEffects::default(),
    };
    let polished = light.scene(&shown(false), &material, pose);
    let frosted = light.scene(&shown(true), &material, pose);
    assert_eq!(
        frosted.facet_finishes,
        facet_finishes_with_frosted(&stone.planes, true, &stone.frosted)
    );
    assert_ne!(
        frosted.facet_finishes, polished.facet_finishes,
        "the girdle flag reaches the traced scene"
    );
}

/// The light of a viewport with nothing special set.
fn plain_light() -> PictureLight {
    PictureLight {
        light_yaw: 0.0,
        light_pitch: 0.0,
        preset: LightingPreset::default(),
        exposure: 1.0,
        backdrop: 0.5,
        surface_glare: 0.0,
        head_shadow_deg: 0.0,
        stone_shadow: false,
        tray_reflection: 0.0,
        env_map: None,
        hdr_orientation: HdrOrientation::default(),
        machine: FacetingMachine::DEFAULT,
        physics_colors: PhysicsColors::default(),
        stamp: RenderContext::default().light_stamp(),
    }
}

/// A Paths picture traces the effects of its design
/// (here an abraded edge and a frosted girdle together) and the physics color data of the
/// material it traces. Fails when the data comes from another material (the viewport's), or
/// when the girdle or the effects are dropped while the data is right.
#[test]
fn a_paths_picture_scene_carries_the_effects_of_its_design() {
    use pleochroma_cut_core::{EdgeAbrasionEffects, StoneRenderEffects};
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.render_effects = StoneRenderEffects {
        edge_abrasion: EdgeAbrasionEffects {
            width: 0.01,
            alpha: 0.3,
            halo_rq_nm: 0.0,
        },
        ..StoneRenderEffects::default()
    };
    design.render_effects.girdle_frosted = true;
    let mut light = plain_light();
    let color = Arc::new(Fluorescence::new(Vec::new()));
    let other = Arc::new(Fluorescence::new(Vec::new()));
    light.physics_colors = PhysicsColors {
        recipes: Arc::new(vec!["Sapphire".to_owned(), "Diamond".to_owned()]),
        emitters: Arc::new(vec![
            ("Sapphire".to_owned(), Arc::clone(&other)),
            ("Diamond".to_owned(), Arc::clone(&color)),
        ]),
    };
    let material = GemMaterial::diamond();
    let shown = pictured(&design, &material, &light).expect("the design solves");
    assert_ne!(shown.effects, SceneEffects::default());
    let scene = light.scene(&shown, &material, (0.0, 0.5, 4.0));
    assert_eq!(
        scene.effects.edge,
        EdgeSpec::from_abrasion(&design.render_effects.edge_abrasion())
    );
    assert!(Arc::ptr_eq(&scene.fluorescence, &color));
    assert_eq!(
        scene.facet_finishes,
        facet_finishes_with_frosted(&shown.stone.planes, true, &shown.stone.frosted)
    );
    // Control: a material without physics color data takes none of another material's.
    let mut unlisted = GemMaterial::diamond();
    unlisted.name = "Plain Stone".into();
    let control = light.scene(&shown, &unlisted, (0.0, 0.5, 4.0));
    assert!(control.fluorescence.is_empty());
    let plain = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    assert_eq!(
        pictured(&plain, &material, &light)
            .expect("the design solves")
            .effects,
        SceneEffects::default()
    );
}

/// A Paths picture draws its design's haze and rounded edges, as the
/// viewport does. Fails when the pictured material is the rated one only.
#[test]
fn a_paths_picture_material_takes_the_haze_and_rounded_edges() {
    let mut design = design_of(4.0);
    design.render_effects.inclusion_sigma_s = 0.2;
    design.render_effects.edge_rounding_radius = 0.02;
    let material = GemMaterial::diamond();
    let light = plain_light();
    let shown = pictured(&design, &material, &light).expect("the design solves");
    let scene = light.scene(&shown, &material, (0.0, 0.5, 4.0));
    let hazy = material
        .clone()
        .with_scattering_amount(0.2)
        .with_edge_rounding(0.02);
    assert_eq!(scene.material, hazy);
    assert_ne!(
        scene.material, material,
        "the two settings change the material"
    );
    let plain = pictured(&design_of(4.0), &material, &light).expect("the design solves");
    assert_eq!(
        light.scene(&plain, &material, (0.0, 0.5, 4.0)).material,
        material
    );
}

/// A tile whose trace failed says so once every picture of it is
/// settled; it does not read "Tracing..." for good, and it keeps saying "Tracing..." while a
/// picture is still to come.
#[test]
fn a_failed_trace_ends_the_tracing_tag_with_a_failure_tag() {
    let mut set = PicSet::default();
    set.traced[Which::Face.index()] = true;
    set.failed[Which::Rocked.index()] = true;
    assert_eq!(set.model(true).tag.as_str(), PICTURE_FAILED_TAG);
    assert_eq!(
        set.model(false).tag.as_str(),
        PICTURE_TRACING_TAG,
        "the card's third picture is still to come"
    );
    set.failed[Which::BaseRocked.index()] = true;
    assert_eq!(set.model(false).tag.as_str(), PICTURE_FAILED_TAG);
}

/// The Design Paths chapter names exactly the tags a card picture can carry.
#[test]
fn the_manual_names_the_tags_a_card_picture_can_carry() {
    let waiting = PicSet::default();
    let mut failed = PicSet::default();
    failed.fail_unsettled();
    let traced = PicSet {
        traced: [true; 3],
        ..PicSet::default()
    };
    let tags: Vec<String> = [waiting, failed, traced]
        .iter()
        .map(|set| set.model(false).tag.to_string())
        .collect();
    assert_eq!(tags, [PICTURE_TRACING_TAG, PICTURE_FAILED_TAG, ""]);

    let card = Page::topic("31-design-paths#a-card");
    for tag in [PICTURE_TRACING_TAG, PICTURE_FAILED_TAG] {
        assert!(card.contains(&format!("\"{tag}\"")), "{tag}: {card}");
    }
    assert!(!card.contains("\"Render Server\""), "{card}");
    let server = Page::topic("31-design-paths#scoring-on-a-render-server");
    assert!(
        server.contains(
            "The searching, the solving and the card pictures stay on this computer."
        ),
        "{server}"
    );
    assert!(!server.contains("drawn by it too"), "{server}");
}

#[test]
fn card_tag_waits_for_all_three_pictures() {
    let mut set = PicSet::default();
    set.traced[Which::Face.index()] = true;
    set.traced[Which::Rocked.index()] = true;
    assert_eq!(set.model(false).tag.as_str(), PICTURE_TRACING_TAG);
    set.traced[Which::BaseRocked.index()] = true;
    assert!(set.model(false).tag.is_empty());
}

// --- make_all ---

/// A stone of nothing: enough to count solves and traces.
fn blank_stone() -> PicturedStone {
    PicturedStone {
        stone: StoneGeometryBuf::default(),
        girdle_frosted: false,
        effects: SceneEffects::default(),
        render_effects: StoneRenderEffects::default(),
    }
}

/// A design that differs from `base()` by its preform, so the two are told apart by value.
fn design_of(height: f64) -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, height),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

fn job(slot: Slot, design: &Arc<Design>) -> PictureJob {
    PictureJob {
        slot,
        design: Arc::clone(design),
        axis: 0,
        tilt_deg: 10,
    }
}

/// What `make_all` reported: the delivered pictures and the failed ones, as `(slot, which)`.
#[derive(Default)]
struct Reports {
    delivered: RefCell<Vec<(Slot, Which, bool)>>,
    failed: RefCell<Vec<(Slot, Which)>>,
}

/// Runs `make_all` with `solve` and `trace` and returns what it reported.
fn run_make_all(
    base: &Design,
    jobs: &[PictureJob],
    solve: &dyn Fn(&Design) -> Option<PicturedStone>,
    trace: Tracer<'_>,
) -> Reports {
    let reports = Reports::default();
    let deliver = |slot: Slot, which: Which, _rgba: Vec<u8>, _edge: u32, traced: bool| {
        reports.delivered.borrow_mut().push((slot, which, traced));
    };
    let failed = |slot: Slot, which: Which| reports.failed.borrow_mut().push((slot, which));
    let cancel = AtomicBool::new(false);
    make_all(
        base,
        jobs,
        &cancel,
        (&deliver, &failed),
        &Makers { solve, trace },
    );
    reports
}

/// Every design of a result is solved once, the base included: the base
/// tile and the cards' "base at this pose" reuse the one solve (it was solved twice).
#[test]
fn make_all_solves_each_design_once() {
    let base = Arc::new(design_of(4.0));
    let card = Arc::new(design_of(5.0));
    let jobs = [
        job(Slot::Base, &base),
        job(Slot::Card(1), &card),
        job(Slot::Card(2), &card),
    ];
    let solves = Cell::new(0_u32);
    let solve = |_: &Design| {
        solves.set(solves.get() + 1);
        Some(blank_stone())
    };
    let trace = |_: &PicturedStone, _: u32, _: i32| Some(vec![0_u8; 4]);
    run_make_all(&base, &jobs, &solve, &trace);
    // The base, and the two cards (each card is its own job).
    assert_eq!(solves.get(), 3, "one solve per card plus one for the base");
}

/// A trace that fails is reported as failed, for its own picture, and the
/// others are still delivered; the picture is never skipped silently.
#[test]
fn make_all_reports_a_failing_trace() {
    let base = Arc::new(design_of(4.0));
    let card = Arc::new(design_of(5.0));
    let jobs = [job(Slot::Card(7), &card)];
    let solve = |_: &Design| Some(blank_stone());
    // The rocked pose (tilt 10) fails; the face-up trace (tilt 0) and the base at the pose work.
    let trace = |_: &PicturedStone, _: u32, tilt: i32| (tilt == 0).then(|| vec![0_u8; 4]);
    let reports = run_make_all(&base, &jobs, &solve, &trace);
    let failed = reports.failed.borrow();
    assert!(
        failed.contains(&(Slot::Card(7), Which::Rocked)),
        "{failed:?}"
    );
    assert!(!failed.contains(&(Slot::Card(7), Which::Face)));
    assert!(
        reports
            .delivered
            .borrow()
            .contains(&(Slot::Card(7), Which::Face, true)),
        "the face-up picture is traced"
    );
}

/// A design that does not solve reports its pictures as failed; its tile
/// is not left with a blank stone and a "Tracing..." tag, and the other tiles go on.
#[test]
fn make_all_reports_a_design_that_does_not_solve() {
    let base = Arc::new(design_of(4.0));
    let broken = Arc::new(design_of(9.0));
    let jobs = [job(Slot::Card(1), &broken), job(Slot::Card(2), &base)];
    let solve = |design: &Design| (!std::ptr::eq(design, Arc::as_ptr(&broken))).then(blank_stone);
    let trace = |_: &PicturedStone, _: u32, _: i32| Some(vec![0_u8; 4]);
    let reports = run_make_all(&base, &jobs, &solve, &trace);
    let failed = reports.failed.borrow();
    for which in [Which::Face, Which::Rocked, Which::BaseRocked] {
        assert!(
            failed.contains(&(Slot::Card(1), which)),
            "{which:?}: {failed:?}"
        );
    }
    assert!(
        reports
            .delivered
            .borrow()
            .contains(&(Slot::Card(2), Which::Face, true)),
        "the next tile is made"
    );
}

/// A trace that a cancel ended is not a failed picture, and nothing is traced
/// after it. Fails when the cancelled trace is reported to `failed` or the loop goes on to the
/// next trace.
#[test]
fn a_cancelled_trace_ends_the_pictures_without_a_failure() {
    let base = Arc::new(design_of(4.0));
    let card = Arc::new(design_of(5.0));
    let jobs = [job(Slot::Card(1), &card), job(Slot::Card(2), &card)];
    let cancel = AtomicBool::new(false);
    let traces = Cell::new(0_u32);
    let solve = |_: &Design| Some(blank_stone());
    let trace = |_: &PicturedStone, _: u32, _: i32| {
        traces.set(traces.get() + 1);
        cancel.store(true, Ordering::Relaxed);
        None
    };
    let failures = Cell::new(0_u32);
    let deliver = |_: Slot, _: Which, _: Vec<u8>, _: u32, traced: bool| {
        assert!(!traced, "only the solid stand-ins are delivered");
    };
    let failed = |_: Slot, _: Which| failures.set(failures.get() + 1);
    let makers = Makers {
        solve: &solve,
        trace: &trace,
    };
    make_all(&base, &jobs, &cancel, (&deliver, &failed), &makers);
    assert_eq!((traces.get(), failures.get()), (1, 0));
}

/// A closure as a [`BatchTracer`].
fn tracer<F>(trace: F) -> F
where
    F: Fn(
        (u32, u32),
        u32,
        u32,
        &Camera,
        &SceneSnapshot,
        &mut [Vec3],
        (usize, StopCheck<'_>),
    ) -> Result<FrameSolveReport, PreparedMaterialError>,
{
    trace
}

/// A run that a newer one supersedes hands the tracer a stop that answers
/// true from then on, delivers no traced picture and fails none; the newer run delivers its
/// pictures. Fails when the call passes a stop that does not read the run's cancel flag.
#[test]
fn a_superseded_run_stops_its_tracer_and_the_newer_run_delivers() {
    let base = Arc::new(design_of(4.0));
    let card = Arc::new(design_of(5.0));
    let jobs = [job(Slot::Card(1), &card)];
    let (material, light) = (GemMaterial::diamond(), plain_light());
    let run = |cancel: &AtomicBool, trace: BatchTracer<'_>| {
        let reports = Reports::default();
        let deliver = |slot: Slot, which: Which, _rgba: Vec<u8>, _edge: u32, traced: bool| {
            reports.delivered.borrow_mut().push((slot, which, traced));
        };
        let failed = |slot: Slot, which: Which| reports.failed.borrow_mut().push((slot, which));
        let lost = RefCell::new(FrameSolveReport::default());
        make_pictures(
            &base,
            &jobs,
            (cancel, &lost, trace),
            (&deliver, &failed),
            (&material, &light),
        );
        let traced: Vec<Which> = reports
            .delivered
            .borrow()
            .iter()
            .filter(|(_, _, traced)| *traced)
            .map(|&(_, which, _)| which)
            .collect();
        (traced, reports.failed.borrow().len())
    };

    let old = AtomicBool::new(false);
    let answers = RefCell::new(Vec::new());
    let superseded = tracer(|_, _, _, _, _, _, (_, stop)| {
        let before = stop();
        old.store(true, Ordering::Relaxed);
        answers.borrow_mut().push((before, stop()));
        Ok(FrameSolveReport::default())
    });
    assert_eq!(run(&old, &superseded), (Vec::new(), 0));
    assert_eq!(*answers.borrow(), [(false, true)], "one trace, then none");

    let newer = AtomicBool::new(false);
    assert_eq!(
        run(&newer, &render_batch_with_threads),
        (vec![Which::Face, Which::Rocked, Which::BaseRocked], 0)
    );
}

/// A worker that ended without an answer leaves every tile that is still tracing in the failure
/// tag, and a picture that was traced stays traced.
#[test]
fn a_dead_worker_fails_what_is_not_traced() {
    let mut pics = Pictures {
        epoch: 3,
        ..Pictures::default()
    };
    pics.base.traced[Which::Face.index()] = true;
    pics.cards.insert(1, PicSet::default());
    assert!(
        !pics.fail_unsettled(2),
        "another result's worker does not count"
    );
    assert_eq!(
        pics.cards[&1].model(false).tag.as_str(),
        PICTURE_TRACING_TAG
    );
    assert!(pics.fail_unsettled(3));
    assert_eq!(pics.cards[&1].model(false).tag.as_str(), PICTURE_FAILED_TAG);
    assert_eq!(pics.base.model(true).tag.as_str(), PICTURE_FAILED_TAG);
    assert!(
        pics.base.traced[Which::Face.index()],
        "a traced picture stays"
    );
}

/// The pictures' worker stops when its holder goes and when the pictures are cleared.
#[test]
fn a_dropped_panel_stops_its_work() {
    for release in [window_local::release_all as fn(), clear as fn()] {
        let cancel = CancelOnDrop::new();
        let running = cancel.shared();
        PICS.with_mut(|pics| pics.cancel = Some(cancel));
        assert!(!running.load(Ordering::Relaxed));
        release();
        assert!(running.load(Ordering::Relaxed));
    }
}

#[test]
fn a_late_answer_of_an_old_window_matches_nothing() {
    clear();
    let first = PICS.with(|pics| pics.epoch);
    window_local::release_all();
    clear();
    let second = PICS.with(|pics| pics.epoch);
    assert!(second > first, "{first} then {second}");
}
