//! The bounce loop's inside/outside state on a concave stone.
//!
//! `inside_gem` toggles at every crossing, and each ray restarts `1e-4` past the surface it
//! crossed. Where a tool meets a facet or another tool (a rim or a crease), a second surface can
//! lie within that `1e-4`. The restart then lands in the other medium, and the toggle names the
//! wrong one for the rest of the stretch. The loop takes the state from the intersection
//! (`intersect_stone_soa_side`), and `inner::debug_assert_inside_gem_matches_geometry` checks it
//! against the geometry in debug builds. The stone in the test below has a ball dimple on the
//! table and a cylinder tunnel through the crown; paths reach the rim rarely (estimated at about
//! one in 10^5, not counted here).

use crate::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::ToolPrimitive},
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            BACKDROP_GREY, Camera, LightingPreset, Ray, build_plane_soa,
            intersect_stone::intersect_stone_soa_side,
        },
    },
    renderer::{
        cpu_frame::trace_pixels_interleaved_geom,
        frame_scene::{FrameScene, PixelPartition, SampleRange},
    },
};
use glam::Vec3;

const SIZE: u32 = 48;
const SPP: u32 = 48;

/// A ball dimple centred on the table plane (so its rim is a circle on the table) and a
/// cylinder tunnel that opens into the dimple and leaves the stone through the crown.
fn dimple_and_tunnel() -> [ToolPrimitive; 2] {
    [
        ToolPrimitive::ball(Vec3::new(0.25, 0.32, 0.1), 0.22),
        ToolPrimitive::cylinder(
            Vec3::new(-0.3, 0.2, -0.2),
            Vec3::new(1.0, 0.0, 0.2).normalize(),
            0.08,
            0.5,
        ),
    ]
}

/// `true` when `p` is in the stone's material: inside every plane and outside every tool.
fn in_material(planes: &[GpuFacetPlane], tools: &[ToolPrimitive], p: Vec3) -> bool {
    planes
        .iter()
        .all(|plane| Vec3::from_array(plane.normal).dot(p) + plane.d <= 0.0)
        && !tools.iter().any(|tool| tool.contains(p))
}

/// One hit: the point, whether the stretch just before it is in the material at two probe
/// distances, and the side the intersection reports.
#[derive(Clone, Copy)]
struct Probe {
    point: Vec3,
    near: bool,
    far: bool,
    entering: bool,
}

/// What the probes say about the reported sides. Only a probe whose two classifications agree
/// decides anything.
#[derive(Debug, Default, PartialEq, Eq)]
struct Tally {
    entries: u32,
    exits: u32,
    ambiguous: u32,
    contradicted: u32,
}

impl Tally {
    const fn record(&mut self, probe: &Probe) {
        if probe.near != probe.far {
            self.ambiguous += 1;
        } else if probe.near == probe.entering {
            self.contradicted += 1;
        } else if probe.entering {
            self.entries += 1;
        } else {
            self.exits += 1;
        }
    }

    fn of(probes: &[Probe]) -> Self {
        let mut tally = Self::default();
        for probe in probes {
            tally.record(probe);
        }
        tally
    }

    /// Passes when no side is wrong and at least `floor` entries and `floor` exits were
    /// decided.
    const fn passes(&self, floor: u32) -> bool {
        self.contradicted == 0 && self.entries >= floor && self.exits >= floor
    }
}

/// The hits of `ray` through the stone, each restarted `1e-4` past the surface it crossed as
/// the bounce loop does.
fn walk(planes: &[GpuFacetPlane], tools: &[ToolPrimitive], mut ray: Ray) -> Vec<Probe> {
    let soa = build_plane_soa(planes);
    let prepared = crate::geometry::tool::PreparedTools::new(tools);
    let mut probes = Vec::new();
    for _ in 0..8 {
        let Some((hit, entering)) = intersect_stone_soa_side(ray, &soa, planes.len(), &prepared)
        else {
            break;
        };
        let entering = entering.expect("a stone with tools reports the side it walked to");
        if hit.t >= 1e-3 {
            probes.push(Probe {
                point: ray.origin + ray.dir * hit.t,
                near: in_material(planes, tools, ray.origin + ray.dir * (hit.t - 1e-4)),
                far: in_material(planes, tools, ray.origin + ray.dir * (hit.t - 2e-4)),
                entering,
            });
        }
        ray.origin += ray.dir * (hit.t + 1e-4);
    }
    probes
}

/// The height of a hit where it is known by hand, and whether the hit enters the material.
type Known = (Option<f32>, bool);

