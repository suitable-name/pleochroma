//! Tests of the extras of a sweep of all axes: the budget, the two motions, the comparison
//! domes, the table curves and the stored form.

use glam::{DVec3, Vec3};

use super::*;
use crate::color::metrics::{
    CellSquare, DLineMetrics, LeafKind, MetricsWanted, StoneOutline, anchored_cell_ray,
    ledger::{
        test_stones::{AnalyticStone, plate},
        trace_pose_ledger,
    },
    path_facet,
    pose_batch::table_facet,
    silhouette_half_extent,
};

/// The five table curves of one axis.
fn table_curves(extras: &AxisExtras) -> [&[f32; 181]; 5] {
    [
        &extras.table_brilliance_pct,
        &extras.table_windowing_pct,
        &extras.table_head_shadow_pct,
        &extras.even_table_brightness_pct,
        &extras.fading_table_brightness_pct,
    ]
}

/// The sweep of all axes of the standard round brilliant in diamond.
fn brilliant() -> Vec<AxisProfile> {
    let planes = StandardGemCuts::standard_round_brilliant();
    evaluate_all_axes_profiles(&planes, &GemMaterial::diamond())
}

/// The sweep of all axes of the Plate of index 1.54.
fn plate_sweep(stone: &AnalyticStone) -> Vec<AxisProfile> {
    evaluate_all_axes_profiles(&stone.planes, &stone.material)
}

fn extras_of(profile: &AxisProfile) -> &AxisExtras {
    profile.extras.as_deref().expect("a sweep of all axes")
}

/// The figures of one pose of the brilliant under `sky` and `head`, from the pose entry point.
fn pose_values(pose: (f32, f32), sky: &Sky, head: Head) -> DLineMetrics {
    let planes = StandardGemCuts::standard_round_brilliant();
    evaluate_pose_figures(
        FinishedStone::polished(StoneGeometry::planes_only(&planes)),
        &GemMaterial::diamond(),
        pose,
        FACE_GRID,
        sky,
        head,
        MetricsWanted::CONSUMED_ONLY,
    )
    .d_line
    .value
    .expect("the pose is measured")
}

/// The camera pose of tilt `tilt` degrees on the axis of `azimuth` degrees.
fn pose_of(azimuth: f32, tilt: i16) -> (f32, f32) {
    if tilt == 0 {
        return (0.0, FACE_UP_PITCH);
    }
    let azimuth = if tilt > 0 { azimuth } else { azimuth + 180.0 };
    let pitch = f32::from(90 - tilt.abs());
    (azimuth.to_radians(), pitch.to_radians())
}

fn index_of(tilt: i16) -> usize {
    usize::try_from(90 + tilt).expect("a tilt of the profile")
}

/// The six shares of the standard budget are all the light at every pose. Fails when an
/// extra is read from another pose, sky or share.
#[test]
fn the_extras_close_the_budget_at_every_tilt() {
    let all = brilliant();
    let mut checked = 0;
    for (axis, profile) in all.iter().enumerate() {
        let extras = extras_of(profile);
        for index in 0..TILT_ANGLES_DEG.len() {
            let sum = profile.brilliance[index]
                + extras.glare_pct[index]
                + extras.head_shadow_pct[index]
                + extras.leak_pct[index]
                + extras.dark_sky_pct[index]
                + extras.unresolved_pct[index];
            assert!((sum - 100.0).abs() < 0.01, "axis {axis} {index}: {sum}");
            checked += 1;
        }
    }
    assert_eq!(checked, 724);
}

/// Removing the head can only add light. Fails when the open curve reads another sky.
#[test]
fn open_brilliance_is_never_below_brilliance() {
    let all = brilliant();
    let mut strictly_above = 0;
    for profile in &all {
        let extras = extras_of(profile);
        for index in 0..TILT_ANGLES_DEG.len() {
            let (open, seen) = (extras.open_brilliance_pct[index], profile.brilliance[index]);
            assert!(open >= seen, "index {index}: {open} below {seen}");
            strictly_above += usize::from(open > seen);
        }
    }
    assert!(strictly_above > 0, "the head blocks some light somewhere");
}

