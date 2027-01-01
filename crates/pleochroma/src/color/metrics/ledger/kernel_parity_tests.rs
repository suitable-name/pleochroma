//! The renderer's kernel as referee: the chain of the ledger against the deterministic branch
//! tree of the path cache, ray by ray and at the same index.
//!
//! The tree is built by the interface kernel of the Path-Traced picture and uses nothing of
//! the chain. Both get the same cell ray; `accounting` reduces both to the same form.

use glam::Vec3;
use pleochroma_vault::test_designs::TestDesign;
use std::f32::consts::FRAC_PI_6;

use super::{
    super::{
        finished::FinishedStone,
        model::{CHAIN_CUTOFF, CHAIN_MAX_SEGMENTS, DOWN_FACING_Y, FACE_GRID, RESTART_SHARE},
        prepared::PreparedEval,
    },
    PoseFrame,
    crystal::{CrystalRay, enter_crystal, solve_hit},
    pose::trace_pose_ledger,
    silhouette_half_extent,
    test_stones::{colorless, designs, library, plate, roof},
    view_cell_ray,
};
use crate::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{
        absorption::AbsorptionTensor,
        fluorescence::Fluorescence,
        materials::GemMaterial,
        polarization::StokesVector,
        raytracer::{
            HitRecord, Ray, build_plane_soa,
            camera::FACE_UP_PITCH,
            intersect_stone::intersect_stone_soa_side,
            refraction::boundary::{BoundaryChannels, BoundaryCrystal},
            surface::SurfaceScene,
            transport::PreparedMaterial,
        },
    },
    renderer::{
        buffers::is_anisotropic,
        path_cache::{
            StoneTraits,
            build::{
                DISPERSION_GATE_BG, Leaf as TreeLeaf, MAX_NODES_PER_TREE, NodeInfo, Pruned,
                TraceKit, Tree,
            },
            check_eligibility,
            eligibility::check_material,
            record::{COMB_LEN, COMB_NM, DEPTH_LEN, FLAG_DIRECT, FLAG_GLARE, REFERENCE_SLOT},
        },
    },
};

mod accounting;

use accounting::{
    Bin, Counts, Fault, Side, Verdict, Way, bin_distance, brightness, chain_side, is_required,
    judge, tree_side, unpaired,
};

/// Cells across the square of the leaf by leaf comparisons.
const GRID: u16 = 12;
/// The index of the singly refracting stones.
const INDEX: f32 = 1.54;

/// The pitches of the comparisons: table-up and tilted by 30 degrees.
const PITCHES: [f32; 2] = [FACE_UP_PITCH, FACE_UP_PITCH - FRAC_PI_6];

/// The figures' preparation of the stone at `wavelength_nm`; the ledger reads no lighting.
fn prepare_at<'a>(
    planes: &'a [GpuFacetPlane],
    material: &GemMaterial,
    wavelength_nm: f32,
) -> PreparedEval<'a> {
    PreparedEval::new_finished_at(
        FinishedStone::polished(StoneGeometry::planes_only(planes)),
        material,
        wavelength_nm,
    )
    .expect("the stone has planes")
}

/// One cell of one pose as both walkers see it.
struct CellPair {
    chain: Side,
    tree: Side,
    /// The unit vector from the stone to the eye.
    eye: Vec3,
    /// Nodes, truncated weight and dropped children of the tree.
    tree_state: (usize, f32, u32),
}

