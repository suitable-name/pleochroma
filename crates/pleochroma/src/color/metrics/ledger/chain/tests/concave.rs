//! Concave stones: light that leaves and meets the stone again.
//!
//! The reference stone is the Plate with a ball-shaped dimple in its table, whose first two
//! surfaces for one ray are worked out by hand. The test library holds no design with a concave
//! tier, so the faceted concave stone is the round brilliant with two tunnels through its
//! pavilion.

use super::*;
use crate::{
    color::metrics::{
        FinishedStone,
        ledger::{record::FACET_PASSES, test_stones::plate},
        model::WORKLIST_CAPACITY,
    },
    geometry::tool::ToolPrimitive,
    optics::raytracer::FacetFinish,
};

/// The surface of the dimple: the one after the six planes of the Plate.
const DIMPLE: u16 = 6;
/// The radius of the dimple; its center lies in the table, so it is half a ball.
const DIMPLE_RADIUS: f32 = 0.6;

/// The planes of the Plate and its dimple, both `factor` times their size.
fn dimpled(factor: f32) -> (Vec<GpuFacetPlane>, [ToolPrimitive; 1]) {
    let mut planes = plate(1.5).planes;
    for plane in &mut planes {
        plane.d *= factor;
    }
    let center = Vec3::new(0.0, 0.5 * factor, 0.0);
    (
        planes,
        [ToolPrimitive::ball(center, DIMPLE_RADIUS * factor)],
    )
}

fn carved<'a>(
    planes: &'a [GpuFacetPlane],
    tools: &'a [ToolPrimitive],
    material: &GemMaterial,
) -> PreparedEval<'a> {
    PreparedEval::new(StoneGeometry { planes, tools }, material).expect("planes")
}

/// The planes of the round brilliant and two tunnels that cross below its middle.
fn tunneled() -> (Vec<GpuFacetPlane>, [ToolPrimitive; 2]) {
    let planes = StandardGemCuts::standard_round_brilliant();
    let eval = prepare(&planes, &glass());
    let width = eval.outline().half_width();
    let below = Ray {
        origin: Vec3::new(1.0e-3, -10.0, 1.0e-3),
        dir: Vec3::Y,
    };
    let culet = -10.0 + eval.stone().intersect(below).expect("the pavilion").t;
    let center = Vec3::new(0.0, 0.35f32.mul_add(width, culet), 0.0);
    let tunnel = |axis| ToolPrimitive::cylinder(center, axis, 0.15 * width, 2.0 * width);
    (planes, [tunnel(Vec3::X), tunnel(Vec3::Z)])
}

/// The cell ray that meets the dimple 50 degrees from its lowest point.
fn rim_ray(factor: f32) -> Ray {
    let x = DIMPLE_RADIUS * 50.0_f32.to_radians().sin();
    Ray {
        origin: Vec3::new(x, 5.0, 0.0) * factor,
        dir: Vec3::NEG_Y,
    }
}

/// The sum of the leaf weights and the unresolved share.
fn total(leaves: &[Leaf], unresolved: f32) -> f64 {
    let leaves: f64 = leaves.iter().map(|leaf| f64::from(leaf.weight)).sum();
    leaves + f64::from(unresolved)
}

fn entries<'a>(buffers: &'a CellBuffers, leaf: &Leaf) -> &'a [u16] {
    let start = usize::from(leaf.path_start);
    &buffers.facets[start..start + usize::from(leaf.path_len)]
}

/// Unpolarized light of intensity `weight` that falls onto the Plate from `x` above it, as a
/// leaf whose path starts at `path_start`.
fn falling(x: f32, weight: f32, path_start: usize, number: u8) -> Outgoing {
    Outgoing {
        kind: LeafKind::Glare,
        exit: Exit {
            at: Vec3::new(x, 2.0, 0.0),
            dir: Vec3::NEG_Y,
            stokes: StokesVector::unpolarized(weight),
            plane_normal: Vec3::ZERO,
            from_inside: false,
        },
        len: 0.0,
        segments: 0,
        stretches: 0,
        path_start,
        record: LeafPaths::NONE,
        ray: number,
        guest: false,
        unsplit: false,
    }
}

