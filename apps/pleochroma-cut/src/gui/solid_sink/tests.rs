use super::{
    PLANE_REPUBLISH_EPSILON, cache_accepts, frame_files_masts, frosting_survives,
    landing::{Landing, frame_is_superseded, frame_landing, landing_of, plan_is_filed},
    planes_equal_within, publish::publish_stone, store_solved,
};
use crate::gui::solid_preview::preview_state::{
    LastSolved, LateFindings, NullSink, PictureSubject, SolidPreviewState, Verdict, tracer_planes,
};
use glam::Vec3;
use pleochroma::geometry::GpuFacetPlane;
use slint::ComponentHandle as _;
use std::sync::{Arc, Mutex};

/// A sink without a window, over the controller `preview_state`.
fn windowless_sink(preview_state: std::sync::Weak<SolidPreviewState>) -> super::SlintSolidSink {
    use crate::bridge::render_thread::RenderContext;
    super::SlintSolidSink {
        ui: slint::Weak::default(),
        pick: Arc::default(),
        last_solved: Arc::default(),
        diagram: Arc::default(),
        hover_text: Arc::default(),
        facet_owners: Arc::default(),
        render_ctx: Arc::new(Mutex::new(RenderContext::default())),
        mesh_bounding_radius: Arc::default(),
        geometry: Arc::default(),
        preview_state: Arc::new(Mutex::new(preview_state)),
    }
}

/// A frame without a diagram takes the shown one away, and every replaced frame goes back to
/// the controller, also while there is none.
#[test]
fn a_frame_without_a_diagram_takes_the_shown_one_away() {
    use crate::gui::solid_preview::diagram_wiring::test_diagrams::shown;

    let state = SolidPreviewState::new(Arc::new(NullSink));
    let spares = [None, Some((200, 100)), Some((240, 120)), Some((240, 120))];
    let cases = [
        (Arc::downgrade(&state), spares),
        (std::sync::Weak::new(), [spares[3]; 4]),
    ];
    for (controller, spares) in cases {
        let sink = windowless_sink(controller);
        let frames = [
            Some(shown((200, 100))),
            Some(shown((240, 120))),
            None,
            None,
        ];
        let widths = [Some(200), Some(240), None, None];
        for ((frame, width), spare) in frames.into_iter().zip(widths).zip(spares) {
            super::show_diagram(&sink, frame);
            let stored = sink
                .diagram
                .lock()
                .expect("the diagram locks")
                .as_ref()
                .map(|diagram| diagram.frame.width());
            assert_eq!(stored, width);
            assert_eq!(state.spare_diagram_size(), spare);
        }
    }
}

/// The cache never moves backwards: a late frame of generation 8 must not overwrite the masts a
/// finish-only edit re-stamped to generation 9, while a newer or equal generation is filed.
#[test]
fn a_late_frame_never_moves_the_cache_generation_backwards() {
    assert!(cache_accepts(None, 0));
    assert!(cache_accepts(Some(8), 9));
    assert!(cache_accepts(Some(9), 9));
    assert!(!cache_accepts(Some(9), 8));

    let cache = Arc::new(Mutex::new(Some(LastSolved::without_design(9, Vec::new()))));
    let stamp = || {
        cache
            .lock()
            .expect("the cache locks")
            .as_ref()
            .map(|held| held.generation)
    };
    store_solved(true, 8, Vec::new(), &cache);
    assert_eq!(stamp(), Some(9));
    store_solved(true, 10, Vec::new(), &cache);
    assert_eq!(stamp(), Some(10));
}

/// A few dozen planes with unit normals spread over yaw/pitch angles.
fn sample_planes() -> Vec<GpuFacetPlane> {
    let mut planes = Vec::new();
    for yaw_step in 0..8_u8 {
        for pitch_step in 0..6_u8 {
            let yaw = f32::from(yaw_step) * 0.7;
            let pitch = f32::from(pitch_step).mul_add(0.4, -1.0);
            let normal = Vec3::new(
                pitch.cos() * yaw.cos(),
                pitch.sin(),
                pitch.cos() * yaw.sin(),
            );
            planes.push(GpuFacetPlane::try_new(normal, -0.5).expect("a valid sample plane"));
        }
    }
    planes
}

