//! The classes of the cells: on hand-written leaves at the edges of the rules, on the Plate
//! and the Roof, and as a partition of whole poses. The zones, Contrast and the lightness grid
//! are in the child modules.

use glam::Vec3;
use pleochroma_vault::test_designs::TestDesign;

use super::{
    super::{
        LeafLight, Ledger,
        pose::trace_pose_ledger,
        rig_sky::RigSky,
        test_stones::{AnalyticStone, designs, library, plate, roof},
    },
    *,
};
use crate::{
    color::metrics::STANDARD_HEAD_DEG,
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane},
    optics::{
        materials::GemMaterial,
        raytracer::{LightingPreset, camera::FACE_UP_PITCH},
    },
};

mod contrast;
mod lightness;
mod zones;

const GRID: u16 = 48;

/// A leaf of a written cell.
fn leaf(kind: LeafKind, dir: Vec3, weight: f32, down_facing: bool) -> Leaf {
    Leaf {
        dir,
        weight,
        exit_cos: 1.0,
        len: 0.0,
        exit_facet: 0,
        reflections: 0,
        kind,
        down_facing,
        ray: 0,
        guest: false,
        unsplit: false,
        path_start: 0,
        path_len: 0,
    }
}

/// A refracted leaf toward the eye over `+y`, lit by every dome and hidden by every head.
fn up(weight: f32) -> Leaf {
    leaf(LeafKind::Refracted, Vec3::Y, weight, false)
}

/// A glare leaf toward the eye.
fn glare(weight: f32) -> Leaf {
    leaf(LeafKind::Glare, Vec3::Y, weight, false)
}

/// A refracted leaf out of the back.
fn out_of_the_back(weight: f32) -> Leaf {
    leaf(LeafKind::Refracted, Vec3::NEG_Y, weight, true)
}

/// A refracted leaf through the front toward the dark half of a dome.
fn into_the_dark(weight: f32) -> Leaf {
    leaf(LeafKind::Refracted, Vec3::NEG_Y, weight, false)
}

/// The budget of `leaves` under the standard, the eye over `+y`.
fn budget(leaves: &[Leaf], unresolved: f32, head: Head) -> CellBudget {
    cell_budget(leaves, unresolved, &Sky::standard(), Vec3::Y, Vec3::Y, head)
}

fn standard_head() -> Head {
    Head::soft(STANDARD_HEAD_DEG)
}

/// The `f32` next below a positive `value`.
fn below(value: f32) -> f32 {
    f32::from_bits(value.to_bits() - 1)
}

/// The `f32` next above a positive `value`.
fn above(value: f32) -> f32 {
    f32::from_bits(value.to_bits() + 1)
}

fn same(value: f32, expected: f32, what: &str) {
    assert_eq!(
        value.to_bits(),
        expected.to_bits(),
        "{what}: {value} against {expected}"
    );
}

const EXTINCT: CellClass = CellClass::Extinct { by_head: false };
const EXTINCT_BY_HEAD: CellClass = CellClass::Extinct { by_head: true };

/// The kept ledger of the view of `stone` at yaw 0 and `pitch`.
fn view(stone: &AnalyticStone, pitch: f32) -> Ledger {
    trace_pose_ledger(&stone.prepare(), 0.0, pitch, GRID, None, false).expect("a solid")
}

/// The area figures of a kept ledger under the standard with `head`.
fn areas(ledger: &Ledger, head: Head) -> AreaReading {
    let mut sink = AppearanceSink::new(ledger.eye, Sky::standard(), head);
    ledger.replay(&mut sink);
    sink.finish()
}

