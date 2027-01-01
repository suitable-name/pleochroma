//! Cells of a birefringent stone.
//!
//! The reference for a split is a solver call the test makes itself at the indices the material
//! has at 589.3 nm; the reference for an energy is that the shares add up to the light that
//! arrived; the reference for a frosted hit is the production sampler.

use super::*;
use crate::{
    color::metrics::{
        FinishedStone,
        frosted::FrostedEvent,
        ledger::{
            crystal_at,
            test_stones::{ROOF_SLOPES, ROOF_TABLE, plate, roof, roof_middle_cells, shallow_roof},
        },
    },
    optics::{
        dispersion::DispersionModel,
        materials::{CrystalSystem, OpticalCharacter},
        raytracer::{
            FacetFinish,
            refraction::boundary::{BoundaryChannels, BoundaryIncident, solve_crystal_boundary},
        },
    },
};

/// Quartz (uniaxial) with its optic axis along `c_axis`.
fn quartz(c_axis: Vec3) -> GemMaterial {
    let mut material = GemMaterial::by_name("Quartz").expect("a built-in material");
    material.c_axis = c_axis;
    material
}

/// Peridot (biaxial), with its own axes.
fn peridot() -> GemMaterial {
    GemMaterial::by_name("Peridot").expect("a built-in material")
}

/// [`quartz`] that absorbs differently across and along its axis, so that records are kept.
fn pleochroic_quartz(c_axis: Vec3) -> GemMaterial {
    let mut material = quartz(c_axis);
    material.absorption = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::new(580.0, 60.0, 0.5)],
        vec![AbsorptionBand::new(450.0, 50.0, 0.5)],
    );
    material
}

/// An axis 30 degrees from the view of a stone seen table-up.
fn tilted_axis() -> Vec3 {
    let (sin, cos) = 30.0_f32.to_radians().sin_cos();
    Vec3::new(sin, cos, 0.0)
}

/// The crystal of `material` at the d line, built here as the path cache builds it.
fn crystal_of(material: &GemMaterial) -> BoundaryCrystal {
    material.biaxial_indicatrix(589.3).map_or_else(
        || {
            let n_o = material.dispersion.evaluate(589.3);
            let n_e = material.extraordinary_index_at(589.3, n_o);
            BoundaryCrystal::uniaxial(n_o, n_e, material.c_axis)
        },
        BoundaryCrystal::biaxial,
    )
}

/// The solver's answer to unpolarized light along `dir` at a surface of `material` with the
/// outward normal `normal`.
fn entry_answer(material: &GemMaterial, dir: Vec3, normal: Vec3) -> BoundaryChannels {
    let light = StokesVector::unpolarized(1.0);
    let incident = BoundaryIncident {
        direction: dir,
        normal,
        s_axis: to_plane_of_incidence(light, dir, normal, None).1,
        inside: false,
        second_mode: false,
        carried_e: None,
    };
    solve_crystal_boundary(incident, crystal_of(material)).expect("the solver answers")
}

/// The intensity channel `slot` of `answer` gives unpolarized light of intensity 1.
fn channel_power(answer: &BoundaryChannels, slot: usize) -> f32 {
    let channel = answer.channels[slot].expect("an open channel");
    channel.stokes(StokesVector::unpolarized(1.0)).intensity()
}

/// The sum of the leaf weights and the unresolved share of a cell.
fn total(leaves: &[Leaf], unresolved: f32) -> f64 {
    let leaves: f64 = leaves.iter().map(|leaf| f64::from(leaf.weight)).sum();
    leaves + f64::from(unresolved)
}

/// Fails when a birefringence too small to see is rounded away, or a stone without any is
/// solved as a crystal.
#[test]
fn weak_birefringence_splits_and_zero_or_cubic_does_not() {
    let planes = plate(1.5).planes;
    let mut material = GemMaterial::sapphire();
    material.uniaxial_extraordinary_dispersion = None;
    material.birefringence_delta = 0.0;
    for offset in [None, Some(0.0)] {
        material.biaxial_delta_beta_alpha = offset;
        let eval = prepare(&planes, &material);
        assert!(eval.crystal().is_none(), "zero offsets {offset:?}");
    }

    material.biaxial_delta_beta_alpha = None;
    for delta in [-5e-5, 5e-5] {
        material.birefringence_delta = delta;
        let eval = prepare(&planes, &material);
        let crystal = eval.crystal().expect("weak birefringence splits");
        assert!(crystal.ordinary_extraordinary, "offset {delta}");
    }

    material.crystal_system = CrystalSystem::Cubic;
    assert!(prepare(&planes, &material).crystal().is_none());
}