#[test]
fn identical_planes_are_equal() {
    let planes = sample_planes();
    assert!(planes_equal_within(
        &planes,
        &planes.clone(),
        PLANE_REPUBLISH_EPSILON
    ));
}

#[test]
fn a_one_ulp_normal_difference_does_not_republish() {
    let planes = sample_planes();
    let mut perturbed = planes.clone();
    perturbed[3].normal[1] = f32::from_bits(perturbed[3].normal[1].to_bits() + 1);
    assert!(planes_equal_within(
        &planes,
        &perturbed,
        PLANE_REPUBLISH_EPSILON
    ));
}

#[test]
fn a_real_geometry_change_republishes() {
    let planes = sample_planes();
    let mut changed = planes.clone();
    changed[3].normal[1] += 0.01;
    assert!(!planes_equal_within(
        &planes,
        &changed,
        PLANE_REPUBLISH_EPSILON
    ));
}

#[test]
fn different_plane_counts_never_match() {
    let planes = sample_planes();
    assert!(!planes_equal_within(
        &planes,
        &planes[..planes.len() - 1],
        PLANE_REPUBLISH_EPSILON
    ));
}

/// Re-normalising a published plane through `GpuFacetPlane::try_new` moves a normal by one ULP
/// at most, which the republish tolerance must absorb (twice, since the wobble has period 2).
#[test]
fn gpu_facet_plane_new_round_trip_stays_within_epsilon() {
    let planes = sample_planes();
    let renormalise = |p: &GpuFacetPlane| {
        GpuFacetPlane::try_new(Vec3::from(p.normal), p.d).expect("a published plane is valid")
    };
    let once: Vec<GpuFacetPlane> = planes.iter().map(renormalise).collect();
    let twice: Vec<GpuFacetPlane> = once.iter().map(renormalise).collect();
    assert!(planes_equal_within(&planes, &once, PLANE_REPUBLISH_EPSILON));
    assert!(planes_equal_within(
        &planes,
        &twice,
        PLANE_REPUBLISH_EPSILON
    ));
}

/// A frame the tracer refuses says so in its status, and every other frame keeps its own.
#[test]
fn a_refused_frame_says_so_in_its_status() {
    assert_eq!(
        super::refused_planes_status(true, "Solved.".to_owned()),
        "This stone has a facet plane that cannot be traced."
    );
    assert_eq!(
        super::refused_planes_status(false, "Solved.".to_owned()),
        "Solved."
    );
    assert_eq!(super::refused_planes_status(false, String::new()), "");
}

/// A refused frame empties the tracer's stone (`active_planes`), so the previous stone is never
/// traced as current; a generation-0 frame (never published) and a Library owner leave it alone.
#[test]
fn a_refused_frame_clears_the_tracers_active_planes() {
    use crate::bridge::render_thread::{PlanesOwner, RenderContext};
    let held = Arc::new(sample_planes());
    let planes = box_stone(0.6);
    let refused = super::StonePublish::new(&planes, None, &[], &[], 0);
    let editor = PlanesOwner::Editor { generation: 3 };
    let library = PlanesOwner::Catalogue { entry_id: 1 };
    for (owner, generation, kept) in [
        (editor, 3, 0),
        (editor, 0, held.len()),
        (library, 4, held.len()),
    ] {
        let ctx = Mutex::new(RenderContext::default());
        assert!(RenderContext::lock(&ctx).claim_active_geometry(
            Arc::clone(&held),
            Arc::new(Vec::new()),
            Vec::new(),
            0,
            None,
            owner,
        ));
        assert!(publish_stone(&refused, &ctx, generation).is_none());
        assert_eq!(
            RenderContext::lock(&ctx).active_planes.len(),
            kept,
            "{owner:?}, generation {generation}"
        );
    }
}