/// The surface a [`falling`] leaf is said to have left.
const LEFT: HitRecord = HitRecord {
    t: 0.0,
    normal: Vec3::NEG_Y,
    facet_idx: 2,
};

/// Fails when light that is reflected off a dimple and meets it again is not split there, or
/// the branch gets another path, flag, length, weight, direction or kind than the hand trace,
/// also on the stone a thousand times the size.
///
/// The ray meets the half ball 50 degrees from its lowest point, at that angle of incidence.
/// The reflected light crosses the dimple and meets it again 30 degrees on the other side, at
/// 50 degrees again. What it reflects there leaves the stone: glare of two surfaces, with
/// `(rs^2 + rp^2) / 2` of the light. What it refracts there runs inside along
/// `(-0.863792, -0.503845)`, is totally reflected at the bottom and at the table, and leaves
/// through the wall at -x, after 0.953438 + 1.984737 + 1.345264 of path.
#[test]
fn glare_off_a_dimple_can_enter_the_stone() {
    let index = f64::from(1.544_f32);
    let first = SlabAngle::new(index, 50.0);
    let sin_wall = index * 0.503_845;
    let wall = SlabAngle::new(index, sin_wall.asin().to_degrees());
    let twice = |r: f64| r * r;
    let through = |r: f64, at_wall: f64| r * (1.0 - r) * (1.0 - at_wall);
    for factor in [1.0_f32, 1000.0] {
        let (planes, tools) = dimpled(factor);
        let eval = carved(&planes, &tools, &glass());
        let mut buffers = CellBuffers::new(false);
        let unresolved = unresolved_of(trace_cell(&eval, rim_ray(factor), &mut buffers));
        assert!((total(&buffers.leaves, unresolved) - 1.0).abs() < 1.0e-5);

        let glare = buffers
            .leaves
            .iter()
            .find(|leaf| leaf.kind == LeafKind::Glare)
            .expect("glare off the dimple");
        assert_eq!(events(&buffers, glare), [(DIMPLE, Reflects); 2]);
        // The last entry is shared with the light that enters there and carries its flag.
        assert_eq!(entries(&buffers, glare), [DIMPLE, DIMPLE | FACET_PASSES]);
        let weight = f64::midpoint(twice(first.r_perp), twice(first.r_par));
        close(glare.weight, weight, 1.0e-5, "glare");
        assert_eq!(glare.len.to_bits(), 0.0_f32.to_bits());
        assert_eq!((glare.reflections, glare.exit_facet), (0, DIMPLE));
        let (sin, cos) = 20.0_f32.to_radians().sin_cos();
        assert!(glare.dir.distance(Vec3::new(-sin, cos, 0.0)) < 1.0e-4);

        let expected = [
            (DIMPLE, Reflects),
            (DIMPLE, Passes),
            (1, Reflects),
            (0, Reflects),
            (3, Passes),
        ];
        let leaf = buffers
            .leaves
            .iter()
            .find(|leaf| events(&buffers, leaf) == expected)
            .expect("the glare enters the stone");
        assert_eq!(
            entries(&buffers, leaf),
            [DIMPLE, DIMPLE | FACET_PASSES, 1, 0, 3]
        );
        assert_eq!(leaf.kind, LeafKind::Refracted);
        assert_eq!(leaf.reflections, 2);
        let len = f64::from(factor) * (0.953_438 + 1.984_737 + 1.345_264);
        close(leaf.len, len, 1.0e-5 * len, "len");
        let weight = f64::midpoint(
            through(first.r_perp, wall.r_perp),
            through(first.r_par, wall.r_par),
        );
        close(leaf.weight, weight, 1.0e-5, "weight");
        let out = Vec3::new(-0.628_343, -0.777_937, 0.0);
        assert!(leaf.dir.distance(out) < 1.0e-4, "{}", leaf.dir);
    }
}