/// Hands `take` every cell of the 12-grid of both poses, traced by both walkers at 560 nm
/// with the same cutoff and depth.
fn for_each_cell(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    mut take: impl FnMut(&CellPair),
) {
    let eval = prepare_at(planes, material, COMB_NM[REFERENCE_SLOT]);
    let soa = build_plane_soa(planes);
    let prepared = PreparedMaterial::new(material);
    let kit = TraceKit::new(
        planes,
        &soa,
        &prepared,
        (CHAIN_MAX_SEGMENTS, CHAIN_CUTOFF),
        DISPERSION_GATE_BG,
    )
    .expect("the path cache traces the material");
    for pitch in PITCHES {
        let ledger = trace_pose_ledger(&eval, 0.0, pitch, GRID, None, false).expect("a solid");
        let frame = PoseFrame::of(0.0, pitch);
        for j in 0..GRID {
            for i in 0..GRID {
                let ray = view_cell_ray(frame, ledger.half, ledger.radius, GRID, i, j, false)
                    .expect("a cell of the grid");
                let cell = &ledger.cells[usize::from(j) * usize::from(GRID) + usize::from(i)];
                let entry_down = intersect_stone_soa_side(
                    ray,
                    &soa,
                    planes.len(),
                    crate::geometry::tool::PreparedTools::none(),
                )
                .is_some_and(|(hit, _)| hit.normal.y < DOWN_FACING_Y);
                let tree = kit.trace(ray, REFERENCE_SLOT);
                take(&CellPair {
                    chain: chain_side(&ledger, cell),
                    tree: tree_side(&tree, planes, entry_down),
                    eye: ledger.eye,
                    tree_state: (tree.nodes.len(), tree.truncated, tree.non_finite_dropped),
                });
            }
        }
    }
}

/// The preconditions of a comparison that the material and the stone decide.
fn assert_eligible(name: &str, material: &GemMaterial) {
    assert_eq!(
        material.edge_rounding_radius.to_bits(),
        0.0_f32.to_bits(),
        "{name}: the tree bends the normal near a rounded edge, the chain does not"
    );
    let traits = StoneTraits {
        material,
        facet_finishes: &[],
        tools: &[],
        fluorescence: Fluorescence::none(),
        surface: SurfaceScene::IDEAL,
    };
    assert_eq!(check_eligibility(&traits), Ok(()), "{name}");
}

/// Fails when a leaf above twice the cutoff of the chain or of the tree has no partner
/// of the same direction and weight on the other side, when the hit masks differ, or when a
/// tree does not meet its preconditions.
#[test]
fn the_chain_and_the_path_cache_tree_carry_the_same_light() {
    let material = colorless(INDEX);
    let mut stones = vec![("Plate", plate(INDEX).planes), ("Roof", roof(INDEX).planes)];
    stones.extend(designs());
    println!("{} of 6 stones", stones.len());
    for (name, planes) in stones {
        assert_eligible(name, &material);
        let mut counts = Counts::default();
        let mut left = [0_usize; 2];
        let mut required = 0_usize;
        for_each_cell(&planes, &material, |cell| {
            let (nodes, truncated, dropped) = cell.tree_state;
            assert!(nodes < MAX_NODES_PER_TREE, "{name}: {nodes} nodes");
            assert!(truncated == 0.0, "{name}: truncated {truncated}");
            assert_eq!(dropped, 0, "{name}");
            let verdict = judge(&cell.chain, &cell.tree);
            counts.add(verdict);
            if verdict == Verdict::Compare {
                let [tree, chain] = unpaired(&cell.tree.ways, &cell.chain.ways);
                left[0] += tree;
                left[1] += chain;
                required += cell.tree.ways.iter().filter(|way| is_required(way)).count();
            }
        });
        println!(
            "V-O1 {name}: {} cells compared, {required} leaves, without a partner: tree {} \
             chain {}",
            counts.compared, left[0], left[1]
        );
        assert_eq!(counts.faults(), [0; 3], "{name}: {counts:?}");
        assert_eq!(counts.truncated, 0, "{name}: {counts:?}");
        assert!(counts.compared > 0 && required > 0, "{name}: {counts:?}");
        assert_eq!(left, [0, 0], "{name}");
    }
}

/// `material` without absorption: the tree prunes by the absorbed intensity and the chain has
/// no absorption, so an absorbing material would be pruned differently.
fn without_absorption(mut material: GemMaterial) -> GemMaterial {
    if material.absorbs() {
        material.absorption = AbsorptionTensor::isotropic(Vec::new());
        println!(
            "{}: the absorption is cleared on the test's copy",
            material.name
        );
    }
    material
}

