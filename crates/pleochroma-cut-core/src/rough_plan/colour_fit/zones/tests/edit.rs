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