/// Fails when `t` is taken as `b - g`, when a rule compares with `>` instead of `>=` or
/// glare makes a cell lit, or when the head loses a tie.
#[test]
fn class_thresholds_avoid_cancellation() {
    // The control: in `f32`, adding the glare and taking it off again misses the threshold.
    let rounded = std::hint::black_box(0.18_f32) + 0.172;
    assert!(rounded - 0.172 < 0.18);
    let cell = budget(&[glare(0.172), up(0.18)], 0.0, Head::none());
    same(cell.t, 0.18, "through");
    same(cell.g, 0.172, "glare");
    assert_eq!(cell.class(), CellClass::Lit);

    for (through, class) in [
        (below(0.18), EXTINCT_BY_HEAD),
        (0.18, CellClass::Lit),
        (above(0.18), CellClass::Lit),
    ] {
        // Nothing is blocked or lost, so the tie of zeros names the head.
        let cell = budget(&[up(through)], 0.0, Head::none());
        assert_eq!(cell.class(), class, "t = {through}");
    }
    for (back, class) in [
        (below(0.5), EXTINCT),
        (0.5, CellClass::Window),
        (above(0.5), CellClass::Window),
    ] {
        let cell = budget(&[out_of_the_back(back)], 0.0, Head::none());
        same(cell.k, back, "leak");
        assert_eq!(cell.class(), class, "k = {back}");
    }
    // Both thresholds at once: the window comes first, and only from its own threshold on.
    for (back, class) in [(0.5, CellClass::Window), (below(0.5), CellClass::Lit)] {
        let cell = budget(&[out_of_the_back(back), up(0.18)], 0.0, Head::none());
        assert_eq!(cell.class(), class, "k = {back}");
    }
    // Glare alone lights nothing.
    let cell = budget(&[glare(0.5)], 0.0, Head::none());
    same(cell.b, 0.5, "seen");
    same(cell.t, 0.0, "through");
    assert!(matches!(cell.class(), CellClass::Extinct { .. }));

    // Head against dark: a tie is the head's, one step more dark is not.
    for (dark, class) in [(0.25, EXTINCT_BY_HEAD), (above(0.25), EXTINCT)] {
        let cell = budget(&[up(0.25), into_the_dark(dark)], 0.0, standard_head());
        same(cell.h, 0.25, "blocked");
        same(cell.d, dark, "dark");
        assert_eq!(cell.class(), class, "d = {dark}");
    }
    // The same against the three other losses together.
    let leaves = [up(0.5), out_of_the_back(0.25), into_the_dark(0.125)];
    for (unresolved, class) in [(0.125, EXTINCT_BY_HEAD), (above(0.125), EXTINCT)] {
        let cell = budget(&leaves, unresolved, standard_head());
        assert_eq!(cell.class(), class, "u = {unresolved}");
    }
}

/// Fails when the window rule does not come before the lit rule.
#[test]
fn the_order_of_the_rules_is_window_then_lit() {
    let cell = budget(&[out_of_the_back(0.5), up(0.5)], 0.0, Head::none());
    same(cell.k, 0.5, "leak");
    same(cell.t, 0.5, "through");
    assert_eq!(cell.class(), CellClass::Window);
}

/// Fails when the reflection off a crown facet lights a dark spot.
///
/// Diamond mirrors 0.172 of a lit dome; 0.02 more through the stone make `b` 0.192, above the
/// threshold, and `t` 0.02.
#[test]
fn a_dark_crown_cell_of_diamond_is_extinct() {
    let cell = budget(&[glare(0.172), up(0.02)], 0.808, Head::none());
    assert!((cell.b - 0.192).abs() < 1.0e-6, "{}", cell.b);
    same(cell.t, 0.02, "through");
    assert_eq!(cell.class(), EXTINCT);
}

/// Fails when blocking the glare of a dark cell changes its class.
///
/// The glare leaf points at the eye and is blocked; the leaf through the stone points 40
/// degrees aside and is not. The head then takes 0.172, less than the 0.808 unresolved.
#[test]
fn extinction_does_not_depend_on_glare() {
    let (sin, cos) = 40.0_f32.to_radians().sin_cos();
    let aside = leaf(LeafKind::Refracted, Vec3::new(sin, cos, 0.0), 0.02, false);
    let leaves = [glare(0.172), aside];
    let lit = budget(&leaves, 0.808, Head::none());
    let blocked = budget(&leaves, 0.808, standard_head());
    same(lit.g, 0.172, "glare");
    same(blocked.g, 0.0, "blocked glare");
    same(blocked.h, 0.172, "blocked");
    assert_eq!([lit.class(), blocked.class()], [EXTINCT; 2]);
}