/// Fails when a principal curve of its own does not make a stone birefringent, or a crystal
/// takes another curve or wavelength than its material's.
///
/// The curves meet near the D line; binary fractions keep the Cauchy coefficients exact. The
/// curve with the curvature `c` differs from the base curve `1.5 + (1/32) / l^2` (`l` in
/// micrometers) by `c (1 / l^2 - 2.875)^2`.
#[test]
fn independent_dispersion_enables_modes_at_zero_nominal_birefringence() {
    const BASE_INDEX: f32 = 1.5;
    const BASE_SLOPE: f32 = 1.0 / 32.0;
    const CURVATURE: f32 = 1.0 / 512.0;
    const INV_CENTER_SQUARED: f32 = 2.875;

    let principal_curve = |curvature: f32| DispersionModel::Cauchy {
        a: curvature.mul_add(INV_CENTER_SQUARED.powi(2), BASE_INDEX),
        b: (-2.0 * curvature).mul_add(INV_CENTER_SQUARED, BASE_SLOPE),
        c: curvature,
    };

    let planes = plate(1.5).planes;
    let mut uniaxial = GemMaterial::sapphire();
    uniaxial.c_axis = Vec3::Z;
    uniaxial.dispersion = principal_curve(0.0);
    uniaxial.birefringence_delta = 0.0;
    uniaxial.uniaxial_extraordinary_dispersion = Some(principal_curve(-CURVATURE));

    let mut biaxial = uniaxial.clone();
    biaxial.crystal_system = CrystalSystem::Orthorhombic;
    biaxial.optical_character = OpticalCharacter::BiaxialPositive;
    biaxial.alpha_axis = Some(Vec3::X);
    biaxial.biaxial_delta_beta_alpha = Some(0.0);
    biaxial.uniaxial_extraordinary_dispersion = None;
    biaxial.biaxial_principal_dispersion =
        Some([principal_curve(-CURVATURE), principal_curve(CURVATURE)]);

    uniaxial.validate().expect("valid uniaxial curves");
    biaxial.validate().expect("valid biaxial curves");
    assert!(prepare(&planes, &uniaxial).crystal().is_some());
    assert!(prepare(&planes, &biaxial).crystal().is_some());

    for (nm, lambda_um) in [(589.3, 0.5893_f64), (486.1, 0.4861), (656.3, 0.6563)] {
        let inv_lambda_squared = lambda_um.powi(2).recip();
        let base = f64::from(BASE_SLOPE).mul_add(inv_lambda_squared, f64::from(BASE_INDEX));
        let offset =
            f64::from(CURVATURE) * (inv_lambda_squared - f64::from(INV_CENTER_SQUARED)).powi(2);
        // Uniaxial: ordinary, ordinary, extraordinary. Biaxial: alpha, beta, gamma.
        for (material, expected) in [
            (&uniaxial, [base, base, base - offset]),
            (&biaxial, [base - offset, base, base + offset]),
        ] {
            let indices = crystal_at(material, nm).indices.to_array();
            for (actual, expected) in indices.into_iter().zip(expected) {
                assert!(
                    (f64::from(actual) - expected).abs() < 4e-6,
                    "{nm} nm: {actual} against {expected}"
                );
            }
        }
    }
}