/// Fails when a leaf that just left a flat facet meets that facet again, or a tool the light
/// never meets changes what a slab returns, also a thousand times the size.
///
/// The returns are those of the slab at normal incidence, as in `a_slab_gives_its_known_returns`.
#[test]
fn a_leaf_that_left_a_flat_facet_does_not_meet_it_again() {
    let index = f64::from(1.544_f32);
    let r = ((index - 1.0) / (index + 1.0)).powi(2);
    let t = 1.0 - r;
    for factor in [1.0_f32, 1000.0] {
        let mut planes = box_planes(1.0, 0.5, 1.0);
        for plane in &mut planes {
            plane.d *= factor;
        }
        let tools = [ToolPrimitive::ball(Vec3::Y * 30.0 * factor, factor)];
        let eval = carved(&planes, &tools, &glass());
        let ray = Ray {
            origin: Vec3::new(0.25, 5.0, 0.125) * factor,
            dir: Vec3::NEG_Y,
        };
        let mut buffers = CellBuffers::new(false);
        let unresolved = unresolved_of(trace_cell(&eval, ray, &mut buffers));
        assert_eq!(buffers.probe.stone_tests, 4, "every leaf is tested");
        assert_eq!(buffers.leaves.len(), 4);
        for (leaf, expected) in buffers
            .leaves
            .iter()
            .zip([r, t * t, t * t * r, t * t * r * r])
        {
            close(leaf.weight, expected, 1.0e-6, "weight");
        }
        close(unresolved, t * r * r * r, 1.0e-6, "unresolved");
    }
}

/// Fails when a stone without tools tests a leaf against itself, or a stored path of it has
/// another flagged entry than its first.
#[test]
fn a_stone_without_tools_is_unchanged() {
    let frame = PoseFrame::of(0.0, FACE_UP_PITCH);
    let mut checked = 0;
    for (name, planes) in designs() {
        let eval = prepare(&planes, &glass());
        let half = silhouette_half_extent(eval.outline(), frame);
        let radius = eval.outline().radius();
        let mut buffers = CellBuffers::new(false);
        for j in 0..48 {
            for i in 0..48 {
                let ray = view_cell_ray(frame, half, radius, 48, i, j, false).expect("a cell");
                trace_cell(&eval, ray, &mut buffers);
                for leaf in &buffers.leaves {
                    let flags: Vec<bool> = entries(&buffers, leaf)
                        .iter()
                        .map(|entry| entry & FACET_PASSES != 0)
                        .collect();
                    assert!(flags[0], "{name}");
                    assert!(flags[1..].iter().all(|&flag| !flag), "{name}: {flags:?}");
                    checked += 1;
                }
            }
        }
        assert_eq!(buffers.probe.stone_tests, 0, "{name}");
    }
    assert!(checked > 1000, "{checked}");
}

/// The passages of a path before its last entry.
fn passages_before_the_end(buffers: &CellBuffers, leaf: &Leaf) -> usize {
    let path = events(buffers, leaf);
    path[..path.len() - 1]
        .iter()
        .filter(|(_, event)| *event == Passes)
        .count()
}

/// Whether the light of a path is reflected off the outside after it has left the stone, and
/// enters it again after that.
fn reflects_outside_and_enters_again(path: &[(u16, PathEvent)]) -> bool {
    let (mut inside, mut left, mut reflected) = (false, false, false);
    for &(_, event) in path {
        match event {
            Passes => {
                if reflected && !inside {
                    return true;
                }
                left |= inside;
                inside = !inside;
            }
            Reflects => reflected |= left && !inside,
        }
    }
    false
}

