//! The zones of the cells: against the Contrast view's amplitudes, against zones worked out by
//! hand about tilted eyes, on whole poses, and the pending comparison with published shares.

use super::{
    super::zones::{ZoneSink, zone_shares_of},
    *,
};
use crate::{
    color::metrics::AsetAreaShares,
    geometry::stone_metrics::{SolidStatus, StoneProportions, build_solid_mesh, measure_solid},
    optics::raytracer::environment::{aset_zone_amplitudes, rig::aset_zone_amplitudes_about},
};
use glam::DVec3;

const RED: [f32; 5] = [1.0, 0.0, 0.0, 0.0, 0.0];
const GREEN: [f32; 5] = [0.0, 1.0, 0.0, 0.0, 0.0];
const BLUE: [f32; 5] = [0.0, 0.0, 1.0, 0.0, 0.0];
const LEAK: [f32; 5] = [0.0, 0.0, 0.0, 1.0, 0.0];
const LOST: [f32; 5] = [0.0, 0.0, 0.0, 0.0, 1.0];

/// The eye over the table, one tilted by 40 degrees and one turned out of every plane of the
/// stone's axes (`0.36^2 + 0.48^2 + 0.8^2 = 1`).
fn eyes() -> [Vec3; 3] {
    let (sin, cos) = 40.0_f32.to_radians().sin_cos();
    [
        Vec3::Y,
        Vec3::new(sin, cos, 0.0),
        Vec3::new(-0.36, 0.48, 0.8),
    ]
}

/// The unit direction `deg` degrees above the plane perpendicular to `eye`.
fn at_elevation(eye: Vec3, deg: f32) -> Vec3 {
    let (sin, cos) = deg.to_radians().sin_cos();
    eye * sin + eye.any_orthonormal_vector() * cos
}

/// A refracted leaf of an up-facing exit.
fn through(dir: Vec3, weight: f32) -> Leaf {
    leaf(LeafKind::Refracted, dir, weight, false)
}

fn close(got: [f32; 5], want: [f32; 5], what: &str) {
    let off = got.iter().zip(want).any(|(a, b)| (a - b).abs() > 1.0e-4);
    assert!(!off, "{what}: {got:?} against {want:?}");
}

/// Fails when the zones of a cell are not the Contrast view's amplitudes of its main
/// leaf about the eye, or `below` does not go to leak.
#[test]
fn the_zone_shares_are_the_contrast_views() {
    let mut seen = [0.0_f32; 4];
    for k in 0..20_u8 {
        // Twenty directions from near the nadir to near the zenith, a golden angle apart.
        let y = 0.095_f32.mul_add(f32::from(k), -0.9);
        let ring = y.mul_add(-y, 1.0).sqrt();
        let (sin, cos) = (2.4 * f32::from(k)).sin_cos();
        let dir = Vec3::new(ring * cos, y, ring * sin);
        for eye in eyes() {
            let got = zone_shares_of(&[through(dir, 1.0)], 0.0, eye);
            let want = aset_zone_amplitudes_about(dir, eye);
            for (zone, value) in want.into_iter().enumerate() {
                same(got[zone], value, "zone");
                seen[zone] += value;
            }
            same(got[4], 0.0, "lost");
            if eye == Vec3::Y {
                for (zone, value) in aset_zone_amplitudes(dir).into_iter().enumerate() {
                    same(got[zone], value, "zone over the table");
                }
            }
        }
    }
    assert!(seen.into_iter().all(|sum| sum > 0.0), "{seen:?}");
}

/// Fails when the zones are measured against the stone's `+y` and not against the line of
/// sight.
///
/// The eye is tilted by 40 degrees. Along the eye the elevation is 90 degrees, blue. Along `+y`
/// it is `90 - 40 = 50` degrees, inside red (46.6 to 71.1) and nothing of it blue.
#[test]
fn the_zones_follow_the_line_of_sight() {
    let eye = eyes()[1];
    close(
        zone_shares_of(&[through(eye, 1.0)], 0.0, eye),
        BLUE,
        "along the eye",
    );
    close(zone_shares_of(&[up(1.0)], 0.0, eye), RED, "along +y");
}

