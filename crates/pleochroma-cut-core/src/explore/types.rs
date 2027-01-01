//! The data types the whole `explore` module shares.
//!
//! Everything here is plain data: the run request ([`ExploreConfig`], [`ExploreOptions`],
//! [`ExploreHooks`]), what sensing finds ([`Weakness`], [`SenseInputs`], [`SenseResult`]), what a
//! candidate must pass ([`Gated`], [`GateFailure`]) and what a run returns ([`ExploreResult`],
//! [`Path`]). No function in this file measures, solves or searches.
//!
//! # Determinism
//!
//! Collections that are iterated are `Vec`s in a fixed order or `BTreeMap`/`BTreeSet`; nothing
//! here hashes. Types that the app or the CLI stores, prints or compares derive `Debug`, `Clone`
//! and `PartialEq` (`Eq` where every field allows it); plain enums are also `Copy`, `Ord` and `Hash`.

mod budget;
mod request;
mod sensing;

pub use budget::*;
pub use request::*;
pub use sensing::*;

use crate::design::{CutMeets, Design, SnapMove};
use pleochroma::geometry::meet_solver::SolvedTier;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// ---------------------------------------------------------------------------------------------
// Move families
// ---------------------------------------------------------------------------------------------

/// The twelve families of structural moves, in the order M1 to M12.
///
/// The order is the order of [`crate::explore::moves::builtin_moves`] and of every table that is
/// indexed by a family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum MoveFamily {
    /// M1: additional facets on the pavilion near the culet.
    Culet,
    /// M2: a pavilion tier's facets become two narrower tiers.
    Split,
    /// M3: a smaller or larger table.
    Table,
    /// M4: a star or upper crown tier, added or re-angled.
    Star,
    /// M5: crown height and angles (a control).
    Crown,
    /// M6: pavilion depth and angles (a control).
    Pavilion,
    /// M7: a break tier between girdle and the mains.
    BreakFacets,
    /// M8: more or fewer girdle flats.
    Girdle,
    /// M9: two neighbouring tiers of one block become one.
    Merge,
    /// M10: a weak tier is removed.
    Remove,
    /// M11: angle and depth shift of one tier pair (a control).
    Pair,
    /// M12: a tier's index set is turned by one or two teeth.
    Turn,
}

impl MoveFamily {
    /// Every family, in the order M1 to M12.
    pub const ALL: [Self; 12] = [
        Self::Culet,
        Self::Split,
        Self::Table,
        Self::Star,
        Self::Crown,
        Self::Pavilion,
        Self::BreakFacets,
        Self::Girdle,
        Self::Merge,
        Self::Remove,
        Self::Pair,
        Self::Turn,
    ];

    /// The position of the family in [`Self::ALL`], from 0.
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The short id that the command line takes and prints: "M1" to "M12".
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Culet => "M1",
            Self::Split => "M2",
            Self::Table => "M3",
            Self::Star => "M4",
            Self::Crown => "M5",
            Self::Pavilion => "M6",
            Self::BreakFacets => "M7",
            Self::Girdle => "M8",
            Self::Merge => "M9",
            Self::Remove => "M10",
            Self::Pair => "M11",
            Self::Turn => "M12",
        }
    }

    /// Whether the family is one of the three controls (M5, M6, M11): angle-only moves that every
    /// run includes, to show what angles alone can do.
    #[must_use]
    pub const fn is_control(self) -> bool {
        matches!(self, Self::Crown | Self::Pavilion | Self::Pair)
    }

    /// Whether the family may change the girdle outline (only M8 may).
    #[must_use]
    pub const fn changes_outline(self) -> bool {
        matches!(self, Self::Girdle)
    }
}

/// What a seed did, as recorded by its builder for the explanation and the cache key.
///
/// A path's copy is re-read from its refined design (see [`super::realized_params`]).
/// All twelve families share this record. Fields a family does not use stay empty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MoveParams {
    /// The family that made the seed.
    pub family: MoveFamily,
    /// Position of the seed in its family's list; the last tie-break of every ordering.
    pub ordinal: usize,
    /// The tiers of the BASE design the move reads or changes, ascending.
    pub tiers: Vec<usize>,
    /// The tier codes ("P3", "C2") in sentence order. Star and break moves record the new
    /// tier's name first, which can differ from its sheet code.
    pub tier_codes: Vec<String>,
    /// The index set of a tier the move cuts or turns, ascending.
    pub index_set: Vec<f64>,
    /// The angle of a tier the move adds or sets, in degrees from the horizontal.
    pub angle_deg: Option<f64>,
    /// An offset applied to an angle, in degrees (the angle shift of a pair, a split's pair offset).
    pub angle_offset_deg: Option<f64>,
    /// A factor or a percentage, in the family's own unit (a factor on tan(angle), the change of the
    /// table width in percent).
    pub amount: Option<f64>,
    /// A tooth offset or turn, signed.
    pub teeth: Option<i32>,
    /// The tiers (base positions) whose facets form the corner the new tier is cut to.
    pub corner_tiers: Vec<usize>,
    /// How many facets or tiers the move adds (positive) or removes (negative).
    pub count_change: Option<i32>,
    /// Anything else a family needs the explanation or the cache key to carry, by a fixed name.
    #[serde(with = "move_params_extra")]
    pub extra: Vec<(&'static str, f64)>,
}