/// Fails when the entry of a cell takes another crystal, direction or light than one
/// solve of the solver, or gives the rays another split state.
#[test]
fn the_entry_split_is_the_solvers() {
    let stone = plate(1.5);
    let material = quartz(tilted_axis());
    let eval = prepare(&stone.planes, &material);
    for degrees in [0.0, 40.0] {
        let ray = oblique(Vec3::new(-1.0, 0.5, 0.125), degrees, 10.0);
        let hit = eval
            .stone()
            .intersect(ray)
            .expect("the ray meets the table");
        let answer = entry_answer(&material, ray.dir, hit.normal);
        let glare = channel_power(&answer, 0).to_bits();

        let mut buffers = CellBuffers::new(false);
        let mut chain = Chain::new(FIGURE_LIMITS, &eval, &mut buffers);
        let crystal = chain.crystal.expect("quartz is birefringent");
        let [first, second] = chain.enter_from_air(crystal, ray, &hit);
        for (walker, number) in [(first, 0), (second, 1)] {
            let next = walker.expect("two modes").next;
            assert_eq!(next.ray.number(), number, "{degrees}");
            assert!(!next.split_available, "{degrees}");
            let expected = channel_power(&answer, usize::from(number) + 1);
            assert_eq!(next.ray.power().to_bits(), expected.to_bits(), "{degrees}");
        }
        assert_eq!(buffers.leaves.len(), 1);
        assert_eq!(buffers.leaves[0].weight.to_bits(), glare, "{degrees}");
        trace_cell(&eval, ray, &mut buffers);
        assert_eq!(buffers.leaves[0].kind, LeafKind::Glare);
        assert_eq!(buffers.leaves[0].weight.to_bits(), glare, "{degrees}");
    }

    // The axis along the normal, at normal incidence: one coherent ray that may split.
    let material = quartz(Vec3::Y);
    let eval = prepare(&stone.planes, &material);
    let ray = oblique(Vec3::new(-1.0, 0.5, 0.125), 0.0, 10.0);
    let hit = eval
        .stone()
        .intersect(ray)
        .expect("the ray meets the table");
    let answer = entry_answer(&material, ray.dir, hit.normal);
    assert!(answer.channels[1].expect("open").field.is_none());
    assert!(answer.channels[2].is_none());
    let mut buffers = CellBuffers::new(false);
    let mut chain = Chain::new(FIGURE_LIMITS, &eval, &mut buffers);
    let crystal = chain.crystal.expect("quartz is birefringent");
    let [first, second] = chain.enter_from_air(crystal, ray, &hit);
    let next = first.expect("one ray").next;
    assert!(second.is_none());
    assert!(next.split_available);
    assert_eq!(
        next.ray.power().to_bits(),
        channel_power(&answer, 1).to_bits()
    );
    assert_eq!(
        buffers.leaves[0].weight.to_bits(),
        channel_power(&answer, 0).to_bits()
    );
}

/// Fails when the ray of the extraordinary wave does not walk off its wave normal as its index
/// surface says, `n_e^2 (k . c) c + n_o^2 (k - (k . c) c)` for the optic axis `c`, or when a
/// ray of the cell takes another direction than that.
#[test]
fn the_extraordinary_ray_walks_off_as_the_index_surface_says() {
    let stone = plate(1.5);
    let material = quartz(tilted_axis());
    let eval = prepare(&stone.planes, &material);
    let n_o = material.dispersion.evaluate(589.3);
    let n_e = material.extraordinary_index_at(589.3, n_o);
    let axis = material.c_axis.normalize();
    let ray = oblique(Vec3::new(-1.0, 0.5, 0.125), 30.0, 10.0);
    let hit = eval
        .stone()
        .intersect(ray)
        .expect("the ray meets the table");
    let answer = entry_answer(&material, ray.dir, hit.normal);

    let mut buffers = CellBuffers::new(false);
    let mut chain = Chain::new(FIGURE_LIMITS, &eval, &mut buffers);
    let crystal = chain.crystal.expect("quartz is birefringent");
    let mut walked_off = 0;
    for walker in chain.enter_from_air(crystal, ray, &hit) {
        let next = walker.expect("two modes").next;
        let channel = answer.channels[usize::from(next.ray.number()) + 1].expect("open");
        let (_, extraordinary, _) = channel.field.expect("single mode");
        let along = axis * channel.k.dot(axis);
        let expected = if extraordinary {
            (along * (n_e * n_e) + (channel.k - along) * (n_o * n_o)).normalize()
        } else {
            channel.k
        };
        assert!(
            next.ray.s().distance(expected) < 1.0e-5,
            "extraordinary = {extraordinary}: {} vs {expected}",
            next.ray.s()
        );
        walked_off += usize::from(expected.distance(channel.k) > 1.0e-3);
    }
    assert_eq!(walked_off, 1, "one ray walks off");
}

