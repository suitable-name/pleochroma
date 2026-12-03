//! Carved-mesh build of a concave design with ball tools (the tessellation cost per tool).
//!
//! The design is a rectangular slab (`|x| <= 2`, `|y| <= 1`, `|z| <= 2`) with ball dimples in
//! its top face, carved by `build_solid_mesh_geom`: the planar mesh, then for every tool the
//! polytope, the faces of that polytope and the clipping of each face against the stone and the
//! neighbouring tools. The dimples do not touch each other, so the work per tool is the same
//! whatever the other tools are and the cases scale with the tool count.
//!
//! Cases:
//!
//! - `g8_carve_one_ball`: one ball, the cost of a single tool.
//! - `g8_carve_balls_same_size`: eight balls of one radius (a faces cache per size would build the
//!   faces once).
//! - `g8_carve_balls_mixed_sizes`: eight balls of six different radii (a cache per size builds
//!   them six times, so a fix saves less here than on the same-size case).
//! - `g8_carve_swept_balls`: eight balls swept across their axis (capsules: 320 icosphere planes
//!   plus the flats of the stroke).
//! - `g8_tessellate_balls`: `tessellate_tool` alone for the eight same-size balls (the polytope
//!   without its faces).
//! - `g8_tool_bounds_balls`: `tool_bounds` alone for the eight same-size balls (the call the cut
//!   core makes per tool and per pair).
//!
//! The carve cases reach `concave::build` in `geometry/stone_metrics/concave.rs`, which calls
//! `faces` once per tool (a square clipped against every other plane of the polytope).
//! `tessellate_tool` and `tool_bounds` reach `polytope` and `bounds` in
//! `concave/tessellation.rs`; the unit icosphere and its volume constant sit in a `LazyLock`
//! there, so those two cases cost little and show that the volume-constant part is cheap.
//!
//! Run: `cargo bench -p pleochroma --bench carve_tools`; one case:
//! `cargo bench -p pleochroma --bench carve_tools -- g8_carve_balls_same_size`.
//!
//! Profile, on the Linux server: `cargo bench -p pleochroma --bench carve_tools --no-run` (cargo
//! prints the path of the bench binary), then
//! `perf record -g -- <path of the bench binary> --bench <case name>`.

use divan::black_box;
use glam::{DVec3, Vec3};
use pleochroma::geometry::{
    stone_metrics::{
        SolidStatus, TOOL_SEGMENTS, build_solid_mesh_geom, tessellate_tool, tool_bounds,
    },
    tool::{ToolPrimitive, ToolSweep},
};

fn main() {
    divan::main();
}

/// Centres of the eight dimples: four columns one unit apart, two rows 1.2 apart, each a tenth
/// of a unit above the top face of the slab.
const CENTRES: [[f32; 3]; 8] = [
    [-1.5, 1.1, -0.6],
    [-0.5, 1.1, -0.6],
    [0.5, 1.1, -0.6],
    [1.5, 1.1, -0.6],
    [-1.5, 1.1, 0.6],
    [-0.5, 1.1, 0.6],
    [0.5, 1.1, 0.6],
    [1.5, 1.1, 0.6],
];

/// Eight radii of six different values; neighbours stay at least 0.15 apart.
const MIXED_RADII: [f32; 8] = [0.25, 0.35, 0.45, 0.30, 0.40, 0.20, 0.45, 0.35];

/// The slab `|x| <= 2`, `|y| <= 1`, `|z| <= 2` as outward planes `(normal, offset)`.
fn slab() -> Vec<(DVec3, f64)> {
    vec![
        (DVec3::X, 2.0),
        (DVec3::NEG_X, 2.0),
        (DVec3::Y, 1.0),
        (DVec3::NEG_Y, 1.0),
        (DVec3::Z, 2.0),
        (DVec3::NEG_Z, 2.0),
    ]
}

/// One ball per centre of [`CENTRES`], with the radius `radii[i]` for centre `i`.
fn balls(radii: &[f32; 8]) -> Vec<ToolPrimitive> {
    CENTRES
        .iter()
        .zip(radii)
        .map(|(centre, &radius)| ToolPrimitive::ball(Vec3::from_array(*centre), radius))
        .collect()
}