impl MoveParams {
    /// Parameters of `family` with nothing set, for a builder to fill in.
    #[must_use]
    pub const fn new(family: MoveFamily) -> Self {
        Self {
            family,
            ordinal: 0,
            tiers: Vec::new(),
            tier_codes: Vec::new(),
            index_set: Vec::new(),
            angle_deg: None,
            angle_offset_deg: None,
            amount: None,
            teeth: None,
            corner_tiers: Vec::new(),
            count_change: None,
            extra: Vec::new(),
        }
    }
}

/// Serde for [`MoveParams::extra`]: the keys are the fixed names of the move builders, so a
/// decoded name is leaked once to live as long as the parameter record that carries it.
mod move_params_extra {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(
        extra: &[(&'static str, f64)],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        extra.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<(&'static str, f64)>, D::Error> {
        let decoded = Vec::<(String, f64)>::deserialize(deserializer)?;
        Ok(decoded
            .into_iter()
            .map(|(name, value)| {
                let name: &'static str = name.leak();
                (name, value)
            })
            .collect())
    }
}

// ---------------------------------------------------------------------------------------------
// The gate
// ---------------------------------------------------------------------------------------------

/// The state of the girdle of a solved stone, for the badge "Girdle level" or "Girdle not level".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GirdleState {
    /// The design has no girdle tier to read.
    None,
    /// Every crown and pavilion facet meets the girdle on one line.
    Level,
    /// Some facet cuts into the girdle.
    NotLevel,
}

/// The facts a candidate that passed the gate carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gated {
    /// The cut-so-far meets of the candidate as gated (after the gate's snap, if it moved a depth).
    pub meets: CutMeets,
    /// The tiers without a meet point, in cutting order.
    pub floating: Vec<usize>,
    /// The girdle level reading.
    pub girdle: GirdleState,
    /// Whether the table's depth is set by size (rule 4 of the meet walk): the badge "Table set by
    /// size".
    pub table_set_by_size: bool,
    /// Whether the girdle tiers or their depths differ from the base (the badge "Outline changed").
    pub outline_changed: bool,
    /// The depths the gate's snap moved to make a tier meet; empty when it moved none. They are
    /// already applied to [`GatedStone::design`].
    pub snapped: Vec<SnapMove>,
    /// Shape and cutting figures; the yield stays empty until a scorer fills it.
    pub shape: ShapeFigures,
    /// A hash of the planes of the candidate as the renderer holds them (`f32`), for the score cache.
    pub planes_hash: u64,
}

/// A candidate that passed the gate, with the design as gated and its solve.
///
/// The design differs from the one handed to the gate only when the gate's snap moved a depth
/// ([`Gated::snapped`]); the solve is the one of that design, so a scorer does not solve again.
#[derive(Debug, Clone)]
pub struct GatedStone {
    /// The facts the badges read.
    pub gated: Gated,
    /// The candidate as gated.
    pub design: Design,
    /// Its solve, aligned with `design.tiers`.
    pub solved: Vec<SolvedTier>,
}

/// Which step of the gate a candidate failed (one of ten), one kind per reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GateFailureKind {
    /// Step 1: the design does not solve.
    Solve,
    /// Step 2: the solid does not close.
    NotClosed,
    /// Step 3: more tiers without a meet point than the base has.
    MoreFloatingTiers,
    /// Step 4: the girdle is not level, and the base's is.
    GirdleNotLevel,
    /// Step 5: the girdle band is thinner than the allowed share of the base's.
    GirdleBandThinner,
    /// Step 5: the band is thin or a knife edge at its thinnest point.
    GirdleThinnestPoint,
    /// Step 5: a girdle wall is lost.
    GirdleWallLost,
    /// Step 5: the outline changed, and the move is not of the girdle family.
    OutlineChanged,
    /// Step 6: a facet is too small to polish that was not.
    UndersizedFacet,
    /// Step 6: a facet vanished that did not.
    VanishedFacet,
    /// Step 6: an index is off the gear.
    OffGear,
    /// Step 6: a tier's index set is not a complete orbit under the symmetry.
    IncompleteOrbit,
    /// Step 7: an angle changes sign or leaves the safe range.
    UnsafeAngle,
    /// Step 7: a pavilion tier is too close to the critical angle.
    BelowCriticalAngle,
    /// Step 8: a tier meets a tier cut later.
    OutOfOrder,
    /// Step 9: the relations do not settle.
    Relations,
    /// Step 10: two tiers have the same name or the same code.
    DuplicateName,
}

