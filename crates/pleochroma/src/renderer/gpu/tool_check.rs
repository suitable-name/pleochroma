//! Concave-stone (tool) GPU self-tests: the megakernel's tool carve against the CPU
//! reference, per tool primitive.
//!
//! # Tier 2: the real kernel code, one query at a time
//!
//! `shaders/tool_probe.wgsl` is appended to the generated megakernel source, so the probe
//! calls the production `intersect_ray`, `scene_any_tool_contains` and
//! `shading_normal_for_hit` against the production bindings (`planes` holds the planes then
//! the packed tool records, `params.num_tools` their count) -- not a hand-copied twin. Its
//! answers are compared with [`intersect_stone`](crate::optics::raytracer::intersect_stone)
//! and [`ToolPrimitive::contains`] for every `ToolKind` x `ToolSweep` combination: cylinder,
//! cone, ball and disc (bicone), each as a plunge (no sweep) and with the along-axis and
//! across-axis reciprocating sweeps, plus one scene holding several tools at once.
//!
//! The GPU uses compensated f32 operations where the CPU uses f64. The
//! comparison uses a distance tolerance. Rays that are knife-edge on the
//! CPU itself (a 2e-5 rad nudge changes the facet, `t` or
//! the entry/exit side) are excluded and counted: for those the two implementations may
//! legitimately pick different sides of a tie. The scenarios also hold restart rays across the
//! rim where a tool meets a facet, and shading probes in the facet plane around each plane hit.
//!
//! # Tier 3: a frame
//!
//! [`run_image_comparison`] renders a concave stone on the GPU
//! ([`GpuFrameRenderer::accumulate_with_tools`]) and on the CPU and checks that the GPU
//! reproduces the CPU's tool effect (cut minus flat) -- which also exercises the tool
//! shadow probe, the HG-scatter exit walk and the edge-rounding rule end to end.
//!
//! Skips (prints, passes) without an adapter; with `PLEOCHROMA_REQUIRE_GPU=1` that is a
//! failure instead, like every other GPU test in this crate.

use glam::Vec3;

use crate::{
    geometry::{
        GpuFacetPlane,
        cuts::StandardGemCuts,
        tool::{PreparedTools, StoneGeometry, ToolKind, ToolPrimitive, ToolSweep},
    },
    optics::raytracer::{
        HitRecord, Ray, build_plane_soa, intersect_stone,
        intersect_stone::intersect_stone_soa_side, shading_normal_near_edge,
    },
    renderer::gpu::{
        GpuContext,
        self_check_error::{InCheck, SelfCheck},
    },
};

mod image;
pub use image::{ImageComparison, image_check_tools, run_image_comparison};

pub(in crate::renderer::gpu) mod probe;
use probe::{ProbeCase, ProbeOut, ToolProbe};

#[cfg(test)]
mod cutter_regressions;

/// Relative tolerance on `t` (GPU FMA contraction and a different `sqrt`/division
/// implementation move it by a few ULP; a wrong carve moves it by geometry).
const T_REL_TOLERANCE: f32 = 1e-4;

/// Absolute tolerance per normal component.
const NORMAL_TOLERANCE: f32 = 2e-3;

/// Angle (radians) a ray is nudged by to decide whether the CPU result is stable.
const NUDGE: f32 = 2e-5;

/// Mismatch details kept per check, for a readable failure.
const KEPT_MISMATCHES: usize = 24;

/// Rounding radius used for the shading-normal queries.
const ROUNDING_RADIUS: f32 = 0.04;

mod planar;
use planar::{PLANAR_ROUNDING_TOLERANCE, nearest_plane_is_stable};