/// The Roof in quartz with its axis along the view: the light enters as one coherent ray and
/// splits at the first slope.
fn assert_the_roof_splits_at_the_first_slope() {
    let stone = roof(1.5);
    let eval = prepare(&stone.planes, &quartz(Vec3::Y));
    let ledger = pose(&eval, 0.0, FACE_UP_PITCH, false);
    let mut checked = 0;
    for (i, j) in roof_middle_cells(48) {
        let cell = &ledger.cells[usize::from(j) * 48 + usize::from(i)];
        let leaves = ledger.leaves_of(cell);
        let mut slopes = [None; 2];
        for leaf in leaves
            .iter()
            .filter(|leaf| leaf.kind == LeafKind::Refracted)
        {
            let path: Vec<_> = path_events(ledger.path(cell, leaf)).collect();
            assert_eq!(path[0], (ROOF_TABLE, Passes), "{path:?}");
            assert!(ROOF_SLOPES.contains(&path[1].0), "{path:?}");
            // The split hit is total reflection: nothing leaves before a third surface.
            assert!(path.len() >= 3 && path[1].1 == Reflects, "{path:?}");
            slopes[usize::from(leaf.ray)] = Some(path[1].0);
        }
        // A ray that is trapped or pruned leaves no leaf; where both do, they share the
        // entries up to the split.
        if slopes[0].is_some() && slopes[1].is_some() {
            assert_eq!(slopes[0], slopes[1]);
            checked += 1;
        }
    }
    assert!(checked > 100, "{checked}");

    // The state itself, on the first of those cells.
    let (i, j) = roof_middle_cells(48)[0];
    let frame = PoseFrame::of(0.0, FACE_UP_PITCH);
    let half = silhouette_half_extent(eval.outline(), frame);
    let ray = view_cell_ray(frame, half, eval.outline().radius(), 48, i, j, false).expect("a cell");
    let hit = eval.stone().intersect(ray).expect("on the stone");
    let mut buffers = CellBuffers::new(false);
    let mut chain = Chain::new(FIGURE_LIMITS, &eval, &mut buffers);
    let crystal = chain.crystal.expect("quartz is birefringent");
    let [first, second] = chain.enter_from_air(crystal, ray, &hit);
    let entered = first.expect("one coherent ray");
    assert!(second.is_none() && entered.next.split_available);
    let split = chain.next_surface(crystal, &entered);
    for (walker, number) in split.into_iter().zip([0, 1]) {
        let next = walker.expect("the slope splits the ray").next;
        assert_eq!(next.ray.number(), number);
        assert!(!next.split_available);
    }
}

/// Fails when an isotropic stone gets a second ray, a birefringent one more than two, a split
/// ray has the wrong shared path, or a ray that cannot split does.
#[test]
fn an_isotropic_stone_has_one_ray_and_a_birefringent_one_at_most_two() {
    let round = StandardGemCuts::standard_round_brilliant();
    let eval = prepare(&round, &GemMaterial::diamond());
    let ledger = pose(&eval, 0.0, FACE_UP_PITCH, false);
    assert!(ledger.leaves.len() > 1000);
    assert!(
        ledger
            .leaves
            .iter()
            .all(|leaf| leaf.ray == 0 && !leaf.guest)
    );

    for material in [quartz(tilted_axis()), peridot()] {
        let eval = prepare(&round, &material);
        let ledger = pose(&eval, 0.0, FACE_UP_PITCH, false);
        assert!(
            ledger.leaves.iter().all(|leaf| leaf.ray <= 1),
            "{}",
            material.name
        );
        assert!(
            ledger.leaves.iter().any(|leaf| leaf.ray == 1),
            "{}",
            material.name
        );
    }

    // Both rays of a Plate cross it and leave through the bottom.
    let stone = plate(1.5);
    let eval = prepare(&stone.planes, &quartz(tilted_axis()));
    let mut buffers = CellBuffers::new(false);
    trace_cell(
        &eval,
        oblique(Vec3::new(-1.0, 0.5, 0.125), 0.0, 10.0),
        &mut buffers,
    );
    for number in [0, 1] {
        let first = buffers
            .leaves
            .iter()
            .find(|leaf| leaf.kind == LeafKind::Refracted && leaf.ray == number)
            .expect("both rays leave");
        assert_eq!(events(&buffers, first), [(0, Passes), (1, Passes)]);
    }

    // Along the axis of a Plate no surface separates the modes.
    let eval = prepare(&stone.planes, &quartz(Vec3::Y));
    let ledger = pose(&eval, 0.0, FACE_UP_PITCH, false);
    assert!(ledger.leaves.len() > 1000);
    assert!(
        ledger
            .leaves
            .iter()
            .all(|leaf| leaf.ray == 0 && !leaf.guest)
    );

    assert_the_roof_splits_at_the_first_slope();
}