impl GateFailureKind {
    /// The step of the gate the failure belongs to, from 1 to 10, as each kind states it.
    #[must_use]
    pub const fn step(self) -> u8 {
        match self {
            Self::Solve => 1,
            Self::NotClosed => 2,
            Self::MoreFloatingTiers => 3,
            Self::GirdleNotLevel => 4,
            Self::GirdleBandThinner
            | Self::GirdleThinnestPoint
            | Self::GirdleWallLost
            | Self::OutlineChanged => 5,
            Self::UndersizedFacet | Self::VanishedFacet | Self::OffGear | Self::IncompleteOrbit => {
                6
            }
            Self::UnsafeAngle | Self::BelowCriticalAngle => 7,
            Self::OutOfOrder => 8,
            Self::Relations => 9,
            Self::DuplicateName => 10,
        }
    }
}

/// Why a candidate was dropped: the kind of failure and the tiers it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateFailure {
    /// What failed.
    pub kind: GateFailureKind,
    /// The tiers the failure names, as positions in the CANDIDATE design (the floating tiers, the
    /// tier with the unsafe angle). Empty when it is about the design as a whole.
    pub tiers: Vec<usize>,
}

impl GateFailure {
    /// A failure of `kind` naming `tiers`.
    #[must_use]
    pub const fn new(kind: GateFailureKind, tiers: Vec<usize>) -> Self {
        Self { kind, tiers }
    }

    /// A failure of `kind` about the design as a whole.
    #[must_use]
    pub const fn whole(kind: GateFailureKind) -> Self {
        Self {
            kind,
            tiers: Vec::new(),
        }
    }
}

/// The switches of the gate that a run can turn off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateRules {
    /// Whether a candidate may not have more tiers without a meet point than the base (step 3). On
    /// by default; off, the badge names what floats instead.
    pub keep_meet_points: bool,
}

impl Default for GateRules {
    fn default() -> Self {
        Self {
            keep_meet_points: true,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The run result
// ---------------------------------------------------------------------------------------------

/// The identity of a path within one result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PathId(pub u32);

/// A figure a path is guarded on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GuardedFigure {
    /// Table-up brilliance.
    TableUpBrilliance,
    /// Table-up windowing.
    TableUpWindowing,
    /// The rated tilt brilliance.
    RatedTiltBrilliance,
    /// The rated tilt windowing.
    RatedTiltWindowing,
    /// The severity of another fired weakness.
    OtherWeakness(WeaknessKind),
    /// Yield, when a preform is set.
    Yield,
    /// The facet count.
    FacetCount,
}

/// What a path costs on one guarded figure.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Cost {
    /// The figure.
    pub figure: GuardedFigure,
    /// How much worse it got, in the figure's own unit, before the free band.
    pub worsening: f32,
    /// The cost in utility units: the worsening past the free band over the figure's scale.
    pub cost: f32,
}

/// One structural move of a path and the design it led to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PathStep {
    /// The family of the move.
    pub family: MoveFamily,
    /// What the move did, read from this step's `design`.
    pub params: MoveParams,
    /// The design after this step.
    #[serde(with = "crate::native::design_serde")]
    pub design: Design,
    /// The path utility of the design against the run's base.
    pub utility: f32,
    /// Whether `utility` comes from a full score (else from screening).
    pub full_figures: bool,
    /// The figures of the design, when it was scored in full.
    pub figures: Option<PathFigures>,
}

/// One continuation a run found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Path {
    /// The id within the result.
    pub id: PathId,
    /// The path this one was explored from, when the run started from a path.
    pub parent: Option<PathId>,
    /// The family of the last move.
    pub family: MoveFamily,
    /// What the last move did, read from `design`.
    pub params: MoveParams,
    /// Every move from the first run's base to this path, the last one included.
    pub chain: Vec<MoveParams>,
    /// One entry per move of THIS run; a one-step path has one.
    ///
    /// `chain` keeps its meaning (every move since the first run's base); `params` and `family`
    /// name the last step.
    pub steps: Vec<PathStep>,
    /// The complete design, applied through a replacement edit.
    #[serde(with = "crate::native::design_serde")]
    pub design: Design,
    /// The weakness the path addresses.
    pub addresses: WeaknessKind,
    /// The figures of the path.
    pub figures: PathFigures,
    /// The figures of the base design of this run.
    pub base_figures: PathFigures,
    /// What the gate found.
    pub gated: Gated,
    /// The path utility.
    pub utility: f32,
    /// What the path costs, figure by figure.
    pub costs: Vec<Cost>,
}

