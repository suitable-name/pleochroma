//! The ledger's record: what is written through the sink is what is read back.

use super::{super::test_stones::table_up_ledger, *};
use crate::{
    color::metrics::zone_path::NO_ZONE_PATH,
    geometry::{
        plane::GpuFacetPlane,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::raytracer::{camera::Ray, intersect_stone},
};

const P: u16 = FACET_PASSES;

/// A refracted leaf of `weight` whose path is `path_len` entries from `path_start`.
fn leaf(weight: f32, path_start: u16, path_len: u16) -> Leaf {
    Leaf {
        dir: Vec3::Y,
        weight,
        exit_cos: 1.0,
        len: 1.0,
        exit_facet: 0,
        reflections: 0,
        kind: LeafKind::Refracted,
        down_facing: false,
        ray: 0,
        guest: false,
        unsplit: false,
        path_start,
        path_len,
    }
}

fn record(principal: f32) -> LeafPaths {
    LeafPaths {
        principal: [principal, 0.0, 0.0],
        zones: NO_ZONE_PATH,
    }
}

fn empty(grid: u16) -> Ledger {
    table_up_ledger(grid, 1.0, 1.0)
}

/// One call of a sink, with everything it was handed.
#[derive(Debug, PartialEq)]
enum Call {
    Cell {
        at: (u16, u16),
        leaves: Vec<Leaf>,
        paths: Vec<LeafPaths>,
        facets: Vec<u16>,
        unresolved: u32,
    },
    Miss((u16, u16)),
}

#[derive(Default)]
struct Recorder {
    calls: Vec<Call>,
}

impl LedgerSink for Recorder {
    fn cell(
        &mut self,
        i: u16,
        j: u16,
        leaves: &[Leaf],
        paths: &[LeafPaths],
        facets: &[u16],
        unresolved: f32,
    ) {
        self.calls.push(Call::Cell {
            at: (i, j),
            leaves: leaves.to_vec(),
            paths: paths.to_vec(),
            facets: facets.to_vec(),
            unresolved: unresolved.to_bits(),
        });
    }

    fn miss(&mut self, i: u16, j: u16) {
        self.calls.push(Call::Miss((i, j)));
    }
}

/// A stand-in for a trace of a 2 x 2 pose: a hit, a miss, a hit without a leaf and a hit,
/// with side records when `records` is set.
fn script(sink: &mut impl LedgerSink, records: bool) {
    let paths = |values: &[f32]| -> Vec<LeafPaths> {
        if records {
            values.iter().copied().map(record).collect()
        } else {
            Vec::new()
        }
    };
    let first = [leaf(0.25, 0, 1), leaf(0.5, 0, 3)];
    sink.cell(0, 0, &first, &paths(&[1.0, 2.0]), &[P, 1, 2], 0.25);
    sink.miss(1, 0);
    sink.cell(0, 1, &[], &[], &[], 1.0);
    let last = [leaf(0.75, 0, 2)];
    sink.cell(1, 1, &last, &paths(&[3.0]), &[P | 3, 4], 0.25);
}

/// Fails when cells are not kept in row order, when a cell's leaves or facet entries are
/// read from another cell's offsets, or when a miss or a cell without leaves is not kept.
#[test]
fn a_ledger_built_through_the_sink_returns_its_cells_in_row_order() {
    let mut ledger = empty(2);
    script(&mut ledger, false);
    let on_stone: Vec<bool> = ledger.cells.iter().map(|cell| cell.on_stone).collect();
    assert_eq!(on_stone, [true, false, true, true]);
    let counts: Vec<u16> = ledger.cells.iter().map(|cell| cell.leaf_count).collect();
    assert_eq!(counts, [2, 0, 0, 1]);
    let weights: Vec<f32> = ledger
        .leaves_of(&ledger.cells[3])
        .iter()
        .map(|leaf| leaf.weight)
        .collect();
    assert_eq!(weights, [0.75]);
    let last = ledger.cells[3];
    assert_eq!((last.first_leaf, last.first_facet), (2, 3));
    assert_eq!(ledger.path(&last, &ledger.leaves_of(&last)[0]), [P | 3, 4]);
    assert_eq!(ledger.cells[2].unresolved.to_bits(), 1.0_f32.to_bits());
}

/// Fails when the main leaf is the glare leaf, the last of equal leaves or a lighter one.
#[test]
fn main_leaf_takes_the_first_on_a_tie() {
    let mut glare = leaf(0.9, 0, 0);
    glare.kind = LeafKind::Glare;
    let mut leaves = [glare, leaf(0.2, 0, 0), leaf(0.3, 0, 0), leaf(0.3, 0, 0)];
    for (mark, leaf) in (0_u8..).zip(&mut leaves) {
        leaf.reflections = mark;
    }
    let mut ledger = empty(2);
    ledger.cell(0, 0, &leaves, &[], &[], 0.0);
    ledger.cell(1, 0, &[glare], &[], &[], 0.0);
    let main = ledger
        .main_leaf(&ledger.cells[0])
        .expect("a refracted leaf");
    assert_eq!(main.reflections, 2);
    assert_eq!(ledger.main_leaf(&ledger.cells[1]), None);
}

/// Fails when a path is not the leaf's own range of the cell's entries, for a leaf of the
/// cell's first and of its second sequence, in a cell that does not start the list.
#[test]
fn a_path_is_the_entries_its_leaf_names() {
    let mut ledger = empty(2);
    ledger.cell(0, 0, &[leaf(1.0, 0, 2)], &[], &[P | 9, 8], 0.0);
    let facets = [P, 1, 2, P, 3, 4];
    let leaves = [leaf(0.25, 0, 1), leaf(0.25, 0, 3), leaf(0.5, 3, 3)];
    ledger.cell(1, 0, &leaves, &[], &facets, 0.0);
    let cell = ledger.cells[1];
    assert_eq!(ledger.path(&cell, &leaves[0]), [P]);
    assert_eq!(ledger.path(&cell, &leaves[1]), [P, 1, 2]);
    assert_eq!(ledger.path(&cell, &leaves[2]), [P, 3, 4]);
    // A range outside the cell is not another cell's entries.
    assert_eq!(ledger.path(&cell, &leaf(0.0, 5, 2)), [] as [u16; 0]);
}

/// Fails when an entry loses its surface or its flag, or names a surface past 15 bits.
#[test]
fn an_entry_keeps_its_facet_and_its_flag() {
    for (surface, passes, entry) in [
        (0_usize, false, 0x0000_u16),
        (0, true, 0x8000),
        (32_767, false, 0x7fff),
        (32_767, true, 0xffff),
    ] {
        assert_eq!(facet_entry(surface, passes), Some(entry));
        assert_eq!(usize::from(path_facet(entry)), surface);
        assert_eq!(path_passes(entry), passes);
    }
    for surface in [32_768, 65_535, 65_536, usize::MAX] {
        assert_eq!(facet_entry(surface, false), None, "{surface}");
        assert_eq!(facet_entry(surface, true), None, "{surface}");
    }
}

/// Fails when the event of the last entry is read from its stored flag, or the side the
/// light arrives from is not the count of the passages before.
#[test]
fn the_last_entry_of_a_path_is_the_leafs_own_event() {
    use PathEvent::{Passes, Reflects};
    let cases: [(&[u16], &[PathEvent]); 5] = [
        (&[P], &[Reflects]),
        (&[P, 1, 2], &[Passes, Reflects, Passes]),
        (
            &[P, 1, P | 2, P | 3, 4],
            &[Passes, Reflects, Passes, Passes, Passes],
        ),
        (&[P, 1, P | 2, 3], &[Passes, Reflects, Passes, Reflects]),
        (&[0, P | 3, 4], &[Reflects, Passes, Passes]),
    ];
    for (path, expected) in cases {
        let (surfaces, events): (Vec<u16>, Vec<PathEvent>) = path_events(path).unzip();
        let named: Vec<u16> = path.iter().map(|&entry| entry & 0x7fff).collect();
        assert_eq!(surfaces, named, "{path:?}");
        assert_eq!(events, expected, "{path:?}");
    }
    assert_eq!(path_events(&[]).count(), 0);
}

/// Fails when the limit leaves out the tool surfaces or the sum wraps.
#[test]
fn the_facet_limit_counts_tool_surfaces() {
    assert!(surfaces_fit(32_767, 0));
    assert!(surfaces_fit(32_700, 67));
    assert!(!surfaces_fit(32_768, 0));
    assert!(!surfaces_fit(32_700, 68));
    assert!(!surfaces_fit(usize::MAX, 1));
}

/// Fails when `replay` hands a sink other calls than the trace made.
#[test]
fn a_replayed_ledger_makes_the_calls_of_the_trace() {
    for records in [false, true] {
        let mut traced = Recorder::default();
        script(&mut traced, records);
        let mut ledger = empty(2).with_paths();
        script(&mut ledger, records);
        let mut replayed = Recorder::default();
        ledger.replay(&mut replayed);
        assert_eq!(replayed.calls.len(), 4);
        assert_eq!(replayed.calls, traced.calls);
    }
}

/// Fails when a ledger built with `with_paths()` loses or shifts a side record, or one
/// built without it keeps any.
#[test]
fn a_ledger_keeps_the_side_records_it_asked_for() {
    let mut asking = empty(2).with_paths();
    assert!(asking.wants_paths());
    script(&mut asking, true);
    assert_eq!(
        asking.paths_of(&asking.cells[0]),
        [record(1.0), record(2.0)]
    );
    assert_eq!(asking.paths_of(&asking.cells[3]), [record(3.0)]);

    let mut plain = empty(2);
    assert!(!plain.wants_paths());
    script(&mut plain, true);
    assert_eq!(plain.paths, [] as [LeafPaths; 0]);
    for cell in &plain.cells {
        assert_eq!(plain.paths_of(cell), [] as [LeafPaths; 0]);
    }
}

/// Fails when a trace that skips a cell is accepted.
#[test]
#[should_panic(expected = "not the next cell")]
fn a_cell_out_of_row_order_is_refused() {
    empty(2).miss(1, 0);
}

/// Fails when a path past the cell's entries is stored.
#[test]
#[should_panic(expected = "lies in the cell's facet entries")]
fn a_path_outside_the_cells_entries_is_refused() {
    empty(1).cell(0, 0, &[leaf(1.0, 1, 2)], &[], &[P, 1], 0.0);
}

/// Fails when side records that are not one per leaf are stored.
#[test]
#[should_panic(expected = "one side record per leaf")]
fn side_records_that_are_not_parallel_are_refused() {
    let leaves = [leaf(0.5, 0, 0), leaf(0.5, 0, 0)];
    empty(1)
        .with_paths()
        .cell(0, 0, &leaves, &[record(1.0)], &[], 0.0);
}

/// Fails when the outgoing cosine accepts a vector that is not a unit vector or a
/// direction into the surface, or is not clamped against rounding.
#[test]
fn the_outgoing_cosine_is_checked_and_clamped() {
    let up = Vec3::Y;
    // 3-4-5: the cosine with +y is 0.8.
    let slant = Vec3::new(0.6, 0.8, 0.0);
    let cosine = Leaf::outgoing_cosine(slant, up).expect("an outgoing direction");
    assert!((cosine - 0.8).abs() < 1.0e-6, "{cosine}");
    let grazing = Vec3::new(1.0, -1.0e-6, 0.0);
    assert_eq!(Leaf::outgoing_cosine(grazing, up), Some(0.0));
    assert_eq!(Leaf::outgoing_cosine(Vec3::new(0.8, -0.6, 0.0), up), None);
    assert_eq!(Leaf::outgoing_cosine(slant * 2.0, up), None);
    assert_eq!(Leaf::outgoing_cosine(slant, up * 0.5), None);
    assert_eq!(
        Leaf::outgoing_cosine(Vec3::new(f32::NAN, 1.0, 0.0), up),
        None
    );
}

/// Fails when a cell's counts wrap, when the weight of a leaf that does not fit is lost or
/// booked twice, or when the next cell is read from the full cell's range.
///
/// 65,536 leaves of weight 2^-16: 65,535 fit, the last weight is unresolved. 65,536 facet
/// entries: the leaf whose path ends at 65,536 does not fit, the one ending at 65,535 does.
#[test]
fn a_full_cell_charges_what_it_cannot_hold_to_unresolved() {
    let share = 1.0 / 65_536.0_f32;
    let many = vec![leaf(share, 0, 0); 65_536];
    let mut ledger = empty(2);
    ledger.cell(0, 0, &many, &[], &[], 0.0);
    let facets = vec![P; 65_536];
    let long = [
        leaf(0.5, 0, 2),
        leaf(0.25, 65_533, 2),
        leaf(0.25, 65_535, 1),
    ];
    ledger.cell(1, 0, &long, &[], &facets, 0.0);
    ledger.cell(0, 1, &[leaf(1.0, 0, 1)], &[], &[P | 7], 0.0);

    let full = ledger.cells[0];
    assert_eq!(full.leaf_count, 65_535);
    assert_eq!(full.unresolved.to_bits(), share.to_bits());
    let cut = ledger.cells[1];
    assert_eq!((cut.leaf_count, cut.facet_count), (2, 65_535));
    assert_eq!(cut.unresolved.to_bits(), 0.25_f32.to_bits());
    let next = ledger.cells[2];
    assert_eq!(ledger.leaves_of(&next), [leaf(1.0, 0, 1)]);
    assert_eq!(ledger.path(&next, &ledger.leaves_of(&next)[0]), [P | 7]);
    for cell in &ledger.cells {
        let stored: f64 = ledger
            .leaves_of(cell)
            .iter()
            .map(|leaf| f64::from(leaf.weight))
            .sum();
        let total = stored + f64::from(cell.unresolved);
        assert!((total - 1.0).abs() < 1.0e-9, "{total}");
    }
}

/// The transmitted share and the refracted direction of unpolarized light leaving glass of
/// index `n` into air, by the textbook Fresnel and Snell formulas.
fn textbook_exit(dir: Vec3, outward: Vec3, n: f32) -> (f32, Vec3, f32) {
    let cos_i = dir.dot(outward);
    let cos_t = (n * n).mul_add(-cos_i.mul_add(-cos_i, 1.0), 1.0).sqrt();
    let across = (n.mul_add(cos_i, -cos_t) / n.mul_add(cos_i, cos_t)).powi(2);
    let along = (n.mul_add(-cos_t, cos_i) / n.mul_add(cos_t, cos_i)).powi(2);
    let out = dir * n - outward * n.mul_add(cos_i, -cos_t);
    (1.0 - f32::midpoint(across, along), out, cos_t)
}

/// Fails when two exits through one curved tool get one cosine or one weight, when the
/// cosine is taken against anything but the normal at the hit, when the last encodable and the
/// first refused surface or offset move, or when a hit's weights do not add up to one.
///
/// A ball of radius 1 is carved out of the middle of a cube of half side 2. Rays run along +x
/// inside the material at heights 0.6 and 0.28 and meet the ball at x = -0.8 and x = -0.96
/// (3-4-5 and 7-24-25), where the normal out of the material is minus the point: the cosines
/// of incidence are 0.8 and 0.96. With n = 1.5 the sines in air are 0.9 and 0.42, so the
/// outgoing cosines are sqrt(0.19) and sqrt(0.8236).
#[test]
fn record_bounds_and_curved_exit_replay() {
    assert_eq!(facet_entry(32_767, true), Some(0xffff));
    assert_eq!(facet_entry(32_768, true), None);
    let max = usize::try_from(u32::MAX).expect("a u32 fits a usize here");
    assert_eq!(append_start(max - 1, 1), Some(u32::MAX - 1));
    assert_eq!(append_start(max - 1, 2), None);
    assert_eq!(append_start(usize::MAX, 1), None);

    let planes: Vec<GpuFacetPlane> = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ]
    .into_iter()
    .map(|normal| GpuFacetPlane::new(normal, -2.0))
    .collect();
    let tools = [ToolPrimitive::ball(Vec3::ZERO, 1.0)];
    let stone = StoneGeometry {
        planes: &planes,
        tools: &tools,
    };
    let mut traced = Recorder::default();
    let mut ledger = empty(2);
    let cases = [
        (0.6_f32, 0.8_f32, 0.19_f32.sqrt()),
        (0.28, 0.96, 0.8236_f32.sqrt()),
    ];
    let mut leaves = Vec::new();
    for (column, (height, cos_i, cos_out)) in (0_u16..).zip(cases) {
        let ray = Ray {
            origin: Vec3::new(-1.5, height, 0.0),
            dir: Vec3::X,
        };
        let hit = intersect_stone(ray, stone).expect("the ray meets the ball");
        assert_eq!(hit.facet_idx, 6);
        let outward = Vec3::new(cos_i, -height, 0.0);
        assert!(hit.normal.distance(outward) < 1.0e-5, "{:?}", hit.normal);
        let (weight, out, cos_t) = textbook_exit(ray.dir, outward, 1.5);
        assert!((cos_t - cos_out).abs() < 1.0e-6, "{cos_t}");
        let exit_cos = Leaf::outgoing_cosine(out, hit.normal).expect("an outgoing direction");
        let entry = facet_entry(hit.facet_idx, true).expect("surface 6 fits");
        let exit = Leaf {
            dir: out,
            exit_cos,
            exit_facet: path_facet(entry),
            ..leaf(weight, 0, 1)
        };
        traced.cell(column, 0, &[exit], &[], &[entry], 1.0 - weight);
        ledger.cell(column, 0, &[exit], &[], &[entry], 1.0 - weight);
        leaves.push(exit);
    }
    traced.cell(0, 1, &[], &[], &[], 1.0);
    ledger.cell(0, 1, &[], &[], &[], 1.0);
    traced.miss(1, 1);
    ledger.miss(1, 1);

    assert!((leaves[0].exit_cos - 0.19_f32.sqrt()).abs() < 1.0e-5);
    assert!((leaves[1].exit_cos - 0.8236_f32.sqrt()).abs() < 1.0e-5);
    assert!(leaves[1].weight - leaves[0].weight > 0.05);
    let mut replayed = Recorder::default();
    ledger.replay(&mut replayed);
    assert_eq!(replayed.calls, traced.calls);
    for cell in ledger.cells.iter().filter(|cell| cell.on_stone) {
        let stored: f32 = ledger.leaves_of(cell).iter().map(|leaf| leaf.weight).sum();
        let total = stored + cell.unresolved;
        assert!((total - 1.0).abs() < 1.0e-6, "{total}");
    }
}