/// Table-up both motions are one; a window is decided by the back alone at every tilt.
/// Fails when the other motion is read at the pole about another zenith, or not at all.
#[test]
fn the_two_motions_agree_table_up() {
    let all = brilliant();
    let mut differing = 0;
    for profile in &all {
        let extras = extras_of(profile);
        for (name, other, rated) in [
            (
                "brilliance",
                extras.other_brilliance_pct[90],
                profile.brilliance[90],
            ),
            (
                "windowing",
                extras.other_windowing_pct[90],
                profile.windowing[90],
            ),
            (
                "extinction",
                extras.other_extinction_pct[90],
                profile.extinction[90],
            ),
        ] {
            assert_eq!(other.to_bits(), rated.to_bits(), "{name}");
        }
        for index in 0..TILT_ANGLES_DEG.len() {
            assert_eq!(
                extras.other_windowing_pct[index].to_bits(),
                profile.windowing[index].to_bits(),
                "index {index}"
            );
            differing += usize::from(
                extras.other_brilliance_pct[index].to_bits() != profile.brilliance[index].to_bits(),
            );
        }
    }
    assert!(
        differing > 0,
        "control: the motions differ away from the pole"
    );
}

/// The closed back is fixed to the stone, so Leak is the same under both motions. Fails
/// when the stored Leak is that of another pose.
#[test]
fn leak_is_the_same_for_both_motions() {
    let all = brilliant();
    let leak = &extras_of(&all[0]).leak_pct;
    let head = Head::soft(16.0);
    for tilt in [0_i16, 20, -45, 70] {
        let pose = pose_of(0.0, tilt);
        let [rocked, walked] = [Sky::standard(), Sky::other_motion()].map(|sky| {
            pose_values(pose, &sky, head)
                .budget
                .expect("an even dome has a budget")
                .leak_pct
                .to_bits()
        });
        assert_eq!(rocked, walked, "tilt {tilt}");
        assert_eq!(leak[index_of(tilt)].to_bits(), rocked, "tilt {tilt}");
    }
}

/// The comparison curves are the pose figures under their sky with the hard head of 10
/// degrees, as the command line gives them. Fails with a soft head or another dome.
#[test]
fn the_even_and_the_fading_dome_agree_with_the_command_lines() {
    let all = brilliant();
    let extras = extras_of(&all[1]);
    let head = Head::hard(10.0);
    for tilt in [-80_i16, -60, -40, -20, -5, 0, 5, 30, 55, 80] {
        let pose = pose_of(45.0, tilt);
        for (name, sky, stored) in [
            ("even", Sky::even_dome(), &extras.even_brightness_pct),
            ("fading", Sky::fading_dome(), &extras.fading_brightness_pct),
        ] {
            let brightness = pose_values(pose, &sky, head)
                .active_energy
                .expect("a measured pose")
                .brightness_pct;
            assert_eq!(
                stored[index_of(tilt)].to_bits(),
                brightness.to_bits(),
                "{name} at {tilt}"
            );
        }
    }
}

/// The three stored curves of a sweep with extras are those of a sweep of one axis, which
/// traces without them. Fails when the extras change what the curves are summed from.
#[test]
fn the_three_curves_keep_their_bits_with_extras() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let all = brilliant();
    for (profile, azimuth) in all.iter().zip(PROFILE_AZIMUTHS_DEG) {
        let one = AxisProfile::from(evaluate_full_axis_profile_at_azimuth(
            &planes, &material, azimuth,
        ));
        for index in 0..TILT_ANGLES_DEG.len() {
            assert_eq!(
                entry(profile, index),
                entry(&one, index),
                "{azimuth} {index}"
            );
        }
    }
}

/// A table curve holds the sentinel where the stone has no table, and where a pose of a
/// stone with one meets no table cell; the other extras are measured there. Fails when such a
/// point reads zero.
#[test]
fn every_table_curve_is_minus_one_without_a_table() {
    // An octahedron: its top is a point.
    let octahedron: Vec<GpuFacetPlane> = [-1.0_f32, 1.0]
        .into_iter()
        .flat_map(|x| {
            [-1.0_f32, 1.0]
                .into_iter()
                .flat_map(move |y| [-1.0_f32, 1.0].map(move |z| Vec3::new(x, y, z)))
        })
        .map(|normal| GpuFacetPlane::new(normal, -1.0))
        .collect();
    assert_eq!(table_facet(StoneGeometry::planes_only(&octahedron)), None);
    let pointed = evaluate_all_axes_profiles(&octahedron, &GemMaterial::diamond());
    for profile in &pointed {
        let extras = extras_of(profile);
        for curve in table_curves(extras) {
            assert!(
                curve
                    .iter()
                    .all(|&v| v.to_bits() == NO_EXTRA_READING.to_bits())
            );
        }
        assert!(extras.leak_pct[90] >= 0.0, "control: the pose is measured");
    }
    for profile in &brilliant() {
        let extras = extras_of(profile);
        for curve in table_curves(extras) {
            for edge_on in [0, 180] {
                assert_eq!(curve[edge_on].to_bits(), NO_EXTRA_READING.to_bits());
            }
            assert!(curve[90] >= 0.0, "control: table-up meets the table");
        }
        assert!(extras.leak_pct[0] >= 0.0 && extras.leak_pct[180] >= 0.0);
    }
}

