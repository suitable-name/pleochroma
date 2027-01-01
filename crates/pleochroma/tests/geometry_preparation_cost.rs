//! Native CPU evidence for the cost of geometry preparation.
//!
//! Run in a fresh test process:
//! `cargo test -p pleochroma --test geometry_preparation_cost geometry_preparation_cost -- --ignored --exact`

#![cfg(not(target_arch = "wasm32"))]

use std::{
    collections::BTreeMap,
    f64::consts::PI,
    hint::black_box,
    io::{self, Write},
    mem::{size_of, size_of_val},
    time::Instant,
};

use glam::{DVec3, Vec3};
use pleochroma::geometry::{
    stone_metrics::{
        SolidMesh, SolidStatus, TOOL_ICOSPHERE_LEVEL, TOOL_SEGMENTS, arrangement_walk_count,
        build_solid_mesh_geom, measure_solid, measure_solid_with_vertices, mesh_volume,
        tessellate_tool,
    },
    tool::{PreparedTool, ToolPrimitive, ToolSweep},
};

type Plane = (DVec3, f64);
const WARM_SAMPLES: usize = 7;

#[test]
#[ignore = "explicit native CPU preparation evidence"]
fn geometry_preparation_cost() -> io::Result<()> {
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "geometry_preparation warm_samples={WARM_SAMPLES} debug_assertions={} target={} cpu_only=true",
        cfg!(debug_assertions),
        std::env::consts::ARCH,
    )?;
    writeln!(
        out,
        "cold=first_invocation_in_this_process; pair_order=cold_control_first,warm_alternates_starting_current_first; \
         timed=operation_and_result_materialization; excluded=fixture_setup,checks,reporting,and_returned_result_drop"
    )?;
    writeln!(
        out,
        "heap_bytes=element_storage_from_actual_lengths_or_capacities; retained_peaks_cover_named_visible_buffers_only; \
         excluded=allocator_overhead,private_temporaries,and_private_cache"
    )?;
    measure_cost(&mut out)?;
    normal_cost(&mut out)?;
    ball_support_cost(&mut out)?;
    carved_mesh_cost(&mut out)
}

fn timed<T>(operation: impl FnOnce() -> T) -> (T, u128) {
    let start = Instant::now();
    let result = black_box(operation());
    (result, start.elapsed().as_nanos())
}

fn report(
    out: &mut impl Write,
    scenario: &str,
    side: &str,
    cold_ns: u128,
    warm: [u128; WARM_SAMPLES],
) -> io::Result<()> {
    let mut sorted = warm;
    sorted.sort_unstable();
    let median = sorted[WARM_SAMPLES / 2];
    let mut deviations = warm.map(|sample| sample.abs_diff(median));
    deviations.sort_unstable();
    writeln!(
        out,
        "{scenario} {side} cold_ns={cold_ns} warm_ns={warm:?} median_ns={median} range_ns={}..{} mad_ns={}",
        sorted[0],
        sorted[WARM_SAMPLES - 1],
        deviations[WARM_SAMPLES / 2],
    )
}

fn paired<C, T>(
    out: &mut impl Write,
    scenario: &str,
    control: impl Fn() -> C,
    current: impl Fn() -> T,
    verify: impl Fn(&C, &T, &mut dyn Write) -> io::Result<()>,
) -> io::Result<()> {
    let before = arrangement_walk_count();
    let (expected, control_cold) = timed(&control);
    let between = arrangement_walk_count();
    let (actual, current_cold) = timed(&current);
    let after = arrangement_walk_count();

    verify(&expected, &actual, out)?;
    drop(expected);
    drop(actual);
    writeln!(
        out,
        "{scenario} cold_arrangement_walks control={} current={}",
        between - before,
        after - between,
    )?;

    let mut samples = [(0, 0); WARM_SAMPLES];
    for (index, sample) in samples.iter_mut().enumerate() {
        let ((expected, control_ns), (actual, current_ns)) = if index.is_multiple_of(2) {
            let current = timed(&current);
            (timed(&control), current)
        } else {
            let control = timed(&control);
            (control, timed(&current))
        };
        verify(&expected, &actual, &mut io::sink())?;
        *sample = (control_ns, current_ns);
    }
    report(
        out,
        scenario,
        "control",
        control_cold,
        samples.map(|pair| pair.0),
    )?;
    report(
        out,
        scenario,
        "current",
        current_cold,
        samples.map(|pair| pair.1),
    )
}

