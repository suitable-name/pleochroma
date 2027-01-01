//! Tests of the scan identity of registered hulls.

use glam::DVec3;

use super::*;
use crate::rough_plan::shape::{
    hull::{add_inclusion_points, import_hull, remove_inclusion, scaled},
    mesh_fixture::{CUBE_OBJ, parse_obj},
};

fn id_of(base: &RoughBase) -> u64 {
    let RoughBase::Hull { id, .. } = *base else {
        panic!("not a hull base");
    };
    id
}

/// A cube rough of side `size`.
fn cube(size: f64) -> RoughBase {
    let (points, _) = parse_obj(CUBE_OBJ);
    let points: Vec<DVec3> = points.iter().map(|&p| p * (size / 20.0)).collect();
    import_hull(&points).expect("a cube")
}

/// `base` with a 1 mm cube inside, which needs a rough of 40 mm or more.
fn with_inclusion(base: &RoughBase) -> RoughBase {
    let (points, tris) = parse_obj(CUBE_OBJ);
    let points: Vec<DVec3> = points
        .iter()
        .map(|&p| p / 20.0 + DVec3::new(5.0, 5.0, 10.0))
        .collect();
    add_inclusion_points(base, &points, &tris, 0.0).expect("the inclusion fits")
}

/// A scan is its own identity at scale one, and a Fit to weight scale keeps
/// the identity with the accumulated factor, however many times it is scaled.
#[test]
fn a_scaled_scan_keeps_its_scan_and_records_the_scale() {
    let scan = cube(41.011);
    let scan_id = id_of(&scan);
    assert_eq!(
        scan_lineage(scan_id),
        Some(ScanLineage {
            scan: scan_id,
            scale: 1.0
        })
    );
    let once = scaled(scan_id, 1.25).expect("scales");
    let twice = scaled(id_of(&once), 2.0).expect("scales again");
    let once = scan_lineage(id_of(&once)).expect("registered");
    let twice = scan_lineage(id_of(&twice)).expect("registered");
    assert_eq!(once.scan, scan_id);
    assert!((once.scale - 1.25).abs() < 1e-12);
    assert_eq!(twice.scan, scan_id);
    assert!((twice.scale - 2.5).abs() < 1e-12);
}

/// Two scans whose bounds are proportional are two identities, and scaling one
/// to the other's size does not make it the other.
#[test]
fn two_proportional_scans_keep_separate_identities() {
    let small = cube(41.021);
    let large = cube(82.042);
    let (small_id, large_id) = (id_of(&small), id_of(&large));
    assert_ne!(
        scan_lineage(small_id).map(|l| l.scan),
        scan_lineage(large_id).map(|l| l.scan)
    );
    let grown = scaled(small_id, 2.0).expect("scales");
    let grown = scan_lineage(id_of(&grown)).expect("registered");
    assert_eq!(grown.scan, small_id, "still the small scan");
    assert_ne!(grown.scan, large_id);
}

/// An inclusion edit, its scaled copy and the removal of the inclusion all stay
/// with the scan, and the scale rides along.
#[test]
fn inclusion_edits_keep_the_scan_identity() {
    let scan = cube(41.031);
    let scan_id = id_of(&scan);
    let fitted = scaled(scan_id, 1.5).expect("scales");
    let edited = with_inclusion(&fitted);
    let edited_lineage = scan_lineage(id_of(&edited)).expect("registered");
    assert_eq!(edited_lineage.scan, scan_id);
    assert!((edited_lineage.scale - 1.5).abs() < 1e-12);
    let again = scaled(id_of(&edited), 2.0).expect("scales");
    let again = scan_lineage(id_of(&again)).expect("registered");
    assert_eq!(again.scan, scan_id);
    assert!((again.scale - 3.0).abs() < 1e-12);
    let removed = remove_inclusion(&edited, 0).expect("removes");
    let removed = scan_lineage(id_of(&removed)).expect("registered");
    assert_eq!(removed.scan, scan_id);
    assert!((removed.scale - 1.5).abs() < 1e-12);
}

/// Two hulls are one surface when they are one scan at one scale, whatever their inclusions.
#[test]
fn one_scan_at_one_scale_is_the_same_surface() {
    let scan = cube(41.051);
    let of = |base: &RoughBase| scan_of(id_of(base));
    let own = of(&scan);
    let grown = scaled(id_of(&scan), 1.25).expect("scales");
    let back = scaled(id_of(&grown), 0.8).expect("scales back");
    let literal = |scale: f64| ScanLineage {
        scan: own.scan,
        scale,
    };
    let rows = [
        (own, own, true),
        (own, of(&with_inclusion(&scan)), true),
        (own, of(&grown), false),
        (own, of(&back), true),
        (own, of(&cube(82.102)), false),
        (literal(1.0), literal(1.0 + 2e-9), false),
        (literal(1.0), literal(1.0 + 5e-10), true),
        (literal(f64::NAN), literal(f64::NAN), false),
        (literal(f64::INFINITY), literal(f64::INFINITY), false),
    ];
    for (first, second, same) in rows {
        assert_eq!(first.same_surface(second), same, "{first:?} and {second:?}");
        assert_eq!(second.same_surface(first), same, "{second:?} and {first:?}");
    }
    let unknown = 0xdead_beef_0000_0002;
    assert_eq!(
        scan_of(unknown),
        ScanLineage {
            scan: unknown,
            scale: 1.0
        }
    );
    assert_eq!(Some(own), scan_lineage(id_of(&scan)));
}

/// Importing the same bytes again names the same scan; an id nobody registered
/// has no identity.
#[test]
fn the_same_bytes_name_the_same_scan() {
    let first = id_of(&cube(41.041));
    let second = id_of(&cube(41.041));
    assert_eq!(first, second);
    assert_eq!(scan_lineage(0xdead_beef_0000_0001), None);
}
