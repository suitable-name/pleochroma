//! The provisional slice at the editor boundary shared by Web and mobile.

use super::*;
use crate::solve_policy::design_to_gpu_planes_from_solved;
use pleochroma_cut_core::History;
use pleochroma_solid::{mesh_cache::MeshCache, preview::StoneGeometryBuf};

fn cube_slice(session: &EditorSession) -> ProvisionalSlice {
    ProvisionalSlice::build(
        slice_line(),
        SliceSide::Right,
        corners(),
        &session.design,
        session.current_generation(),
        false,
    )
    .expect("one plane on the cube")
}

fn cube_session() -> EditorSession {
    let cube = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 8, 1.54);
    EditorSession::with_history(cube, History::default())
}

/// Use the solved stone's own centroids so a plane outside the block has no area.
fn land_frame(slice: &mut ProvisionalSlice) {
    let solved = slice.design.solve().expect("pinned plane solves");
    let planes = design_to_gpu_planes_from_solved(&slice.design, &solved);
    let stone = StoneGeometryBuf::planes_only(planes)
        .with_preform_planes(slice.design.preform.plane_count());
    let mut cache = MeshCache::default();
    let mesh = cache.get_or_build_geometry(&stone).expect("closed block");
    let mut geometry = frame_geometry();
    geometry.facet_centroids = Arc::clone(&mesh.facet_centroids);
    slice.note_masts(solved);
    let map = slice.facet_map().expect("solved facets");
    slice
        .take_outline_update(Some((&geometry, drawn_as(&map))))
        .expect("the frame landed");
}

#[test]
fn keep_refuses_an_outside_plane_then_adds_the_inward_cut_as_one_undoable_tier() {
    let mut session = cube_session();
    let mut slice = cube_slice(&session);
    let before = session.design.clone();
    let id = before.peek_next_tier_id();

    // A unit normal at distance 2 misses every corner of the cube [-1, 1]^3.
    slice.apply_step(Step::Mast(2.0)).unwrap();
    land_frame(&mut slice);
    assert_eq!(slice.facet_count(), 0);
    assert!(!slice.may_keep());
    assert!(
        slice
            .hint(text::InputStyle::Touch)
            .contains("depth handle inward")
    );

    // At 0.5 the plane passes through the inscribed sphere.
    slice.apply_step(Step::Mast(0.5)).unwrap();
    assert!(!slice.may_keep(), "the edited frame is still pending");
    land_frame(&mut slice);
    assert!(slice.may_keep());
    assert_eq!(slice.facet_count(), 1);
    assert_eq!(session.design, before);
    assert!(!session.history().can_undo());
    assert!(session_outlives(
        slice.base_generation,
        session.current_generation()
    ));

    let tier = slice.tier().unwrap().clone();
    assert_eq!(tier.constraint, MeetConstraint::ScaleReference(0.5));
    assert_eq!(tier.indices.len(), 1);
    session.end_coalesce_run();
    session.apply(Edit::AddTier { index: 0, tier }).unwrap();
    assert_eq!(session.design.tiers, slice.design.tiers);
    assert_eq!(session.design.tier_id_at(0), Some(id));
    assert!(!session_outlives(
        slice.base_generation,
        session.current_generation()
    ));

    session.undo().unwrap().expect("one Keep to undo");
    assert_eq!(session.design.tiers, before.tiers);
    assert_eq!(session.design.tier_ids, before.tier_ids);
    assert!(!session.history().can_undo());
    session.redo().unwrap().expect("redo the kept tier");
    assert_eq!(session.design.tiers, slice.design.tiers);
    assert_eq!(session.design.tier_id_at(0), Some(id));
}

#[test]
fn escape_restores_the_pressed_cut_and_requires_its_own_frame_before_keep() {
    let session = cube_session();
    let mut slice = cube_slice(&session);
    slice.apply_step(Step::Mast(0.5)).unwrap();
    land_frame(&mut slice);
    assert!(slice.may_keep());
    let original = Arc::clone(&slice.design);
    let pressed = slice.generation();
    let snapshot = slice
        .gesture_inputs(0, POINTER_DEAD_ZONE_PX)
        .unwrap()
        .restore
        .unwrap();

    slice.apply_step(Step::Mast(0.25)).unwrap();
    land_frame(&mut slice);
    assert!(slice.may_keep());
    let dragged = slice.generation();
    assert_ne!(pressed, dragged);
    assert!(slice.restore(snapshot));
    assert_eq!(slice.design, original);
    assert!(!slice.answers(pressed));
    assert!(!slice.answers(dragged));
    assert!(!slice.may_keep());
    assert_eq!(slice.take_outline_update(None), Some((true, Vec::new())));
    land_frame(&mut slice);
    assert!(slice.may_keep());
    assert_eq!(session.current_generation(), 0);
    assert!(!session.history().can_undo());
    assert_eq!(
        session.design.tiers,
        [] as [pleochroma_cut_core::ConstraintTier; 0]
    );
}

#[test]
fn cut_slider_warning_tracks_both_sides_of_the_same_slice_line() {
    let design = Design::concave_fixture();
    // Three flat pavilion/girdle steps precede the new pavilion cut. For a crown
    // cut the pavilion groove and two existing crown tiers also come first.
    for (side, step) in [(SliceSide::Right, 3), (SliceSide::Left, 6)] {
        let slice =
            ProvisionalSlice::build(slice_line(), side, corners(), &design, 7, true).unwrap();
        assert_eq!(slice.tier_index, 5);
        let hint =
            |through| resting_hint(Some(&slice), through, true, true, text::InputStyle::Pointer);
        for cutoff in [-2, step - 1] {
            assert_eq!(
                hint(cutoff),
                "The Cut To slider is hiding the new facet: move it to the end to see and adjust it."
            );
        }
        for cutoff in [step, -1] {
            assert!(hint(cutoff).starts_with("New tier "));
        }
    }
}