/// The built-in birefringent materials the path cache accepts, in the order of the table.
fn birefringent_materials() -> impl Iterator<Item = &'static GemMaterial> {
    GemMaterial::built_in()
        .iter()
        .filter(|material| is_anisotropic(material) && check_material(material).is_ok())
}

/// The first accepted material of one kind that does not absorb, else the first accepted one
/// without its absorption.
fn first_of_kind(biaxial: bool) -> GemMaterial {
    let of_kind =
        || birefringent_materials().filter(|m| m.biaxial_delta_beta_alpha.is_some() == biaxial);
    let material = of_kind()
        .find(|material| !material.absorbs())
        .or_else(|| of_kind().next())
        .unwrap_or_else(|| panic!("no accepted material, biaxial: {biaxial}"));
    without_absorption(material.clone())
}

/// The sums of the per-cell differences of one design in one material.
#[derive(Default)]
struct Differences {
    counts: Counts,
    d_sum: f64,
    d_max: f64,
    brightness_sum: f64,
    brightness_max: f64,
}

/// Compares the bins and the Brightness of every cell, prints the line of the design and
/// returns the mean of `D` and of the Brightness difference.
fn compare_bins(
    design: &str,
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
) -> (Counts, f64, f64) {
    let name = format!("{design}, {}", material.name);
    assert_eligible(&name, material);
    let mut sums = Differences::default();
    for_each_cell(planes, material, |cell| {
        let verdict = judge(&cell.chain, &cell.tree);
        sums.counts.add(verdict);
        if verdict != Verdict::Compare {
            return;
        }
        let distance = bin_distance(&cell.chain, &cell.tree);
        let difference =
            (brightness(&cell.chain.ways, cell.eye) - brightness(&cell.tree.ways, cell.eye)).abs();
        sums.d_sum += distance;
        sums.d_max = sums.d_max.max(distance);
        sums.brightness_sum += difference;
        sums.brightness_max = sums.brightness_max.max(difference);
    });
    let counts = sums.counts;
    assert_eq!(counts.faults(), [0; 3], "{name}: {counts:?}");
    assert!(counts.compared > 0, "{name}: {counts:?}");
    let cells = f64::from(counts.compared);
    let (d_mean, brightness_mean) = (sums.d_sum / cells, sums.brightness_sum / cells);
    println!(
        "V-O2 {name}: D mean {d_mean:.4} max {:.4}; Brightness difference mean \
         {brightness_mean:.3} max {:.3} points; {} cells compared, {} excluded",
        sums.d_max, sums.brightness_max, counts.compared, counts.truncated
    );
    (counts, d_mean, brightness_mean)
}

/// The round brilliant and, with the design library, one of its designs.
fn crystal_designs() -> Vec<(&'static str, Vec<GpuFacetPlane>)> {
    let mut stones = vec![(
        "standard round brilliant",
        StandardGemCuts::standard_round_brilliant(),
    )];
    let design = TestDesign::RoundTrichecker12;
    let loaded = library(design);
    stones.extend(loaded.map(|planes| (design.name(), planes)));
    stones
}

/// Fails when the energy of a birefringent stone's cells lies in other bins than the
/// tree's (mean `D` above 0.03), when the Brightness differs by more than 2 points on the
/// mean, or when more than a tenth of the hit cells had to be left out.
#[test]
fn a_birefringent_stone_agrees_with_the_tree() {
    let materials = [first_of_kind(false), first_of_kind(true)];
    let most = birefringent_materials()
        .max_by(|a, b| {
            a.birefringence_delta
                .abs()
                .total_cmp(&b.birefringence_delta.abs())
        })
        .expect("an accepted birefringent material");
    let most = without_absorption(most.clone());
    for (design, planes) in crystal_designs() {
        for material in &materials {
            let (counts, d_mean, brightness_mean) = compare_bins(design, &planes, material);
            let name = format!("{design}, {}", material.name);
            assert!(counts.exclusion_within_limit(), "{name}: {counts:?}");
            assert!(d_mean <= 0.03, "{name}: mean D {d_mean}");
            assert!(brightness_mean <= 2.0, "{name}: {brightness_mean} points");
        }
        // Printed for the record, without a limit.
        compare_bins(design, &planes, &most);
    }
}

