use std::{collections::BTreeMap, hint::black_box, io::Write, time::Instant};

use super::*;

fn pyramid(sides: usize) -> Vec<GpuFacetPlane> {
    let mut planes: Vec<_> = (0..sides)
        .map(|i| {
            let theta = std::f64::consts::TAU * i as f64 / sides as f64;
            let (sin, cos) = theta.sin_cos();
            // Keep the side planes' common Y coefficient, so their apex is the
            // exact same binary point in every represented plane equation.
            GpuFacetPlane {
                normal: [f64_to_f32(0.8 * cos), 0.6, f64_to_f32(0.8 * sin)],
                d: -0.6,
            }
        })
        .collect();
    planes.push(GpuFacetPlane::new(Vec3::NEG_Y, -1.0));
    planes
}

#[test]
fn regular_pyramid_welding_preserves_every_ring_under_the_work_budget() {
    for sides in [16, 64, 128] {
        let (hull, work) =
            GemPolyhedron::from_planes_with_limits(pyramid(sides), BrepLimits::default(), || false)
                .expect("regular pyramid closes");
        let apex = hull
            .vertices
            .iter()
            .position(|v| v.y > 0.5)
            .expect("one apex");
        assert_eq!(hull.vertices.len(), sides + 1);
        assert_eq!(work.distinct_points, sides + 1);
        let apex_triples = sides * (sides - 1) * (sides - 2) / 6;
        assert_eq!(work.feasible_triples, apex_triples + sides);
        assert!(
            work.distance_comparisons < 32 * work.feasible_triples,
            "{work:?}"
        );
        assert!(work.candidate_peak_bytes < 128 * 1024 * 1024, "{work:?}");
        let mut edges = BTreeMap::<(u32, u32), (usize, i32)>::new();
        for (i, face) in hull.facet_polygons.iter().enumerate() {
            assert_eq!(face.len(), if i < sides { 3 } else { sides });
            assert_eq!(
                face.contains(&u32::try_from(apex).expect("small fixture")),
                i < sides
            );
            for (&a, &b) in face.iter().zip(face.iter().cycle().skip(1)) {
                let edge = edges.entry((a.min(b), a.max(b))).or_default();
                edge.0 += 1;
                edge.1 += if a < b { 1 } else { -1 };
            }
        }
        assert!(
            edges
                .values()
                .all(|&(degree, direction)| degree == 2 && direction == 0)
        );
        assert_eq!(
            hull.vertices.len() + hull.facet_polygons.len(),
            edges.len() + 2
        );
        let exact_volume =
            2.0 * sides as f64 * 1.5_f64.powi(2) * (std::f64::consts::PI / sides as f64).tan()
                / 3.0;
        assert!((f64::from(hull.volume()) - exact_volume).abs() < 3e-6);
    }
}

#[test]
fn nonaxial_certified_concurrence_uses_one_retained_witness() {
    let apex = DVec3::new(0.125, 1.0, -0.0625);
    let dyadic = |x: f64| (16_384.0 * x).round() / 16_384.0;
    let sides = 32;
    let mut planes: Vec<_> = (0..sides)
        .map(|i| {
            let theta = std::f64::consts::TAU * f64::from(i) / f64::from(sides);
            let (sin, cos) = theta.sin_cos();
            // These binary fractions and their translated offsets are representable
            // exactly in f32, including the off-axis common point.
            let normal = DVec3::new(dyadic(0.8 * cos), dyadic(0.6), dyadic(0.8 * sin));
            GpuFacetPlane {
                normal: normal.as_vec3().to_array(),
                d: -f64_to_f32(normal.dot(apex)),
            }
        })
        .collect();
    planes.push(GpuFacetPlane::new(Vec3::NEG_Y, -1.0));
    let (hull, work) =
        GemPolyhedron::from_planes_with_limits(planes, BrepLimits::default(), || false)
            .expect("exact translated pyramid");
    assert_eq!(hull.vertices.len(), 33);
    assert_eq!(work.distinct_points, 33);
    assert_eq!(work.feasible_triples, 4960 + 32);
    assert!(
        hull.vertices
            .iter()
            .any(|vertex| (vertex.as_dvec3() - apex).length() < 1e-7)
    );
}

type Component = (Vec<usize>, [usize; 3], [u64; 3]);

fn summarize(actual: &[MeetCandidate], welded: Vec<WeldedVertex>) -> Vec<Component> {
    let mut output: Vec<_> = welded
        .into_iter()
        .map(|w| {
            let at = actual[w.best];
            (w.incident, at.planes, at.v.to_array().map(f64::to_bits))
        })
        .collect();
    output.sort();
    output
}