/// For concave stones: fails when a cell loses or makes light, no light leaves and
/// enters again, the unresolved share of the face exceeds 3 %, or a cell spends its surface
/// budget. It prints the face mean of the unresolved share.
#[test]
fn a_grooved_stone_conserves_energy_and_reenters() {
    let (planes, tools) = tunneled();
    let eval = carved(&planes, &tools, &glass());
    let frame = PoseFrame::of(0.0, FACE_UP_PITCH);
    let half = silhouette_half_extent(eval.outline(), frame);
    let radius = eval.outline().radius();
    let mut buffers = CellBuffers::new(false);
    let (mut unresolved, mut cells, mut most) = (0.0_f64, 0_u32, 0);
    let (mut in_out_in, mut tested_again) = (0, 0);
    for j in 0..48 {
        for i in 0..48 {
            let ray = view_cell_ray(frame, half, radius, 48, i, j, false).expect("a cell");
            let CellOutcome::Traced { unresolved: share } = trace_cell(&eval, ray, &mut buffers)
            else {
                continue;
            };
            let sum = total(&buffers.leaves, share);
            assert!((sum - 1.0).abs() < 1.0e-5, "cell ({i}, {j}): {sum}");
            unresolved += f64::from(share);
            cells += 1;
            most = most.max(buffers.probe.events);
            for leaf in &buffers.leaves {
                in_out_in += u32::from(passages_before_the_end(&buffers, leaf) >= 3);
                let path = events(&buffers, leaf);
                tested_again += u32::from(reflects_outside_and_enters_again(&path));
            }
        }
    }
    assert!(cells > 48 * 48 / 4, "{cells}");
    let mean = 100.0 * unresolved / f64::from(cells);
    println!(
        "unresolved, round brilliant with tunnels: {mean:.4} % of {cells} cells; most surfaces in a cell {most}"
    );
    assert!(mean <= 3.0, "{mean}");
    assert!(most < CHAIN_MAX_SURFACE_EVENTS, "{most}");
    assert!(in_out_in > 0, "no light enters a second time");
    assert!(
        tested_again > 0,
        "no light is reflected outside and enters again"
    );
}

/// Fails when a leaf that meets the stone while the list is full is emitted or lost, or a free
/// place is not taken.
#[test]
fn a_full_list_books_the_leaf_as_unresolved() {
    let (planes, tools) = dimpled(1.0);
    let eval = carved(&planes, &tools, &glass());
    let mut buffers = CellBuffers::new(false);
    let mut chain = Chain::new(FIGURE_LIMITS, &eval, &mut buffers);
    chain.push_facet(2, false);
    for _ in 0..WORKLIST_CAPACITY {
        chain.emit(&falling(1.5, 0.125, 0, 0), &LEFT);
    }
    assert_eq!(chain.unresolved.to_bits(), 0.0_f32.to_bits());
    chain.emit(&falling(1.5, 0.25, 0, 0), &LEFT);
    assert_eq!(chain.unresolved.to_bits(), 0.25_f32.to_bits());

    assert!(chain.work.pop().is_some());
    chain.emit(&falling(1.5, 0.5, 0, 0), &LEFT);
    assert_eq!(chain.unresolved.to_bits(), 0.25_f32.to_bits());
    let held = chain.work.pop().expect("the last one");
    assert_eq!(held.stokes.intensity().to_bits(), 0.5_f32.to_bits());
    assert_eq!(buffers.leaves.len(), 0);
}

/// Fails when a leaf below the cutoff that meets the stone is held or emitted.
#[test]
fn a_light_leaf_that_meets_the_stone_is_unresolved() {
    let (planes, tools) = dimpled(1.0);
    let eval = carved(&planes, &tools, &glass());
    let mut buffers = CellBuffers::new(false);
    let mut chain = Chain::new(FIGURE_LIMITS, &eval, &mut buffers);
    chain.push_facet(2, false);
    let half = 0.5 * CHAIN_CUTOFF;
    chain.emit(&falling(1.5, half, 0, 0), &LEFT);
    assert_eq!(chain.unresolved.to_bits(), half.to_bits());
    assert!(chain.work.pop().is_none());
    chain.emit(&falling(1.5, CHAIN_CUTOFF, 0, 0), &LEFT);
    assert_eq!(chain.unresolved.to_bits(), half.to_bits());
    assert!(chain.work.pop().is_some());
    assert_eq!(buffers.leaves.len(), 0);
}

