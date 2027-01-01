//! Fixtures and helpers shared by the tests of the pipeline: designs with their hulls, the
//! rough fixtures, a recording [`Silent`] hook and the bit flattening of a layout.

use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use pleochroma::optics::materials::GemMaterial;

use super::{PlanHint, PlanHooks};
use crate::{
    crystal_axis::{CrystalOrientation, OrientationRule, OrientationRuleKind, RuleStrength},
    rough_plan::{
        Axis, BoxFace, CandidateDesign, CutOrder, CutPlan, DesignHull, PlacedStone, PlanInput,
        PlanProgress, PlanSettings, RoughBase, RoughCut, RoughLayout, RoughModel, StonePose,
        orientation::ResolvedRule,
    },
};

/// The piece-table entries of a whole shaped plan that checks a property no resolution changes:
/// seven cells an axis for a cube against sixteen on the default grid.
pub(super) const SMALL_PIECE_CAP: usize = 25_000;

/// The lane counts every equality is checked for: one lane, fewer and more lanes than the six
/// cut orders, and counts that divide nothing evenly.
pub(super) const LANES: [usize; 5] = [1, 2, 3, 5, 7];

/// A hook that never reports and can be told to stop after some events, as a cancel or as the
/// time limit. It can record what it is told. Once an event was refused every further event and
/// every stop test says stop.
#[derive(Default)]
pub(super) struct Silent {
    events: AtomicUsize,
    stop_after: Option<usize>,
    by_time_limit: bool,
    refused: AtomicBool,
    record: bool,
    log: Mutex<Vec<PlanProgress>>,
    hints: Mutex<Vec<PlanHint>>,
}

impl Silent {
    /// A hook that cancels at event number `events + 1`.
    pub(super) fn stopping_after(events: usize) -> Self {
        Self {
            stop_after: Some(events),
            ..Self::default()
        }
    }

    /// A hook whose time limit passes at event number `events + 1`: it refuses that event and
    /// says so through [`PlanHooks::time_stopped`].
    pub(super) fn time_limited_after(events: usize) -> Self {
        Self {
            by_time_limit: true,
            ..Self::stopping_after(events)
        }
    }

    /// A hook that never stops and keeps the events and hints it was told.
    pub(super) fn recording() -> Self {
        Self {
            record: true,
            ..Self::default()
        }
    }

    /// How many events were reported.
    pub(super) fn events(&self) -> usize {
        self.events.load(Ordering::Relaxed)
    }

