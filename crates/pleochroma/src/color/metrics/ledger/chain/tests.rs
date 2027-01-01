//! The chain of a cell on slabs, whose returns are worked out by hand, and on whole poses.
//!
//! A slab has parallel faces, so a ray meets every face in one plane of incidence: the s and p
//! light never mix, and every weight is a product of the two reflectances of that angle.

use glam::{DVec3, Vec3};

use super::{super::test_stones::designs, *};
use crate::{
    cast::f64_to_f32,
    color::metrics::{
        CellSquare, Ledger, LedgerSink, PathEvent, PoseFrame, path_events, silhouette_half_extent,
        view_cell_ray,
    },
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::{AbsorptionUnit, GemMaterial},
        raytracer::camera::FACE_UP_PITCH,
        zoning::{Zone, ZoneAbsorption, ZoneFrame, ZoneShape, ZonedAbsorption},
    },
};

use PathEvent::{Passes, Reflects};

mod birefringent;
mod concave;
mod frost;

/// The box with the given half sides; its planes are +X, -X, +Y (surface 2, the top), -Y (3,
/// the bottom), +Z and -Z.
fn box_planes(hx: f32, hy: f32, hz: f32) -> Vec<GpuFacetPlane> {
    [
        (Vec3::X, hx),
        (Vec3::NEG_X, hx),
        (Vec3::Y, hy),
        (Vec3::NEG_Y, hy),
        (Vec3::Z, hz),
        (Vec3::NEG_Z, hz),
    ]
    .into_iter()
    .map(|(normal, half)| GpuFacetPlane::new(normal, -half))
    .collect()
}

/// `planes` enlarged a thousandfold: the same normals, a thousand times the offsets.
fn thousandfold(planes: &[GpuFacetPlane]) -> Vec<GpuFacetPlane> {
    enlarged(planes, 1000.0)
}

/// `planes` with the same normals and `factor` times the offsets.
fn enlarged(planes: &[GpuFacetPlane], factor: f32) -> Vec<GpuFacetPlane> {
    planes
        .iter()
        .map(|plane| {
            let mut enlarged = *plane;
            enlarged.d *= factor;
            enlarged
        })
        .collect()
}

/// A colorless stone of index 1.544 at every wavelength.
fn glass() -> GemMaterial {
    GemMaterial::new_custom("slab", 1.544, 0.0, 0.0, [0.0, 0.0, 0.0])
}

/// A uniaxial pleochroic stone without birefringence, its optic axis along `c_axis`.
fn pleochroic(c_axis: Vec3) -> GemMaterial {
    let mut material = GemMaterial::sapphire();
    material.birefringence_delta = 0.0;
    material.uniaxial_extraordinary_dispersion = None;
    material.absorption = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::new(580.0, 60.0, 0.5)],
        vec![AbsorptionBand::new(450.0, 50.0, 0.5)],
    );
    material.c_axis = c_axis;
    material
}

/// [`glass`] with a colored zone where `x >= 0` mm, at `scale` millimetres per model unit.
fn zoned(scale: f32) -> GemMaterial {
    let color = AbsorptionTensor::isotropic(vec![AbsorptionBand::new(540.0, 80.0, 0.2)]);
    let zoning = ZonedAbsorption {
        frame: ZoneFrame::IDENTITY,
        base: ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new())),
        zones: vec![Zone {
            shape: ZoneShape::HalfSpace {
                normal: DVec3::X,
                offset: 0.0,
            },
            absorption: ZoneAbsorption::per_mm(color),
        }],
        boundary_softness_mm: 0.0,
        follows_axis: false,
    };
    let mut material = glass()
        .with_zoning(zoning)
        .with_absorption_path_scale(scale);
    material.absorption_unit = AbsorptionUnit::PerMm;
    material
}

fn prepare<'a>(planes: &'a [GpuFacetPlane], material: &GemMaterial) -> PreparedEval<'a> {
    PreparedEval::new(StoneGeometry::planes_only(planes), material).expect("planes")
}

/// The ray that meets the point `entry` of the top face at `degrees` from its normal, in the
/// xy plane, travelling towards +x.
fn oblique(entry: Vec3, degrees: f32, distance: f32) -> Ray {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let dir = Vec3::new(sin, -cos, 0.0);
    Ray {
        origin: entry - dir * distance,
        dir,
    }
}