/// Fails when the branches are not followed last in, first out.
///
/// Three leaves whose paths are one wall each fall onto the table. Each branch stores its wall
/// first, so the walls stand in the facet entries in the order the branches were followed.
#[test]
fn branches_are_taken_last_in_first_out() {
    let (planes, tools) = dimpled(1.0);
    let eval = carved(&planes, &tools, &glass());
    let mut buffers = CellBuffers::new(false);
    let mut chain = Chain::new(FIGURE_LIMITS, &eval, &mut buffers);
    for (at, wall) in [2, 3, 4].into_iter().enumerate() {
        chain.push_facet(wall, false);
        chain.emit(&falling(1.5, 0.2, at, 0), &LEFT);
    }
    chain.drain();
    let order: Vec<u16> = buffers.facets[3..]
        .iter()
        .copied()
        .filter(|entry| (2..=4).contains(&(entry & !FACET_PASSES)))
        .collect();
    let mut first_seen = order.clone();
    first_seen.dedup();
    assert_eq!(first_seen, [4, 3, 2], "{order:?}");
    // The wall was reflected off, the table is entered.
    assert_eq!(buffers.facets[3..5], [4, FACET_PASSES]);
    assert_eq!(
        events(&buffers, &buffers.leaves[0]),
        [(4, Reflects), (0, Reflects)]
    );
}

/// Quartz with a tilted axis and bands that differ along and across it.
fn crystal_material() -> GemMaterial {
    let mut material = GemMaterial::by_name("Quartz").expect("a built-in material");
    material.absorption = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::new(580.0, 60.0, 0.5)],
        vec![AbsorptionBand::new(450.0, 50.0, 0.5)],
    );
    material.c_axis = Vec3::new(0.5, 0.866, 0.0).normalize();
    material
}

/// Fails when a re-entry of a birefringent stone starts a second ray or takes another number
/// than its leaf's, loses light, or a branch does not go on with its record.
#[test]
fn a_birefringent_branch_keeps_the_rays_number() {
    let (planes, tools) = dimpled(1.0);
    let eval = carved(&planes, &tools, &crystal_material());
    for number in [0, 1] {
        let mut buffers = CellBuffers::new(false);
        let mut chain = Chain::new(FIGURE_LIMITS, &eval, &mut buffers);
        chain.push_facet(2, false);
        chain.emit(&falling(1.5, 0.5, 0, number), &LEFT);
        chain.drain();
        let unresolved = chain.unresolved;
        assert!(buffers.leaves.len() > 1);
        assert!(buffers.leaves.iter().all(|leaf| leaf.ray == number));
        assert!((total(&buffers.leaves, unresolved) - 0.5).abs() < 1.0e-5);
    }

    let mut ledger_leaves = 0;
    for pitch in [FACE_UP_PITCH, tilted()] {
        let ledger = pose(&eval, 0.0, pitch, true);
        assert_eq!(ledger.paths.len(), ledger.leaves.len());
        for cell in ledger.cells.iter().filter(|cell| cell.on_stone) {
            let leaves = ledger.leaves_of(cell);
            assert!(leaves.iter().all(|leaf| leaf.ray <= 1));
            assert!((total(leaves, cell.unresolved) - 1.0).abs() < 1.0e-5);
        }
        for (leaf, record) in ledger.leaves.iter().zip(&ledger.paths) {
            let split: f32 = record.principal.iter().sum();
            assert!(
                (split - leaf.len).abs() <= 1.0e-4 * leaf.len.max(1.0e-3),
                "{split} against {}",
                leaf.len
            );
            ledger_leaves += usize::from(leaf.ray == 1);
        }
    }
    assert!(ledger_leaves > 0);
}