fn spatial(points: &[MeetCandidate], radius: f64) -> (Vec<Component>, BrepWork) {
    let mut storage = CandidatePoints::default();
    for &point in points {
        storage
            .insert(point, point.v, false, 16 * 1024 * 1024)
            .expect("small fixture");
    }
    let (actual, welded, work) = storage
        .weld(radius, 16 * 1024 * 1024, &|| false)
        .expect("small fixture");
    (summarize(&actual, welded), work)
}

/// Plain all-pairs graph traversal, using exact integer squared distances
/// between fixture coordinates on a binary lattice with eight subdivisions.
fn oracle(points: &[MeetCandidate], radius: f64) -> (Vec<Component>, usize) {
    use crate::cast::f64_to_i64;
    let distance = |a: DVec3, b: DVec3| {
        let [x, y, z] = (8.0 * (a - b)).to_array().map(f64_to_i64);
        x * x + y * y + z * z
    };
    let radius_squared = f64_to_i64(8.0 * radius).pow(2);
    components_from_graph(points, |a, b| distance(a, b) < radius_squared)
}

fn components_from_graph(
    points: &[MeetCandidate],
    is_link: impl Fn(DVec3, DVec3) -> bool,
) -> (Vec<Component>, usize) {
    let mut visited = vec![false; points.len()];
    let mut output = Vec::new();
    let mut comparisons = 0;
    for seed in 0..points.len() {
        if visited[seed] {
            continue;
        }
        visited[seed] = true;
        let mut stack = vec![seed];
        let mut incident = Vec::new();
        let mut best = points[seed];
        while let Some(i) = stack.pop() {
            let at = points[i];
            incident.extend(at.planes);
            if at.det.abs() > best.det.abs()
                || (at.det.abs() == best.det.abs() && at.planes < best.planes)
            {
                best = at;
            }
            for (j, seen) in visited.iter_mut().enumerate() {
                if j == i {
                    continue;
                }
                comparisons += 1;
                if is_link(at.v, points[j].v) && !*seen {
                    *seen = true;
                    stack.push(j);
                }
            }
        }
        incident.sort_unstable();
        incident.dedup();
        output.push((incident, best.planes, best.v.to_array().map(f64::to_bits)));
    }
    output.sort();
    (output, comparisons)
}

fn candidates(points: impl IntoIterator<Item = DVec3>) -> Vec<MeetCandidate> {
    points
        .into_iter()
        .enumerate()
        .map(|(index, v)| MeetCandidate {
            planes: [index, index + 1, index + 2],
            det: match index % 4 {
                1 => -0.5,
                3 => -0.875,
                _ => 0.75,
            },
            v,
        })
        .collect()
}

#[test]
fn transitive_strict_weld_matches_exact_graph_across_cell_boundaries() {
    for displacement in [0.0, -0.625, 0.5, 1.125] {
        let shift = DVec3::splat(displacement);
        let mut points = candidates(
            [
                DVec3::ZERO,
                DVec3::new(0.75, 0.0, 0.0),
                DVec3::new(1.5, 0.0, 0.0),
                DVec3::new(1.5, 0.0, 0.0), // duplicate, different incidence
                DVec3::new(1.875, 0.375, 0.375), // link across a cell corner
                DVec3::new(2.875, 0.375, 0.375), // exactly one radius, never linked
                DVec3::new(-8.0, 7.0, 3.0),
            ]
            .map(|v| v + shift),
        );
        let wanted = oracle(&points, 1.0).0;
        assert_eq!(wanted.len(), 3);
        assert_eq!(wanted[0].0, (0..=6).collect::<Vec<_>>());
        assert_eq!(
            wanted[0].1,
            [3, 4, 5],
            "the better-conditioned duplicate wins"
        );
        let (actual, work) = spatial(&points, 1.0);
        assert_eq!(actual, wanted);
        assert!(work.cross_cell_links >= 2, "{work:?}");
        points.reverse();
        assert_eq!(spatial(&points, 1.0).0, wanted);
    }
}