/// Outcome of the Tier 2 check over every scenario.
#[derive(Debug, Clone, Default)]
pub struct ToolCheckResult {
    /// Queries compared.
    pub compared: usize,
    /// Rays and points left out because the CPU result is knife-edge.
    pub excluded_knife_edge: usize,
    /// True number of disagreements (`mismatches` holds the first few).
    pub total_mismatches: usize,
    /// The first disagreements, one line each.
    pub mismatches: Vec<String>,
    /// Hits on a tool surface (facet id `>= planes`) among the compared rays: proof the
    /// scenarios exercise the tool path at all.
    pub tool_hits: usize,
    /// Rim-wedge restart rays among the compared rays: proof the wedge scenario (a restart
    /// `5e-5` outside a tool and `1e-4` below a facet) is exercised at all.
    pub rim_wedge_rays: usize,
}

impl ToolCheckResult {
    /// Whether every compared query agreed.
    #[must_use]
    pub const fn passed(&self) -> bool {
        self.total_mismatches == 0
    }

    fn note(&mut self, scenario: &str, what: &str) {
        self.total_mismatches += 1;
        if self.mismatches.len() < KEPT_MISMATCHES {
            self.mismatches.push(format!("[{scenario}] {what}"));
        }
    }
}

/// xorshift32, as in the other seeded generators in this workspace.
struct Rng(u32);

impl Rng {
    const fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }

    /// Uniform in `[-1, 1)`.
    fn signed(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }

    /// Uniform in `[lo, hi)`.
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        // The unfused product: the seeded rays are part of the measured scenario (knife-edge
        // counts, tool-hit counts), so the last bit of every generated ray stays.
        let scaled = (hi - lo) * 0.5 * (self.signed() + 1.0);
        lo + scaled
    }

    fn unit_vec(&mut self) -> Vec3 {
        loop {
            let v = Vec3::new(self.signed(), self.signed(), self.signed());
            let l = v.length();
            if (0.1..=1.0).contains(&l) {
                return v / l;
            }
        }
    }
}

// ---- scenarios ----

/// The tool kinds with their stone-cutting names (a disc is a bicone: a wheel with a
/// bevelled rim).
const KINDS: [(&str, ToolKind); 4] = [
    ("cylinder", ToolKind::Cylinder),
    ("cone", ToolKind::Frustum),
    ("ball", ToolKind::Ball),
    ("disc", ToolKind::Bicone),
];

/// The sweeps: a plunge presses the tool in; the others reciprocate it.
const SWEEPS: [(&str, ToolSweep); 3] = [
    ("plunge", ToolSweep::None),
    ("along-axis", ToolSweep::AlongAxis),
    ("across-axis", ToolSweep::AcrossAxis),
];

/// One tool of the given kind and sweep, centred at `centre` near the crown of the round
/// brilliant, so it cuts the facets and leaves part of itself in air.
fn make_tool(kind: ToolKind, sweep: ToolSweep, centre: Vec3, axis: Vec3) -> ToolPrimitive {
    let base = match kind {
        ToolKind::Ball => ToolPrimitive::ball(centre, 0.25),
        ToolKind::Cylinder => ToolPrimitive::cylinder(centre, axis, 0.12, 0.3),
        ToolKind::Frustum => ToolPrimitive::frustum(centre, axis, 0.08, 0.2, 0.3),
        ToolKind::Bicone => ToolPrimitive::bicone(centre, axis, 0.25, 0.1),
    };
    match sweep {
        ToolSweep::None => base,
        ToolSweep::AlongAxis => base.with_sweep(sweep, 0.15, Vec3::ZERO),
        ToolSweep::AcrossAxis => {
            // Perpendicular to the tool's own axis (a ball's is +Z, whatever `axis` is).
            let own = Vec3::new(base.axis[0], base.axis[1], base.axis[2]);
            base.with_sweep(sweep, 0.2, own.any_orthonormal_vector())
        }
    }
}