/// Fails when a leaf given off up to the surface where the coherent ray splits is not
/// unsplit, a later one is, or a singly refracting stone has any.
///
/// Quartz with its axis along the view: the light goes down as one coherent ray and meets a
/// slope at 25 degrees, below the critical angle of about 40. What leaves there has two
/// surfaces, the table and the slope; the reflected light is 50 degrees off the axis and
/// splits. It is totally reflected at the table and leaves through the other slope or later,
/// after four surfaces or more.
#[test]
fn the_leaves_up_to_the_split_surface_are_unsplit() {
    let planes = shallow_roof(25.0);
    let eval = prepare(&planes, &quartz(Vec3::Y));
    let ledger = pose(&eval, 0.0, FACE_UP_PITCH, false);
    let (mut before, mut after, mut second) = (0, 0, 0);
    for cell in ledger.cells.iter().filter(|cell| cell.on_stone) {
        for leaf in ledger.leaves_of(cell) {
            let path = ledger.path(cell, leaf);
            if leaf.kind == LeafKind::Glare {
                assert!(leaf.unsplit);
                continue;
            }
            assert_eq!(leaf.unsplit, path.len() == 2, "{path:?}");
            if leaf.unsplit {
                assert_eq!(leaf.ray, 0);
                before += 1;
            } else {
                after += 1;
                second += usize::from(leaf.ray == 1);
            }
        }
    }
    assert!(
        before > 500 && after > 500 && second > 100,
        "{before} {after} {second}"
    );

    // A singly refracting stone has none.
    let eval = prepare(&planes, &glass());
    let ledger = pose(&eval, 0.0, FACE_UP_PITCH, false);
    assert!(ledger.leaves.len() > 500);
    assert!(ledger.leaves.iter().all(|leaf| !leaf.unsplit));
}

/// Fails when a cell of a birefringent stone loses or makes light. It prints the face
/// mean of the unresolved share of each design.
#[test]
fn a_birefringent_cell_conserves_energy() {
    let materials = [
        ("quartz, axis along the view", quartz(Vec3::Y)),
        ("quartz, axis tilted", quartz(tilted_axis())),
        ("peridot", peridot()),
    ];
    let (mut second_rays, mut guests) = (0, 0);
    for (name, planes) in designs() {
        let mut means = Vec::new();
        for (label, material) in &materials {
            let eval = prepare(&planes, material);
            let (mut unresolved, mut cells) = (0.0_f64, 0_u32);
            for pitch in [FACE_UP_PITCH, tilted()] {
                let ledger = pose(&eval, 0.0, pitch, false);
                for cell in ledger.cells.iter().filter(|cell| cell.on_stone) {
                    let leaves = ledger.leaves_of(cell);
                    let sum = total(leaves, cell.unresolved);
                    assert!((sum - 1.0).abs() < 1.0e-5, "{name}, {label}: {sum}");
                    assert!(leaves.iter().all(|leaf| leaf.ray <= 1), "{name}, {label}");
                    second_rays += leaves.iter().filter(|leaf| leaf.ray == 1).count();
                    guests += leaves.iter().filter(|leaf| leaf.guest).count();
                    unresolved += f64::from(cell.unresolved);
                    cells += 1;
                }
            }
            assert!(cells > 48 * 48 / 4, "{name}, {label}: {cells} cells");
            let mean = 100.0 * unresolved / f64::from(cells);
            means.push(format!("{label}: {mean:.4} % of {cells} cells"));
        }
        println!("unresolved, {name}: {}", means.join("; "));
    }
    assert!(second_rays > 0 && guests > 0, "{second_rays} {guests}");
}