/// Fails when an edge of a zone moves, the first of two equal leaves does not win, an
/// unresolved share equal to the main weight is lost or a larger one is not, or the elevation
/// is measured about `+y`.
///
/// The edges of the amplitudes are `sin e`: 45 degrees blended over `0.7071 +- 0.02` (43.4 to
/// 46.6 degrees), 75 degrees over `0.9659 +- 0.02` (71.1 to 80.4), the horizon over
/// `+- 0.05`. At the middle of a blend (45, 75, 0 degrees) each side has one half.
#[test]
fn zones_match_rotated_amplitudes() {
    let examples = [
        (-10.0, LEAK),
        (0.0, [0.0, 0.5, 0.0, 0.5, 0.0]),
        (20.0, GREEN),
        (43.0, GREEN),
        (45.0, [0.5, 0.5, 0.0, 0.0, 0.0]),
        (47.0, RED),
        (71.0, RED),
        (75.0, [0.5, 0.0, 0.5, 0.0, 0.0]),
        (81.0, BLUE),
    ];
    for eye in eyes() {
        for (deg, want) in examples {
            let got = zone_shares_of(&[through(at_elevation(eye, deg), 1.0)], 0.0, eye);
            close(got, want, &format!("{deg} degrees about {eye}"));
        }
        let blue = through(eye, 0.4);
        let green = through(at_elevation(eye, 20.0), 0.4);
        close(
            zone_shares_of(&[blue, green], 0.0, eye),
            BLUE,
            "first of a tie",
        );
        close(
            zone_shares_of(&[green, blue], 0.0, eye),
            GREEN,
            "first of a tie",
        );
        let heavier = through(at_elevation(eye, 20.0), above(0.4));
        close(
            zone_shares_of(&[blue, heavier], 0.0, eye),
            GREEN,
            "the heavier",
        );
        close(zone_shares_of(&[blue], 0.4, eye), BLUE, "unresolved tie");
        close(
            zone_shares_of(&[blue], above(0.4), eye),
            LOST,
            "more unresolved",
        );
    }
}

/// Fails when a main leaf out of the back is weighed by its direction, or a lighter one
/// out of the back takes the cell.
///
/// The leaf points at the eye, which would be blue.
#[test]
fn a_down_facing_main_leaf_is_all_leak() {
    let back = leaf(LeafKind::Refracted, Vec3::Y, 0.6, true);
    close(zone_shares_of(&[back, up(0.3)], 0.0, Vec3::Y), LEAK, "main");
    close(
        zone_shares_of(&[up(0.7), back], 0.0, Vec3::Y),
        BLUE,
        "not main",
    );
}

/// Fails when the glare leaf is a main leaf or is compared with the unresolved share.
#[test]
fn a_cell_without_a_refracted_leaf_is_lost() {
    close(zone_shares_of(&[], 0.0, Vec3::Y), LOST, "no leaf");
    close(
        zone_shares_of(&[glare(0.9)], 0.0, Vec3::Y),
        LOST,
        "glare only",
    );
    let cell = [glare(0.5), up(0.2)];
    close(
        zone_shares_of(&cell, 0.2, Vec3::Y),
        BLUE,
        "tie with the main leaf",
    );
    close(
        zone_shares_of(&cell, 0.3, Vec3::Y),
        LOST,
        "less than the glare",
    );
}

/// Fails when the sink counts a miss or a cell that is not finite as a sample, divides by
/// another number than the samples, or gives shares without a sample.
///
/// Four samples, one each of blue, leak, lost and green: 25 % each.
#[test]
fn the_zone_sink_takes_its_mean_over_the_finite_cells() {
    let green = through(at_elevation(Vec3::Y, 20.0), 1.0);
    let cells: [&[Leaf]; 4] = [
        &[up(1.0)],
        &[out_of_the_back(1.0)],
        &[],
        std::slice::from_ref(&green),
    ];
    let broken = [up(f32::NAN)];
    let mut sink = ZoneSink::new(Vec3::Y);
    sink.miss(0, 0);
    sink.cell(1, 0, &broken, &[], &[], 0.0);
    sink.cell(2, 0, &[up(1.0)], &[], &[], f32::NAN);
    let empty = sink.finish(7.5);
    assert_eq!((empty.on_stone, empty.samples), (2, 0));
    assert!(empty.shares.is_none());

    let mut sink = ZoneSink::new(Vec3::Y);
    sink.cell(0, 0, &broken, &[], &[], 0.0);
    for (i, cell) in (1..).zip(cells) {
        sink.cell(i, 0, cell, &[], &[], 0.0);
    }
    sink.miss(5, 0);
    let reading = sink.finish(7.5);
    assert_eq!((reading.on_stone, reading.samples), (5, 4));
    let expected = AsetAreaShares {
        red_pct: 0.0,
        green_pct: 25.0,
        blue_pct: 25.0,
        leak_pct: 25.0,
        lost_pct: 25.0,
        contrast: 7.5,
    };
    assert_eq!(reading.shares, Some(expected));
}

/// Fails when a cell on the stone adds more or less than one cell to the five shares.
///
/// The round brilliant and, with the design library, three designs in diamond, table-up and
/// tilted by 30 degrees.
#[test]
fn the_five_shares_add_up_to_one_hundred() {
    for (name, planes) in designs() {
        let stone = AnalyticStone {
            planes,
            material: GemMaterial::diamond(),
        };
        for pitch in [FACE_UP_PITCH, FACE_UP_PITCH - 30.0_f32.to_radians()] {
            let ledger = view(&stone, pitch);
            let mut sink = ZoneSink::new(ledger.eye);
            ledger.replay(&mut sink);
            let reading = sink.finish(0.0);
            assert!(reading.on_stone > 0, "{name}");
            assert_eq!(reading.samples, reading.on_stone, "{name}");
            let shares = reading.shares.expect("cells");
            let sum = [
                shares.red_pct,
                shares.green_pct,
                shares.blue_pct,
                shares.leak_pct,
                shares.lost_pct,
            ];
            let sum: f64 = sum.into_iter().map(f64::from).sum();
            assert!((sum - 100.0).abs() < 0.01, "{name} at {pitch}: {sum}");
        }
    }
}