/// Every scenario: each kind x sweep alone, then several mixed tools at once.
///
/// Also the scene table of the event-wavefront tool tests (`event_wavefront::tool_tests`).
pub(crate) fn scenarios() -> Vec<(String, Vec<ToolPrimitive>)> {
    let axis = Vec3::new(0.3, 0.9, 0.4).normalize();
    let mut out = Vec::new();
    for (kind_name, kind) in KINDS {
        for (sweep_name, sweep) in SWEEPS {
            let tool = make_tool(kind, sweep, Vec3::new(0.3, 0.2, 0.15), axis);
            debug_assert!(tool.validate().is_ok(), "{kind_name} {sweep_name}");
            out.push((format!("{kind_name} {sweep_name}"), vec![tool]));
        }
    }
    let mut mixed = Vec::new();
    for (i, (_, kind)) in KINDS.iter().enumerate() {
        for (j, (_, sweep)) in SWEEPS.iter().enumerate() {
            if (i + j) % 2 == 0 {
                let (fi, fj) = (i as f32, j as f32);
                // Unfused products: the centres the scenarios were written and measured with.
                let (px, py, pz) = (0.28 * fi, 0.08 * fj, 0.3 * fj);
                let centre = Vec3::new(-0.45 + px, 0.1 + py, -0.3 + pz);
                mixed.push(make_tool(*kind, *sweep, centre, axis));
            }
        }
    }
    out.push(("mixed tools".to_string(), mixed));
    out
}

fn inside_planes(planes: &[GpuFacetPlane], p: Vec3) -> bool {
    planes
        .iter()
        .all(|pl| Vec3::from_array(pl.normal).dot(p) + pl.d <= 0.0)
}

fn any_tool_contains(tools: &[ToolPrimitive], p: Vec3) -> bool {
    tools.iter().any(|t| t.contains(p))
}

const fn tool_centre(tool: &ToolPrimitive) -> Vec3 {
    Vec3::new(tool.origin[0], tool.origin[1], tool.origin[2])
}

/// Rays from outside aimed around the tools, from inside the material, and from inside a
/// tool (within the polyhedron).
fn scenario_rays(rng: &mut Rng, planes: &[GpuFacetPlane], tools: &[ToolPrimitive]) -> Vec<Ray> {
    let mut rays = Vec::new();
    for i in 0..600_usize {
        let from = rng.unit_vec() * 4.0;
        let tool = &tools[i % tools.len()];
        let target = tool_centre(tool) + Vec3::new(rng.signed(), rng.signed(), rng.signed()) * 0.45;
        rays.push(Ray {
            origin: from,
            dir: (target - from).normalize(),
        });
    }
    for _ in 0..1_500 {
        let p = Vec3::new(
            rng.range(-0.9, 0.9),
            rng.range(-0.7, 0.4),
            rng.range(-0.9, 0.9),
        );
        if rays.len() >= 1_100 {
            break;
        }
        if inside_planes(planes, p) && !any_tool_contains(tools, p) {
            rays.push(Ray {
                origin: p,
                dir: rng.unit_vec(),
            });
        }
    }
    for i in 0..800_usize {
        let tool = &tools[i % tools.len()];
        let p = tool_centre(tool) + rng.unit_vec() * rng.range(0.0, 0.3);
        if inside_planes(planes, p) && any_tool_contains(tools, p) {
            rays.push(Ray {
                origin: p,
                dir: rng.unit_vec(),
            });
        }
    }
    rays
}

/// Seed of the rim-wedge ray generator: its own stream, so adding it leaves every other seeded
/// scenario ray where it was.
const WEDGE_SEED: u32 = 0x0BED_6E01;