    /// The events reported, when the hook records.
    pub(super) fn log(&self) -> Vec<PlanProgress> {
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The hints given, when the hook records.
    pub(super) fn hints(&self) -> Vec<PlanHint> {
        self.hints
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl PlanHooks for Silent {
    fn event(&self, event: PlanProgress) -> bool {
        let seen = self.events.fetch_add(1, Ordering::Relaxed) + 1;
        if self.record {
            self.log
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(event);
        }
        let go_on = !self.refused.load(Ordering::Relaxed)
            && self.stop_after.is_none_or(|limit| seen <= limit);
        if !go_on {
            self.refused.store(true, Ordering::Relaxed);
        }
        go_on
    }

    fn lane_spawn_failed(&self) -> bool {
        false
    }

    fn hint(&self, hint: PlanHint) {
        if self.record {
            self.hints
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(hint);
        }
    }

    fn should_stop(&self) -> bool {
        self.refused.load(Ordering::Relaxed)
    }

    fn time_stopped(&self) -> bool {
        self.by_time_limit && self.refused.load(Ordering::Relaxed)
    }
}

/// Appends the bits of `values` to `bits`.
fn push_floats(bits: &mut Vec<u64>, values: &[f64]) {
    bits.extend(values.iter().map(|value| value.to_bits()));
}

/// Every number of `layout` as its bits, every discrete choice as an integer, in a fixed order:
/// two layouts are the same exactly when their flattenings are equal. Unlike `==` it tells `0.0`
/// from `-0.0` and never calls a NaN different from itself.
pub(super) fn layout_bits(layout: &RoughLayout) -> Vec<u64> {
    let mut bits = vec![
        CutOrder::ALL
            .iter()
            .position(|&order| order == layout.cut_order)
            .map_or(u64::MAX, |index| index as u64),
        u64::from(layout.exact_fit),
        layout.stones.len() as u64,
    ];
    push_floats(
        &mut bits,
        &[
            layout.total_carat,
            layout.total_volume_mm3,
            layout.yield_fraction,
        ],
    );
    for stone in &layout.stones {
        bits.push(stone.entry_id.cast_unsigned());
        bits.push(match stone.table_axis {
            Axis::X => 0,
            Axis::Y => 1,
            Axis::Z => 2,
        });
        push_floats(&mut bits, &stone.piece_origin_mm);
        push_floats(&mut bits, &stone.piece_size_mm);
        push_floats(&mut bits, &stone.stone_size_mm);
        push_floats(&mut bits, &[stone.carat, stone.volume_mm3]);
        push_floats(&mut bits, &stone.pose.center_mm);
        for axis in &stone.pose.axes {
            push_floats(&mut bits, axis);
        }
        push_floats(&mut bits, &[stone.pose.mm_per_unit]);
    }
    bits.push(layout.cut_plan.slabs.len() as u64);
    for slab in &layout.cut_plan.slabs {
        push_floats(&mut bits, &[slab.thickness_mm]);
        bits.push(slab.bars.len() as u64);
        for bar in &slab.bars {
            push_floats(&mut bits, &[bar.width_mm]);
            bits.push(bar.pieces_mm.len() as u64);
            push_floats(&mut bits, &bar.pieces_mm);
        }
    }
    bits
}

/// [`layout_bits`] of every layout of a list.
pub(super) fn list_bits(layouts: &[RoughLayout]) -> Vec<Vec<u64>> {
    layouts.iter().map(layout_bits).collect()
}

/// A box design of `[width, height, length]` and its hull in the caliper frame.
pub(super) fn box_design(entry_id: i64, [w, h, l]: [f64; 3]) -> (CandidateDesign, DesignHull) {
    let mut vertices = Vec::new();
    for sx in [-0.5, 0.5] {
        for sy in [-0.5, 0.5] {
            for sz in [-0.5, 0.5] {
                vertices.push([sx * w, sy * h, sz * l]);
            }
        }
    }
    let volume = w * h * l;
    (
        CandidateDesign {
            entry_id,
            width: w,
            length: l,
            height: h,
            volume,
            orientation: None,
        },
        DesignHull {
            entry_id,
            vertices,
            volume,
            width: w,
        },
    )
}

/// An octahedron with half extents `[a, b, c]` along width, height and length.
pub(super) fn octahedron(entry_id: i64, [a, b, c]: [f64; 3]) -> (CandidateDesign, DesignHull) {
    let vertices = vec![
        [a, 0.0, 0.0],
        [-a, 0.0, 0.0],
        [0.0, b, 0.0],
        [0.0, -b, 0.0],
        [0.0, 0.0, c],
        [0.0, 0.0, -c],
    ];
    let volume = 4.0 / 3.0 * a * b * c;
    (
        CandidateDesign {
            entry_id,
            width: 2.0 * a,
            length: 2.0 * c,
            height: 2.0 * b,
            volume,
            orientation: None,
        },
        DesignHull {
            entry_id,
            vertices,
            volume,
            width: 2.0 * a,
        },
    )
}

/// Everything one plan needs, owned.
pub(super) struct Fixture {
    pub(super) model: RoughModel,
    pub(super) settings: PlanSettings,
    pub(super) designs: Vec<CandidateDesign>,
    pub(super) hulls: Vec<DesignHull>,
}

impl Fixture {
    pub(super) fn new(
        model: RoughModel,
        max_designs: u8,
        catalogue: Vec<(CandidateDesign, DesignHull)>,
    ) -> Self {
        let (designs, hulls) = catalogue.into_iter().unzip();
        Self {
            model,
            settings: PlanSettings {
                max_designs,
                ..PlanSettings::default()
            },
            designs,
            hulls,
        }
    }

    /// The same fixture planning with at most `max_stones` stones per layout in all.
    pub(super) fn with_stones(mut self, max_stones: u8) -> Self {
        self.settings.max_stones = max_stones;
        self
    }

    pub(super) fn input(&self) -> PlanInput<'_> {
        PlanInput {
            model: &self.model,
            settings: &self.settings,
            designs: &self.designs,
            hulls: &self.hulls,
        }
    }
}

pub(super) fn block(x_mm: f64, y_mm: f64, z_mm: f64) -> RoughBase {
    RoughBase::Block { x_mm, y_mm, z_mm }
}

/// Three designs to choose from, for the fixtures that plan several stones.
pub(super) fn catalogue() -> Vec<(CandidateDesign, DesignHull)> {
    vec![
        box_design(1, [1.0, 0.5, 1.5]),
        box_design(2, [1.0, 0.7, 1.0]),
        octahedron(3, [0.5, 0.4, 0.6]),
    ]
}

/// Three designs that are all on the Pareto front (design 3 has the smallest `l` and `h`), so
/// a plan over them can use all three and a cap of two binds. In [`catalogue`] the octahedron is
/// dominated by design 2 (`l` 1.2 > 1.0, `h` 0.8 > 0.7, `f` 0.16 < 0.7), so its front has two.
pub(super) fn front_of_three_catalogue() -> Vec<(CandidateDesign, DesignHull)> {
    vec![
        box_design(1, [1.0, 0.5, 1.5]),
        box_design(2, [1.0, 0.7, 1.0]),
        box_design(3, [1.0, 0.4, 0.8]),
    ]
}

pub(super) fn plain_block() -> Fixture {
    Fixture::new(
        RoughModel::new(block(9.0, 7.0, 5.0), Vec::new()),
        3,
        catalogue(),
    )
}

/// The plain block with at most two of three designs per layout, so the design-cap chain and
/// its second branch run (the three designs are all on the Pareto front, see
/// [`front_of_three_catalogue`]; before, the front held two and the cap never bound).
pub(super) fn plain_block_of_two_designs() -> Fixture {
    Fixture::new(
        RoughModel::new(block(9.0, 7.0, 5.0), Vec::new()),
        2,
        front_of_three_catalogue(),
    )
}

/// The plain block planning with one design per layout, the first design under a Preferred
/// table-across rule: the layouts are ranked by weight times the rule's factor, and the
/// single-design groups of a cap of one run.
pub(super) fn ruled_plain_block() -> Fixture {
    let material = GemMaterial::by_name("Sapphire").expect("a built-in material");
    let rule = ResolvedRule::from_rule(
        &OrientationRule {
            kind: OrientationRuleKind::TableAcross,
            tolerance_deg: 15.0,
            strength: RuleStrength::Preferred {
                weight_per_deg: 0.5,
            },
        },
        CrystalOrientation::from_angles(0.0, 0.0, None),
        &material,
    )
    .expect("a rule that applies");
    let mut fixture = Fixture::new(
        RoughModel::new(block(9.0, 7.0, 5.0), Vec::new()),
        1,
        catalogue(),
    );
    fixture.designs[0].orientation = Some(rule);
    fixture
}

fn cut_edge() -> RoughCut {
    RoughCut::Edge {
        faces: [BoxFace::Top, BoxFace::Front],
        setbacks_mm: [2.0, 2.0],
    }
}

pub(super) fn cut_block() -> Fixture {
    Fixture::new(
        RoughModel::new(block(8.0, 6.0, 5.0), vec![cut_edge()]),
        1,
        vec![
            box_design(1, [1.0, 0.5, 1.5]),
            octahedron(3, [0.5, 0.4, 0.6]),
        ],
    )
}

/// The cut block planning with at most two of three designs per layout (so the design-cap
/// chain runs whenever the best mixed layout uses all three).
pub(super) fn cut_block_of_two_designs() -> Fixture {
    Fixture::new(
        RoughModel::new(block(8.0, 6.0, 5.0), vec![cut_edge()]),
        2,
        catalogue(),
    )
}

fn cylinder_base() -> RoughBase {
    RoughBase::Cylinder {
        diameter_mm: 6.0,
        length_mm: 8.0,
        axis: Axis::Y,
    }
}

pub(super) fn cylinder() -> Fixture {
    Fixture::new(
        RoughModel::new(cylinder_base(), Vec::new()),
        1,
        vec![
            box_design(2, [1.0, 0.7, 1.0]),
            octahedron(3, [0.5, 0.4, 0.6]),
        ],
    )
}

/// The cylinder planning with at most two of three designs per layout.
pub(super) fn cylinder_of_two_designs() -> Fixture {
    Fixture::new(RoughModel::new(cylinder_base(), Vec::new()), 2, catalogue())
}

/// A pebble with its top sawn flat, planning with at most two of three designs per layout.
pub(super) fn cut_pebble_of_two_designs() -> Fixture {
    let pebble = RoughBase::Pebble {
        x_mm: 7.0,
        y_mm: 5.0,
        z_mm: 6.0,
    };
    let saw = RoughCut::Face {
        normal: [0.0, 1.0, 0.0],
        depth_mm: 1.0,
    };
    Fixture::new(RoughModel::new(pebble, vec![saw]), 2, catalogue())
}

/// A one-stone layout that carries `slot` as the stone's entry id, to see which slot a layout
/// came from.
pub(super) fn marked_layout(slot: usize) -> RoughLayout {
    RoughLayout {
        cut_order: CutOrder::Xyz,
        stones: vec![PlacedStone {
            entry_id: i64::try_from(slot).expect("a test slot fits i64"),
            piece_origin_mm: [0.0; 3],
            piece_size_mm: [1.0; 3],
            stone_size_mm: [1.0; 3],
            table_axis: Axis::Y,
            carat: 0.1,
            volume_mm3: 1.0,
            pose: StonePose {
                center_mm: [0.5; 3],
                axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                mm_per_unit: 1.0,
            },
        }],
        cut_plan: CutPlan { slabs: Vec::new() },
        total_carat: 0.1,
        total_volume_mm3: 1.0,
        yield_fraction: 0.5,
        exact_fit: false,
    }
}