/// What the rays of a cell that enters through the table have to be in one pose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AxisCase {
    /// One coherent ray.
    Coherent,
    /// Two single-mode rays that the solver takes as both polarizations at the first
    /// pavilion facet.
    BothPolarizations,
    /// Two single-mode rays that the solver takes as their modes there.
    Modes,
}

/// Whether a solver answer changes with the polarization of the incident light. A wave the
/// solver takes as one mode answers with the intensity alone, bit for bit.
fn reads_the_polarization(answer: &BoundaryChannels) -> bool {
    let s_wave = StokesVector::new(1.0, 1.0, 0.0, 0.0);
    let p_wave = StokesVector::new(1.0, -1.0, 0.0, 0.0);
    answer.channels.iter().flatten().any(|channel| {
        (channel.stokes(s_wave).intensity() - channel.stokes(p_wave).intensity()).abs() > 1.0e-3
    })
}

/// The first facet that the ray of `ray_dir` from `origin` meets inside the stone.
fn first_facet_inside(eval: &PreparedEval<'_>, origin: Vec3, ray_dir: Vec3) -> HitRecord {
    let restart = RESTART_SHARE * eval.outline().half_width();
    let inside = Ray {
        origin: origin + ray_dir * restart,
        dir: ray_dir,
    };
    eval.stone()
        .intersect(inside)
        .expect("a ray from the table meets the pavilion")
}

/// Asserts the state of the rays of every cell of the pose at `pitch` that enters through the
/// table.
fn assert_the_rays_are(
    eval: &PreparedEval<'_>,
    crystal: BoundaryCrystal,
    pitch: f32,
    case: AxisCase,
) {
    let frame = PoseFrame::of(0.0, pitch);
    let half = silhouette_half_extent(eval.outline(), frame);
    let radius = eval.outline().radius();
    let mut through_the_table = 0_u32;
    for j in 0..GRID {
        for i in 0..GRID {
            let ray = view_cell_ray(frame, half, radius, GRID, i, j, false).expect("a cell");
            let Some(hit) = eval.stone().intersect(ray) else {
                continue;
            };
            if hit.normal != Vec3::Y {
                continue;
            }
            through_the_table += 1;
            let light = StokesVector::unpolarized(1.0);
            let [first, second] = enter_crystal(ray.dir, light, &hit, crystal, None).rays;
            let first = first.expect("light enters");
            if case == AxisCase::Coherent {
                assert!(second.is_none(), "{case:?}");
                assert!(matches!(first.ray, CrystalRay::Coherent { .. }), "{case:?}");
                assert!(first.split_available, "{case:?}");
                continue;
            }
            let point = ray.origin + hit.t * ray.dir;
            for next in [first, second.expect("two rays")] {
                assert!(matches!(next.ray, CrystalRay::Mode { .. }), "{case:?}");
                assert!(!next.split_available, "{case:?}");
                let pavilion = first_facet_inside(eval, point, next.ray.s());
                assert!(
                    pavilion.normal.y < DOWN_FACING_Y,
                    "{case:?}: {}",
                    pavilion.normal
                );
                let answer = solve_hit(&next.ray, &pavilion, crystal)
                    .host
                    .expect("the solver answers");
                assert_eq!(
                    reads_the_polarization(&answer),
                    case == AxisCase::BothPolarizations,
                    "{case:?}, cell ({i}, {j})"
                );
            }
        }
    }
    assert!(through_the_table > 0, "{case:?}");
}