/// Fails when a branch that left the stone before the split of its cell loses that state
/// on its way back in, or a branch that did not takes it on.
///
/// The branch re-enters as one settled ray, so no ray of it says that it could still split.
#[test]
fn an_unsplit_branch_stays_unsplit_through_its_re_entry() {
    let (planes, tools) = dimpled(1.0);
    let eval = carved(&planes, &tools, &crystal_material());
    for unsplit in [true, false] {
        let mut buffers = CellBuffers::new(false);
        let mut chain = Chain::new(FIGURE_LIMITS, &eval, &mut buffers);
        chain.push_facet(2, false);
        let mut light = falling(1.5, 0.5, 0, 0);
        light.unsplit = unsplit;
        chain.emit(&light, &LEFT);
        chain.drain();
        // What the table reflects at the re-entry, and what leaves after it.
        assert!(buffers.leaves.len() > 1);
        assert!(
            buffers
                .leaves
                .iter()
                .any(|leaf| leaf.kind == LeafKind::Refracted)
        );
        for leaf in &buffers.leaves {
            assert_eq!(leaf.unsplit, unsplit, "{:?}", events(&buffers, leaf));
        }
    }
}

/// Fails when the glare of the first entry that falls back into the stone counts as light
/// of ray 0, one of the two rays the transmitted light splits into at that entry.
#[test]
fn reentered_glare_is_of_neither_ray() {
    let (planes, tools) = dimpled(1.0);
    let eval = carved(&planes, &tools, &crystal_material());
    let mut buffers = CellBuffers::new(false);
    trace_cell(&eval, rim_ray(1.0), &mut buffers);
    let (mut reentered, mut transmitted) = (0, 0);
    for leaf in &buffers.leaves {
        let path = events(&buffers, leaf);
        let off_the_entry = path[0] == (DIMPLE, Reflects);
        assert_eq!(leaf.unsplit, off_the_entry, "{path:?}");
        if leaf.kind == LeafKind::Refracted {
            reentered += u32::from(off_the_entry);
            transmitted += u32::from(!off_the_entry);
        }
    }
    assert!(
        reentered > 0 && transmitted > 0,
        "{reentered} {transmitted}"
    );
}

/// Fails when a frosted surface met by a branch draws with another event number than the
/// number of surfaces in the branch's own sequence.
///
/// The dimple is frosted. A cell is sought whose ray it reflects back onto itself and reflects
/// there again, out of the stone: the second draw is event 1.
#[test]
fn a_frosted_branch_draws_with_its_own_surface_count() {
    let (planes, tools) = dimpled(1.0);
    let finishes: Vec<_> = (0..7)
        .map(|at| {
            if at == 6 {
                FacetFinish::Frosted
            } else {
                FacetFinish::Polished
            }
        })
        .collect();
    let material = glass();
    let eval = PreparedEval::new_finished(
        FinishedStone::new(
            StoneGeometry {
                planes: &planes,
                tools: &tools,
            },
            &finishes,
        ),
        &material,
    )
    .expect("planes");
    let draw = |hit: &HitRecord, dir: Vec3, seed: u32, number: u32| {
        let cos_i = (-dir).dot(hit.normal).clamp(0.0, 1.0);
        frosted_from_outside(1.544, hit.normal, dir, cos_i, seed, number)
    };
    let mut checked = 0;
    for step in 0_u16..10_000 {
        let along = 0.002 * f32::from(step % 100);
        let across = 0.002 * f32::from(step / 100);
        let (x, z) = (0.35 + along, across - 0.1);
        let ray = Ray {
            origin: Vec3::new(x, 5.0, z),
            dir: Vec3::NEG_Y,
        };
        let hit = eval.stone().intersect(ray).expect("the dimple");
        let point = ray.origin + hit.t * ray.dir;
        let seed = path_seed(point, ray.dir);
        let first = draw(&hit, ray.dir, seed, 0);
        if first.crossed {
            continue;
        }
        let onward = Ray {
            origin: point + first.dir * (1.0e-4 * eval.outline().half_width()),
            dir: first.dir,
        };
        let Some(again) = eval.stone().intersect(onward) else {
            continue;
        };
        let second = draw(&again, first.dir, seed, 1);
        let next = Ray {
            origin: onward.origin + again.t * onward.dir + second.dir * 4.0e-4,
            dir: second.dir,
        };
        if second.crossed || eval.stone().intersect(next).is_some() {
            continue;
        }
        let mut buffers = CellBuffers::new(false);
        trace_cell(&eval, ray, &mut buffers);
        let [leaf] = buffers.leaves[..] else {
            panic!("one glare leaf: {:?}", buffers.leaves);
        };
        assert!(leaf.dir.distance(second.dir) < 1.0e-6, "{}", leaf.dir);
        assert_eq!(events(&buffers, &leaf), [(DIMPLE, Reflects); 2]);
        checked += 1;
        if checked == 3 {
            break;
        }
    }
    assert_eq!(checked, 3);
}