/// Fails when a part of a cell is counted twice or not at all.
///
/// Glare 0.1 and a leaf of 0.3 toward the eye, both hidden by the head, 0.2 out of the back,
/// 0.15 into the dark, 0.25 unresolved.
#[test]
fn the_parts_of_a_cell_add_up_to_its_light() {
    let leaves = [
        glare(0.1),
        up(0.3),
        out_of_the_back(0.2),
        into_the_dark(0.15),
    ];
    let cell = budget(&leaves, 0.25, standard_head());
    same(cell.b, 0.0, "seen");
    same(cell.h, 0.4, "blocked");
    same(cell.k, 0.2, "leak");
    same(cell.d, 0.15, "dark");
    same(cell.u, 0.25, "unresolved");
    let sum = [cell.b, cell.h, cell.k, cell.d, cell.u].map(f64::from);
    assert!((sum.into_iter().sum::<f64>() - 1.0).abs() < 1.0e-6);
}

/// A lighting with the same light, against white, in every direction.
struct Lamp(f32);

impl LeafSource for Lamp {
    fn light_of(&self, _leaf: &Leaf, _axis: Vec3, _eye: Vec3, _head: Head) -> LeafLight {
        LeafLight {
            open: self.0,
            seen: self.0,
        }
    }

    fn splits_into_shares(&self) -> bool {
        false
    }

    fn at_most_one(&self) -> bool {
        false
    }
}

/// Fails when a light brighter than white makes a cell lit that sends little light.
#[test]
fn bright_light_counts_as_white_in_a_cell() {
    for (weight, class) in [(0.17, EXTINCT_BY_HEAD), (0.2, CellClass::Lit)] {
        let lamp = Lamp(20.0);
        let cell = cell_budget(&[up(weight)], 0.0, &lamp, Vec3::Y, Vec3::Y, Head::none());
        same(cell.b, weight, "seen");
        same(cell.t, weight, "through");
        same(cell.d, 0.0, "dark");
        assert_eq!(cell.class(), class, "{weight}");
    }
}

/// Fails when a pose without a finite cell reports shares of zero, or a cell that is not
/// finite gets a class.
#[test]
fn a_cell_that_is_not_finite_has_no_class() {
    let broken = [up(f32::NAN)];
    let mut sink = AppearanceSink::new(Vec3::Y, Sky::standard(), Head::none());
    sink.miss(0, 0);
    sink.cell(1, 0, &broken, &[], &[], 0.0);
    let reading = sink.finish();
    assert_eq!((reading.on_stone, reading.counts.samples()), (1, 0));
    assert!(reading.appearance.is_none());

    let mut sink = AppearanceSink::new(Vec3::Y, Sky::standard(), Head::none());
    sink.cell(0, 0, &broken, &[], &[], 0.0);
    sink.cell(1, 0, &[up(0.9)], &[], &[], 0.1);
    let reading = sink.finish();
    assert_eq!((reading.on_stone, reading.counts.samples()), (2, 1));
    let shares = reading.appearance.expect("one finite cell");
    same(shares.lit_pct, 100.0, "lit");
}

/// Fails when a light that is not finite is read as white or black and its cell gets a
/// class: the energy figures leave the same cell out of their samples.
#[test]
fn a_light_that_is_not_finite_gives_no_class() {
    for light in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut sink = AppearanceSink::new(Vec3::Y, Lamp(light), Head::none());
        sink.cell(0, 0, &[up(0.9)], &[], &[], 0.1);
        let reading = sink.finish();
        assert_eq!(
            (reading.on_stone, reading.counts.samples()),
            (1, 0),
            "{light}"
        );
        assert!(reading.appearance.is_none(), "{light}");
    }
    // A leaf out of the back reads no light, so only the leaf itself shows that its direction
    // is not finite.
    let lost = leaf(LeafKind::Refracted, Vec3::NAN, 0.9, true);
    let mut sink = AppearanceSink::new(Vec3::Y, Sky::standard(), Head::none());
    sink.cell(0, 0, &[lost], &[], &[], 0.1);
    assert_eq!(sink.finish().counts.samples(), 0);
}