#[test]
fn a_camera_follow_frame_behind_the_cache_watermark_is_never_superseded() {
    assert!(!frame_is_superseded(false, 3, 9));
}

#[test]
fn a_planned_frame_behind_the_cache_watermark_is_superseded() {
    assert!(frame_is_superseded(true, 3, 9));
}

#[test]
fn a_planned_frame_at_or_past_the_watermark_is_not_superseded() {
    assert!(!frame_is_superseded(true, 9, 9));
    assert!(!frame_is_superseded(true, 10, 9));
}

/// The frosting names planes by index, so it survives only an arrangement in which every
/// frosted plane is still where it was, with the same count and the same tool placements. A
/// rotated plane of equal count, a replaced frosted facet or changed placements start polished.
#[test]
fn frosting_is_kept_only_while_its_planes_and_placements_are_unchanged() {
    let old = sample_planes();
    let frosted = [3_u32, 10];
    assert!(
        frosting_survives((&old, &old), &frosted, true),
        "nothing moved"
    );

    let mut moved_other = old.clone();
    moved_other[5] = GpuFacetPlane::try_new(Vec3::X, -0.9).expect("a valid plane");
    assert!(
        frosting_survives((&old, &moved_other), &frosted, true),
        "an unfrosted plane moved: the frosted ones are still theirs"
    );

    let mut moved_frosted = old.clone();
    moved_frosted[10] = GpuFacetPlane::try_new(Vec3::X, -0.9).expect("a valid plane");
    assert!(
        !frosting_survives((&old, &moved_frosted), &frosted, true),
        "a frosted facet was replaced by another plane of the same count"
    );
    assert!(
        !frosting_survives((&old, &old), &frosted, false),
        "the tools' placements changed"
    );
    assert!(
        !frosting_survives((&old, &old[..old.len() - 1]), &frosted, true),
        "another plane count"
    );
    assert!(
        !frosting_survives((&old, &old[..9]), &[3, 12], true),
        "a frosted index past the new arrangement"
    );
}

fn box_stone(y_half: f32) -> Vec<(Vec3, f32)> {
    vec![
        (Vec3::X, 1.0),
        (Vec3::NEG_X, 1.0),
        (Vec3::Y, y_half),
        (Vec3::NEG_Y, y_half),
        (Vec3::Z, 1.0),
        (Vec3::NEG_Z, 1.0),
    ]
}

/// Publishes `planes` with `placements` as the solid frame of `generation`, through the real
/// publish path (`sync_planes_and_check_trace_match`).
fn publish(
    ctx: &Mutex<crate::bridge::render_thread::RenderContext>,
    planes: &[(Vec3, f32)],
    placements: &[(usize, usize)],
    generation: u64,
) -> bool {
    let converted = tracer_planes(planes).map(Arc::new);
    super::sync_planes_and_check_trace_match(
        &super::StonePublish::new(planes, converted.as_ref(), &[], placements, 0),
        ctx,
        generation,
    )
}