/// The base design of a run as the result shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BaseSummary {
    /// The figures of the base.
    pub figures: PathFigures,
    /// The tiers without a meet point, in cutting order; empty for a meet-point design.
    pub floating: Vec<usize>,
    /// The girdle level reading.
    pub girdle: GirdleState,
    /// The tiers of the base design.
    pub tier_count: usize,
    /// The facets of the base design.
    pub facet_count: usize,
}

/// Why a family was not tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum NotTried {
    /// A switch of the run form is off (an option, "Keep the Outline").
    OptionOff,
    /// The run was restricted to other families or to one block.
    NotRequested,
    /// The family's precondition does not hold for this design.
    NotApplicable,
    /// The budget's family limit was reached.
    OverBudget,
}

/// What happened to the seeds of one family.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FamilyTried {
    /// The family.
    pub family: MoveFamily,
    /// Why it was not tried, or `None` when it was.
    pub not_tried: Option<NotTried>,
    /// Seeds the family emitted.
    pub seeds: usize,
    /// Seeds that failed the gate, by the kind of failure.
    pub gate_failures: BTreeMap<GateFailureKind, usize>,
    /// Seeds dropped by the cutting-error test.
    pub too_sensitive: usize,
    /// Seeds dropped because they were worse than the base design.
    pub worse: usize,
    /// Children dropped because their stone was seen before in the run.
    pub same_as_earlier: usize,
    /// Paths of the family in the result.
    pub shown: usize,
}

impl FamilyTried {
    /// A family that was not tried, for `reason`.
    #[must_use]
    pub const fn skipped(family: MoveFamily, reason: NotTried) -> Self {
        Self {
            family,
            not_tried: Some(reason),
            seeds: 0,
            gate_failures: BTreeMap::new(),
            too_sensitive: 0,
            worse: 0,
            same_as_earlier: 0,
            shown: 0,
        }
    }

    /// A family that was tried, with nothing counted yet.
    #[must_use]
    pub const fn tried(family: MoveFamily) -> Self {
        Self {
            family,
            not_tried: None,
            seeds: 0,
            gate_failures: BTreeMap::new(),
            too_sensitive: 0,
            worse: 0,
            same_as_earlier: 0,
            shown: 0,
        }
    }

    /// Seeds that failed the gate, over every kind.
    #[must_use]
    pub fn gate_failure_count(&self) -> usize {
        self.gate_failures.values().sum()
    }
}

/// What a run tried, per family, in the order of [`MoveFamily::ALL`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TriedSummary {
    /// One entry per family.
    pub families: Vec<FamilyTried>,
}

impl TriedSummary {
    /// The families that applied and emitted at least one seed: "move types tried" of the texts.
    #[must_use]
    pub fn families_tried(&self) -> usize {
        self.families
            .iter()
            .filter(|tried| tried.not_tried.is_none() && tried.seeds > 0)
            .count()
    }

    /// The seeds (designs) tried, over every family.
    #[must_use]
    pub fn designs_tried(&self) -> usize {
        self.families.iter().map(|tried| tried.seeds).sum()
    }
}

/// Where the final scoring ran: one place per run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScoredOn {
    /// On this computer.
    ThisComputer,
    /// On the named render server.
    Worker(String),
}

/// What a run returns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExploreResult {
    /// The base design as sensed.
    pub base: BaseSummary,
    /// The weaknesses of the base, most severe first.
    pub weaknesses: Vec<Weakness>,
    /// The paths, in the order shown.
    pub paths: Vec<Path>,
    /// What was tried.
    pub tried: TriedSummary,
    /// Whether the run was cancelled and returns what had finished.
    pub stopped_early: bool,
    /// [`crate::explore::EXPLORE_MODEL_VERSION`] when the run was made.
    pub model_version: u32,
    /// The rating range of the run, in degrees (30 or 90).
    pub tilt_rating_range_deg: u16,
    /// Where the final scoring ran.
    pub scored_on: ScoredOn,
    /// Observation outcomes for the base and each full-scoring pass.
    pub observations: super::observations::ExploreObservations,
}

// ---------------------------------------------------------------------------------------------
// The base design
// ---------------------------------------------------------------------------------------------

/// One girdle wall of the outline: its depth and its index positions.
#[derive(Debug, Clone, PartialEq)]
pub struct OutlineWall {
    /// The mast (distance from the axis) of the girdle tier.
    pub mast: f64,
    /// The index positions of the tier, ascending.
    pub indices: Vec<f64>,
}

/// The counts of the warnings of one tier that the gate compares (gate steps 6 and 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WarningCounts {
    /// Facets of the tier that vanished.
    pub vanishing: usize,
    /// Facets of the tier below the polishing floor.
    pub undersized: usize,
    /// Indices of the tier that are off the gear.
    pub fractional: usize,
    /// Meets of the tier that name a tier cut later.
    pub out_of_order: usize,
}