/// Fails when the Plate is no window or the head does not explain the dark Roof.
///
/// Table-up 91 % of each cell of the Plate leaves through its back. Every cell of the Roof
/// returns its light at the eye, where the head of 16 degrees takes all of it.
#[test]
fn the_plate_is_all_window_and_the_roof_all_extinct_by_head_at_sixteen_degrees() {
    let reading = areas(&view(&plate(1.54), FACE_UP_PITCH), standard_head());
    let window = ClassCounts {
        window: 2304,
        ..ClassCounts::default()
    };
    assert_eq!(reading.counts, window);
    let shares = reading.appearance.expect("cells");
    same(shares.window_pct, 100.0, "window");
    same(shares.extinct_pct, 0.0, "extinct");

    let reading = areas(&view(&roof(1.54), FACE_UP_PITCH), standard_head());
    let dark = ClassCounts {
        extinct: 1152,
        extinct_by_head: 1152,
        ..ClassCounts::default()
    };
    assert_eq!(reading.counts, dark);
    let shares = reading.appearance.expect("cells");
    same(shares.extinct_pct, 100.0, "extinct");
    same(shares.extinct_by_head_pct, 100.0, "by head");
}

/// Fails when the light the Roof returns does not light it without a head.
#[test]
fn the_roof_is_all_lit_without_a_head() {
    let reading = areas(&view(&roof(1.54), FACE_UP_PITCH), Head::none());
    let lit = ClassCounts {
        lit: 1152,
        ..ClassCounts::default()
    };
    assert_eq!(reading.counts, lit);
    same(reading.appearance.expect("cells").lit_pct, 100.0, "lit");
}

/// Fails when a cell on the stone has no class or two, or the shares do not add up.
///
/// The round brilliant in diamond and in quartz, the Plate, the Roof and, with the design
/// library, three designs, table-up and tilted by 30 degrees, with and without the head.
#[test]
fn the_three_classes_add_up_to_one_hundred() {
    let quartz = GemMaterial::by_name("Quartz").expect("a built-in material");
    let mut stones = vec![plate(1.54), roof(1.54)];
    for material in [quartz, GemMaterial::diamond()] {
        stones.push(AnalyticStone {
            planes: StandardGemCuts::standard_round_brilliant(),
            material,
        });
    }
    for design in [
        TestDesign::RoundTrichecker12,
        TestDesign::ForFun,
        TestDesign::LargeTexasStar,
    ] {
        if let Some(planes) = library(design) {
            stones.push(AnalyticStone {
                planes,
                material: GemMaterial::diamond(),
            });
        }
    }
    let mut seen = ClassCounts::default();
    for stone in &stones {
        for pitch in [FACE_UP_PITCH, FACE_UP_PITCH - 30.0_f32.to_radians()] {
            let ledger = view(stone, pitch);
            let on_stone = ledger.cells.iter().filter(|cell| cell.on_stone).count();
            let on_stone = u32::try_from(on_stone).expect("a grid of cells");
            assert!(on_stone > 0);
            for head in [Head::none(), standard_head()] {
                let reading = areas(&ledger, head);
                assert_eq!(reading.on_stone, on_stone);
                assert_eq!(reading.counts.samples(), on_stone);
                assert!(reading.counts.extinct_by_head <= reading.counts.extinct);
                let shares = reading.appearance.expect("cells");
                let sum = [shares.lit_pct, shares.window_pct, shares.extinct_pct];
                let sum: f64 = sum.into_iter().map(f64::from).sum();
                assert!((sum - 100.0).abs() < 1.0e-4, "{sum}");
                assert!(shares.extinct_by_head_pct <= shares.extinct_pct);
                seen.window += reading.counts.window;
                seen.lit += reading.counts.lit;
                seen.extinct += reading.counts.extinct;
                seen.extinct_by_head += reading.counts.extinct_by_head;
            }
        }
    }
    let occur = [seen.window, seen.lit, seen.extinct, seen.extinct_by_head];
    assert!(occur.into_iter().all(|count| count > 0), "{seen:?}");
}

