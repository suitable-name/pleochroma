//! Frosted facets: the one branch of the production sampler takes all of the light.

use super::*;
use crate::{
    color::metrics::{
        FinishedStone,
        frosted::{FrostedEvent, frosted_event},
        stone_arena::refract_into,
    },
    optics::raytracer::FacetFinish,
};

/// The index of [`glass`].
const INDEX: f32 = 1.544;

fn prepare_finished<'a>(
    planes: &'a [GpuFacetPlane],
    finishes: &'a [FacetFinish],
    material: &GemMaterial,
) -> PreparedEval<'a> {
    PreparedEval::new_finished(
        FinishedStone::new(StoneGeometry::planes_only(planes), finishes),
        material,
    )
    .expect("planes")
}

/// The finishes of a box with only `surface` frosted.
fn only(surface: usize) -> Vec<FacetFinish> {
    (0..6)
        .map(|at| {
            if at == surface {
                FacetFinish::Frosted
            } else {
                FacetFinish::Polished
            }
        })
        .collect()
}

/// The `step`-th candidate ray at `degrees` onto the top of the wide slab.
fn candidate(step: u16, degrees: f32) -> Ray {
    let x = f32::from(step).mul_add(0.01, -3.0);
    oblique(Vec3::new(x, 0.5, 0.125), degrees, 10.0)
}

/// The seed of the frosted draws of the ray that meets the stone of `eval`.
fn seed_of(eval: &PreparedEval<'_>, ray: Ray) -> u32 {
    let hit = eval.stone().intersect(ray).expect("a hit");
    path_seed(ray.origin + hit.t * ray.dir, ray.dir)
}

/// The direction outside of light that leaves a horizontal face of glass along `inside`.
fn refracted_out(inside: Vec3) -> Vec3 {
    let (x, z) = (inside.x * INDEX, inside.z * INDEX);
    let y = x.mul_add(-x, z.mul_add(-z, 1.0)).sqrt();
    Vec3::new(x, y.copysign(inside.y), z)
}

/// The mean reflectance of a face for unpolarized light that runs inside along `inside`.
fn reflectance_inside(inside: Vec3) -> f64 {
    let sin_inside = f64::from(inside.x.hypot(inside.z));
    let index = f64::from(INDEX);
    let degrees = (index * sin_inside).asin().to_degrees();
    SlabAngle::new(index, degrees).glare()
}

/// Whether a direction is steep enough to leave a face partly and not too close to the normal
/// for the angle forms.
fn steep(dir: Vec3) -> bool {
    (0.82..0.999).contains(&dir.y.abs())
}

/// The frosted entry: a frosted top over a polished slab, both outcomes of the draw.
fn entry_frost() {
    let planes = box_planes(20.0, 0.5, 20.0);
    let finishes = only(2);
    let material = glass();
    let frosted = prepare_finished(&planes, &finishes, &material);
    let polished = prepare(&planes, &material);
    let mut found = [false; 2];
    for step in 0..600 {
        let ray = candidate(step, 30.0);
        let cos_i = -ray.dir.y;
        let sin2_t = cos_i.mul_add(-cos_i, 1.0) / (INDEX * INDEX);
        let seed = seed_of(&frosted, ray);
        let event = frosted_event((1.0, INDEX), cos_i, sin2_t, (Vec3::Y, ray.dir), seed, 0);
        let outcome = usize::from(event.crossed);
        if found[outcome] || (event.crossed && !steep(event.dir)) {
            continue;
        }
        found[outcome] = true;
        check_entry(&frosted, &polished, ray, event);
    }
    assert_eq!(
        found, [true; 2],
        "a reflection and a transmission at the entry"
    );
}