/// The Brightness of the pose at `pitch` in points, after asserting that every cell closes.
fn pose_brightness(eval: &PreparedEval<'_>, pitch: f32) -> f64 {
    let ledger = trace_pose_ledger(eval, 0.0, pitch, FACE_GRID, None, false).expect("a solid");
    let (mut sum, mut cells) = (0.0, 0_u32);
    for cell in ledger.cells.iter().filter(|cell| cell.on_stone) {
        let side = chain_side(&ledger, cell);
        let energy: f64 = side.ways.iter().map(|way| way.weight).sum();
        let total = energy + side.unresolved;
        assert!((total - 1.0).abs() < 1.0e-5, "pitch {pitch}: {total}");
        sum += brightness(&side.ways, ledger.eye);
        cells += 1;
    }
    assert!(cells > 0, "pitch {pitch}");
    sum / f64::from(cells)
}

/// Fails when a pose does not reach the state of the rays it is there for, when a cell
/// loses light, or when the Brightness steps by a point or more next to the optic axis.
///
/// The three poses, in `f32`. `FACE_UP_PITCH` is the `f32` next to a quarter turn,
/// 1.570796371, which is 4.37e-8 rad above it, and the frame takes that exact value as a
/// quarter turn: the view runs along `(0, -1, 0)`, the optic axis, and light through a table
/// with that normal is one coherent ray. Between 1 and 2 the spacing of `f32` is 2^-23 =
/// 1.19e-7, so the next value below is 7.55e-8 rad short of a quarter turn: the view has a z
/// component of -7.55e-8, the wave in the crystal is `7.55e-8 / n`, about 4.9e-8 rad, off the
/// axis. There the two indices differ by about `dn * angle^2`, 1e-17, below the 64 `f64`
/// epsilons (1.4e-14) at which the solver joins two waves, but the walk-off of about
/// `2 dn / n * angle`, 5e-10 rad, is far above 256 epsilons (5.7e-14): two single-mode rays.
/// (The two roots of the solver coincide to rounding there, and the fields it builds for them
/// lie in the plane normal to the permittivity times the wave vector, which keeps the walk-off
/// of the extraordinary one.) Both waves are inside the 8 `f32` epsilons (9.5e-7 rad) within
/// which the solver takes an incoming wave as both polarizations. At `FACE_UP_PITCH - 1e-4`
/// the wave is about `1e-4 / n` rad off the axis, outside that window: each ray is solved as
/// its mode.
#[test]
fn next_to_the_optic_axis_the_figures_do_not_jump() {
    let material = first_of_kind(false);
    assert_eq!(
        material.c_axis,
        Vec3::Y,
        "{}: this test needs a material whose optic axis is exactly +y",
        material.name
    );
    // A design without a flat table has no ray along its axis inside.
    let has_flat_table = |planes: &[GpuFacetPlane]| {
        planes
            .iter()
            .any(|plane| Vec3::from_array(plane.normal) == Vec3::Y)
    };
    let (design, planes) = crystal_designs()
        .into_iter()
        .rev()
        .find(|(_, planes)| has_flat_table(planes))
        .expect("the round brilliant has a table whose normal is exactly (0, 1, 0)");

    let below = f32::from_bits(FACE_UP_PITCH.to_bits() - 1);
    let poses = [
        (FACE_UP_PITCH, AxisCase::Coherent),
        (below, AxisCase::BothPolarizations),
        (FACE_UP_PITCH - 1.0e-4, AxisCase::Modes),
    ];
    let eval = PreparedEval::new(StoneGeometry::planes_only(&planes), &material)
        .expect("the stone has planes");
    let crystal = eval.crystal().expect("a birefringent stone");
    let readings = poses.map(|(pitch, case)| {
        assert_the_rays_are(&eval, crystal, pitch, case);
        pose_brightness(&eval, pitch)
    });
    let [on, beside, off] = readings;
    let differences = [on - beside, on - off, beside - off].map(f64::abs);
    println!(
        "V-O3 {design}, {}: Brightness {on:.3} {beside:.3} {off:.3}; differences {:.3} {:.3} \
         {:.3} points",
        material.name, differences[0], differences[1], differences[2]
    );
    assert!(
        differences.iter().all(|&difference| difference < 1.0),
        "{differences:?}"
    );
}