#[test]
fn brep_limits_refuse_each_phase_without_publishing_a_partial_mesh() {
    let limits = BrepLimits::default();
    let planes = pyramid(16);
    let (baseline, budget) =
        GemPolyhedron::from_planes_with_limits(planes.clone(), limits, || false)
            .expect("complete reference");
    // The weld budget is the probes plus the distance comparisons of the successful run.
    let weld_total = budget.cell_probes + budget.distance_comparisons;
    assert!(weld_total > 0, "the reference walk welds something");
    let runs = [
        (
            BrepLimits {
                enumeration_work: 3,
                ..limits
            },
            "triple enumeration",
        ),
        (
            BrepLimits {
                enumeration_work: budget.enumeration_work - 1,
                ..limits
            },
            "triple enumeration",
        ),
        (
            BrepLimits {
                candidate_bytes: 0,
                ..limits
            },
            "candidate storage",
        ),
        (
            BrepLimits {
                candidate_bytes: budget.candidate_peak_bytes - 1,
                ..limits
            },
            "candidate storage",
        ),
        (
            BrepLimits {
                weld_work: 0,
                ..limits
            },
            "candidate welding",
        ),
        (
            BrepLimits {
                weld_work: weld_total - 1,
                ..limits
            },
            "candidate welding",
        ),
    ];
    let exact = GemPolyhedron::from_planes_with_limits(
        planes.clone(),
        BrepLimits {
            weld_work: weld_total,
            ..limits
        },
        || false,
    )
    .expect("a weld budget equal to the successful run's work passes");
    assert_eq!(exact.1, budget);
    for (limit, stage) in runs {
        let result = GemPolyhedron::from_planes_with_limits(planes.clone(), limit, || false);
        assert!(matches!(result, Err(BrepError::ResourceLimit { phase }) if phase == stage));
    }
    let cancelled = std::cell::Cell::new(0);
    let interrupted = GemPolyhedron::from_planes_with_limits(planes.clone(), limits, || {
        cancelled.set(cancelled.get() + 1);
        cancelled.get() >= 32
    });
    assert!(matches!(interrupted, Err(BrepError::Cancelled)));
    let (after, work) = GemPolyhedron::from_planes_with_limits(planes, limits, || false)
        .expect("a new walk after refusal has no residual state");
    assert_eq!(after.facet_polygons, baseline.facet_polygons);
    assert_eq!(after.vertices, baseline.vertices);
    assert_eq!(work, budget);

    let distinct = candidates((0..256).map(|i| DVec3::new(f64::from(i) / 8192.0, 0.0, 0.0)));
    let mut scratch = CandidatePoints::default();
    assert!(matches!(
        distinct
            .into_iter()
            .try_for_each(|point| scratch.insert(point, point.v, false, 12 * 1024)),
        Err(BrepError::ResourceLimit {
            phase: "candidate storage"
        }),
    ));
}

fn sample_summary(mut nanos: [u128; 7]) -> (u128, u128, u128, u128) {
    nanos.sort_unstable();
    let median = nanos[3];
    let mut deviations = nanos.map(|sample| sample.abs_diff(median));
    deviations.sort_unstable();
    (median, nanos[0], nanos[6], deviations[3])
}

fn exact_small_candidates(planes: &[GpuFacetPlane]) -> Vec<MeetCandidate> {
    use crate::cast::f64_to_i64;
    let raw: Vec<_> = planes
        .iter()
        .map(|plane| {
            let [a, b, c] = plane.normal;
            [a, b, c, -plane.d].map(|x| i128::from(f64_to_i64(f64::from(x) * 1_073_741_824.0)))
        })
        .collect();
    let det = |[a, b, c]: [[i128; 3]; 3]| {
        a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
            + a[2] * (b[0] * c[1] - b[1] * c[0])
    };
    let mut points = Vec::new();
    for a in 0..raw.len() {
        for b in a + 1..raw.len() {
            for c in b + 1..raw.len() {
                let rows = [raw[a], raw[b], raw[c]];
                let lhs = rows.map(|[x, y, z, _]| [x, y, z]);
                let d = det(lhs);
                if d == 0 {
                    continue;
                }
                let numerator = [0, 1, 2].map(|axis| {
                    let mut replaced = lhs;
                    for row in 0..3 {
                        replaced[row][axis] = rows[row][3];
                    }
                    det(replaced)
                });
                let is_inside = raw.iter().all(|&[x, y, z, m]| {
                    let side = x * numerator[0] + y * numerator[1] + z * numerator[2] - m * d;
                    side == 0 || side.signum() != d.signum()
                });
                if is_inside {
                    points.push(MeetCandidate {
                        planes: [a, b, c],
                        det: d as f64,
                        v: DVec3::from_array(numerator.map(|n| n as f64 / d as f64)),
                    });
                }
            }
        }
    }
    points
}

fn small_pyramid(shift: f32) -> Vec<GpuFacetPlane> {
    vec![
        GpuFacetPlane {
            normal: [0.8, 0.6, 0.0],
            d: -0.6 + shift,
        },
        GpuFacetPlane {
            normal: [-0.8, 0.6, 0.0],
            d: -0.6 + shift,
        },
        GpuFacetPlane {
            normal: [0.0, 0.6, 0.8],
            d: -0.6,
        },
        GpuFacetPlane {
            normal: [0.0, 0.6, -0.8],
            d: -0.6,
        },
        GpuFacetPlane::new(Vec3::NEG_Y, -1.0),
    ]
}