/// The reflectances of a face of a slab of index `index` for light at `degrees` outside, and
/// the cosine of the angle inside. They are the angle forms of the Fresnel equations, the same
/// from either side of a face.
struct SlabAngle {
    r_perp: f64,
    r_par: f64,
    sin_inside: f64,
    cos_inside: f64,
}

impl SlabAngle {
    fn new(index: f64, degrees: f64) -> Self {
        let outside = degrees.to_radians();
        let sin_inside = outside.sin() / index;
        let inside = sin_inside.asin();
        let (difference, sum) = (outside - inside, outside + inside);
        Self {
            r_perp: (difference.sin() / sum.sin()).powi(2),
            r_par: (difference.tan() / sum.tan()).powi(2),
            sin_inside,
            cos_inside: inside.cos(),
        }
    }

    fn glare(&self) -> f64 {
        f64::midpoint(self.r_perp, self.r_par)
    }

    /// The weight of the `exit`-th leaf that left the stone, from 1: two transmissions and
    /// `exit - 1` reflections per channel.
    fn exit(&self, exit: i32) -> f64 {
        let (t_perp, t_par) = (1.0 - self.r_perp, 1.0 - self.r_par);
        f64::midpoint(
            t_perp * t_perp * self.r_perp.powi(exit - 1),
            t_par * t_par * self.r_par.powi(exit - 1),
        )
    }

    /// What is still inside after `exits` leaves.
    fn inside(&self, exits: i32) -> f64 {
        f64::midpoint(
            (1.0 - self.r_perp) * self.r_perp.powi(exits),
            (1.0 - self.r_par) * self.r_par.powi(exits),
        )
    }
}

fn close(value: f32, expected: f64, tolerance: f64, what: &str) {
    assert!(
        (f64::from(value) - expected).abs() < tolerance,
        "{what}: {value} against {expected}"
    );
}

fn events(buffers: &CellBuffers, leaf: &Leaf) -> Vec<(u16, PathEvent)> {
    let start = usize::from(leaf.path_start);
    path_events(&buffers.facets[start..start + usize::from(leaf.path_len)]).collect()
}

fn unresolved_of(outcome: CellOutcome) -> f32 {
    match outcome {
        CellOutcome::Traced { unresolved } => unresolved,
        CellOutcome::Miss => panic!("the ray misses the stone"),
    }
}

/// A4/02: fails when a slab loses or reorders a return, books a wrong path, length, direction
/// or exit cosine, or leaves the restart offset out of the length.
///
/// At normal incidence a face of index 1.544 reflects `R = ((n-1)/(n+1))^2 = 0.04573`. The
/// glare is `R`; the leaves that left are `T^2`, `T^2 R`, `T^2 R^2` after one, two and three
/// crossings of the unit thickness; `T R^3 = 9.1e-5` is below the cutoff and unresolved.
#[test]
fn a_slab_gives_its_known_returns() {
    let planes = box_planes(1.0, 0.5, 1.0);
    let material = glass();
    let eval = prepare(&planes, &material);
    let mut buffers = CellBuffers::new(false);
    let ray = Ray {
        origin: Vec3::new(0.25, 5.0, 0.125),
        dir: Vec3::NEG_Y,
    };
    let unresolved = unresolved_of(trace_cell(&eval, ray, &mut buffers));

    let n = f64::from(1.544_f32);
    let r = ((n - 1.0) / (n + 1.0)).powi(2);
    let t = 1.0 - r;
    close(unresolved, t * r * r * r, 1.0e-6, "unresolved");
    let weights = [r, t * t, t * t * r, t * t * r * r];
    let paths = [
        vec![(2, Reflects)],
        vec![(2, Passes), (3, Passes)],
        vec![(2, Passes), (3, Reflects), (2, Passes)],
        vec![(2, Passes), (3, Reflects), (2, Reflects), (3, Passes)],
    ];
    assert_eq!(buffers.leaves.len(), 4);
    for (at, leaf) in buffers.leaves.iter().enumerate() {
        let up = at % 2 == 0;
        let kind = if at == 0 {
            LeafKind::Glare
        } else {
            LeafKind::Refracted
        };
        close(leaf.weight, weights[at], 1.0e-6, "weight");
        close(
            leaf.len,
            f64::from(u8::try_from(at).expect("small")),
            1.0e-6,
            "len",
        );
        close(leaf.exit_cos, 1.0, 1.0e-6, "exit cosine");
        assert_eq!(leaf.kind, kind, "leaf {at}");
        assert_eq!(
            leaf.dir,
            if up { Vec3::Y } else { Vec3::NEG_Y },
            "leaf {at}"
        );
        assert_eq!(leaf.down_facing, !up, "leaf {at}");
        assert_eq!(leaf.exit_facet, if up { 2 } else { 3 }, "leaf {at}");
        assert_eq!(usize::from(leaf.reflections), at.saturating_sub(1));
        assert_eq!(events(&buffers, leaf), paths[at], "leaf {at}");
        assert_eq!([leaf.ray, u8::from(leaf.guest)], [0, 0]);
    }
    assert_eq!(buffers.paths.len(), 0);
}

