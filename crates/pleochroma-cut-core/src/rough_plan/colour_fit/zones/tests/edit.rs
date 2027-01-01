//! Tests of the zone editing backend.

use super::*;

#[test]
fn zones_are_added_removed_and_reordered() {
    let z = two_zones();
    let added = apply(
        &z,
        &ZoneEdit::Add {
            zone: half_space(1.0),
            position: Some(1),
        },
    )
    .expect("an insertion");
    assert_eq!(added.zones.len(), 3);
    assert_eq!(offset_of(&added, 1), 1.0);
    assert_eq!(z.zones.len(), 2, "the input is untouched");

    let removed = apply(&added, &ZoneEdit::Remove { zone: 1 }).expect("a removal");
    assert_eq!(removed, z);

    let swapped = apply(&z, &ZoneEdit::Reorder { from: 1, to: 2 }).expect("a reorder");
    assert!(matches!(
        swapped.zones[0].shape,
        ZoneShape::CoaxialCylinder { .. }
    ));
    assert!(matches!(
        swapped.zones[1].shape,
        ZoneShape::HalfSpace { .. }
    ));

    assert!(matches!(
        apply(&z, &ZoneEdit::Remove { zone: 0 }),
        Err(ZoneEditError::BaseHasNoGeometry)
    ));
    assert!(matches!(
        apply(&z, &ZoneEdit::Remove { zone: 3 }),
        Err(ZoneEditError::NoSuchZone { zone: 3 })
    ));
    assert!(matches!(
        apply(
            &z,
            &ZoneEdit::Add {
                zone: half_space(0.0),
                position: Some(9)
            }
        ),
        Err(ZoneEditError::BadPosition { position: 9 })
    ));
    assert!(matches!(
        apply(&z, &ZoneEdit::Reorder { from: 1, to: 3 }),
        Err(ZoneEditError::BadPosition { position: 3 })
    ));
}

#[test]
fn a_fifth_zone_is_refused() {
    let mut z = ZonedAbsorption::new(band(0.05));
    for i in 0..4 {
        z = apply(
            &z,
            &ZoneEdit::Add {
                zone: half_space(f64::from(i)),
                position: None,
            },
        )
        .expect("up to four zones");
    }
    assert!(matches!(
        apply(
            &z,
            &ZoneEdit::Add {
                zone: half_space(9.0),
                position: None
            }
        ),
        Err(ZoneEditError::Invalid(ZoningError::TooManyZones { .. }))
    ));
}

#[test]
fn parameters_are_set_and_validated() {
    let z = two_zones();
    let moved = apply(
        &z,
        &ZoneEdit::SetParameter {
            zone: 1,
            parameter: ZoneParameter::Offset,
            value: 0.75,
        },
    )
    .expect("an offset");
    assert_eq!(offset_of(&moved, 1), 0.75);
    assert!(matches!(
        apply(
            &z,
            &ZoneEdit::SetParameter {
                zone: 1,
                parameter: ZoneParameter::ROut,
                value: 1.0
            }
        ),
        Err(ZoneEditError::NoSuchParameter { zone: 1, .. })
    ));
    assert!(matches!(
        apply(
            &z,
            &ZoneEdit::SetParameter {
                zone: 1,
                parameter: ZoneParameter::Offset,
                value: f64::NAN
            }
        ),
        Err(ZoneEditError::NotFinite)
    ));
    // An inner radius above the outer one fails the kernels' validation and changes nothing.
    assert!(matches!(
        apply(
            &z,
            &ZoneEdit::SetParameter {
                zone: 2,
                parameter: ZoneParameter::RIn,
                value: 5.0
            }
        ),
        Err(ZoneEditError::Invalid(ZoningError::BadRadii { zone: 2 }))
    ));
    assert_eq!(z, two_zones());
}

/// A direction that is not a finite non-zero vector (NaN, infinite, zero length) is refused
/// with the typed `NotFinite` error before any angle is carried, for a plane and for an axis, and
/// the zoning is left as it was.
#[test]
fn a_direction_that_is_not_a_finite_vector_is_refused_with_a_typed_error() {
    let z = two_zones();
    for zone in [1, 2] {
        for direction in [
            DVec3::new(f64::NAN, 0.0, 1.0),
            DVec3::new(0.0, f64::INFINITY, 0.0),
            DVec3::new(f64::NEG_INFINITY, 1.0, 1.0),
            DVec3::ZERO,
        ] {
            let edit = ZoneEdit::SetDirection { zone, direction };
            assert!(
                matches!(apply(&z, &edit), Err(ZoneEditError::NotFinite)),
                "zone {zone}, direction {direction:?}"
            );
            assert!(
                matches!(
                    apply_with_locks(&z, &ZoneLocks::new(), &edit),
                    Err(ZoneEditError::NotFinite)
                ),
                "zone {zone}, direction {direction:?} with locks"
            );
        }
    }
    assert_eq!(z, two_zones());
}