/// A tree of the root and, per entry of `leaves`, one child node that ends in a leaf with
/// these flags and this weight in the reference slot.
fn hand_tree(leaves: &[(u32, f32)]) -> Tree {
    let node = |sig, parent| NodeInfo {
        sig,
        parent,
        diverged: false,
        weight: 1.0,
    };
    let mut tree = Tree::default();
    tree.nodes.push(node(0, u32::MAX));
    for &(flags, weight) in leaves {
        let index = if flags & FLAG_DIRECT != 0 {
            0
        } else {
            let sig = u64::try_from(tree.nodes.len()).expect("few nodes");
            tree.nodes.push(node(sig, 0));
            tree.nodes.len() - 1
        };
        // The other slots differ, so a reader of another slot or of the mean is seen.
        let mut smooth = [0.9; COMB_LEN];
        smooth[REFERENCE_SLOT] = weight;
        tree.leaves.push(TreeLeaf {
            node: u32::try_from(index).expect("few nodes"),
            sig: tree.nodes[index].sig,
            branch: [0; 2],
            dir: Vec3::Y,
            weight: [0.5; COMB_LEN],
            smooth,
            depth: [0.0; DEPTH_LEN],
            flags,
        });
    }
    tree
}

/// A hit side with these leaves along +y and this energy without a leaf.
fn hand_side(ways: &[(Bin, f64)], unresolved: f64) -> Side {
    Side {
        hit: true,
        ways: ways
            .iter()
            .map(|&(bin, weight)| Way {
                bin,
                dir: Vec3::Y,
                down_facing: false,
                weight,
            })
            .collect(),
        unresolved,
        ..Side::default()
    }
}

/// The verdicts on the hand-made trees, one per reason.
fn assert_the_verdicts(planes: &[GpuFacetPlane]) -> Counts {
    let miss = Side::default();
    let glare = hand_side(&[(Bin::Glare, 0.25)], 0.0);
    let read = |tree: &Tree| tree_side(tree, planes, false);
    let mut counts = Counts::default();
    let mut expect = |chain: &Side, tree: &Side, verdict: Verdict| {
        assert_eq!(judge(chain, tree), verdict);
        counts.add(verdict);
    };

    // The unit leaf of the root is a miss, and only against a miss.
    let direct = read(&hand_tree(&[(FLAG_DIRECT, 1.0)]));
    assert!(!direct.hit && direct.ways.is_empty());
    expect(&miss, &direct, Verdict::Miss);
    expect(&glare, &direct, Verdict::Fault(Fault::HitMask));
    let genuine = read(&hand_tree(&[(FLAG_GLARE, 0.25)]));
    expect(&miss, &genuine, Verdict::Fault(Fault::HitMask));

    // A real glare leaf is a hit with its reference-slot weight in the glare bin.
    assert!(genuine.hit);
    assert_eq!(genuine.ways.len(), 1);
    assert_eq!(genuine.ways[0].bin, Bin::Glare);
    assert_eq!(genuine.ways[0].weight.to_bits(), 0.25_f64.to_bits());
    expect(&glare, &genuine, Verdict::Compare);

    // A refracted leaf whose signature no facet explains.
    let lost = read(&hand_tree(&[(FLAG_GLARE, 0.25), (0, 0.5)]));
    assert_eq!(lost.ways[1].bin, Bin::NoFacet);
    expect(&glare, &lost, Verdict::Fault(Fault::NoFacet));

    // A dropped child is a fault also in a tree that was cut short.
    let mut dropped = hand_tree(&[(FLAG_GLARE, 0.25)]);
    dropped.truncated = 0.2;
    dropped.non_finite_dropped = 1;
    expect(&glare, &read(&dropped), Verdict::Fault(Fault::NotFinite));
    let not_a_number = hand_side(&[(Bin::Glare, f64::NAN)], 0.0);
    expect(&not_a_number, &genuine, Verdict::Fault(Fault::NotFinite));

    let mut cut = hand_tree(&[(FLAG_GLARE, 0.25)]);
    cut.truncated = 0.2;
    expect(&glare, &read(&cut), Verdict::Truncated);
    counts
}