/// Fails when a frame that was not published is recorded as the published stone, so the traced
/// picture counts as matching it.
#[test]
fn a_frame_that_was_not_published_does_not_match_the_traced_picture() {
    use crate::bridge::render_thread::{PlanesOwner, RenderContext};

    let ctx = Mutex::new(RenderContext::default());
    let cube = box_stone(0.6);
    let mut cut = cube.clone();
    cut.push((Vec3::new(0.0, 0.6, 0.8), 0.9));
    let flatter = box_stone(0.4);
    let held = || Arc::clone(&RenderContext::lock(&ctx).active_planes);
    let trace_present = || {
        let scene = RenderContext::lock(&ctx).scene_generation();
        super::record_traced_frame(&ctx, scene)
    };
    let returns_published = |planes: &[(Vec3, f32)], generation: u64| {
        let converted = tracer_planes(planes).map(Arc::new);
        let stone = super::StonePublish::new(planes, converted.as_ref(), &[], &[], 0);
        let drawn = publish_stone(&stone, &ctx, generation).expect("a drawn arrangement");
        Arc::ptr_eq(&drawn, &held())
    };

    // 1. The published stone, then traced.
    publish(&ctx, &cube, &[], 1);
    assert!(trace_present());
    assert!(publish(&ctx, &cube, &[], 1));
    assert!(returns_published(&cube, 1));
    let committed = held();

    // 2. A provisional facet publishes nothing.
    assert!(!publish(&ctx, &cut, &[], 0));
    assert!(Arc::ptr_eq(&held(), &committed));
    assert!(!returns_published(&cut, 0));

    // 3. A provisional frame of the published stone.
    assert!(publish(&ctx, &cube, &[], 0));
    assert!(returns_published(&cube, 0));

    // 4. The facet is kept.
    assert!(!publish(&ctx, &cut, &[], 2));
    assert_eq!(held().len(), 7);
    assert!(trace_present());
    assert!(returns_published(&cut, 2));
    let kept = held();

    // 5. A Library design holds the tracer.
    RenderContext::lock(&ctx).planes_owner = PlanesOwner::Catalogue { entry_id: 3 };
    assert!(!publish(&ctx, &flatter, &[], 3));
    assert!(!returns_published(&flatter, 3));
    assert!(Arc::ptr_eq(&held(), &kept));

    // 6. The claim of an overtaken frame is refused.
    RenderContext::lock(&ctx).planes_owner = PlanesOwner::Editor { generation: 9 };
    assert!(!publish(&ctx, &flatter, &[], 3));
    assert!(!returns_published(&flatter, 3));
    assert!(Arc::ptr_eq(&held(), &kept));

    // 7. A frame without planes records nothing.
    assert!(!publish(&ctx, &[], &[], 10));

    // 8. A filed stone is not on screen.
    let ctx = Mutex::new(RenderContext::default());
    publish(&ctx, &cube, &[], 1);
    let scene = RenderContext::lock(&ctx).scene_generation();
    assert!(super::record_traced_frame(&ctx, scene));
    let converted = tracer_planes(&flatter).map(Arc::new);
    let filed = super::StonePublish::new(&flatter, converted.as_ref(), &[], &[], 0);
    let _ = publish_stone(&filed, &ctx, 2);
    assert!(RenderContext::lock(&ctx).traced_matches_solid());
}

/// Fails when the flag of the Slice tool is set for a kept frame or for a preview.
#[test]
fn only_a_slice_is_provisional() {
    for (committed, preview) in [(false, false), (false, true), (true, false), (true, true)] {
        assert_eq!(
            super::shows_provisional(committed, preview),
            (committed, preview) == (false, false),
            "committed {committed}, preview {preview}"
        );
    }
}

/// Fails when the record of pushed rows and the count of redraws survive the window, so the
/// next window drops findings of a lower generation.
#[test]
fn a_new_window_starts_without_the_findings_of_the_old_one() {
    use crate::gui::window_local;

    let findings = || LateFindings {
        generation: 3,
        design: Arc::new(pleochroma_cut_core::Design::concave_fixture()),
        masts: Vec::new(),
        warnings: Arc::default(),
    };
    let arrive_then_land = || {
        let early = super::LATE_ROWS.with_mut(|rows| rows.findings_arrived(findings()));
        assert!(early.is_none(), "their frame has not landed");
        super::late_rows::land_committed_frame(&super::LATE_ROWS, 3, false, || true)
            .map(|late| late.generation)
    };
    let leave_behind = || {
        super::LATE_ROWS.with_mut(|rows| rows.frame_pushed(40, true));
        super::DIAGRAM_HEALS.set(3);
    };
    let holds = |names: &[&str], wanted: &str| names.iter().any(|name| name.ends_with(wanted));

    leave_behind();
    for wanted in ["solid_sink LATE_ROWS", "solid_sink DIAGRAM_HEALS"] {
        assert!(holds(&window_local::registered(), wanted), "{wanted}");
        assert!(!holds(&window_local::held(), wanted), "{wanted}");
    }
    window_local::release_all();
    assert_eq!(window_local::registered(), [] as [&str; 0]);
    assert_eq!(super::DIAGRAM_HEALS.peek(|heals| *heals), 0);
    assert_eq!(arrive_then_land(), Some(3));

    // Without the release the findings of the lower generation are dropped.
    window_local::release_all();
    leave_behind();
    assert_eq!(arrive_then_land(), None);
    window_local::release_all();
}