/// The eight same-size balls, radius 0.4.
fn same_size_balls() -> Vec<ToolPrimitive> {
    balls(&[0.4; 8])
}

/// Carves the slab with `tools`; the timed work is the whole mesh build.
fn carve(bencher: divan::Bencher, tools: &[ToolPrimitive]) {
    let planes = slab();
    // One untimed build checks the workload's output: the carved slab is a closed mesh.
    match build_solid_mesh_geom(&planes, tools) {
        SolidStatus::Closed(mesh) => assert!(
            !mesh.positions.is_empty() && mesh.positions.iter().all(|p| p.is_finite()),
            "the carved mesh is empty or has a non-finite vertex"
        ),
        other => panic!("the carved slab is not a closed solid: {other:?}"),
    }
    bencher.bench_local(|| black_box(build_solid_mesh_geom(black_box(&planes), black_box(tools))));
}

/// One ball: the cost of a single tool's polytope, faces and clipping.
///
/// Serves the carved-mesh finding (tessellation data rebuilt per tool). A faces cache changes
/// nothing here (one tool, one size); it is the unit the other carve cases are read in.
#[divan::bench(sample_count = 20)]
fn g8_carve_one_ball(bencher: divan::Bencher) {
    carve(
        bencher,
        &[ToolPrimitive::ball(Vec3::new(0.0, 1.1, 0.0), 0.4)],
    );
}

/// Eight balls of one radius.
///
/// Serves the carved-mesh finding. Every tool rebuilds the 320 faces of an identical polytope;
/// a faces cache per tool size should make this case the cost of one build plus eight cheap
/// scaled copies, the largest saving of the carve cases.
#[divan::bench(sample_count = 20)]
fn g8_carve_balls_same_size(bencher: divan::Bencher) {
    carve(bencher, &same_size_balls());
}

/// Eight balls of six different radii.
///
/// Serves the carved-mesh finding. A cache per tool size builds the faces six times here, so
/// its saving is smaller than on the same-size case; if the fix scales the unit faces instead,
/// the two cases cost the same afterwards.
#[divan::bench(sample_count = 20)]
fn g8_carve_balls_mixed_sizes(bencher: divan::Bencher) {
    carve(bencher, &balls(&MIXED_RADII));
}

/// Eight balls swept across their axis by 0.1 along `x`.
///
/// Serves the carved-mesh finding for the swept ball (the capsule's 368 planes, each face clipped
/// against 367 others). Every ball has the same radius (0.35), so a cache per size and sweep
/// builds the faces once.
#[divan::bench(sample_count = 10)]
fn g8_carve_swept_balls(bencher: divan::Bencher) {
    let tools: Vec<ToolPrimitive> = balls(&[0.35; 8])
        .into_iter()
        .map(|tool| tool.with_sweep(ToolSweep::AcrossAxis, 0.1, Vec3::X))
        .collect();
    carve(bencher, &tools);
}

/// `tessellate_tool` for the eight same-size balls: the polytope's planes, not its faces.
///
/// Serves the carved-mesh finding (the icosphere and its volume constant per tool). Both sit in
/// a `LazyLock`, so this case stays small; it bounds the saving a cache can still bring on the
/// polytope side.
#[divan::bench(sample_count = 30)]
fn g8_tessellate_balls(bencher: divan::Bencher) {
    let tools = same_size_balls();
    bencher.bench_local(|| {
        for tool in black_box(&tools) {
            black_box(tessellate_tool(black_box(tool), TOOL_SEGMENTS));
        }
    });
}

/// `tool_bounds` for the eight same-size balls.
///
/// Serves the carved-mesh finding (the bounds call needs the same volume constant). The cut core
/// calls this per tool and per pair of tools in its manufacturability checks; the case shows the
/// price of one such call.
#[divan::bench(sample_count = 30)]
fn g8_tool_bounds_balls(bencher: divan::Bencher) {
    let tools = same_size_balls();
    bencher.bench_local(|| {
        for tool in black_box(&tools) {
            black_box(tool_bounds(black_box(tool), TOOL_SEGMENTS));
        }
    });
}