const fn capacity_bytes<T>(values: &Vec<T>) -> usize {
    values.capacity() * size_of::<T>()
}

const fn slab(half: DVec3) -> [Plane; 6] {
    [
        (DVec3::X, half.x),
        (DVec3::NEG_X, half.x),
        (DVec3::Y, half.y),
        (DVec3::NEG_Y, half.y),
        (DVec3::Z, half.z),
        (DVec3::NEG_Z, half.z),
    ]
}

fn measure_cost(out: &mut impl Write) -> io::Result<()> {
    // The non-unit scale makes the control explicitly materialize world-space vertices.
    let (planes, setup_ns) = timed(|| slab(DVec3::new(1.5, 2.0, 3.0)));
    writeln!(
        out,
        "measure setup_ns={setup_ns} query_planes={} queries_per_sample=1 input_inline_bytes={}",
        planes.len(),
        size_of_val(&planes),
    )?;
    paired(
        out,
        "measure",
        || {
            let (metrics, vertices) =
                measure_solid_with_vertices(black_box(&planes)).expect("closed control slab");
            black_box(vertices.as_slice());
            (metrics, vertices)
        },
        || measure_solid(black_box(&planes)).expect("closed measure-only slab"),
        |(expected, vertices), actual, out| {
            assert_eq!(expected, actual);
            assert_eq!(actual.vertex_count, vertices.len());
            assert!((actual.volume - 72.0).abs() < 1e-10);
            assert!(
                vertices
                    .iter()
                    .all(|v| v.abs() == DVec3::new(1.5, 2.0, 3.0))
            );
            writeln!(
                out,
                "measure verified=true control_scaled_vertex_payload_bytes={} \
                 control_cold_peak_retained_scaled_vertex_bytes={} current_returned_scaled_vertex_bytes=0",
                size_of_val(vertices.as_slice()),
                capacity_bytes(vertices),
            )
        },
    )
}

fn normal_cost(out: &mut impl Write) -> io::Result<()> {
    const POINTS: usize = 128;
    let ((tools, points), setup_ns) = timed(|| {
        let tools = [
            ToolPrimitive::ball(Vec3::new(0.1, -0.2, 0.3), 0.4).with_sweep(
                ToolSweep::AcrossAxis,
                0.2,
                Vec3::X,
            ),
            ToolPrimitive::bicone(Vec3::new(-0.2, 0.1, -0.05), Vec3::Y, 0.5, 0.7),
        ];
        let points: [_; POINTS] = std::array::from_fn(|index| {
            let i = f32::from(u16::try_from(index).expect("small point index"));
            let t = i * 0.076;
            Vec3::new(0.6 * t.cos(), 0.55 * t.sin(), 0.01_f32.mul_add(i, -0.68))
        });
        (tools, points)
    });
    for tool in &tools {
        tool.validate().expect("valid normal fixture");
    }
    writeln!(
        out,
        "normals setup_ns={setup_ns} tools={} points_per_tool={POINTS} timed_current_includes_preparation=true",
        tools.len(),
    )?;
    paired(
        out,
        "normals",
        || black_box(tools).map(|tool| points.map(|p| tool.outward_normal(black_box(p)))),
        || {
            black_box(tools).map(|tool| {
                let prepared = PreparedTool::new(tool);
                points.map(|p| prepared.outward_normal(black_box(p)))
            })
        },
        |expected, actual, out| {
            assert_eq!(expected, actual);
            assert!(actual.iter().flatten().all(|n| n.is_normalized()));
            writeln!(
                out,
                "normals verified=true queries={} control_tool_decompositions_from_query_count={} \
                 current_tool_decompositions_from_constructor_count={} output_inline_bytes_each={} \
                 current_cold_peak_retained_prepared_tool_inline_bytes={} returned_heap_bytes_each=0",
                tools.len() * POINTS,
                tools.len() * POINTS,
                tools.len(),
                size_of_val(actual),
                size_of::<PreparedTool>(),
            )
        },
    )
}