/// A pose without a sample has no reading in any extras curve. Fails when it reads zero.
#[test]
fn a_pose_without_a_sample_reads_minus_one_in_every_extra() {
    let all = evaluate_all_axes_profiles(&[], &GemMaterial::diamond());
    for profile in &all {
        assert!(!profile.measured);
        for curve in curves_of(extras_of(profile)) {
            assert!(
                curve
                    .iter()
                    .all(|&v| v.to_bits() == NO_EXTRA_READING.to_bits())
            );
        }
    }
}

/// The table is the highest-pointing facet within half a degree of the axis; among equal
/// ones the inner plane, and among identical ones the first. Fails on another tie rule.
#[test]
fn the_table_is_the_innermost_level_facet() {
    let tilted = |degrees: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Vec3::new(sin, cos, 0.0)
    };
    let table = |planes: &[(Vec3, f32)]| {
        let planes: Vec<GpuFacetPlane> = planes
            .iter()
            .map(|&(normal, offset)| GpuFacetPlane::new(normal, -offset))
            .collect();
        table_facet(StoneGeometry::planes_only(&planes))
    };
    assert_eq!(
        table(&[(Vec3::Y, 1.0), (Vec3::Y, 0.5), (Vec3::Y, 0.5)]),
        Some(1)
    );
    assert_eq!(table(&[(Vec3::X, 1.0), (tilted(0.4), 1.0)]), Some(1));
    assert_eq!(table(&[(Vec3::X, 1.0), (tilted(0.6), 1.0)]), None);
    assert_eq!(table(&[(tilted(0.4), 0.1), (Vec3::Y, 1.0)]), Some(1));
    assert_eq!(table(&[]), None);
}

/// `R0 = ((n - 1) / (n + 1))^2` of the Plate and what its two families carry table-up: the
/// glare `R0` and the returns through the bottom `R0 (1 - R0) / (1 + R0)`.
fn plate_normal_series() -> (f32, f32) {
    let r0 = (0.54_f32 / 2.54).powi(2);
    (100.0 * r0, 100.0 * r0 * (1.0 - r0) / (1.0 + r0))
}

fn close(value: f32, wanted: f32, what: &str) {
    assert!(
        (value - wanted).abs() < 0.05,
        "{what}: {value} and {wanted}"
    );
}

/// Table-up the Plate is seen through its table alone, and every one of the sixteen
/// extras is a number of the normal-incidence series: the glare (4.520) and the bottom returns
/// (4.129) go straight back into the head, the rest leaves through the back. Fails when an
/// extra is read under another sky or head, and when a measured zero is the sentinel.
#[test]
fn table_glare_and_internal_returns_follow_the_head() {
    let all = plate_sweep(&plate(1.54));
    let (glare, internal) = plate_normal_series();
    close(glare, 4.520, "the series");
    close(internal, 4.129, "the series");
    for profile in &all {
        let extras = extras_of(profile);
        let at = |curve: &[f32; 181]| curve[90];
        close(at(&extras.head_shadow_pct), glare + internal, "head shadow");
        close(at(&extras.leak_pct), 100.0 - glare - internal, "leak");
        close(at(&extras.open_brilliance_pct), internal, "open brilliance");
        close(at(&extras.other_windowing_pct), 100.0, "other windowing");
        close(at(&extras.table_windowing_pct), 100.0, "table windowing");
        close(
            at(&extras.table_head_shadow_pct),
            glare + internal,
            "table head shadow",
        );
        close(at(&extras.unresolved_pct), 0.0, "unresolved");
        for (name, curve) in [
            ("glare", &extras.glare_pct),
            ("dark sky", &extras.dark_sky_pct),
            ("other brilliance", &extras.other_brilliance_pct),
            ("other extinction", &extras.other_extinction_pct),
            ("even", &extras.even_brightness_pct),
            ("fading", &extras.fading_brightness_pct),
            ("table brilliance", &extras.table_brilliance_pct),
            ("even table", &extras.even_table_brightness_pct),
            ("fading table", &extras.fading_table_brightness_pct),
        ] {
            assert_eq!(at(curve).to_bits(), 0.0_f32.to_bits(), "{name}");
        }
    }
}