#[test]
fn directions_points_absorption_and_softness_are_edited() {
    let z = two_zones();
    let tilted = apply(
        &z,
        &ZoneEdit::SetDirection {
            zone: 1,
            direction: DVec3::new(0.0, 0.0, 2.0),
        },
    )
    .expect("a direction");
    match tilted.zones[0].shape {
        ZoneShape::HalfSpace { normal, .. } => assert!((normal - DVec3::Z).length() < 1e-12),
        _ => panic!("not a half space"),
    }
    assert_eq!(offset_of(&tilted, 1), 0.0);
    let mut offset_plane = ZonedAbsorption::new(band(0.05));
    offset_plane.zones.push(half_space(2.0));
    let turned = apply(
        &offset_plane,
        &ZoneEdit::SetDirection {
            zone: 1,
            direction: DVec3::new(0.0, 0.0, 2.0),
        },
    )
    .expect("a direction");
    assert!(matches!(
        turned.zones[0].shape,
        ZoneShape::HalfSpace { normal, .. } if (normal - DVec3::Z).length() < 1e-12
    ));
    assert_eq!(offset_of(&turned, 1), 2.0);
    assert!(matches!(
        apply(
            &z,
            &ZoneEdit::SetDirection {
                zone: 1,
                direction: DVec3::ZERO
            }
        ),
        Err(ZoneEditError::NotFinite)
    ));
    let shifted = apply(
        &z,
        &ZoneEdit::SetAxisPoint {
            zone: 2,
            point: DVec3::new(1.0, 2.0, 3.0),
        },
    )
    .expect("an axis point");
    assert!(matches!(
        shifted.zones[1].shape,
        ZoneShape::CoaxialCylinder { axis_point, .. } if axis_point == DVec3::new(1.0, 2.0, 3.0)
    ));
    assert!(matches!(
        apply(
            &z,
            &ZoneEdit::SetAxisPoint {
                zone: 1,
                point: DVec3::ONE
            }
        ),
        Err(ZoneEditError::NoSuchParameter { .. })
    ));
    let recoloured = apply(
        &z,
        &ZoneEdit::SetAbsorption {
            zone: 0,
            absorption: band(0.4),
        },
    )
    .expect("a base absorption");
    assert_eq!(recoloured.base, band(0.4));
    let soft = apply(&z, &ZoneEdit::SetSoftness { millimetres: 0.3 }).expect("softness");
    assert!((soft.boundary_softness_mm - 0.3).abs() < 1e-6);
    assert!(matches!(
        apply(&z, &ZoneEdit::SetSoftness { millimetres: -1.0 }),
        Err(ZoneEditError::Invalid(ZoningError::BadSoftness))
    ));
}

/// The half space of the turning tests: the plane x = 10, as the only zone.
fn plane_at_ten() -> ZonedAbsorption {
    let mut zoned = ZonedAbsorption::new(band(0.05));
    zoned.zones.push(half_space(10.0));
    zoned
}

/// The slab of the turning tests: 8 to 12 along X, as the only zone.
fn slab_around_ten() -> ZonedAbsorption {
    let mut zoned = ZonedAbsorption::new(band(0.05));
    zoned.zones.push(Zone {
        shape: ZoneShape::Slab {
            normal: DVec3::X,
            offset_min: 8.0,
            offset_max: 12.0,
        },
        absorption: band(0.2),
    });
    zoned
}

/// The normal and the offsets of a plane zone (a half space has one offset).
fn plane_of(zoned: &ZonedAbsorption) -> (DVec3, Vec<f64>) {
    match zoned.zones[0].shape {
        ZoneShape::HalfSpace { normal, offset } => (normal, vec![offset]),
        ZoneShape::Slab {
            normal,
            offset_min,
            offset_max,
        } => (normal, vec![offset_min, offset_max]),
        _ => panic!("not a plane"),
    }
}