/// The trace of one ray into a Plate at 60 degrees, with the second mode pruned: the ray of
/// the smaller entry power is below the cutoff when it starts.
fn assert_a_pruned_ray_is_unresolved(material: &GemMaterial) {
    let stone = plate(1.5);
    let eval = prepare(&stone.planes, material);
    let ray = oblique(Vec3::new(-1.0, 0.5, 0.125), 60.0, 10.0);
    let hit = eval
        .stone()
        .intersect(ray)
        .expect("the ray meets the table");
    let answer = entry_answer(material, ray.dir, hit.normal);
    let powers = [channel_power(&answer, 1), channel_power(&answer, 2)];
    assert!((powers[0] - powers[1]).abs() > 1.0e-3, "{powers:?}");
    let weak = u8::from(powers[1] < powers[0]);
    let strong = 1 - weak;
    let of_weak = powers[usize::from(weak)];
    let of_strong = powers[usize::from(strong)];

    let mut buffers = CellBuffers::new(false);
    let uncut = unresolved_of(trace_cell(&eval, ray, &mut buffers));
    for number in [0, 1] {
        assert!(
            buffers
                .leaves
                .iter()
                .any(|leaf| leaf.kind == LeafKind::Refracted && leaf.ray == number),
            "{}: ray {number} leaves without the limit",
            material.name
        );
    }
    assert!((total(&buffers.leaves, uncut) - 1.0).abs() < 1.0e-5);

    let limits = ChainLimits {
        cutoff: f32::midpoint(powers[0], powers[1]),
        ..FIGURE_LIMITS
    };
    let unresolved = unresolved_of(trace_within(limits, &eval, ray, &mut buffers));
    let left: Vec<_> = buffers
        .leaves
        .iter()
        .filter(|leaf| leaf.kind == LeafKind::Refracted)
        .collect();
    // The stronger ray leaves once; what it reflects is below the cutoff.
    let [leaf] = left[..] else {
        panic!("{}: one refracted leaf, {left:?}", material.name);
    };
    assert_eq!(leaf.ray, strong, "{}", material.name);
    assert_eq!(events(&buffers, leaf), [(0, Passes), (1, Passes)]);
    let expected = f64::from(of_weak) + f64::from(of_strong) - f64::from(leaf.weight);
    close(unresolved, expected, 1.0e-6, &material.name);
    assert!((total(&buffers.leaves, unresolved) - 1.0).abs() < 1.0e-5);

    // Both rays trapped before any surface.
    let none = ChainLimits {
        max_segments: 0,
        ..FIGURE_LIMITS
    };
    let unresolved = unresolved_of(trace_within(none, &eval, ray, &mut buffers));
    assert_eq!(buffers.leaves.len(), 1, "{}", material.name);
    let both = f64::from(of_weak) + f64::from(of_strong);
    close(unresolved, both, 1.0e-6, &material.name);
}

/// Fails when a ray that is not followed makes a leaf or loses its light, in either crystal
/// class.
#[test]
fn trapped_second_mode_preserves_energy() {
    // Across the plane of incidence, the axis gives the two modes the s and the p light.
    assert_a_pruned_ray_is_unresolved(&quartz(Vec3::Z));
    assert_a_pruned_ray_is_unresolved(&peridot());
}

/// What the sampler draws at the bottom of the slab for ray `number` of the cell ray `ray`,
/// from the index and the wave direction the solver reports for it; with them the ray
/// direction.
fn bottom_draw(
    eval: &PreparedEval<'_>,
    material: &GemMaterial,
    ray: Ray,
    number: u8,
) -> (FrostedEvent, f32, Vec3, Vec3) {
    let hit = eval.stone().intersect(ray).expect("a hit");
    let answer = entry_answer(material, ray.dir, hit.normal);
    let channel = answer.channels[usize::from(number) + 1].expect("open");
    let (_, _, index) = channel.field.expect("single mode");
    let seed = path_seed(ray.origin + hit.t * ray.dir, ray.dir);
    let cos_i = -channel.k.y;
    // Event 1: the top was event 0, for both rays.
    let event = frosted_from_inside(index, Vec3::NEG_Y, channel.k, cos_i, seed, 1);
    (event, index, channel.k, channel.s)
}