/// Fails when the chain stops at another share than the cutoff, on the wrong side of it, or
/// runs a segment more or less than its cap.
///
/// On the slab at normal incidence the light inside after `k` exits is `T R^k`: 0.954,
/// 0.0436, 0.001995, 0.0000912. A cutoff of 0.0019 follows the third, one of 0.0021 does not.
#[test]
fn the_chain_stops_at_the_cutoff_and_the_segment_cap() {
    let planes = box_planes(1.0, 0.5, 1.0);
    let material = glass();
    let eval = prepare(&planes, &material);
    let n = f64::from(1.544_f32);
    let r = ((n - 1.0) / (n + 1.0)).powi(2);
    let t = 1.0 - r;
    let ray = Ray {
        origin: Vec3::new(0.25, 5.0, 0.125),
        dir: Vec3::NEG_Y,
    };
    let mut buffers = CellBuffers::new(false);
    for (cutoff, max_segments, exits) in [
        (CHAIN_CUTOFF, CHAIN_MAX_SEGMENTS, 3),
        (0.0019, CHAIN_MAX_SEGMENTS, 3),
        (0.0021, CHAIN_MAX_SEGMENTS, 2),
        (CHAIN_CUTOFF, 2, 2),
        (CHAIN_CUTOFF, 1, 1),
        (CHAIN_CUTOFF, 0, 0),
    ] {
        let limits = ChainLimits {
            cutoff,
            max_segments,
            ..FIGURE_LIMITS
        };
        let unresolved = unresolved_of(trace_within(limits, &eval, ray, &mut buffers));
        assert_eq!(buffers.leaves.len(), exits + 1, "{limits:?}");
        let exits = i32::try_from(exits).expect("small");
        close(unresolved, t * r.powi(exits), 1.0e-6, "unresolved");
    }
    assert_eq!(FIGURE_LIMITS.cutoff.to_bits(), CHAIN_CUTOFF.to_bits());
    assert_eq!(FIGURE_LIMITS.max_segments, CHAIN_MAX_SEGMENTS);
    assert_eq!(FIGURE_LIMITS.max_events, CHAIN_MAX_SURFACE_EVENTS);
}

/// A4/01 and A4/02: fails when a totally reflected hit emits a leaf, when the vector is not
/// carried as one polarized vector from hit to hit, or when a length or direction is wrong.
///
/// Light enters the top at 60 degrees, 0.2 from the side face +X, and runs inside at
/// `asin(sin 60 / 1.544) = 34.1` degrees. It meets the side at `90 - 34.1 = 55.9` degrees,
/// above the critical 40.4, and is reflected whole; the plane of incidence is the same on
/// every face. The exits are those of the slab: `(Ts^2 Rs^(k-1) + Tp^2 Rp^(k-1)) / 2` with
/// the angle forms at 60 degrees (a chain of unpolarized means would give another second
/// leaf), and each crossing of the unit thickness is `1 / cos 34.1` long.
#[test]
fn an_oblique_ray_keeps_its_polarization_through_a_total_reflection() {
    let planes = box_planes(1.0, 0.5, 1.0);
    let material = glass();
    let eval = prepare(&planes, &material);
    let angle = SlabAngle::new(f64::from(1.544_f32), 60.0);
    let mut buffers = CellBuffers::new(false);
    let ray = oblique(Vec3::new(0.8, 0.5, 0.125), 60.0, 10.0);
    let unresolved = unresolved_of(trace_cell(&eval, ray, &mut buffers));

    close(unresolved, angle.inside(4), 1.0e-6, "unresolved");
    assert_eq!(buffers.leaves.len(), 5);
    close(buffers.leaves[0].weight, angle.glare(), 1.0e-6, "glare");
    for (exit, leaf) in (1..).zip(&buffers.leaves[1..]) {
        close(leaf.weight, angle.exit(exit), 1.0e-6, "weight");
        let len = f64::from(exit) / angle.cos_inside;
        close(leaf.len, len, 1.0e-5, "len");
        close(leaf.exit_cos, 0.5, 1.0e-5, "exit cosine");
        assert!(leaf.exit_facet == 2 || leaf.exit_facet == 3, "{leaf:?}");
    }
    let first = &buffers.leaves[1];
    assert_eq!(
        events(&buffers, first),
        [(2, Passes), (0, Reflects), (3, Passes)]
    );
    assert_eq!(first.reflections, 1);
    let expected = Vec3::new(-(60.0_f32.to_radians().sin()), -0.5, 0.0);
    assert!(first.dir.distance(expected) < 1.0e-6, "{}", first.dir);
}