/// Fails when the accounting of the comparison takes a miss for a leaf, leaves out a cell for
/// the wrong reason, reads the spectral mean for the reference slot, pairs a leaf twice or
/// lets an unmatched leaf of twice the cutoff pass.
#[test]
fn physical_bins_exclude_only_matched_misses() {
    let planes = plate(INDEX).planes;
    let counts = assert_the_verdicts(&planes);
    assert_eq!(
        counts,
        Counts {
            misses: 1,
            compared: 1,
            truncated: 1,
            mask_faults: 2,
            not_finite: 2,
            no_facet: 1,
        }
    );
    // One in ten may be left out, one in nine may not.
    let tenth = |compared| Counts {
        compared,
        truncated: 1,
        ..Counts::default()
    };
    assert!(tenth(9).exclusion_within_limit());
    assert!(!tenth(8).exclusion_within_limit());

    // The energy without a leaf is the pruned power of the reference slot: 0.1, not the
    // spectral mean 0.3, and not the truncated 0.2.
    let mut pruned = hand_tree(&[(FLAG_GLARE, 0.25)]);
    pruned.pruned.push(Pruned {
        parent: 0,
        child_sig: 0,
        mean: 0.3,
        hero: 0.1,
    });
    pruned.truncated = 0.2;
    let tree = tree_side(&pruned, &planes, false);
    assert_eq!(tree.unresolved.to_bits(), f64::from(0.1_f32).to_bits());
    let chain = hand_side(&[(Bin::Glare, 0.25)], f64::from(0.1_f32));
    assert!(bin_distance(&chain, &tree) < 1.0e-12);

    // 0.65 in facet 1 against 0.65 in facet 2 is 0.65 of the light in the wrong bin.
    let first = hand_side(&[(Bin::Glare, 0.25), (Bin::Facet(1), 0.65)], 0.1);
    let second = hand_side(&[(Bin::Glare, 0.25), (Bin::Facet(2), 0.65)], 0.1);
    assert!((bin_distance(&first, &second) - 0.65).abs() < 1.0e-12);
    assert!(bin_distance(&first, &first) < 1.0e-12);

    assert_the_pairing();
}

/// The pairing cases of [`physical_bins_exclude_only_matched_misses`].
fn assert_the_pairing() {
    let ways = |weights: &[f64]| {
        let leaves: Vec<_> = weights.iter().map(|&w| (Bin::Glare, w)).collect();
        hand_side(&leaves, 0.0).ways
    };
    // One direction with two powers, in reversed order.
    let tree = ways(&[0.3, 0.1]);
    assert_eq!(unpaired(&tree, &ways(&[0.1, 0.3])), [0, 0]);
    // An extra duplicate, and a missing leaf.
    assert_eq!(unpaired(&tree, &ways(&[0.1, 0.3, 0.3])), [0, 1]);
    assert_eq!(unpaired(&tree, &ways(&[0.1])), [1, 0]);
    // A weight 2e-4 off, and a direction 2e-4 off.
    assert_eq!(unpaired(&ways(&[0.3]), &ways(&[0.3002])), [1, 1]);
    let mut turned = ways(&[0.3]);
    turned[0].dir = Vec3::new(2.0e-4, 1.0, 0.0).normalize();
    assert_eq!(unpaired(&ways(&[0.3]), &turned), [1, 1]);
    // Twice the cutoff needs a partner, less does not; a lighter leaf may be the partner.
    let floor = 2.0 * f64::from(CHAIN_CUTOFF);
    assert_eq!(unpaired(&ways(&[floor]), &[]), [1, 0]);
    assert_eq!(unpaired(&[], &ways(&[floor])), [0, 1]);
    assert_eq!(unpaired(&ways(&[0.999 * floor]), &[]), [0, 0]);
    assert_eq!(unpaired(&ways(&[floor]), &ways(&[floor - 5.0e-5])), [0, 0]);
}