/// The angle in degrees between the normal of `plane` and `pole`.
fn angle_from(plane: &GpuFacetPlane, pole: Vec3) -> f32 {
    Vec3::from_array(plane.normal)
        .dot(pole)
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
}

/// Whether `planes` are a round brilliant of the reference proportions: an outline as long as
/// it is wide, a table of 53 % of the width, eight crown facets at 34.5 degrees and eight
/// pavilion facets at 40.75 degrees.
fn is_reference_brilliant(planes: &[GpuFacetPlane]) -> bool {
    let solid: Vec<(DVec3, f64)> = planes
        .iter()
        .map(|plane| {
            let normal = Vec3::from_array(plane.normal);
            (normal.as_dvec3(), -f64::from(plane.d))
        })
        .collect();
    let (SolidStatus::Closed(mesh), Some(metrics)) =
        (build_solid_mesh(&solid), measure_solid(&solid))
    else {
        return false;
    };
    let proportions = StoneProportions::from_solid(&metrics, &mesh, &solid);
    let at = |pole: Vec3, deg: f32| {
        let facets = planes.iter();
        facets
            .filter(|plane| (angle_from(plane, pole) - deg).abs() < 0.05)
            .count()
    };
    proportions
        .table_percent
        .is_some_and(|table| (table - 53.0).abs() <= 0.5)
        && proportions
            .length_to_width
            .is_some_and(|ratio| (ratio - 1.0).abs() <= 0.01)
        && at(Vec3::Y, 34.5) == 8
        && at(Vec3::NEG_Y, 40.75) == 8
}

/// The standard round brilliant with its pavilion mains set to 40.75 degrees and its table
/// plane set to `y = 0.33467`.
///
/// At that height the eight star planes (15 degrees, offset 0.45) bound the table: their
/// distance from the axis is `(0.45 - 0.33467 cos 15) / sin 15 = 0.4897`, the corners of
/// their octagon lie at `0.4897 / cos 22.5 = 0.530` on the axes, and the girdle radius is 1,
/// so the table is 53 % of the width.
fn brilliant_of_the_reference_proportions() -> Vec<GpuFacetPlane> {
    let mut planes = StandardGemCuts::standard_round_brilliant();
    planes[0] = GpuFacetPlane::new(Vec3::Y, -0.334_67);
    let (sin, cos) = 40.75_f32.to_radians().sin_cos();
    for plane in &mut planes {
        if (angle_from(plane, Vec3::NEG_Y) - 41.0).abs() < 0.05 {
            let normal = Vec3::from_array(plane.normal);
            let side = Vec3::new(normal.x, 0.0, normal.z).normalize();
            let turned = Vec3::new(side.x * sin, -cos, side.z * sin);
            *plane = GpuFacetPlane::new(turned, plane.d);
        }
    }
    planes
}

/// Fails when the check of the reference geometry takes a near match or rejects the
/// proportions it asks for.
///
/// The standard round brilliant has a pavilion of 41 degrees and a wider table.
#[test]
fn the_reference_geometry_check_takes_only_the_reference_proportions() {
    assert!(!is_reference_brilliant(
        &StandardGemCuts::standard_round_brilliant()
    ));
    assert!(is_reference_brilliant(
        &brilliant_of_the_reference_proportions()
    ));
}

/// Pending: fails when a share of the reference round brilliant in diamond, table-up,
/// is more than 4 points from the published one, or the test library holds no such design.
///
/// AGS 2007 gives 20.5 % high (75 to 90 degrees, blue), 67.0 % medium (45 to 75, red), 7.2 %
/// low (0 to 45, green) and 5.3 % leakage.
#[test]
#[ignore = "pending: needs a round brilliant with a table of 53 %, a crown of 34.5 and a pavilion of 40.75 degrees in the test library"]
fn a_round_brilliant_of_the_reference_proportions_has_about_the_published_shares() {
    let planes = TestDesign::ALL
        .into_iter()
        // The one design of the list that is not an `.asc` text.
        .filter(|&design| design != TestDesign::OctabarXGcs)
        .filter_map(library)
        .find(|planes| is_reference_brilliant(planes))
        .expect("V-P1 pending: no design of the test library has the reference proportions");
    let stone = AnalyticStone {
        planes,
        material: GemMaterial::diamond(),
    };
    let ledger = view(&stone, FACE_UP_PITCH);
    let mut sink = ZoneSink::new(ledger.eye);
    ledger.replay(&mut sink);
    let shares = sink.finish(0.0).shares.expect("cells");
    let got = [
        shares.blue_pct,
        shares.red_pct,
        shares.green_pct,
        shares.leak_pct,
    ];
    println!("V-P1, blue, red, green and leak: {got:?}");
    for (value, published) in got.into_iter().zip([20.5_f32, 67.0, 7.2, 5.3]) {
        assert!(
            (value - published).abs() <= 4.0,
            "{value} against {published}"
        );
    }
}