/// Fails when a ray that misses is traced, or when light that meets no facet from inside is
/// dropped instead of unresolved.
#[test]
fn a_miss_has_no_leaves_and_a_lost_ray_is_unresolved() {
    let planes = box_planes(1.0, 0.5, 1.0);
    let material = glass();
    let eval = prepare(&planes, &material);
    let mut buffers = CellBuffers::new(false);
    let past = Ray {
        origin: Vec3::new(3.0, 5.0, 0.0),
        dir: Vec3::NEG_Y,
    };
    assert_eq!(trace_cell(&eval, past, &mut buffers), CellOutcome::Miss);
    assert!(buffers.leaves.is_empty() && buffers.facets.is_empty());

    // Above the stone and going up: there is no facet ahead.
    let mut chain = Chain::new(FIGURE_LIMITS, &eval, &mut buffers);
    chain.follow(Branch {
        origin: Vec3::new(0.0, 5.0, 0.0),
        dir: Vec3::Y,
        stokes: StokesVector::unpolarized(0.7),
        plane_normal: None,
        segments: 0,
        len: 0.0,
        stretches: 1,
        record: LeafPaths::NONE,
        path_start: 0,
    });
    assert_eq!(chain.unresolved.to_bits(), 0.7_f32.to_bits());
    assert_eq!(buffers.leaves.len(), 0);
}

/// The ledger of one pose of `eval`, with side records when `keeps_paths`.
fn pose(eval: &PreparedEval<'_>, yaw: f32, pitch: f32, keeps_paths: bool) -> Ledger {
    let grid = 48;
    let frame = PoseFrame::of(yaw, pitch);
    let half = silhouette_half_extent(eval.outline(), frame);
    let radius = eval.outline().radius();
    let square = CellSquare {
        center: frame,
        grid,
        half,
        half_cell_shift: false,
    };
    let mut ledger = Ledger::new(square, frame, radius);
    if keeps_paths {
        ledger = ledger.with_paths();
    }
    let mut buffers = CellBuffers::new(ledger.wants_paths());
    for j in 0..grid {
        for i in 0..grid {
            let ray =
                view_cell_ray(frame, half, radius, grid, i, j, false).expect("a cell of the grid");
            match trace_cell(eval, ray, &mut buffers) {
                CellOutcome::Miss => ledger.miss(i, j),
                CellOutcome::Traced { unresolved } => ledger.cell(
                    i,
                    j,
                    &buffers.leaves,
                    &buffers.paths,
                    &buffers.facets,
                    unresolved,
                ),
            }
        }
    }
    ledger
}

fn tilted() -> f32 {
    FACE_UP_PITCH - 30.0_f32.to_radians()
}

/// Fails when the leaves and the unresolved share of some cell do not add up to its incident
/// light.
#[test]
fn every_cell_conserves_energy() {
    let material = GemMaterial::diamond();
    for (name, planes) in designs() {
        let eval = prepare(&planes, &material);
        for pitch in [FACE_UP_PITCH, tilted()] {
            let ledger = pose(&eval, 0.0, pitch, false);
            let mut on_stone = 0;
            let mut left = 0;
            for cell in ledger.cells.iter().filter(|cell| cell.on_stone) {
                on_stone += 1;
                let leaves = ledger.leaves_of(cell);
                assert_eq!(leaves.first().map(|leaf| leaf.kind), Some(LeafKind::Glare));
                left += leaves.len() - 1;
                let total: f64 = leaves
                    .iter()
                    .map(|leaf| f64::from(leaf.weight))
                    .sum::<f64>()
                    + f64::from(cell.unresolved);
                assert!((total - 1.0).abs() < 1.0e-5, "{name} at {pitch}: {total}");
            }
            assert!(on_stone > 48 * 48 / 4, "{name}: {on_stone} cells");
            assert!(
                left > on_stone,
                "{name}: {left} leaves left {on_stone} cells"
            );
        }
    }
}