#[test]
fn perturbed_and_permuted_breps_match_integer_plane_intersections() {
    let cube: Vec<_> = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ]
    .map(|axis| GpuFacetPlane::new(axis, -1.0))
    .to_vec();
    for mut planes in [cube, small_pyramid(0.0), small_pyramid(1.0 / 65_536.0)] {
        for _ in 0..planes.len() {
            let exact = exact_small_candidates(&planes);
            let radius = VERTEX_WELD_EPS_REL
                * exact
                    .iter()
                    .map(|candidate| candidate.v.length())
                    .fold(0.0, f64::max);
            let (mut reference, _) =
                components_from_graph(&exact, |a, b| (a - b).length() < radius);
            reference.sort_by(|a, b| a.0.cmp(&b.0));
            let hull = GemPolyhedron::from_planes(planes.clone()).expect("small control closes");
            assert_eq!(hull.vertices.len(), reference.len());
            for (index, ((incident, _, position), vertex)) in
                reference.iter().zip(&hull.vertices).enumerate()
            {
                let vertex_idx = u32::try_from(index).expect("small fixture");
                let actual: Vec<_> = hull
                    .facet_polygons
                    .iter()
                    .enumerate()
                    .filter(|(_, face)| face.contains(&vertex_idx))
                    .map(|(i, _)| i)
                    .collect();
                assert_eq!(&actual, incident);
                let reference_position = DVec3::from_array(position.map(f64::from_bits));
                // Equal exact determinant ties may swap perturbed near-apex
                // points due to f64 determinant rounding; both are in this weld.
                assert!((vertex.as_dvec3() - reference_position).length() < radius);
            }
            planes.rotate_left(1);
        }
    }
}

fn baseline_pair_count(points: &[MeetCandidate], radius: f64) -> usize {
    // The reference: an X-window narrow phase, with the strict distance
    // comparison forced even when two points are already linked.
    let mut order: Vec<_> = points.iter().collect();
    order.sort_unstable_by(|a, b| a.v.x.total_cmp(&b.v.x));
    let mut comparisons = 0;
    for (i, &a) in order.iter().enumerate() {
        for &b in &order[i + 1..] {
            if b.v.x - a.v.x >= radius {
                break;
            }
            black_box((a.v - b.v).length() < radius);
            comparisons += 1;
        }
    }
    comparisons
}

fn timed<T>(run: impl FnOnce() -> T) -> (T, u128) {
    let start = Instant::now();
    let output = black_box(run());
    (output, start.elapsed().as_nanos())
}

/// Executable comparison fixture for the B-rep work and storage budgets.
#[test]
#[ignore = "paired comparative timing fixture"]
fn paired_weld_work_fixture() -> std::io::Result<()> {
    let stdout = std::io::stdout();
    let mut report = stdout.lock();
    let points = candidates((0..896).map(|i| {
        let group = i / 32;
        DVec3::new(0.0, f64::from(i % 8) * 0.125, f64::from(group) * 1.5)
    }));
    let reference = oracle(&points, 1.0).0;
    let baseline = || timed(|| baseline_pair_count(black_box(&points), 1.0));
    let accelerated = || timed(|| spatial(black_box(&points), 1.0));
    let ((actual, work), cold_spatial) = accelerated();
    let (comparisons, cold_baseline) = baseline();
    assert_eq!(actual, reference);
    writeln!(
        report,
        "cold weld ns: spatial {cold_spatial}, baseline {cold_baseline}; baseline {comparisons} distances, spatial {work:?}"
    )?;
    let mut baseline_ns = [0; 7];
    let mut spatial_ns = [0; 7];
    for run in 0..7 {
        let ((actual, work), comparisons);
        if run % 2 == 0 {
            (comparisons, baseline_ns[run]) = baseline();
            ((actual, work), spatial_ns[run]) = accelerated();
        } else {
            ((actual, work), spatial_ns[run]) = accelerated();
            (comparisons, baseline_ns[run]) = baseline();
        }
        assert_eq!(actual, reference);
        writeln!(
            report,
            "warm pair {run}: baseline {comparisons} distances, spatial {work:?}"
        )?;
    }
    writeln!(
        report,
        "baseline weld (median/min/max/MAD ns): {:?}",
        sample_summary(baseline_ns)
    )?;
    writeln!(
        report,
        "spatial weld (median/min/max/MAD ns): {:?}",
        sample_summary(spatial_ns)
    )?;
    for sides in [16, 64, 128] {
        let planes = pyramid(sides);
        let run = || {
            timed(|| {
                GemPolyhedron::from_planes_with_limits(
                    black_box(planes.clone()),
                    BrepLimits::default(),
                    || false,
                )
                .expect("regular pyramid")
            })
        };
        let ((hull, counts), cold) = run();
        assert_eq!(hull.vertices.len(), sides + 1);
        let warm = [(); 7].map(|()| run().1);
        writeln!(
            report,
            "{sides}-side reconstruction: cold {cold} ns, warm (median/min/max/MAD ns) {:?}, {counts:?}",
            sample_summary(warm)
        )?;
    }
    Ok(())
}