/// Table-up every cell on the Plate is a table cell, so a table curve is the whole one.
/// Fails when the table restriction drops or adds a cell.
#[test]
fn the_table_curves_of_the_plate_equal_its_whole_curves_table_up() {
    for profile in &plate_sweep(&plate(1.54)) {
        let extras = extras_of(profile);
        for (table, whole) in [
            (extras.table_brilliance_pct[90], profile.brilliance[90]),
            (extras.table_windowing_pct[90], profile.windowing[90]),
            (extras.table_head_shadow_pct[90], extras.head_shadow_pct[90]),
            (
                extras.even_table_brightness_pct[90],
                extras.even_brightness_pct[90],
            ),
            (
                extras.fading_table_brightness_pct[90],
                extras.fading_brightness_pct[90],
            ),
        ] {
            assert_eq!(table.to_bits(), whole.to_bits());
        }
    }
}

/// The two families of the table cells of the Plate at one pose, in percent, by hand.
struct PlateByHand {
    cells: u32,
    /// The glare.
    glare: f64,
    /// The returns through the bottom that leave toward the mirror direction.
    internal: f64,
    /// The same returns if no light met a wall.
    internal_without_walls: f64,
}

/// Follows the s and p series of every cell ray that enters the table of the Plate (8 wide
/// along the travel, 1 thick).
///
/// The `k`-th return through the top has travelled `2 k tan(theta_t)` sideways and carries
/// `(1 - r)^2 r^(2 k - 1)`. Each wall it met on the way mirrors it, totally, within the plane
/// of incidence: after an odd number it leaves toward the eye itself, inside the head, and
/// after an even number in the mirror direction, `2 theta` from the eye, outside it.
fn plate_table_by_hand(stone: &AnalyticStone, pose: (f32, f32), n: f64) -> PlateByHand {
    let frame = PoseFrame::of(pose.0, pose.1);
    let outline = StoneOutline::measure(&stone.planes);
    let square = CellSquare {
        center: frame,
        grid: FACE_GRID,
        half: silhouette_half_extent(&outline, frame),
        half_cell_shift: false,
    };
    let (mut cells, mut glare, mut internal, mut flat) = (0_u32, 0.0, 0.0, 0.0);
    for j in 0..FACE_GRID {
        for i in 0..FACE_GRID {
            let ray = anchored_cell_ray(square, outline.radius(), i, j, frame.forward)
                .expect("a cell of the grid");
            let (origin, dir): (DVec3, DVec3) = (ray.origin.as_dvec3(), ray.dir.as_dvec3());
            let at = origin + (0.5 - origin.y) / dir.y * dir;
            if !(at.x.abs() < 4.0 && at.z.abs() < 4.0) {
                continue;
            }
            cells += 1;
            let (position, sign) = if dir.x.abs() > dir.z.abs() {
                (at.x, dir.x.signum())
            } else {
                (at.z, dir.z.signum())
            };
            let start = position * sign;
            let theta = (-dir.y).acos();
            let inner = (theta.sin() / n).asin();
            let reflectances = [
                ((theta - inner).sin() / (theta + inner).sin()).powi(2),
                ((theta - inner).tan() / (theta + inner).tan()).powi(2),
            ];
            for r in reflectances {
                glare = 0.5f64.mul_add(r, glare);
                for k in 1..40_i32 {
                    let carried = 0.5 * (1.0 - r).powi(2) * r.powi(2 * k - 1);
                    flat += carried;
                    let sideways = 2.0 * f64::from(k) * inner.tan();
                    let travelled = start + sideways;
                    let walls = ((travelled + 4.0) / 8.0).floor();
                    if walls.rem_euclid(2.0) < 0.5 {
                        internal += carried;
                    }
                }
            }
        }
    }
    let percent = |sum: f64| 100.0 * sum / f64::from(cells);
    PlateByHand {
        cells,
        glare: percent(glare),
        internal: percent(internal),
        internal_without_walls: percent(flat),
    }
}