#[test]
fn turning_a_plane_about_a_point_keeps_the_point_where_it_is() {
    let diagonal = std::f64::consts::FRAC_1_SQRT_2;
    let tilted = DVec3::new(diagonal, diagonal, 0.0);
    let at_ten = DVec3::new(10.0, 0.0, 0.0);
    let rows = [
        (plane_at_ten(), DVec3::new(1.0, 1.0, 0.0), at_ten, tilted, vec![7.0711]),
        (plane_at_ten(), DVec3::new(3.0, 3.0, 0.0), at_ten, tilted, vec![7.0711]),
        (
            plane_at_ten(),
            DVec3::new(1.0, 1.0, 0.0),
            DVec3::new(13.0, 0.0, 0.0),
            tilted,
            vec![6.1924],
        ),
        (plane_at_ten(), DVec3::X, at_ten, DVec3::X, vec![10.0]),
        (
            slab_around_ten(),
            DVec3::new(1.0, 1.0, 0.0),
            at_ten,
            tilted,
            vec![5.0711, 9.0711],
        ),
    ];
    for (row, (zoning, direction, about, normal, offsets)) in rows.into_iter().enumerate() {
        let row = row + 1;
        let before = zoning.clone();
        let turned = apply(
            &zoning,
            &ZoneEdit::TurnPlane {
                zone: 1,
                direction,
                about,
            },
        )
        .expect("a turned plane");
        let (new_normal, new_offsets) = plane_of(&turned);
        let (_, old_offsets) = plane_of(&before);
        assert!((new_normal - normal).length() < 1e-4, "row {row}: {new_normal}");
        assert!((new_normal - direction.normalize()).length() < 1e-9, "row {row}");
        assert_eq!(new_offsets.len(), offsets.len(), "row {row}");
        for ((new, expected), old) in new_offsets.iter().zip(&offsets).zip(&old_offsets) {
            assert!((new - expected).abs() < 1e-4, "row {row}: {new} for {expected}");
            let kept = about.dot(new_normal) - new;
            assert!((kept - (about.dot(DVec3::X) - old)).abs() < 1e-9, "row {row}: {kept}");
        }
        assert_eq!(zoning, before, "row {row}: the input is untouched");
    }
}

/// One refused turn: the zoning, its locks, the edit and the refusal.
type RefusedTurn = (ZonedAbsorption, ZoneLocks, ZoneEdit, ZoneEditError);

/// A turn of zone `zone` to (1, 1, 0) about (10, 0, 0).
fn diagonal_turn(zone: usize) -> ZoneEdit {
    ZoneEdit::TurnPlane {
        zone,
        direction: DVec3::new(1.0, 1.0, 0.0),
        about: DVec3::new(10.0, 0.0, 0.0),
    }
}

/// The turns refused for a number that is not usable.
fn turns_with_bad_numbers() -> Vec<RefusedTurn> {
    let at_ten = DVec3::new(10.0, 0.0, 0.0);
    let diagonal = DVec3::new(1.0, 1.0, 0.0);
    [
        (DVec3::ZERO, at_ten),
        (DVec3::new(f64::NAN, 0.0, 1.0), at_ten),
        (diagonal, DVec3::new(f64::INFINITY, 0.0, 0.0)),
    ]
    .into_iter()
    .map(|(direction, about)| {
        let edit = ZoneEdit::TurnPlane {
            zone: 1,
            direction,
            about,
        };
        let none = ZoneLocks::new();
        (plane_at_ten(), none, edit, ZoneEditError::NotFinite)
    })
    .collect()
}

/// The turns refused for a locked parameter.
fn turns_against_a_lock() -> Vec<RefusedTurn> {
    [
        (plane_at_ten(), ZoneParameter::Direction),
        (plane_at_ten(), ZoneParameter::Offset),
        (slab_around_ten(), ZoneParameter::OffsetMin),
        (slab_around_ten(), ZoneParameter::OffsetMax),
    ]
    .into_iter()
    .map(|(zoning, parameter)| {
        let lock = ZoneEdit::Lock { zone: 1, parameter };
        let (_, locks) = apply_with_locks(&zoning, &ZoneLocks::new(), &lock).expect("a lock");
        let refusal = ZoneEditError::Locked { zone: 1, parameter };
        (zoning, locks, diagonal_turn(1), refusal)
    })
    .collect()
}