/// Light inside a round cavity of the Plate falls back onto its wall from outside again and
/// again; the chain must stop at its budget with all light booked once.
fn assert_a_loop_in_a_cavity_ends_at_the_budget() {
    let planes = plate(1.5).planes;
    let tools = [ToolPrimitive::ball(Vec3::ZERO, 0.3)];
    let eval = carved(&planes, &tools, &glass());
    let mut start = falling(0.0, 1.0, 0, 0);
    (start.exit.at, start.exit.dir) = (Vec3::ZERO, Vec3::Y);
    let below = HitRecord {
        normal: Vec3::Y,
        ..LEFT
    };
    for max_events in [0, 1, 2, 3, 40] {
        let limits = ChainLimits {
            cutoff: 0.0,
            max_events,
            ..FIGURE_LIMITS
        };
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut buffers = CellBuffers::new(false);
            let mut chain = Chain::new(limits, &eval, &mut buffers);
            chain.push_facet(usize::from(DIMPLE), false);
            chain.emit(&start, &below);
            chain.drain();
            let (events, unresolved) = (chain.events, chain.unresolved);
            assert_eq!(events, max_events);
            let sum = total(&buffers.leaves, unresolved);
            assert!((sum - 1.0).abs() < 1.0e-5, "{max_events}: {sum}");
            let leaves: Vec<_> = buffers.leaves.iter().map(leaf_bits).collect();
            runs.push((leaves, buffers.facets.clone(), unresolved.to_bits()));
        }
        assert_eq!(runs[0], runs[1], "{max_events}");
    }
}

/// Fails when the surface budget does not count the meetings outside, does not stop the chain
/// at its limit, or books the light that is left twice or not at all.
#[test]
fn exterior_loop_and_queued_branches_terminate() {
    assert_a_loop_in_a_cavity_ends_at_the_budget();

    let (planes, tools) = dimpled(1.0);
    let eval = carved(&planes, &tools, &glass());
    let mut buffers = CellBuffers::new(false);
    let full = unresolved_of(trace_cell(&eval, rim_ray(1.0), &mut buffers));
    let spent = buffers.probe.events;
    let leaves: Vec<_> = buffers.leaves.iter().map(leaf_bits).collect();
    assert!(spent > 4, "{spent}");
    // With the entry alone, the glare that waits and the light inside are both left.
    for max_events in [1, spent - 1, spent, spent + 1] {
        let limits = ChainLimits {
            max_events,
            ..FIGURE_LIMITS
        };
        let unresolved = unresolved_of(trace_within(limits, &eval, rim_ray(1.0), &mut buffers));
        assert!((total(&buffers.leaves, unresolved) - 1.0).abs() < 1.0e-5);
        assert_eq!(buffers.probe.events, max_events.min(spent));
        let got: Vec<_> = buffers.leaves.iter().map(leaf_bits).collect();
        if max_events == 1 {
            assert_eq!(got.len(), 0);
            close(unresolved, 1.0, 1.0e-6, "nothing is followed");
        } else if max_events < spent {
            // What was traced stands as it was.
            assert_eq!(got[..], leaves[..got.len()]);
            assert!(
                f64::from(unresolved) > f64::from(full) - 1.0e-6,
                "{unresolved}"
            );
        } else {
            assert_eq!(got, leaves);
            assert_eq!(unresolved.to_bits(), full.to_bits());
        }
    }
}