/// Restart rays across the rim where a tool meets a facet, built like the wedge test of
/// `intersect_stone.rs`.
///
/// The bounce loop's `1e-4` restart can land in the sliver of material between a tool's rim and a
/// facet. Each ray starts `5e-5` outside the tool and `1e-4` below the facet, heading in-plane
/// into the tool. A rim that cannot be found for a draw (the tool does not reach that facet)
/// yields no ray.
fn rim_wedge_rays(rng: &mut Rng, planes: &[GpuFacetPlane], tools: &[ToolPrimitive]) -> Vec<Ray> {
    let mut rays = Vec::new();
    for tool in tools {
        let centre = tool_centre(tool);
        for _ in 0..24 {
            let facet = &planes[rng.next_u32() as usize % planes.len()];
            let normal = Vec3::from_array(facet.normal);
            let along = rng.unit_vec();
            let u = (along - normal * normal.dot(along)).normalize_or_zero();
            if u == Vec3::ZERO {
                continue;
            }
            // The centre projected onto the facet's plane, `1e-4` below it (inside the material).
            let foot = centre - normal * (normal.dot(centre) + facet.d);
            let below = |s: f32| foot + u * s - normal * 1e-4;
            if !tool.contains(below(0.0)) || tool.contains(below(1.0)) {
                continue;
            }
            let (mut inner, mut outer) = (0.0f32, 1.0f32);
            for _ in 0..30 {
                let mid = f32::midpoint(inner, outer);
                if tool.contains(below(mid)) {
                    inner = mid;
                } else {
                    outer = mid;
                }
            }
            let origin = below(inner) + u * 5e-5;
            if inside_planes(planes, origin) && !any_tool_contains(tools, origin) {
                rays.push(Ray { origin, dir: -u });
            }
        }
    }
    rays
}

/// Whether the CPU answer for `ray` survives a small nudge of its direction: same facet,
/// `t` within a relative `1e-3`, and the same entry/exit side (`base_side`, from
/// `intersect_stone_soa_side`). A knife-edge ray is one where GPU and CPU may legitimately land
/// on different sides of a tie.
fn cpu_hit_is_stable(
    ray: Ray,
    geom: StoneGeometry<'_>,
    base: Option<HitRecord>,
    (soa, prepared): (&crate::simd::PlanesSoA32, &PreparedTools),
    base_side: Option<bool>,
) -> bool {
    let dir = ray.dir.normalize();
    let across = dir.any_orthonormal_vector();
    let other = dir.cross(across);
    [across, -across, other, -other].into_iter().all(|side| {
        let nudged = Ray {
            origin: ray.origin,
            dir: (dir + side * NUDGE).normalize(),
        };
        let nudged_side = intersect_stone_soa_side(nudged, soa, geom.planes.len(), prepared)
            .and_then(|(_, entering)| entering);
        nudged_side == base_side
            && match (base, intersect_stone(nudged, geom)) {
                (None, None) => true,
                (Some(before), Some(after)) => {
                    before.facet_idx == after.facet_idx
                        && (before.t - after.t).abs() <= 1e-3 * (1.0 + before.t.abs())
                }
                _ => false,
            }
    })
}

/// Whether `contains` for `p` survives a `1e-4` nudge along each axis.
fn contains_is_stable(tools: &[ToolPrimitive], p: Vec3) -> bool {
    let base = any_tool_contains(tools, p);
    [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ]
    .into_iter()
    .all(|axis| any_tool_contains(tools, p + axis * 1e-4) == base)
}

/// `HitInfo::side` as the probe writes it, for the CPU's `Option<bool>` (`Some(true)` is an
/// entry into the material, `Some(false)` an exit): `HIT_SIDE_ENTRY` 1, `HIT_SIDE_EXIT` 2.
fn side_code(entering: Option<bool>) -> f32 {
    entering.map_or(0.0, |entering| if entering { 1.0 } else { 2.0 })
}