/// The turns of something that is no plane.
fn turns_without_a_plane() -> Vec<RefusedTurn> {
    let no_offset = ZoneEditError::NoSuchParameter {
        zone: 2,
        parameter: ZoneParameter::Offset,
    };
    [
        (two_zones(), 2, no_offset),
        (plane_at_ten(), 0, ZoneEditError::BaseHasNoGeometry),
        (plane_at_ten(), 9, ZoneEditError::NoSuchZone { zone: 9 }),
    ]
    .into_iter()
    .map(|(zoning, zone, refusal)| (zoning, ZoneLocks::new(), diagonal_turn(zone), refusal))
    .collect()
}

#[test]
fn a_plane_is_not_turned_when_something_forbids_it() {
    let mut rows = turns_with_bad_numbers();
    rows.extend(turns_against_a_lock());
    rows.extend(turns_without_a_plane());
    assert_eq!(rows.len(), 10);
    for (row, (zoning, locks, edit, expected)) in rows.into_iter().enumerate() {
        let row = row + 1;
        let before = zoning.clone();
        let refused = apply_with_locks(&zoning, &locks, &edit).map(|_| ());
        assert_eq!(refused, Err(expected), "row {row}");
        assert_eq!(zoning, before, "row {row}");
    }
}

#[test]
fn locks_block_edits_and_follow_the_zones() {
    let z = two_zones();
    let locks = ZoneLocks::new();
    let (z, locks) = apply_with_locks(
        &z,
        &locks,
        &ZoneEdit::Lock {
            zone: 2,
            parameter: ZoneParameter::ROut,
        },
    )
    .expect("a lock");
    assert!(locks.is_locked(2, ZoneParameter::ROut));
    assert!(matches!(
        apply_with_locks(
            &z,
            &locks,
            &ZoneEdit::SetParameter {
                zone: 2,
                parameter: ZoneParameter::ROut,
                value: 3.0
            }
        ),
        Err(ZoneEditError::Locked { zone: 2, .. })
    ));
    // Locking something the shape lacks is an error.
    assert!(
        apply_with_locks(
            &z,
            &locks,
            &ZoneEdit::Lock {
                zone: 1,
                parameter: ZoneParameter::ROut
            }
        )
        .is_err()
    );
    // Removing zone 1 moves the lock of zone 2 down to zone 1.
    let (removed, after) =
        apply_with_locks(&z, &locks, &ZoneEdit::Remove { zone: 1 }).expect("a removal");
    assert_eq!(removed.zones.len(), 1);
    assert!(after.is_locked(1, ZoneParameter::ROut) && !after.is_locked(2, ZoneParameter::ROut));
    // Inserting before it moves it up; reordering follows the zone.
    let (inserted, up) = apply_with_locks(
        &z,
        &locks,
        &ZoneEdit::Add {
            zone: half_space(5.0),
            position: Some(1),
        },
    )
    .expect("an insertion");
    assert_eq!(inserted.zones.len(), 3);
    assert!(up.is_locked(3, ZoneParameter::ROut));
    let (_, swapped) =
        apply_with_locks(&z, &locks, &ZoneEdit::Reorder { from: 2, to: 1 }).expect("a reorder");
    assert!(swapped.is_locked(1, ZoneParameter::ROut));
    // A shape replacement that changes the locked radius is refused, one that keeps it is not.
    assert!(matches!(
        apply_with_locks(
            &z,
            &locks,
            &ZoneEdit::SetShape {
                zone: 2,
                shape: tube(0.0, 2.5).shape
            }
        ),
        Err(ZoneEditError::Locked { .. })
    ));
    assert!(
        apply_with_locks(
            &z,
            &locks,
            &ZoneEdit::SetShape {
                zone: 2,
                shape: tube(0.5, 2.0).shape
            }
        )
        .is_ok()
    );
    let (_, released) = apply_with_locks(
        &z,
        &locks,
        &ZoneEdit::Unlock {
            zone: 2,
            parameter: ZoneParameter::ROut,
        },
    )
    .expect("an unlock");
    assert!(released.is_empty());
    // Plain apply has no locks: a lock edit returns the zoning unchanged.
    let same = apply(
        &z,
        &ZoneEdit::Lock {
            zone: 2,
            parameter: ZoneParameter::ROut,
        },
    )
    .expect("a lock edit without locks");
    assert_eq!(same, z);
}