/// Through the production publish path: the same planes with other tool placements are a
/// different stone and are republished (`active_placements` changes, the viewport is dirty).
/// Fails while placements are left out of the comparison.
#[test]
fn the_same_planes_with_other_placements_are_republished() {
    use crate::bridge::render_thread::RenderContext;
    let ctx = Mutex::new(RenderContext::default());
    let planes = box_stone(0.6);
    publish(&ctx, &planes, &[(0, 0)], 1);
    {
        let mut held = RenderContext::lock(&ctx);
        assert_eq!(held.active_placements, vec![(0, 0)], "the premise");
        held.dirty = false;
    }
    publish(&ctx, &planes, &[(0, 1)], 2);
    let held = RenderContext::lock(&ctx);
    assert_eq!(held.active_placements, vec![(0, 1)]);
    assert!(held.dirty, "a republished stone redraws the viewport");
    drop(held);
}

/// Through the production publish path: a same-count arrangement in which a FROSTED plane
/// was replaced drops the frosting, one in which only an unfrosted plane moved keeps it.
/// Fails while the frosting is kept whenever the plane count matches.
#[test]
fn a_replaced_frosted_plane_empties_the_frosting_and_an_unfrosted_move_keeps_it() {
    use crate::bridge::render_thread::RenderContext;
    let ctx = Mutex::new(RenderContext::default());
    publish(&ctx, &box_stone(0.6), &[], 1);
    RenderContext::lock(&ctx).claim_active_frosted(vec![2]);

    // Plane 4 (an unfrosted one) moves: plane 2 is still plane 2.
    let mut moved_other = box_stone(0.6);
    moved_other[4] = (Vec3::Z, 0.9);
    publish(&ctx, &moved_other, &[], 2);
    assert_eq!(
        RenderContext::lock(&ctx).active_frosted.as_slice(),
        [2],
        "the frosted plane is where it was"
    );

    // Plane 2 itself is replaced by another plane of the same count.
    let mut replaced = moved_other;
    replaced[2] = (Vec3::new(0.0, 0.6, 0.8), 0.7);
    publish(&ctx, &replaced, &[], 3);
    assert!(
        RenderContext::lock(&ctx).active_frosted.is_empty(),
        "a stale index must not frost another facet"
    );
}

/// Takes the scene as it stands, as the render loop does every frame, then clears the request
/// for a redraw. Without the question every later write would still count as a new scene.
fn drawn(ctx: &Mutex<crate::bridge::render_thread::RenderContext>) {
    use crate::bridge::render_thread::RenderContext;

    let _ = RenderContext::lock(ctx).scene_generation();
    RenderContext::lock(ctx).dirty = false;
}