/// At 12 degrees both families of the Plate leave at 24 degrees from the eye, outside the
/// hard head, so the even table brightness is surface glare plus the bottom returns, less what
/// the walls turn back into the head at the edge. Fails for a glare-only figure, for a figure
/// that ignores the edge cells, and when the table cells are others.
#[test]
fn plate_dip_includes_both_families() {
    let stone = plate(1.54);
    let pose = pose_of(0.0, 12);
    let hand = plate_table_by_hand(&stone, pose, 1.54);
    assert!(hand.cells > 1000, "{} table cells", hand.cells);
    assert!(hand.glare > 4.0 && hand.internal > 3.5);

    let all = plate_sweep(&stone);
    let extras = extras_of(&all[0]);
    let index = index_of(12);
    let total = f64::from(extras.even_table_brightness_pct[index]);
    assert!((total - hand.glare - hand.internal).abs() < 0.05, "{total}");
    // Lambert's factor of the fading dome for both families, 24 degrees from its zenith.
    let fading = f64::from(extras.fading_table_brightness_pct[index]);
    let faded = 24.0_f64.to_radians().cos() * total;
    assert!((fading - faded).abs() < 0.05, "{fading}");
    assert!(
        (total - hand.glare).abs() > 1.0,
        "glare alone is not the dip"
    );
    assert!(
        hand.glare + hand.internal_without_walls - total > 0.05,
        "control: the edge cells count"
    );

    // Each family of the trace against its series.
    let eval = PreparedEval::new_finished(
        FinishedStone::polished(StoneGeometry::planes_only(&stone.planes)),
        &stone.material,
    )
    .expect("planes");
    let ledger =
        trace_pose_ledger(&eval, pose.0, pose.1, FACE_GRID, Some(1), false).expect("a solid");
    let cos_head = 10.0_f32.to_radians().cos();
    let (mut cells, mut glare, mut internal) = (0_u32, 0.0_f64, 0.0_f64);
    for cell in ledger.cells.iter().filter(|cell| cell.on_stone) {
        let entry = usize::try_from(cell.first_facet).expect("an offset");
        // The table is the first plane of the Plate.
        if path_facet(ledger.facets[entry]) != 0 {
            continue;
        }
        cells += 1;
        for leaf in ledger.leaves_of(cell) {
            if leaf.dir.dot(ledger.eye) > cos_head {
                continue;
            }
            match leaf.kind {
                LeafKind::Glare => glare += f64::from(leaf.weight),
                LeafKind::Refracted if !leaf.down_facing => internal += f64::from(leaf.weight),
                LeafKind::Refracted => {}
            }
        }
    }
    assert_eq!(cells, hand.cells);
    let percent = |sum: f64| 100.0 * sum / f64::from(cells);
    assert!(
        (percent(glare) - hand.glare).abs() < 0.01,
        "{}",
        percent(glare)
    );
    assert!(
        (percent(internal) - hand.internal).abs() < 0.05,
        "{}",
        percent(internal)
    );
}

/// All sixteen curves, in the order of the struct.
fn curves_of(extras: &AxisExtras) -> [&[f32; 181]; 16] {
    let [brilliance, windowing, head_shadow, even, fading] = table_curves(extras);
    [
        &extras.glare_pct,
        &extras.head_shadow_pct,
        &extras.leak_pct,
        &extras.dark_sky_pct,
        &extras.unresolved_pct,
        &extras.open_brilliance_pct,
        &extras.other_brilliance_pct,
        &extras.other_windowing_pct,
        &extras.other_extinction_pct,
        &extras.even_brightness_pct,
        &extras.fading_brightness_pct,
        brilliance,
        windowing,
        head_shadow,
        even,
        fading,
    ]
}

/// The names of the sixteen curves, in the order of the struct.
const NAMES: [&str; 16] = [
    "glare_pct",
    "head_shadow_pct",
    "leak_pct",
    "dark_sky_pct",
    "unresolved_pct",
    "open_brilliance_pct",
    "other_brilliance_pct",
    "other_windowing_pct",
    "other_extinction_pct",
    "even_brightness_pct",
    "fading_brightness_pct",
    "table_brilliance_pct",
    "table_windowing_pct",
    "table_head_shadow_pct",
    "even_table_brightness_pct",
    "fading_table_brightness_pct",
];