/// Fails when an enlarged stone is traced otherwise than the original: a restart offset or a
/// self-hit distance that does not grow with the stone, or any other absolute length in the
/// chain.
///
/// The offsets of the same planes times 1024 give the same directions and weights and 1024
/// times the lengths, bit for bit: a power of two scales every length without rounding, so no
/// ray that passes next to an edge or the cutoff can fall on its other side. The restart offset
/// is `1e-4` girdle half-widths of each.
#[test]
fn an_enlarged_stone_gives_the_same_leaves() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let large_planes = enlarged(&planes, 1024.0);
    let material = pleochroic(Vec3::new(0.3, 1.0, 0.2).normalize());
    let (small, large) = (
        prepare(&planes, &material),
        prepare(&large_planes, &material),
    );
    for eval in [&small, &large] {
        let mut buffers = CellBuffers::new(false);
        let restart = Chain::new(FIGURE_LIMITS, eval, &mut buffers).restart;
        let expected = f64::from(eval.outline().half_width()) * 1.0e-4;
        close(restart, expected, expected * 1.0e-6, "restart");
    }
    let one = pose(&small, 0.3, tilted(), true);
    let other = pose(&large, 0.3, tilted(), true);
    assert_eq!(one.facets, other.facets);
    assert_eq!(one.leaves.len(), other.leaves.len());
    assert!(one.leaves.len() > 1000);
    for (a, b) in one.cells.iter().zip(&other.cells) {
        assert_eq!([a.leaf_count, a.facet_count], [b.leaf_count, b.facet_count]);
        assert_eq!(a.unresolved.to_bits(), b.unresolved.to_bits());
    }
    for (at, (a, b)) in one.leaves.iter().zip(&other.leaves).enumerate() {
        assert_eq!(
            a.weight.to_bits(),
            b.weight.to_bits(),
            "leaf {at}: {a:?} {b:?}"
        );
        assert_eq!(a.dir, b.dir, "leaf {at}");
        assert_eq!([a.exit_facet, a.path_len], [b.exit_facet, b.path_len]);
        assert_eq!(
            (a.len * 1024.0).to_bits(),
            b.len.to_bits(),
            "leaf {at}: {a:?} {b:?}"
        );
    }
}

/// A4/03, the oblique and zoned paths: fails when a side record misses or doubles a segment,
/// reads the wrong principal axis or zone, or does not scale with the stone, and when the
/// cutoff lies on the wrong side.
///
/// One ray enters a slab at 60 degrees, at `x = -1`, and leaves the thickness 1 per segment
/// going towards +x. With the optic axis along z, across the plane of incidence, unpolarized
/// light has half of every segment on it. A colored zone fills `x >= 0`: the first
/// `1 / sin(inside)` of a path lies in the base zone, the rest in the colored one.
#[test]
fn scale_preserves_power_and_scales_path() {
    let planes = box_planes(20.0, 0.5, 20.0);
    let enlarged = thousandfold(&planes);
    let entry = Vec3::new(-1.0, 0.5, 0.125);
    for (factor, planes) in [(1.0_f32, &planes), (1000.0, &enlarged)] {
        let ray = oblique(entry * factor, 60.0, 10.0 * factor);
        for material in [pleochroic(Vec3::Z), zoned(1.0 / factor)] {
            let eval = prepare(planes, &material);
            let index = f64::from(material.dispersion.evaluate(589.3));
            let angle = SlabAngle::new(index, 60.0);
            let mut buffers = CellBuffers::new(true);
            trace_cell(&eval, ray, &mut buffers);
            assert_eq!(buffers.paths.len(), buffers.leaves.len());
            assert_eq!(buffers.paths[0], LeafPaths::NONE);
            close(buffers.leaves[0].weight, angle.glare(), 1.0e-6, "glare");
            for (exit, (leaf, record)) in
                (1..).zip(buffers.leaves.iter().zip(&buffers.paths).skip(1))
            {
                close(leaf.weight, angle.exit(exit), 1.0e-6, "weight");
                assert_eq!(
                    events(&buffers, leaf).len(),
                    1 + usize::try_from(exit).expect("small")
                );
                let len = f64::from(factor) * f64::from(exit) / angle.cos_inside;
                let slack = 1.0e-4 * len;
                close(leaf.len, len, slack, "len");
                let zones = record.zones.map(|zone| zone.iter().sum::<f32>());
                if material.zoning.is_some() {
                    let base = len.min(f64::from(factor) / angle.sin_inside);
                    close(zones[0], base, slack, "base zone");
                    close(zones[1], len - base, slack, "colored zone");
                    assert_eq!(record.principal.map(f32::to_bits), [0; 3]);
                } else {
                    close(record.principal.iter().sum(), len, slack, "axes");
                    close(record.principal[2], 0.5 * len, slack, "optic axis");
                }
            }
            // The light inside after two exits, on both sides of the cutoff.
            let second = f64_to_f32(angle.inside(2));
            for (cutoff, exits) in [(second * 1.02, 2), (second * 0.98, 3)] {
                let limits = ChainLimits {
                    cutoff,
                    ..FIGURE_LIMITS
                };
                trace_within(limits, &eval, ray, &mut buffers);
                assert_eq!(buffers.leaves.len(), exits + 1, "cutoff {cutoff}");
            }
        }
    }
}