fn check_entry(
    frosted: &PreparedEval<'_>,
    polished: &PreparedEval<'_>,
    ray: Ray,
    event: FrostedEvent,
) {
    let mut smooth = CellBuffers::new(false);
    trace_cell(polished, ray, &mut smooth);
    let mut buffers = CellBuffers::new(false);
    let unresolved = unresolved_of(trace_cell(frosted, ray, &mut buffers));
    let first = buffers.leaves[0];
    if event.crossed {
        // No glare: the first leaf has been through the stone, with all of the light less
        // what the polished bottom sends back.
        assert_eq!(first.kind, LeafKind::Refracted);
        assert_eq!(events(&buffers, &first), [(2, Passes), (3, Passes)]);
        let weight = 1.0 - reflectance_inside(event.dir);
        close(first.weight, weight, 1.0e-5, "weight");
        close(first.len, f64::from(-event.dir.y).recip(), 1.0e-5, "len");
        assert!(first.dir.distance(refracted_out(event.dir)) < 1.0e-5);
        assert_eq!(smooth.leaves[0].kind, LeafKind::Glare);
    } else {
        assert_eq!(buffers.leaves.len(), 1);
        assert_eq!(first.kind, LeafKind::Glare);
        assert_eq!(first.weight.to_bits(), 1.0_f32.to_bits());
        assert_eq!(unresolved.to_bits(), 0.0_f32.to_bits());
        assert_eq!(first.len.to_bits(), 0.0_f32.to_bits());
        assert_eq!(events(&buffers, &first), [(2, Reflects)]);
        assert_eq!(buffers.facets, [2]);
        assert!(first.dir.distance(event.dir) < 1.0e-5, "{}", first.dir);
        assert!(first.dir.distance(smooth.leaves[0].dir) > 1.0e-3);
        assert!(smooth.leaves.len() > 1);
    }
}

/// The frosted hit inside: a polished top over a frosted bottom. The light meets the bottom
/// below unit power and polarized, both outcomes of the draw.
fn inside_frost() {
    let planes = box_planes(20.0, 0.5, 20.0);
    let finishes = only(3);
    let material = glass();
    let frosted = prepare_finished(&planes, &finishes, &material);
    let mut found = [false; 2];
    for step in 0..600 {
        let ray = candidate(step, 60.0);
        let (inside, _) = refract_into(ray.dir, Vec3::Y, -ray.dir.y, INDEX).expect("enters");
        let cos_i = -inside.y;
        let sin2_t = (INDEX * INDEX) * cos_i.mul_add(-cos_i, 1.0);
        let seed = seed_of(&frosted, ray);
        // Event 1: the top was event 0.
        let event = frosted_event((INDEX, 1.0), cos_i, sin2_t, (Vec3::Y, inside), seed, 1);
        let outcome = usize::from(event.crossed);
        if found[outcome] || (!event.crossed && !steep(event.dir)) {
            continue;
        }
        found[outcome] = true;
        check_inside(&frosted, ray, event);
    }
    assert_eq!(found, [true; 2], "a reflection and a transmission inside");
}

fn check_inside(frosted: &PreparedEval<'_>, ray: Ray, event: FrostedEvent) {
    let angle = SlabAngle::new(f64::from(INDEX), 60.0);
    // What the polished top let in.
    let power = angle.inside(0);
    assert!(power < 0.99, "{power}");
    let mut buffers = CellBuffers::new(false);
    let unresolved = unresolved_of(trace_cell(frosted, ray, &mut buffers));
    let second = buffers.leaves[1];
    if event.crossed {
        assert_eq!(buffers.leaves.len(), 2);
        assert_eq!(second.exit_facet, 3);
        close(second.weight, power, 1.0e-6, "the whole power leaves");
        assert!(second.dir.distance(event.dir) < 1.0e-5, "{}", second.dir);
        assert_eq!(events(&buffers, &second), [(2, Passes), (3, Passes)]);
        close(second.len, angle.cos_inside.recip(), 1.0e-5, "len");
        assert_eq!(unresolved.to_bits(), 0.0_f32.to_bits());
    } else {
        // No leaf at the bottom; the next one is from the top, and unpolarized light of the
        // whole power met it there.
        assert_eq!(second.exit_facet, 2);
        let weight = power * (1.0 - reflectance_inside(event.dir));
        close(second.weight, weight, 1.0e-5, "weight");
        assert!(second.dir.distance(refracted_out(event.dir)) < 1.0e-5);
        assert_eq!(
            events(&buffers, &second),
            [(2, Passes), (3, Reflects), (2, Passes)]
        );
        assert_eq!(second.reflections, 1);
        let len = angle.cos_inside.recip() + f64::from(event.dir.y).recip();
        close(second.len, len, 1.0e-5, "len");
    }
    // The polished slab's second leaf leaves the bottom along the ray's own direction.
    assert!(second.dir.distance(ray.dir) > 1.0e-3, "{}", second.dir);
    let again: Vec<_> = buffers.leaves.iter().map(leaf_bits).collect();
    trace_cell(frosted, ray, &mut buffers);
    assert_eq!(
        buffers.leaves.iter().map(leaf_bits).collect::<Vec<_>>(),
        again
    );
}