/// Segments through each tool shape whose sides are known by hand, and a
/// probe bank that is all ambiguous or has one wrong side. Counting disagreeing probes, or
/// accepting a flipped decided side, fails here.
#[test]
fn only_decided_probes_count_and_a_flipped_side_fails() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let [ball, cylinder] = dimple_and_tunnel();
    // Vertical rays: the table is at y = 0.32, the dimple floor at 0.32 - 0.22 and the
    // tunnel, on its own axis point, between 0.2 - 0.08 and 0.2 + 0.08.
    let cases: [(ToolPrimitive, f32, f32, f32, &[Known]); 4] = [
        (ball, 0.25, 0.1, -1.0, &[(Some(0.10), true), (None, false)]),
        (ball, 0.25, 0.1, 1.0, &[(None, true), (Some(0.10), false)]),
        (
            cylinder,
            -0.3,
            -0.2,
            -1.0,
            &[
                (Some(0.32), true),
                (Some(0.28), false),
                (Some(0.12), true),
                (None, false),
            ],
        ),
        (
            cylinder,
            -0.3,
            -0.2,
            1.0,
            &[
                (None, true),
                (Some(0.12), false),
                (Some(0.28), true),
                (Some(0.32), false),
            ],
        ),
    ];
    let mut bank = Vec::new();
    for (tool, x, z, up, known) in cases {
        let ray = Ray {
            origin: Vec3::new(x, -3.0 * up, z),
            dir: Vec3::new(0.0, up, 0.0),
        };
        let probes = walk(&planes, &[tool], ray);
        assert_eq!(probes.len(), known.len(), "x {x} z {z} up {up}");
        for (probe, &(height, entering)) in probes.iter().zip(known) {
            assert_eq!(probe.entering, entering, "at {:?}", probe.point);
            assert_eq!(probe.near, !entering, "at {:?}", probe.point);
            assert_eq!(probe.far, !entering, "at {:?}", probe.point);
            if let Some(height) = height {
                assert!((probe.point.y - height).abs() < 1e-3, "{:?}", probe.point);
            }
        }
        bank.extend(probes);
    }
    let decided = Tally {
        entries: 6,
        exits: 6,
        ambiguous: 0,
        contradicted: 0,
    };
    assert_eq!(Tally::of(&bank), decided);
    assert!(Tally::of(&bank).passes(6));

    // Disagreeing probes decide nothing, whatever side is reported.
    let ambiguous: Vec<Probe> = bank
        .iter()
        .map(|probe| Probe {
            far: !probe.near,
            ..*probe
        })
        .collect();
    let tally = Tally::of(&ambiguous);
    assert_eq!((tally.entries, tally.exits, tally.ambiguous), (0, 0, 12));
    assert!(!tally.passes(1), "an all-ambiguous bank proves nothing");

    // One wrong side among the decided probes fails, on either side.
    for flipped in [0, 1] {
        let mut wrong = bank.clone();
        wrong[flipped].entering = !wrong[flipped].entering;
        let tally = Tally::of(&wrong);
        assert_eq!(tally.contradicted, 1);
        assert!(!tally.passes(1), "probe {flipped}");
    }
}

/// The side the intersection reports against a point classification, in every build: straight
/// rays through the dimple and tunnel stone, each restarted `1e-4` past the surface it crossed as
/// the bounce loop does, and at every hit the stretch just before it is in the material exactly
/// when the intersection says the hit is an exit. A probe within a few `1e-4` of another surface
/// can classify either way, so the check applies only where two probes agree (the rule of the
/// loop's own debug check).
///
/// This is the loop's classification rule (two agreeing probes) run in every build.
#[test]
fn the_reported_side_matches_the_point_classification_on_a_concave_stone() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let tools = dimple_and_tunnel();
    let dir = Vec3::new(0.15, -1.0, 0.05).normalize();
    let mut tally = Tally::default();
    for ix in 0..48u16 {
        for iz in 0..48u16 {
            let origin = Vec3::new(
                (2.4 / 47.0f32).mul_add(f32::from(ix), -1.2),
                3.0,
                (2.4 / 47.0f32).mul_add(f32::from(iz), -1.2),
            );
            for probe in walk(&planes, &tools, Ray { origin, dir }) {
                tally.record(&probe);
                assert_eq!(
                    tally.contradicted, 0,
                    "ray {ix},{iz}: the hit at {:?} reports entering = {}, but the stretch \
                     before it is in the material = {}",
                    probe.point, probe.entering, probe.near
                );
            }
        }
    }
    assert!(
        tally.passes(101),
        "test premise: decided entries and exits are needed ({tally:?})"
    );
}

/// 48 x 48 pixels at 48 samples each. In a debug build every bounce checks the loop's state
/// against a point classification, which panics if the two disagree (for example after a
/// reflection off the table lands inside the dimple). That check is a `debug_assert`; the test
/// above runs the same comparison in every build, and this one proves that a full trace runs and
/// that the tools change the picture.
#[test]
fn a_dimple_and_tunnel_trace_without_losing_track_of_the_medium() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let soa = build_plane_soa(&planes);
    let material = GemMaterial::by_name("Diamond").expect("Diamond is a built-in material");
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let scene = FrameScene {
        camera: &camera,
        width: SIZE,
        height: SIZE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 8,
        environment: LightingPreset::LightTent
            .studio(1.0, 0.4, 0.35)
            .with_backdrop(BACKDROP_GREY),
    };
    let tools = dimple_and_tunnel();
    let whole_frame = PixelPartition {
        first_pixel: 0,
        stride: 1,
    };
    let samples = SampleRange {
        offset: 0,
        count: SPP,
    };
    let cut = trace_pixels_interleaved_geom(
        &scene,
        &tools,
        Fluorescence::none(),
        &soa,
        whole_frame,
        samples,
    )
    .expect("a valid frame");
    let flat = trace_pixels_interleaved_geom(
        &scene,
        &[],
        Fluorescence::none(),
        &soa,
        whole_frame,
        samples,
    )
    .expect("a valid frame");

    assert_eq!(cut.len(), (SIZE * SIZE) as usize);
    assert!(cut.iter().all(|p| p.is_finite()), "a non-finite pixel");
    // The test premise: the tools change the picture.
    assert_ne!(
        cut.iter().map(|p| p.y).sum::<f32>().to_bits(),
        flat.iter().map(|p| p.y).sum::<f32>().to_bits(),
        "the dimple and tunnel must show in the picture"
    );
}