// Build the fixture's raw, outward icosphere candidates before either path runs. The order
// affects early exits of the duplicate scan, so preserve the base-face and subdivision order.
fn unit_support_candidates() -> (Vec<Plane>, f64) {
    let golden = f64::midpoint(1.0, 5.0_f64.sqrt());
    let mut vertices: Vec<_> = [
        (-1.0, golden, 0.0),
        (1.0, golden, 0.0),
        (-1.0, -golden, 0.0),
        (1.0, -golden, 0.0),
        (0.0, -1.0, golden),
        (0.0, 1.0, golden),
        (0.0, -1.0, -golden),
        (0.0, 1.0, -golden),
        (golden, 0.0, -1.0),
        (golden, 0.0, 1.0),
        (-golden, 0.0, -1.0),
        (-golden, 0.0, 1.0),
    ]
    .into_iter()
    .map(|(x, y, z)| DVec3::new(x, y, z).normalize())
    .collect();
    let mut faces = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    for _ in 0..TOOL_ICOSPHERE_LEVEL {
        let mut midpoints = BTreeMap::new();
        let mut midpoint = |a: usize, b: usize| {
            *midpoints.entry((a.min(b), a.max(b))).or_insert_with(|| {
                vertices.push((vertices[a] + vertices[b]).normalize());
                vertices.len() - 1
            })
        };
        faces = faces
            .into_iter()
            .flat_map(|[a, b, c]| {
                let ab = midpoint(a, b);
                let bc = midpoint(b, c);
                let ca = midpoint(c, a);
                [[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]
            })
            .collect();
    }
    let mut volume = 0.0;
    let candidates = faces
        .into_iter()
        .map(|[a, b, c]| {
            let [a, mut b, mut c] = [vertices[a], vertices[b], vertices[c]];
            if (b - a).cross(c - a).dot(a) < 0.0 {
                std::mem::swap(&mut b, &mut c);
            }
            volume += a.dot(b.cross(c)) / 6.0;
            let normal = (b - a).cross(c - a).normalize();
            (normal, normal.dot(a))
        })
        .collect();
    (candidates, volume)
}

// Model the former per-call add_plane filter. This control starts at raw candidate planes,
// with the unit geometry supplied by setup, and applies the scale and translation before scanning.
fn per_ball_dedup(tool: &ToolPrimitive, candidates: &[Plane], unit_volume: f64) -> Vec<Plane> {
    tool.validate().expect("valid unswept ball");
    let [x, y, z, radius] = tool.origin.map(f64::from);
    let centre = DVec3::new(x, y, z);
    let scale = radius * (4.0 * PI / 3.0 / unit_volume).cbrt();
    let mut accepted: Vec<Plane> = Vec::new();
    for &(raw, unit_offset) in candidates {
        let length = raw.length();
        if length <= 1e-12 || !length.is_finite() {
            continue;
        }
        let normal = raw / length;
        let offset = unit_offset * scale / length + normal.dot(centre);
        if !accepted
            .iter()
            .any(|&(n, d)| normal.dot(n) > 1.0 - 1e-12 && (offset - d).abs() < 1e-9)
        {
            accepted.push((normal, offset));
        }
    }
    accepted
}

fn ball_support_cost(out: &mut impl Write) -> io::Result<()> {
    let ((balls, (candidates, unit_volume)), setup_ns) = timed(|| {
        (
            [
                ToolPrimitive::ball(Vec3::new(0.1, -0.2, 0.3), 0.3),
                ToolPrimitive::ball(Vec3::new(-0.6, 0.7, -0.8), 0.45),
                ToolPrimitive::ball(Vec3::new(2.0, -3.0, 5.0), 1.2),
            ],
            unit_support_candidates(),
        )
    });
    let count = candidates.len();
    assert_eq!(count, 20 * 4_usize.pow(TOOL_ICOSPHERE_LEVEL));
    writeln!(
        out,
        "ball_support setup_ns={setup_ns} balls={} candidates_per_ball={count} tool_segments={TOOL_SEGMENTS} \
         control_setup_candidate_payload_bytes={} control_setup_candidate_retained_bytes={} \
         current_cold_includes_lazy_unit_cache=true",
        balls.len(),
        size_of_val(candidates.as_slice()),
        capacity_bytes(&candidates),
    )?;
    paired(
        out,
        "ball_support",
        || black_box(balls).map(|ball| per_ball_dedup(&ball, black_box(&candidates), unit_volume)),
        || black_box(balls).map(|ball| tessellate_tool(&ball, TOOL_SEGMENTS)),
        |control, current, out| {
            for (expected, actual) in control.iter().zip(current) {
                assert_eq!(expected.len(), count);
                assert_eq!(actual.len(), count);
                for (&(n, d), &(normal, offset)) in expected.iter().zip(actual) {
                    assert!((n - normal).length() < 1e-14);
                    assert!((d - offset).abs() < 1e-13);
                }
            }
            // Every candidate passed the filter, so every scan visited all prior entries.
            let comparisons = balls.len() * count * (count - 1) / 2;
            let control_peak: usize = control.iter().map(capacity_bytes).sum();
            let current_peak: usize = current.iter().map(capacity_bytes).sum();
            writeln!(
                out,
                "ball_support verified=true control_pair_checks_from_accepted_lengths={comparisons} \
                 output_payload_bytes_each={} control_cold_peak_retained_output_bytes={control_peak} \
                 current_cold_peak_retained_output_bytes={current_peak} control_cold_peak_retained_with_setup_bytes={}",
                balls.len() * count * size_of::<Plane>(),
                control_peak + capacity_bytes(&candidates),
            )
        },
    )
}

fn carved_mesh_cost(out: &mut impl Write) -> io::Result<()> {
    let ((planes, tools), setup_ns) = timed(|| {
        (
            slab(DVec3::ONE),
            [
                ToolPrimitive::ball(Vec3::new(0.15, 0.09, -0.05), 0.3),
                ToolPrimitive::ball(Vec3::new(0.45, 0.09, -0.05), 0.3),
                ToolPrimitive::ball(Vec3::new(-0.55, -0.1, 0.2), 0.2).with_sweep(
                    ToolSweep::AcrossAxis,
                    0.1,
                    Vec3::X,
                ),
            ],
        )
    });
    let build = || build_solid_mesh_geom(black_box(&planes), black_box(&tools));
    let before = arrangement_walk_count();
    let (status, first_ns) = timed(build);
    let walks = arrangement_walk_count() - before;
    let mesh = closed_mesh(status);
    let (volume, smooth_reference_volume) = verify_carved_mesh(&mesh, &planes, &tools);
    let (mesh_payload_bytes, mut mesh_retained_bytes) = mesh_bytes(&mesh);
    let rings = mesh.rings.len();
    let tool_rings = mesh
        .rings
        .iter()
        .filter(|(facet, _)| *facet >= planes.len())
        .count();
    let vertices = mesh.positions.len();
    let indices = mesh.indices.len();
    drop(mesh);

    let warm = std::array::from_fn(|_| {
        let (status, elapsed) = timed(build);
        let mesh = closed_mesh(status);
        let (warm_volume, _) = verify_carved_mesh(&mesh, &planes, &tools);
        assert!((warm_volume - volume).abs() < 1e-12);
        assert_eq!(mesh.rings.len(), rings);
        assert_eq!(mesh.positions.len(), vertices);
        assert_eq!(mesh.indices.len(), indices);
        mesh_retained_bytes = mesh_retained_bytes.max(mesh_bytes(&mesh).1);
        elapsed
    });
    writeln!(
        out,
        "carved_mesh contextual_current_only=true setup_ns={setup_ns} tools={} unit_cache_hot=true \
         first_arrangement_walks={walks} rings={rings} tool_rings={tool_rings} vertices={vertices} triangle_indices={indices} \
         first_mesh_output_payload_bytes={mesh_payload_bytes} peak_retained_mesh_output_bytes={mesh_retained_bytes} \
         volume={volume:.15} smooth_reference_volume={smooth_reference_volume:.15} verified=true",
        tools.len(),
    )?;
    report(out, "carved_mesh", "context_unit_cache_hot", first_ns, warm)
}

fn closed_mesh(status: SolidStatus) -> SolidMesh {
    let SolidStatus::Closed(mesh) = status else {
        panic!("carved fixture must be closed: {status:?}");
    };
    mesh
}

fn verify_carved_mesh(
    mesh: &SolidMesh,
    planes: &[Plane],
    tools: &[ToolPrimitive; 3],
) -> (f64, f64) {
    let radius = f64::from(tools[0].origin[3]);
    let separation = f64::from(tools[1].origin[0]) - f64::from(tools[0].origin[0]);
    let overlap =
        PI * 4.0_f64.mul_add(radius, separation) * 2.0_f64.mul_add(radius, -separation).powi(2)
            / 12.0;
    let sphere = |r: f64| (4.0 / 3.0) * PI * r.powi(3);
    let sweep_radius = f64::from(tools[2].origin[3]);
    let sweep_length = 2.0 * f64::from(tools[2].profile[2]);
    let pair_volume = 2.0_f64.mul_add(sphere(radius), -overlap);
    let capsule_volume = PI.mul_add(sweep_radius.powi(2) * sweep_length, sphere(sweep_radius));
    let expected = 8.0 - pair_volume - capsule_volume;
    let actual = mesh_volume(mesh);
    // The smooth reference includes the equal-ball union and a separate capsule.
    // The tessellation approximates their curved intersection and sweep surfaces.
    assert!(
        (expected - actual).abs() < 0.015,
        "{expected} versus {actual}"
    );
    let from_triangles: f64 = mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&indices| {
            let [a, b, c] = indices
                .map(|index| mesh.positions[usize::try_from(index).expect("mesh vertex index")]);
            a.dot(b.cross(c)) / 6.0
        })
        .sum();
    assert!((actual - from_triangles).abs() < 1e-9);

    let normals = mesh.piece_normals.as_ref().expect("carved piece normals");
    assert_eq!(normals.len(), mesh.rings.len());
    let mut tool_rings = [0; 3];
    for ((facet, ring), &normal) in mesh.rings.iter().zip(normals) {
        if let Some(tool_index) = facet.checked_sub(planes.len()) {
            tool_rings[tool_index] += 1;
            let centre = ring.iter().copied().sum::<DVec3>() / ring.len() as f64;
            let expected = -tools[tool_index]
                .outward_normal(centre.as_vec3())
                .as_dvec3();
            assert!((expected - normal).length() < 1e-6);
        }
    }
    assert!(tool_rings.into_iter().all(|count| count > 0));
    (actual, expected)
}

const fn account_buffer<T>(bytes: &mut (usize, usize), values: &Vec<T>) {
    bytes.0 += size_of_val(values.as_slice());
    bytes.1 += capacity_bytes(values);
}

fn mesh_bytes(mesh: &SolidMesh) -> (usize, usize) {
    let mut bytes = (0, 0);
    account_buffer(&mut bytes, &mesh.positions);
    account_buffer(&mut bytes, &mesh.normals);
    account_buffer(&mut bytes, &mesh.facet_id);
    account_buffer(&mut bytes, &mesh.indices);
    account_buffer(&mut bytes, &mesh.rings);
    for (_, ring) in &mesh.rings {
        account_buffer(&mut bytes, ring);
    }
    if let Some(normals) = &mesh.piece_normals {
        account_buffer(&mut bytes, normals);
    }
    if let Some(edges) = &mesh.edge_visible {
        account_buffer(&mut bytes, edges);
        for flags in edges {
            account_buffer(&mut bytes, flags);
        }
    }
    bytes
}