/// Fails when a side record of a real stone does not add up to the path of its leaf, or glare
/// has a record.
#[test]
fn the_side_record_splits_the_whole_path() {
    let material = pleochroic(Vec3::new(0.3, 1.0, 0.2).normalize());
    for (name, planes) in designs() {
        let eval = prepare(&planes, &material);
        let ledger = pose(&eval, 0.0, FACE_UP_PITCH, true);
        assert_eq!(ledger.paths.len(), ledger.leaves.len(), "{name}");
        let mut checked = 0;
        for (leaf, record) in ledger.leaves.iter().zip(&ledger.paths) {
            if leaf.kind == LeafKind::Glare {
                assert_eq!(*record, LeafPaths::NONE, "{name}");
                continue;
            }
            checked += 1;
            let split: f32 = record.principal.iter().sum();
            assert!(
                (split - leaf.len).abs() <= 1.0e-4 * leaf.len,
                "{name}: {split} against {}",
                leaf.len
            );
        }
        assert!(checked > 500, "{name}: {checked}");
    }
}

/// Fails when records are filled for a sink that does not ask, or for a material that has
/// nothing to split.
#[test]
fn a_trace_that_is_not_asked_fills_no_record() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let ray = Ray {
        origin: Vec3::new(0.3, 5.0, 0.2),
        dir: Vec3::NEG_Y,
    };
    for (material, asks) in [(pleochroic(Vec3::X), false), (glass(), true)] {
        let eval = prepare(&planes, &material);
        let mut buffers = CellBuffers::new(asks);
        trace_cell(&eval, ray, &mut buffers);
        assert!(buffers.leaves.len() > 1, "{}", material.name);
        assert!(buffers.paths.is_empty(), "{}", material.name);
    }
    // The control: the pleochroic stone with a sink that asks.
    let material = pleochroic(Vec3::X);
    let eval = prepare(&planes, &material);
    let mut buffers = CellBuffers::new(true);
    trace_cell(&eval, ray, &mut buffers);
    assert_eq!(buffers.paths.len(), buffers.leaves.len());
}

/// What a leaf holds, for a bit for bit comparison.
fn leaf_bits(leaf: &Leaf) -> ([u32; 6], [u16; 3], [u8; 2], LeafKind, [bool; 3]) {
    let [x, y, z] = leaf.dir.to_array();
    (
        [x, y, z, leaf.weight, leaf.exit_cos, leaf.len].map(f32::to_bits),
        [leaf.exit_facet, leaf.path_start, leaf.path_len],
        [leaf.reflections, leaf.ray],
        leaf.kind,
        [leaf.down_facing, leaf.guest, leaf.unsplit],
    )
}

/// Fails when keeping the side records changes a leaf, a facet entry or the unresolved share.
#[test]
fn the_leaves_do_not_depend_on_the_side_record() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = pleochroic(Vec3::new(0.3, 1.0, 0.2).normalize());
    let eval = prepare(&planes, &material);
    let without = pose(&eval, 0.0, tilted(), false);
    let with = pose(&eval, 0.0, tilted(), true);
    assert!(without.paths.is_empty() && !with.paths.is_empty());
    assert_eq!(without.cells, with.cells);
    assert_eq!(without.facets, with.facets);
    assert_eq!(
        without.leaves.iter().map(leaf_bits).collect::<Vec<_>>(),
        with.leaves.iter().map(leaf_bits).collect::<Vec<_>>()
    );
}