fn compare_hit(
    cpu: Option<HitRecord>,
    cpu_side: Option<bool>,
    gpu: &ProbeOut,
) -> Result<(), String> {
    let gpu_hit = gpu.a[0] > 0.5;
    match (cpu, gpu_hit) {
        (None, false) => Ok(()),
        (Some(c), false) => Err(format!(
            "CPU hit t={} facet {}, GPU missed",
            c.t, c.facet_idx
        )),
        (None, true) => Err(format!(
            "CPU missed, GPU hit t={} facet {}",
            gpu.a[1], gpu.a[2]
        )),
        (Some(c), true) => {
            // The probe writes a small non-negative facet id as an exact float.
            let facet = crate::cast::f32_to_usize(gpu.a[2]);
            let t = gpu.a[1];
            let normal = Vec3::new(gpu.b[0], gpu.b[1], gpu.b[2]);
            if facet != c.facet_idx {
                Err(format!(
                    "facet CPU {} vs GPU {facet} (t {} vs {t})",
                    c.facet_idx, c.t
                ))
            } else if (t - c.t).abs() > T_REL_TOLERANCE * (1.0 + c.t.abs()) {
                Err(format!("t CPU {} vs GPU {t} (facet {facet})", c.t))
            } else if (normal - c.normal).abs().max_element() > NORMAL_TOLERANCE {
                Err(format!(
                    "normal CPU {:?} vs GPU {normal:?} (facet {facet}, t {t})",
                    c.normal
                ))
            } else if (gpu.a[3] - side_code(cpu_side)).abs() > 0.5 {
                // The entry/exit `bounce_extend` adopts as `inside_gem`.
                Err(format!(
                    "side CPU {cpu_side:?} vs GPU code {} (facet {facet}, t {t})",
                    gpu.a[3]
                ))
            } else {
                Ok(())
            }
        }
    }
}

/// The tool-proximity test of `shading_normal_for_hit` (the four in-plane probes one radius
/// away), written with the CPU's `ToolPrimitive::contains`.
fn near_tool(tools: &[ToolPrimitive], point: Vec3, normal: Vec3) -> bool {
    let (t, b) = in_plane_basis(normal);
    [t, -t, b, -b]
        .into_iter()
        .any(|dir| any_tool_contains(tools, point + dir * ROUNDING_RADIUS))
}

/// The two in-plane probe directions of `shading_normal_for_hit` for a facet `normal`.
fn in_plane_basis(normal: Vec3) -> (Vec3, Vec3) {
    let a = if normal.x.abs() > 0.9 {
        Vec3::Y
    } else {
        Vec3::X
    };
    let t = (a - normal * normal.dot(a)).normalize_or_zero();
    (t, normal.cross(t))
}