/// Fails when a frosted hit inside a crystal is sampled with another index, direction, seed or
/// event number than the ray's, or when the segment to it does not run along the ray
/// direction.
#[test]
fn a_frosted_hit_in_a_crystal_draws_with_the_rays_index_and_runs_along_s() {
    let planes = box_planes(20.0, 0.5, 20.0);
    let finishes: Vec<_> = (0..6)
        .map(|at| {
            if at == 3 {
                FacetFinish::Frosted
            } else {
                FacetFinish::Polished
            }
        })
        .collect();
    let material = quartz(tilted_axis());
    let eval = PreparedEval::new_finished(
        FinishedStone::new(StoneGeometry::planes_only(&planes), &finishes),
        &material,
    )
    .expect("planes");
    let crystal = crystal_of(&material);
    let mut checked = 0;
    for step in 0_u8..200 {
        let along = 0.01 * f32::from(step);
        let ray = oblique(Vec3::new(along - 1.0, 0.5, 0.125), 60.0, 10.0);
        let (event, index, k, s) = bottom_draw(&eval, &material, ray, 1);
        if !event.crossed {
            continue;
        }
        // The extraordinary wave has an index and a ray direction of its own.
        assert!((index - crystal.indices.y).abs() > 1.0e-3, "{index}");
        assert!(k.distance(s) > 1.0e-3, "{k} {s}");
        let mut buffers = CellBuffers::new(false);
        let unresolved = unresolved_of(trace_cell(&eval, ray, &mut buffers));
        let leaf = buffers
            .leaves
            .iter()
            .find(|leaf| leaf.kind == LeafKind::Refracted && leaf.ray == 1 && leaf.exit_facet == 3)
            .expect("ray 1 leaves through the bottom");
        assert!(leaf.dir.distance(event.dir) < 1.0e-6, "{}", leaf.dir);
        assert_eq!(events(&buffers, leaf), [(2, Passes), (3, Passes)]);
        close(leaf.len, f64::from(-s.y).recip(), 1.0e-5, "len");
        assert!((leaf.len + k.y.recip()).abs() > 1.0e-3, "{}", leaf.len);
        assert!((total(&buffers.leaves, unresolved) - 1.0).abs() < 1.0e-5);
        checked += 1;
        if checked == 5 {
            break;
        }
    }
    assert_eq!(checked, 5);
}

/// Fails when a frosted stone of a birefringent material loses light, is traced otherwise the
/// second time or with its records, or a record misses a segment.
#[test]
fn a_frosted_birefringent_stone_closes_its_energy() {
    let planes = StandardGemCuts::standard_round_brilliant();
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
    for material in [pleochroic_quartz(tilted_axis()), peridot()] {
        for finishes in [&all, &some] {
            let eval = PreparedEval::new_finished(
                FinishedStone::new(StoneGeometry::planes_only(&planes), finishes),
                &material,
            )
            .expect("planes");
            let plain = pose(&eval, 0.0, tilted(), false);
            let kept = pose(&eval, 0.0, tilted(), true);
            assert_eq!(plain.cells, kept.cells);
            assert_eq!(plain.facets, kept.facets);
            assert_eq!(
                plain.leaves.iter().map(leaf_bits).collect::<Vec<_>>(),
                kept.leaves.iter().map(leaf_bits).collect::<Vec<_>>()
            );
            assert_eq!(plain.paths.len(), 0);
            assert_eq!(kept.paths.len(), kept.leaves.len(), "{}", material.name);
            for cell in kept.cells.iter().filter(|cell| cell.on_stone) {
                let sum = total(kept.leaves_of(cell), cell.unresolved);
                assert!((sum - 1.0).abs() < 1.0e-5, "{}: {sum}", material.name);
            }
            for (leaf, record) in kept.leaves.iter().zip(&kept.paths) {
                let split: f32 = record.principal.iter().sum();
                assert!(
                    (split - leaf.len).abs() <= 1.0e-4 * leaf.len.max(1.0e-3),
                    "{}: {split} against {}",
                    material.name,
                    leaf.len
                );
            }
        }
    }
}