/// Fails when a frosted hit draws from other streams or another seed than the production
/// sampler, splits the light by a second Fresnel factor, keeps the polarization or does not
/// change the path.
///
/// The candidates are spread along the slab; for each the test asks the sampler itself what
/// the ray draws, and checks the first of each outcome. The sampled direction is the
/// sampler's; the weights are the whole power there and the angle forms at the polished face.
#[test]
fn seeded_frost_changes_the_path() {
    entry_frost();
    inside_frost();
}

/// Fails when two traces of a frosted stone differ, a cell loses or gains light, an
/// all-frosted stone splits a ray, or a side record misses a segment.
#[test]
fn a_frosted_stone_is_reproducible_and_conserves_energy() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = pleochroic(Vec3::new(0.3, 1.0, 0.2).normalize());
    let all = vec![FacetFinish::Frosted; planes.len()];
    let some: Vec<_> = (0..planes.len())
        .map(|at| {
            if at % 3 == 0 {
                FacetFinish::Frosted
            } else {
                FacetFinish::Polished
            }
        })
        .collect();
    let smooth = pose(&prepare(&planes, &material), 0.0, tilted(), false);
    for finishes in [&all, &some] {
        let eval = prepare_finished(&planes, finishes, &material);
        let ledger = pose(&eval, 0.0, tilted(), true);
        let again = pose(&eval, 0.0, tilted(), true);
        assert_eq!(ledger.cells, again.cells);
        assert_eq!(ledger.facets, again.facets);
        assert_eq!(ledger.paths, again.paths);
        assert_eq!(
            ledger.leaves.iter().map(leaf_bits).collect::<Vec<_>>(),
            again.leaves.iter().map(leaf_bits).collect::<Vec<_>>()
        );
        assert_ne!(ledger.leaves, smooth.leaves);
        for cell in ledger.cells.iter().filter(|cell| cell.on_stone) {
            let leaves = ledger.leaves_of(cell);
            let total: f64 = leaves
                .iter()
                .map(|leaf| f64::from(leaf.weight))
                .sum::<f64>()
                + f64::from(cell.unresolved);
            assert!((total - 1.0).abs() < 1.0e-5, "{total}");
            if finishes
                .iter()
                .all(|&finish| finish == FacetFinish::Frosted)
            {
                assert!(leaves.len() <= 1, "{} leaves", leaves.len());
            }
        }
        for (leaf, record) in ledger.leaves.iter().zip(&ledger.paths) {
            let split: f32 = record.principal.iter().sum();
            assert!((split - leaf.len).abs() <= 1.0e-4 * leaf.len.max(1.0e-3));
        }
    }
}

/// Fails when an empty or all-polished finish list changes a bit, or a frosted surface the
/// light never meets does.
#[test]
fn a_polished_stone_is_unchanged_by_the_frosted_code() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let listed = vec![FacetFinish::Polished; planes.len()];
    let without = pose(&prepare(&planes, &material), 0.0, tilted(), false);
    let empty: &[FacetFinish] = &[];
    for finishes in [empty, &listed] {
        let eval = prepare_finished(&planes, finishes, &material);
        let with = pose(&eval, 0.0, tilted(), false);
        assert_eq!(without, with);
    }

    // A frosted side face of a slab, seen at normal incidence: the seed is drawn and unused.
    let slab = box_planes(1.0, 0.5, 1.0);
    let side = only(0);
    let material = glass();
    let ray = Ray {
        origin: Vec3::new(0.25, 5.0, 0.125),
        dir: Vec3::NEG_Y,
    };
    let mut smooth = CellBuffers::new(false);
    let mut frosted = CellBuffers::new(false);
    let one = trace_cell(&prepare(&slab, &material), ray, &mut smooth);
    let two = trace_cell(
        &prepare_finished(&slab, &side, &material),
        ray,
        &mut frosted,
    );
    assert_eq!(one, two);
    assert_eq!(smooth.facets, frosted.facets);
    assert_eq!(
        smooth.leaves.iter().map(leaf_bits).collect::<Vec<_>>(),
        frosted.leaves.iter().map(leaf_bits).collect::<Vec<_>>()
    );
}