#[test]
fn a_filed_plan_publishes_its_stone_and_leaves_the_record_of_the_screen() {
    use crate::bridge::render_thread::{PlanesOwner, RenderContext};
    use super::StonePublish;

    let ctx = Mutex::new(RenderContext::default());
    publish(&ctx, &box_stone(0.6), &[], 1);
    let traced_matches_solid = {
        let mut held = RenderContext::lock(&ctx);
        let scene = held.scene_generation();
        held.note_traced_scene(scene);
        held.traced_matches_solid()
    };
    assert!(traced_matches_solid);
    drawn(&ctx);
    let next = box_stone(0.5);
    let converted = Arc::new(tracer_planes(&next).expect("a closed box"));
    let stone = StonePublish::new(&next, Some(&converted), &[], &[], 0);
    publish_stone(&stone, &ctx, 2);
    let (planes_match, dirty, traced_matches_solid) = {
        let held = RenderContext::lock(&ctx);
        (
            Arc::ptr_eq(&held.active_planes, &converted),
            held.dirty,
            held.traced_matches_solid(),
        )
    };
    assert!(planes_match);
    assert!(dirty);
    assert!(traced_matches_solid);
    drawn(&ctx);
    publish_stone(&stone, &ctx, 2);
    assert!(!RenderContext::lock(&ctx).dirty);

    let invalid = [(Vec3::ZERO, 0.0)];
    let refused = StonePublish::new(&invalid, None, &[], &[], 0);
    publish_stone(&refused, &ctx, 3);
    assert!(RenderContext::lock(&ctx).active_planes.is_empty());

    for owner in [PlanesOwner::Catalogue { entry_id: 3 }, PlanesOwner::Job { job_id: 5 }] {
        let other = Arc::new(tracer_planes(&box_stone(0.7)).expect("a closed box"));
        let claimed = RenderContext::lock(&ctx).claim_active_planes(Arc::clone(&other), None, owner);
        assert!(claimed);
        drawn(&ctx);
        publish_stone(&stone, &ctx, 4);
        publish_stone(&refused, &ctx, 4);
        let (planes_owner, planes, dirty) = {
            let held = RenderContext::lock(&ctx);
            (held.planes_owner, Arc::clone(&held.active_planes), held.dirty)
        };
        assert_eq!(planes_owner, owner);
        assert!(Arc::ptr_eq(&planes, &other));
        assert!(!dirty);
    }

    let claimed = RenderContext::lock(&ctx).claim_active_planes(
        Arc::clone(&converted),
        None,
        PlanesOwner::Editor { generation: 4 },
    );
    assert!(claimed);
    drawn(&ctx);
    let empty = Arc::new(tracer_planes(&[]).expect("an empty arrangement"));
    assert!(empty.is_empty());
    publish_stone(&StonePublish::new(&[], Some(&empty), &[], &[], 0), &ctx, 5);
    let (planes, dirty) = {
        let held = RenderContext::lock(&ctx);
        (Arc::clone(&held.active_planes), held.dirty)
    };
    assert!(Arc::ptr_eq(&planes, &converted));
    assert!(!dirty);
}

#[test]
fn a_preview_frame_keeps_no_owner_table_and_says_it_is_one() {
    use super::owners_to_keep;
    use crate::gui::solid_preview::{facet_selection, preview_state::FacetOwners};

    let owners = Arc::new(FacetOwners {
        flat: vec![Some(0), Some(1)],
        concave: vec![None, None],
    });
    let preview = owners_to_keep(PictureSubject::Preview { ticket: 1 }, Arc::clone(&owners));
    assert!(preview.flat.is_empty() && preview.concave.is_empty());
    for subject in [PictureSubject::Design, PictureSubject::Library { entry_id: 1 }] {
        assert!(Arc::ptr_eq(&owners_to_keep(subject, Arc::clone(&owners)), &owners));
    }

    facet_selection::note_drawn_preview(true);
    assert!(facet_selection::drawn_is_preview());
    facet_selection::note_drawn_preview(false);
    assert!(!facet_selection::drawn_is_preview());
}

#[test]
fn only_a_current_committed_plan_may_file_its_results() {
    for replaced in [false, true] {
        for superseded in [false, true] {
            for committed in [false, true] {
                assert_eq!(
                    plan_is_filed(replaced, superseded, committed),
                    (replaced, superseded, committed) == (false, false, true),
                );
            }
        }
    }
    for (verdict, planned, expected) in [
        (Verdict::Show, false, Landing::Show),
        (Verdict::Show, true, Landing::Show),
        (Verdict::FileOnly, false, Landing::Drop),
        (Verdict::FileOnly, true, Landing::File),
        (Verdict::Drop, false, Landing::Drop),
        (Verdict::Drop, true, Landing::Drop),
    ] {
        assert_eq!(landing_of(verdict, planned), expected);
    }
}