/// Prints, per material, the share of the cells of the library designs within 0.05 of
/// a threshold, and fails when they pile up there.
///
/// The two bands are a tenth of the range of their figure each, so cells spread evenly over
/// both ranges put a fifth of themselves into them. A share above that would mean that the
/// thresholds stand where the cells of real stones gather, and that the classes turn on them.
#[test]
fn the_cells_do_not_gather_at_a_threshold() {
    let designs: Vec<Vec<GpuFacetPlane>> = TestDesign::ALL
        .into_iter()
        // The one design of the list that is not an `.asc` text.
        .filter(|&design| design != TestDesign::OctabarXGcs)
        .filter_map(library)
        .collect();
    if designs.is_empty() {
        return;
    }
    let mut failed = Vec::new();
    for name in ["Quartz", "Sapphire", "Diamond", "Synthetic Moissanite"] {
        let material = GemMaterial::by_name(name).expect("a built-in material");
        let (mut near, mut cells) = (0_u32, 0_u32);
        for planes in &designs {
            let stone = AnalyticStone {
                planes: planes.clone(),
                material: material.clone(),
            };
            let ledger = view(&stone, FACE_UP_PITCH);
            for cell in ledger.cells.iter().filter(|cell| cell.on_stone) {
                let leaves = ledger.leaves_of(cell);
                let budget = cell_budget(
                    leaves,
                    cell.unresolved,
                    &Sky::standard(),
                    ledger.eye,
                    ledger.eye,
                    standard_head(),
                );
                let on_a_threshold = (budget.t - DARK_LUMINANCE_FACTOR).abs() <= 0.05
                    || (budget.k - WINDOW_LEAK_SHARE).abs() <= 0.05;
                near += u32::from(on_a_threshold);
                cells += 1;
            }
        }
        assert!(cells > 0, "{name}: no cell");
        let share = 100.0 * f64::from(near) / f64::from(cells);
        println!(
            "cells on a threshold, {name}: {share:.3} % ({near} of {cells}, {} designs)",
            designs.len()
        );
        if share > 20.0 {
            failed.push((name, share));
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}

/// Fails when the head of a rig does not take its share of a cell, or a studio rig gets a
/// head.
///
/// One leaf of the whole cell along the eye. The picture of the light tent lights nothing
/// there with a head of 16 degrees, so what the eye would get without the head is blocked.
#[test]
fn the_head_takes_its_share_of_a_cell_under_a_rig() {
    let leaves = [up(1.0)];
    let read =
        |rig: RigSky| cell_budget(&leaves, 0.0, &Sky::Rig(rig), Vec3::Y, Vec3::Y, Head::none());
    let tent = LightingPreset::LightTent.studio(1.0, 0.85, 0.95);
    let rig = RigSky::new(&tent.with_head_shadow(16.0)).expect("white paper is lit");
    let open = rig.factor_open(Vec3::Y, Vec3::Y).min(1.0);
    assert!(open > 0.0, "{open}");

    let without = read(rig.with_head(0.0));
    let with = read(rig);
    same(with.b, 0.0, "seen under the head");
    same(with.h, open, "blocked");
    assert!((f64::from(with.d) - (1.0 - f64::from(open))).abs() < 1.0e-6);
    let by_head = f64::from(with.h) >= f64::from(with.d);
    assert_eq!(with.class(), CellClass::Extinct { by_head });
    same(without.h, 0.0, "blocked without a head");
    same(without.b, open, "seen without a head");

    let studio_lamps = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    for degrees in [0.0, 16.0, 30.0] {
        let rig = RigSky::new(&studio_lamps.with_head_shadow(degrees)).expect("white paper is lit");
        same(read(rig).h, 0.0, "a studio rig has no head");
    }
}

/// Fails when a field of the stored type is renamed or lost.
#[test]
fn the_shares_travel_under_their_names() {
    let shares = FaceAppearance {
        lit_pct: 1.0,
        window_pct: 2.0,
        extinct_pct: 3.0,
        extinct_by_head_pct: 4.0,
    };
    let text = toml::to_string(&shares).expect("the shares serialize");
    assert_eq!(
        text,
        "lit_pct = 1.0\nwindow_pct = 2.0\nextinct_pct = 3.0\nextinct_by_head_pct = 4.0\n"
    );
    let read: FaceAppearance = toml::from_str(&text).expect("the shares read back");
    assert_eq!(read, shares);
}
