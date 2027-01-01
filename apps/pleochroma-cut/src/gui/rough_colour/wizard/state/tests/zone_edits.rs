//! Zone edits on the state: what is added, what is refused and what becomes of the marks.

use crate::gui::rough_colour::wizard::{
    state::State,
    test_fixtures::{cylinder_state, fitted_state, one_zone},
    zone_rows::{ShapeKind, default_shape},
};
use glam::DVec3;
use pleochroma::optics::zoning::{MAX_ZONES, ZoneShape, ZoningError};
use pleochroma_cut_core::rough_plan::colour_fit::zones::{ZoneEdit, ZoneEditError, ZoneParameter};

fn shape(kind: ShapeKind) -> ZoneShape {
    default_shape(kind, DVec3::ZERO, 12.0)
}

/// The cylinder, `half_spaces` further zones and one click in two views.
fn marked(half_spaces: usize) -> State {
    let mut state = cylinder_state();
    for _ in 0..half_spaces {
        state
            .add_zone(shape(ShapeKind::HalfSpace))
            .expect("room for a zone");
    }
    state.marks.resize(2);
    state.marks.click(0, [1.0, 1.0]);
    state.marks.click(1, [2.0, 2.0]);
    state
}

#[test]
fn marks_are_spent_only_when_their_zone_was_added() {
    let mut full = marked(3);
    full.pending_first = Some(full.marks.polylines());
    let (geometry, undo) = (full.geometry.clone(), full.zone_undo.len());
    let marks = full.marks.clone();
    assert_eq!(
        full.take_marked_zone(shape(ShapeKind::Slab)),
        Err(ZoneEditError::Invalid(ZoningError::TooManyZones {
            count: 5
        }))
    );
    assert_eq!(full.marks, marks);
    assert!(full.pending_first.is_some());
    assert_eq!(full.geometry, geometry);
    assert_eq!(full.zone_undo.len(), undo);

    let mut room = marked(2);
    room.pending_first = Some(room.marks.polylines());
    let undo = room.zone_undo.len();
    assert_eq!(room.take_marked_zone(shape(ShapeKind::Slab)), Ok(()));
    assert_eq!(room.geometry.as_ref().map(|g| g.zones.len()), Some(4));
    assert_eq!(room.marks.polylines(), [] as [pleochroma_cut_core::rough_plan::locate::ViewPolyline; 0]);
    assert!(room.pending_first.is_none());
    assert_eq!(room.zone_undo.len(), undo + 1);
    assert_eq!(room.selected_zone, 4);
}

#[test]
fn a_shape_that_cannot_be_a_zone_keeps_the_marks() {
    let mut state = marked(0);
    let marks = state.marks.clone();
    let error = state
        .take_marked_zone(ZoneShape::HalfSpace {
            normal: DVec3::ZERO,
            offset: 0.0,
        })
        .expect_err("no direction");
    assert!(
        error.to_string().contains("is not a unit vector"),
        "{error}"
    );
    assert_eq!(state.marks, marks);
    assert_eq!(state.geometry.as_ref().map(|g| g.zones.len()), Some(1));
}

#[test]
fn an_edit_is_one_undo_step_or_nothing() {
    let mut state = fitted_state();
    state.geometry = Some(one_zone());
    state.selected_zone = 1;
    let radius = |value| ZoneEdit::SetParameter {
        zone: 1,
        parameter: ZoneParameter::ROut,
        value,
    };
    assert_eq!(state.apply_zone_edit(&radius(4.0)), Ok(true));
    let edited = state.geometry.clone();
    assert_eq!(state.zone_undo.len(), 1);
    assert!(state.fit.is_none());

    assert!(state.apply_zone_edit(&radius(-1.0)).is_err());
    assert_eq!(state.geometry, edited);
    assert_eq!(state.zone_undo.len(), 1);
}

#[test]
fn an_edit_that_changes_nothing_makes_no_undo_step() {
    let mut state = cylinder_state();
    state.fit = fitted_state().fit;
    let radius = |value| ZoneEdit::SetParameter {
        zone: 1,
        parameter: ZoneParameter::ROut,
        value,
    };
    let outer = |state: &State| match state.geometry.as_ref().expect("zones").zones[0].shape {
        ZoneShape::CoaxialCylinder { r_out, .. } => r_out,
        _ => panic!("a cylinder"),
    };

    assert_eq!(state.apply_zone_edit(&radius(3.0)), Ok(false));
    assert!(state.fit.is_some() && state.zone_undo.is_empty());

    assert_eq!(state.apply_zone_edit(&radius(4.0)), Ok(true));
    assert_eq!(state.zone_undo.len(), 1);
    assert!(state.fit.is_none());
    assert!((outer(&state) - 4.0).abs() < 1e-12);

    assert!(state.apply_zone_edit(&radius(-1.0)).is_err());
    assert_eq!(state.zone_undo.len(), 1);
    assert!((outer(&state) - 4.0).abs() < 1e-12);

    let mut fresh = State::new();
    let sharp = ZoneEdit::SetSoftness { millimetres: 0.0 };
    assert_eq!(fresh.apply_zone_edit(&sharp), Ok(false));
    assert!(fresh.geometry.is_none() && fresh.zone_undo.is_empty());
}

#[test]
fn the_list_of_zones_is_full_at_the_programs_limit() {
    let mut state = State::new();
    assert_eq!(state.zones_full(), None);
    for count in 1..=MAX_ZONES {
        state
            .add_zone(shape(ShapeKind::HalfSpace))
            .expect("room for a zone");
        let expected = (count == MAX_ZONES).then_some(
            "The stone has four zones already, the most a fit can take. Remove one first.",
        );
        assert_eq!(state.zones_full(), expected, "{count} zones");
    }
}