/// Runs one scenario's intersection, containment and shading-normal queries.
fn check_scenario(
    probe: &ToolProbe<'_>,
    name: &str,
    planes: &[GpuFacetPlane],
    tools: &[ToolPrimitive],
    rng: &mut Rng,
    result: &mut ToolCheckResult,
) -> SelfCheck<()> {
    let geom = StoneGeometry { planes, tools };
    let soa = build_plane_soa(planes);
    let prepared = PreparedTools::new(tools);

    // Intersection. The rim-wedge restart rays start `5e-5` outside a tool, closer than the
    // `1e-4` containment nudge, so only the ordinary rays need a stable origin; each wedge ray is
    // compared (and counted in `rim_wedge_rays`) or counted as knife-edge like any other.
    let wedge_rays = rim_wedge_rays(&mut Rng(WEDGE_SEED), planes, tools);
    let ordinary_rays = scenario_rays(rng, planes, tools);
    let mut rays = Vec::new();
    let mut expected = Vec::new();
    let mut wedge_flags = Vec::new();
    let candidates = ordinary_rays
        .into_iter()
        .map(|ray| (ray, false))
        .chain(wedge_rays.into_iter().map(|ray| (ray, true)));
    for (ray, is_wedge) in candidates {
        let cpu = intersect_stone(ray, geom);
        // The side the CPU bounce loop adopts (`intersect_stone_soa_side`).
        let side = intersect_stone_soa_side(ray, &soa, planes.len(), &prepared)
            .and_then(|(_, entering)| entering);
        let origin_stable = is_wedge || contains_is_stable(tools, ray.origin);
        if origin_stable && cpu_hit_is_stable(ray, geom, cpu, (&soa, &prepared), side) {
            rays.push(ray);
            expected.push((cpu, side));
            wedge_flags.push(is_wedge);
        } else {
            result.excluded_knife_edge += 1;
        }
    }
    let cases: Vec<ProbeCase> = rays.iter().copied().map(ProbeCase::intersect).collect();
    let outs = probe.run(planes, tools, &cases)?;
    for (((ray, (cpu, side)), out), is_wedge) in
        rays.iter().zip(&expected).zip(&outs).zip(&wedge_flags)
    {
        result.compared += 1;
        if *is_wedge {
            result.rim_wedge_rays += 1;
        }
        if cpu.is_some_and(|h| h.facet_idx >= planes.len()) {
            result.tool_hits += 1;
        }
        if let Err(what) = compare_hit(*cpu, *side, out) {
            result.note(name, &format!("ray {ray:?}: {what}"));
        }
    }

    // Containment (`scene_any_tool_contains` vs `ToolPrimitive::contains`).
    let mut points = Vec::new();
    for i in 0..1_500_usize {
        let tool = &tools[i % tools.len()];
        let p = tool_centre(tool) + Vec3::new(rng.signed(), rng.signed(), rng.signed()) * 0.6;
        if contains_is_stable(tools, p) {
            points.push(p);
        } else {
            result.excluded_knife_edge += 1;
        }
    }
    let cases: Vec<ProbeCase> = points.iter().copied().map(ProbeCase::contains).collect();
    let outs = probe.run(planes, tools, &cases)?;
    for (p, out) in points.iter().zip(&outs) {
        result.compared += 1;
        let cpu = any_tool_contains(tools, *p);
        if (out.a[0] > 0.5) != cpu {
            result.note(
                name,
                &format!("contains {p:?}: CPU {cpu}, GPU {}", out.a[0]),
            );
        }
    }

    // Shading normal at the hits found above, and at in-plane points around each plane hit.
    let hits: Vec<(Vec3, usize, Vec3, Vec3)> = rays
        .iter()
        .zip(&expected)
        .filter_map(|(ray, (cpu, _))| {
            cpu.map(|h| (ray.origin + ray.dir * h.t, h.facet_idx, h.normal, ray.dir))
        })
        .take(600)
        .collect();
    check_shading(probe, name, planes, tools, &hits, result)
}

/// In-plane offsets of the extra shading probes, in rounding radii: just inside and just beyond
/// the radius at which `shading_normal_for_hit` looks for a tool, and half and one and a half
/// radii away.
const SHADING_RING_FACTORS: [f32; 4] = [0.5, 0.95, 1.05, 1.5];

/// The shading-normal queries at `hits` (point, facet, geometric normal, travel direction)
/// and, for every plane hit, at points [`SHADING_RING_FACTORS`] radii away in the facet's
/// plane, each with the hit's direction and with one that runs almost along the facet, so that
/// some bent normals face away from it.
///
/// A tool hit and a plane hit near a tool keep the geometric normal; any other plane hit gets
/// the planar edge rounding.
fn check_shading(
    probe: &ToolProbe<'_>,
    name: &str,
    planes: &[GpuFacetPlane],
    tools: &[ToolPrimitive],
    hits: &[(Vec3, usize, Vec3, Vec3)],
    result: &mut ToolCheckResult,
) -> SelfCheck<()> {
    let mut queries = hits.to_vec();
    for &(p, facet, n, travel) in hits.iter().filter(|hit| hit.1 < planes.len()) {
        let basis: [Vec3; 2] = in_plane_basis(n).into();
        for factor in SHADING_RING_FACTORS {
            for dir in basis {
                let at = p + dir * (factor * ROUNDING_RADIUS);
                queries.push((at, facet, n, travel));
                queries.push((at, facet, n, (dir - 0.05 * n).normalize()));
            }
        }
    }
    let cases: Vec<ProbeCase> = queries
        .iter()
        .map(|&(p, facet, n, travel)| ProbeCase::shading(p, facet, n, travel))
        .collect();
    let with_tools = probe.run(planes, tools, &cases)?;
    for (&(p, facet, n, travel), got) in queries.iter().zip(&with_tools) {
        // A probe point within 1e-4 of a tool boundary may land on either side on the GPU.
        if facet < planes.len() && !tools_clear_of_probes(tools, p, n) {
            result.excluded_knife_edge += 1;
            continue;
        }
        // A point about equally near two neighbour planes may blend toward either one.
        if facet < planes.len()
            && !near_tool(tools, p, n)
            && !nearest_plane_is_stable(planes, p, facet)
        {
            result.excluded_knife_edge += 1;
            continue;
        }
        // A ray about perpendicular to the bent normal may land on either side of the
        // facing limit on the GPU.
        if facet < planes.len() && near_facing_limit(planes, p, facet, n, travel) {
            result.excluded_knife_edge += 1;
            continue;
        }
        result.compared += 1;
        let got = Vec3::new(got.b[0], got.b[1], got.b[2]);
        // The planar rounding is the CPU's `shading_normal_near_edge`, not the same kernel run
        // without tools: an error in the megakernel's rounding must not agree with itself.
        let (expected, why, tolerance) = shading_expectation(planes, tools, (p, facet, n, travel));
        if (got - expected).abs().max_element() > tolerance {
            result.note(
                name,
                &format!("shading at {p:?} facet {facet}: GPU {got:?} != {why} {expected:?}"),
            );
        }
    }
    Ok(())
}