/// Fails when a frame without a Solid picture leaves the stored one counted as current, or takes
/// it away.
#[test]
fn a_picture_is_current_only_after_a_frame_that_drew_it() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = crate::MainWindow::new().expect("the window is built");
        let model = ui.global::<crate::SolidPreviewModel>();
        let buffer = |width| slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(width, 3);
        let shown = || {
            let size = model.get_image().size();
            (model.get_image_current(), size.width, size.height)
        };
        assert!(!model.get_image_current());
        super::show_solid_image(&model, Some(buffer(4)));
        assert_eq!(shown(), (true, 4, 3));
        super::show_solid_image(&model, None);
        assert_eq!(shown(), (false, 4, 3));
        super::show_solid_image(&model, Some(buffer(5)));
        assert_eq!(shown(), (true, 5, 3));
    });
}

/// Fails when a failed picture is not dimmed and named, lets a click edit the old stone, or when
/// the failure of a picture that left the screen changes anything.
#[test]
fn a_failure_that_lands_dims_the_picture_and_stops_clicks() {
    use super::landing::land_failure;
    use crate::gui::solid_preview::{facet_selection, preview_state::PictureFailure};

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = crate::MainWindow::new().expect("the window is built");
        let model = ui.global::<crate::SolidPreviewModel>();
        let state = SolidPreviewState::new(Arc::new(NullSink));
        let failure = || PictureFailure {
            token: state.token(),
            generation: 8,
        };
        let shown = || {
            (
                model.get_status().to_string(),
                model.get_picture_outdated(),
                facet_selection::drawn_held_over(),
            )
        };
        facet_selection::note_drawn_held_over(false);

        land_failure(&ui, &state, failure());
        let failed = "The picture of this design could not be drawn.";
        assert_eq!(shown(), (failed.to_owned(), true, true));
        assert_eq!(ui.get_toast_message(), "", "a lasting state is no message");

        model.set_status("".into());
        model.set_picture_outdated(false);
        facet_selection::note_drawn_held_over(false);
        let late = failure();
        state.retire_picture();
        land_failure(&ui, &state, late);
        assert_eq!(shown(), (String::new(), false, false));
    });
}

/// Every frame released before replacing a document is refused at window delivery.
#[test]
fn the_landing_drops_every_frame_released_before_a_replacement() {
    let state = SolidPreviewState::new(Arc::new(NullSink));
    let handle = Mutex::new(Arc::downgrade(&state));
    let old = state.take_picture(PictureSubject::Design);
    let released = [(true, 5), (false, 5), (false, 0), (true, u64::MAX)];
    for (planned, generation) in released {
        assert_eq!(frame_landing(&handle, 0, (planned, generation, old)), Landing::Show);
    }
    state.bump_generation_floor(6);
    for (planned, generation) in released {
        assert_eq!(frame_landing(&handle, 0, (planned, generation, old)), Landing::Drop);
    }
    let current = state.take_picture(PictureSubject::Design);
    assert_eq!(frame_landing(&handle, 0, (true, 6, current)), Landing::Show);
    assert_eq!(frame_landing(&handle, 0, (false, 0, current)), Landing::Show);
    assert_eq!(frame_landing(&handle, 9, (true, 6, current)), Landing::Drop);
    let preview = state.take_picture(PictureSubject::Preview { ticket: 1 });
    assert_eq!(frame_landing(&handle, 9, (true, 0, preview)), Landing::Show);
    assert_eq!(frame_landing(&handle, 0, (true, 6, current)), Landing::File);
    assert_eq!(frame_landing(&handle, 0, (false, 0, current)), Landing::Drop);
}

/// Masts are filed only from planned frames that are not behind the watermark. A
/// camera-follow frame repeats the worker's last masts under a generation they may not
/// describe (after an unsolvable plan).
#[test]
fn only_a_current_planned_frame_files_its_masts() {
    assert!(frame_files_masts(true, false));
    assert!(!frame_files_masts(true, true), "behind the watermark");
    assert!(!frame_files_masts(false, false), "a camera-follow frame");
    assert!(!frame_files_masts(false, true));
}