/// A profile whose every extra value names its curve and its angle.
fn made_up_profile() -> AxisProfile {
    let curve = |number: u16| -> [f32; 181] {
        std::array::from_fn(|angle| {
            f32::from(number * 1000 + u16::try_from(angle).expect("an angle"))
        })
    };
    AxisProfile {
        brilliance: [1.0; 181],
        extinction: [0.0; 181],
        windowing: [0.0; 181],
        measured: true,
        extras: Some(Box::new(AxisExtras {
            glare_pct: curve(1),
            head_shadow_pct: curve(2),
            leak_pct: curve(3),
            dark_sky_pct: curve(4),
            unresolved_pct: curve(5),
            open_brilliance_pct: curve(6),
            other_brilliance_pct: curve(7),
            other_windowing_pct: curve(8),
            other_extinction_pct: curve(9),
            even_brightness_pct: curve(10),
            fading_brightness_pct: curve(11),
            table_brilliance_pct: curve(12),
            table_windowing_pct: curve(13),
            table_head_shadow_pct: curve(14),
            even_table_brightness_pct: curve(15),
            fading_table_brightness_pct: curve(16),
        })),
    }
}

/// The extras cross in the curve form, a curve of another length or a missing curve is
/// refused. Fails when two curves share a field or a length goes unchecked.
#[test]
fn the_extras_round_trip_in_the_curve_form() {
    let profile = made_up_profile();
    let text = toml::to_string(&profile).expect("serializes");
    let back: AxisProfile = toml::from_str(&text).expect("decodes");
    assert_eq!(back, profile);
    for (number, curve) in (1_u16..).zip(curves_of(extras_of(&back))) {
        assert_eq!(
            curve[180].to_bits(),
            f32::from(number * 1000 + 180).to_bits()
        );
    }

    let value: toml::Value = toml::from_str(&text).expect("TOML");
    let refused = |value: &toml::Value| {
        let text = toml::to_string(value).expect("serializes");
        toml::from_str::<AxisProfile>(&text).is_err()
    };
    for name in NAMES {
        for longer in [false, true] {
            let mut copy = value.clone();
            let curve = copy
                .get_mut("extras")
                .and_then(|extras| extras.get_mut(name))
                .and_then(toml::Value::as_array_mut)
                .expect("the curve");
            if longer {
                curve.push(toml::Value::Float(0.0));
            } else {
                curve.pop();
            }
            assert!(refused(&copy), "{name}, longer {longer}");
        }
        let mut copy = value.clone();
        copy.get_mut("extras")
            .and_then(toml::Value::as_table_mut)
            .expect("the extras")
            .remove(name);
        assert!(refused(&copy), "{name} missing");
    }
}

/// A profile written with the three curves alone reads back without extras, its measured
/// zeros kept.
#[test]
fn a_profile_written_without_extras_still_reads() {
    let curve = vec!["0.0"; 181].join(", ");
    let text = format!(
        "brilliance = [{curve}]\nextinction = [{curve}]\nwindowing = [{curve}]\nmeasured = true\n"
    );
    let profile: AxisProfile = toml::from_str(&text).expect("decodes");
    assert!(profile.extras.is_none());
    assert!(profile.measured);
    assert_eq!(profile.brilliance[90].to_bits(), 0.0_f32.to_bits());
}

/// A window and a converted triple have no extras; a whole sweep has them on every axis.
#[test]
fn windows_and_converted_triples_carry_no_extras() {
    let converted = AxisProfile::from(([1.0; 181], [0.0; 181], [0.0; 181]));
    assert!(converted.extras.is_none());
    let stone = plate(1.54);
    let window = evaluate_tilt_window_finished_threaded(
        FinishedStone::polished(StoneGeometry::planes_only(&stone.planes)),
        &stone.material,
        None,
        5,
        &AtomicBool::new(false),
    )
    .expect("not cancelled");
    assert_eq!(window.axes.len(), 4);
    assert!(window.axes.iter().all(|axis| axis.extras.is_none()));
    let whole = plate_sweep(&stone);
    assert_eq!(whole.len(), 4);
    assert!(whole.iter().all(|axis| axis.extras.is_some()));
}