/// What the megakernel's `shading_normal_for_hit` must answer at a hit (point `p`, `facet`,
/// geometric normal `n`), its description and the per-component tolerance. A tool hit and a plane
/// hit near a tool keep the geometric normal; any other plane hit gets the CPU's
/// `shading_normal_near_edge` (never the same kernel run without tools).
fn shading_expectation(
    planes: &[GpuFacetPlane],
    tools: &[ToolPrimitive],
    (p, facet, n, travel): (Vec3, usize, Vec3, Vec3),
) -> (Vec3, &'static str, f32) {
    if facet >= planes.len() || near_tool(tools, p, n) {
        (n, "the geometric normal", 1e-5)
    } else {
        (
            shading_normal_near_edge(planes, p, facet, n, ROUNDING_RADIUS, travel),
            "the planar edge rounding",
            PLANAR_ROUNDING_TOLERANCE,
        )
    }
}

/// Whether `travel` is so close to perpendicular to the bent normal at `p` that rounding
/// decides which normal is used.
fn near_facing_limit(
    planes: &[GpuFacetPlane],
    p: Vec3,
    facet: usize,
    n: Vec3,
    travel: Vec3,
) -> bool {
    // A ray along `-n` faces every bent normal of this facet, so this is the bent one.
    let bent = shading_normal_near_edge(planes, p, facet, n, ROUNDING_RADIUS, -n);
    travel.dot(bent).abs() < 1e-4
}

/// Whether every shading probe point is clear (by `1e-4` in any axis nudge) of a tool
/// boundary, i.e. whether the tool-proximity decision is stable.
fn tools_clear_of_probes(tools: &[ToolPrimitive], point: Vec3, normal: Vec3) -> bool {
    let (t, b) = in_plane_basis(normal);
    [t, -t, b, -b]
        .into_iter()
        .all(|dir| contains_is_stable(tools, point + dir * ROUNDING_RADIUS))
}

/// Runs the Tier 2 check over every scenario against a live GPU.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when a probe dispatch or readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// On `wgpu` API misuse.
pub fn run(ctx: &GpuContext) -> SelfCheck<ToolCheckResult> {
    let planes = StandardGemCuts::standard_round_brilliant();
    let probe = ToolProbe::new(ctx);
    let mut rng = Rng(0x7001_C0DE);
    let mut result = ToolCheckResult::default();
    for (name, tools) in scenarios() {
        check_scenario(&probe, &name, &planes, &tools, &mut rng, &mut result)
            .in_check("tool_check::run")?;
    }
    ctx.check_no_failure("tool_check::run")?;
    Ok(result)
}

#[cfg(test)]
mod tests;
