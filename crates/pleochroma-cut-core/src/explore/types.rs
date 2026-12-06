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

use crate::{
    design::{CutMeets, Design, SnapMove, girdle_level::GirdleLevel},
    manufacturability::ManufacturabilityWarning,
    optimize::CANONICAL_LIGHTING_PRESET,
    yield_metrics::YieldReport,
};
use pleochroma::{
    color::metrics::{
        AsetAreaShares, GemOpticalMetrics, PATHS_TILT_RATING_DEFAULT_DEG, PatternFigures,
        TiltMeans, TiltWindow,
    },
    geometry::meet_solver::{Block, SolvedTier},
    optics::{
        materials::{GemMaterial, OpticalCharacter},
        raytracer::LightingPreset,
    },
};
use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------------------------------------
// Move families
// ---------------------------------------------------------------------------------------------

/// The twelve families of structural moves (blueprint 3.5), in the order M1 to M12.
///
/// The order is the order of [`crate::explore::moves::builtin_moves`] and of every table that is
/// indexed by a family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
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

    /// The blueprint's short id: "M1" to "M12".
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

/// What a seed did, kept for the explanation and for the cache key (blueprint 3.1).
///
/// One plain record for all twelve families, so the explanation text, the cache key and the golden
/// files do not have to know a family's own parameter type. A family's own `params` struct (in its
/// move file) is turned into this by its builder. Fields a family does not use stay empty.
#[derive(Debug, Clone, PartialEq)]
pub struct MoveParams {
    /// The family that made the seed.
    pub family: MoveFamily,
    /// Position of the seed in its family's list; the last tie-break of every ordering.
    pub ordinal: usize,
    /// The tiers of the BASE design the move reads or changes, ascending.
    pub tiers: Vec<usize>,
    /// The codes ("P3", "C2") of the tiers the sentence names, in the order it names them. A new
    /// tier is named by the code it will have.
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

// ---------------------------------------------------------------------------------------------
// Sensing
// ---------------------------------------------------------------------------------------------

/// The twelve detectors S1 to S12 (blueprint 2.4), in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WeaknessKind {
    /// S1: viewer's reflection in the center.
    ViewerReflection,
    /// S2: one-note center.
    OneNoteCenter,
    /// S3: static center or static face.
    Static,
    /// S4: coarse center.
    CoarseCenter,
    /// S5: the window opens at a small tilt.
    SmallTiltWindow,
    /// S6: a dark pocket.
    DarkPocket,
    /// S7: low contrast.
    LowContrast,
    /// S8: weak fire.
    WeakFire,
    /// S9: weak sparkle.
    WeakSparkle,
    /// S10: low yield or awkward depth.
    YieldOrDepth,
    /// S11: cuttability.
    Cuttability,
    /// S12: dark center by depth.
    DarkCenter,
}

impl WeaknessKind {
    /// Every detector, in the order S1 to S12.
    pub const ALL: [Self; 12] = [
        Self::ViewerReflection,
        Self::OneNoteCenter,
        Self::Static,
        Self::CoarseCenter,
        Self::SmallTiltWindow,
        Self::DarkPocket,
        Self::LowContrast,
        Self::WeakFire,
        Self::WeakSparkle,
        Self::YieldOrDepth,
        Self::Cuttability,
        Self::DarkCenter,
    ];

    /// The position of the detector in [`Self::ALL`], from 0.
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The blueprint's short id: "S1" to "S12".
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::ViewerReflection => "S1",
            Self::OneNoteCenter => "S2",
            Self::Static => "S3",
            Self::CoarseCenter => "S4",
            Self::SmallTiltWindow => "S5",
            Self::DarkPocket => "S6",
            Self::LowContrast => "S7",
            Self::WeakFire => "S8",
            Self::WeakSparkle => "S9",
            Self::YieldOrDepth => "S10",
            Self::Cuttability => "S11",
            Self::DarkCenter => "S12",
        }
    }
}

/// The part of the stone a weakness is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Region {
    /// Within a third of the radius.
    Center,
    /// Between a third and two thirds of the radius.
    Mid,
    /// The outer third.
    Rim,
    /// The whole face.
    Face,
}

/// What a measured value in a [`Weakness`] stands for, so the sentence can name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WeaknessValue {
    /// Share of the center that is the viewer's reflection, percent.
    CenterObserverPct,
    /// Share of the face that is the viewer's reflection, percent.
    FaceObserverPct,
    /// Light mix of the center, 0 to 1.
    CenterZoneEvenness,
    /// The largest single zone share of the center, percent.
    LargestZonePct,
    /// Dark share of the center, percent.
    CenterDarkPct,
    /// Static area of the center, percent.
    CenterStaticPct,
    /// Static area of the face, percent.
    FaceStaticPct,
    /// Pattern size of the center, percent of the face.
    CenterGrainPct,
    /// Pattern size of the mid region, percent of the face.
    MidGrainPct,
    /// Count of virtual facets in the center.
    CenterVirtualFacets,
    /// The tilt, in degrees, at which a small-tilt value was read.
    TiltDegrees,
    /// Windowing at that tilt, percent.
    SmallTiltWindowingPct,
    /// Size of the largest dark pocket, percent of the face.
    DarkPocketPct,
    /// Contrast of the face, 0 to 100.
    FaceContrast,
    /// Contrast of the region the weakness names, 0 to 100.
    RegionContrast,
    /// The table-up fire index.
    FireIndex,
    /// The floor the fire index is judged against.
    FireFloor,
    /// Sparkle (lit-edge share) of the face, percent.
    FaceEdgePct,
    /// Flashes when rocked, of the face, percent.
    FaceFlipPct,
    /// Yield, percent of the preform.
    YieldPct,
    /// Depth, percent of the width.
    DepthPct,
    /// Smallest facet area as a fraction of the width squared.
    SmallestFacetFraction,
    /// Facet count.
    FacetCount,
    /// Lightness (L*) of the center.
    CenterLightness,
    /// Lightness (L*) of the rim.
    RimLightness,
    /// A measured value that has no other name here.
    Measured,
    /// The limit the measured value was judged against.
    Limit,
}

/// A weakness a detector found: what, where, how bad, and the numbers its sentence needs.
#[derive(Debug, Clone, PartialEq)]
pub struct Weakness {
    /// The detector that fired.
    pub kind: WeaknessKind,
    /// The part of the stone it is about.
    pub region: Region,
    /// How far past its threshold, clamped to 0..1. Orders the list and weights the search.
    pub severity: f32,
    /// The measured values the sentence prints.
    pub values: Vec<(WeaknessValue, f32)>,
}

/// What the stone's material is, as far as the moves and the detectors need it.
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialFacts {
    /// The material's name.
    pub name: String,
    /// The refractive index at the sodium D line.
    pub refractive_index: f64,
    /// The critical angle at that index, in degrees.
    pub critical_angle_deg: f64,
    /// Whether the material is birefringent (every cost of tracing doubles).
    pub anisotropic: bool,
    /// Whether the material absorbs visible light (a colored stone), for detector S12.
    pub absorbs: bool,
}

/// The wavelength, in nanometres, the refractive index of [`MaterialFacts`] is read at.
const SODIUM_D_NM: f32 = 589.3;

impl MaterialFacts {
    /// The facts of `material`.
    #[must_use]
    pub fn of(material: &GemMaterial) -> Self {
        let refractive_index = f64::from(material.dispersion.evaluate(SODIUM_D_NM));
        Self {
            name: material.name.clone(),
            refractive_index,
            critical_angle_deg: crate::optics_hints::critical_angle_deg(refractive_index),
            anisotropic: material.optical_character != OpticalCharacter::Isotropic,
            absorbs: !material.absorption.o_ray.is_empty() || !material.absorption.e_ray.is_empty(),
        }
    }
}

/// The table-up figures of one stone: [`GemOpticalMetrics`] as plain, comparable data.
///
/// `GemOpticalMetrics` has no `PartialEq`, and a path must compare equal run to run, so the figures
/// a path keeps are copied into this.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TableUpFigures {
    /// Brilliance, percent of the rays visibly returned.
    pub brilliance_pct: f32,
    /// The fire index.
    pub fire_index: f32,
    /// Scintillation, 0 to 100.
    pub scintillation_pct: f32,
    /// Windowing, percent.
    pub windowing_pct: f32,
    /// Extinction, percent.
    pub extinction_pct: f32,
    /// Doubling of a birefringent stone, in arc-minutes.
    pub doubling_arcmin: f32,
    /// The zone shares and Contrast, when they were traced.
    pub aset: Option<AsetAreaShares>,
    /// Whether fire and scintillation were computed (a core pass has neutral values for them).
    pub fire_and_scintillation_measured: bool,
}

impl TableUpFigures {
    /// The Contrast of the pose, when the zones were traced.
    #[must_use]
    pub fn contrast(&self) -> Option<f32> {
        self.aset.map(|shares| shares.contrast)
    }
}

impl From<GemOpticalMetrics> for TableUpFigures {
    fn from(metrics: GemOpticalMetrics) -> Self {
        Self {
            brilliance_pct: metrics.brilliance_pct,
            fire_index: metrics.fire_index,
            scintillation_pct: metrics.scintillation_pct,
            windowing_pct: metrics.windowing_pct,
            extinction_pct: metrics.extinction_pct,
            doubling_arcmin: metrics.doubling_arcmin,
            aset: metrics.aset,
            fire_and_scintillation_measured: metrics.fire_and_scintillation_measured,
        }
    }
}

/// The shape and cutting figures of a solved stone (blueprint 5.1).
///
/// Everything the gate can read from one solid mesh, so a candidate costs no second solid. The two
/// yield figures stay `None` until [`Self::with_yield`] fills them from a [`YieldReport`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeFigures {
    /// Finished volume over preform volume.
    pub volumetric_yield: Option<f64>,
    /// The estimated weight in carat, when a girdle diameter is set.
    pub carat_weight: Option<f64>,
    /// Total height, percent of the width.
    pub depth_pct: Option<f64>,
    /// Table width, percent of the width.
    pub table_width_pct: Option<f64>,
    /// Crown height, percent of the width.
    pub crown_height_pct: Option<f64>,
    /// Pavilion depth, percent of the width.
    pub pavilion_depth_pct: Option<f64>,
    /// The thinnest and thickest girdle, percent of the width.
    pub girdle_thickness_pct: Option<(f64, f64)>,
    /// The facets on the finished stone (rings of tier planes).
    pub facet_count: usize,
    /// The tiers of the design.
    pub tier_count: usize,
    /// The smallest facet area as a fraction of the width squared.
    pub smallest_facet_area_w2: Option<f64>,
    /// The side of a square of the smallest facet's area, in millimetres, when a girdle diameter is
    /// set.
    pub smallest_facet_mm: Option<f64>,
}

impl ShapeFigures {
    /// These figures with the yield and the carat weight of `report`.
    #[must_use]
    pub const fn with_yield(mut self, report: &YieldReport) -> Self {
        self.volumetric_yield = report.volumetric_yield;
        self.carat_weight = report.carat_weight;
        self
    }
}

/// Every figure one path or the base design is rated by (blueprint 5.1).
#[derive(Debug, Clone, PartialEq)]
pub struct PathFigures {
    /// The table-up pose, full pass.
    pub table_up: TableUpFigures,
    /// The pattern figures of the reported grid (64).
    pub pattern: PatternFigures,
    /// The pattern figures of the grid shifted by half a cell (blueprint 5.4).
    pub pattern_second_grid: PatternFigures,
    /// The largest dark pocket (unlit or lost in at least 10 of 13 poses), percent of the face.
    pub dark_pocket_pct: f32,
    /// Windowing at 5, 10, 15 and 20 degrees of tilt, percent, when the profile holds it.
    pub small_tilt_windowing_pct: Option<[f32; 4]>,
    /// The tilt profile entries up to the run's rating range.
    pub tilt: TiltWindow,
    /// The means of `tilt` over the run's rating range.
    pub tilt_means: TiltMeans,
    /// The range of `tilt` and `tilt_means`, in degrees from table-up.
    pub tilt_rating_range_deg: u16,
    /// Shape, yield, facet and tier figures.
    pub shape: ShapeFigures,
}

/// Everything the detectors read (blueprint 2.4).
///
/// The pattern stack itself is not kept: its one figure that needs the whole stack, the dark pocket,
/// is in [`PathFigures::dark_pocket_pct`]. So the detectors run on a stored path as well as on a
/// fresh sensing.
#[derive(Debug, Clone, PartialEq)]
pub struct SenseInputs {
    /// The rated figures.
    pub figures: PathFigures,
    /// The manufacturability warnings of the design.
    pub warnings: Vec<ManufacturabilityWarning>,
    /// The cut-so-far meets.
    pub cut_meets: CutMeets,
    /// The girdle level reading, `None` for a design without a girdle tier.
    pub girdle_level: Option<GirdleLevel>,
    /// The yield report.
    pub yield_report: YieldReport,
    /// The material facts.
    pub material: MaterialFacts,
    /// The fire index of a reference round brilliant in the same material (detector S8).
    pub reference_fire_index: Option<f32>,
    /// The lightness (L*) of the center, mid and rim regions (detector S12), when traced.
    pub region_lightness: Option<[f32; 3]>,
}

/// The base design as sensing saw it: its inputs and the weaknesses found.
#[derive(Debug, Clone, PartialEq)]
pub struct SenseResult {
    /// What the detectors read.
    pub inputs: SenseInputs,
    /// The weaknesses, most severe first.
    pub weaknesses: Vec<Weakness>,
}

// ---------------------------------------------------------------------------------------------
// The gate
// ---------------------------------------------------------------------------------------------

/// The state of the girdle of a solved stone, for the badge "Girdle level" or "Girdle not level".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GirdleState {
    /// The design has no girdle tier to read.
    None,
    /// Every crown and pavilion facet meets the girdle on one line.
    Level,
    /// Some facet cuts into the girdle.
    NotLevel,
}

/// The facts a candidate that passed the gate carries (blueprint 3.3, 5.6).
#[derive(Debug, Clone, PartialEq)]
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

/// Which step of the gate a candidate failed (blueprint 3.3), one kind per reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
    /// The step of blueprint 3.3 the failure belongs to, from 1 to 10.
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
    /// by default; off, the badge of blueprint 5.6 names what floats instead.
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
// The run request
// ---------------------------------------------------------------------------------------------

/// The most paths a run returns.
pub const MAX_PATHS: usize = 10;

/// The paths a run returns when the caller asks for no number.
pub const DEFAULT_MAX_PATHS: usize = 8;

/// The wide rating range of a run: the range every other tool rates tilt on, in degrees.
pub const TILT_RATING_WIDE_DEG: u16 = 90;

/// Quick: the most families tried. Start value until the calibration sessions.
pub const QUICK_FAMILIES: usize = 6;
/// Quick: the most seeds per family.
pub const QUICK_SEEDS_PER_FAMILY: usize = 8;
/// Quick: seeds kept per family after screening.
pub const QUICK_KEEP_PER_FAMILY: usize = 1;
/// Quick: refinement evaluations per kept seed.
pub const QUICK_REFINE_EVALUATIONS: usize = 0;
/// Quick: seeds per family that get a probe refinement in step 1; 0 means none.
pub const QUICK_PROBE_PER_FAMILY: usize = 0;
/// Quick: evaluations of one probe refinement.
pub const QUICK_PROBE_EVALUATIONS: usize = 0;
/// Quick: the tiers a refinement may vary.
pub const QUICK_REFINE_SCOPE: RefineScope = RefineScope::Seed;
/// Quick: the most structural moves of one path in a run.
pub const QUICK_STEPS: usize = 1;
/// Quick: the designs carried on after steps 1 to 4.
pub const QUICK_CARRY: [usize; MAX_STEPS - 1] = [0, 0, 0, 0];
/// Quick: seeds per family when a carried design is expanded in step 2 or later.
pub const QUICK_LATER_SEEDS_PER_FAMILY: usize = 0;
/// Quick: probe refinements per carried design in step 2 or later.
pub const QUICK_LATER_PROBE_PER_DESIGN: usize = 0;
/// Quick: children kept per carried design in step 2 or later.
pub const QUICK_LATER_KEEP_PER_DESIGN: usize = 0;
/// Quick: the most gate checks (one solve and one meet walk each).
pub const QUICK_GATE_CHECKS: usize = 48;
/// Quick: the screening budget in units (one unit is one core pose, 900 traces).
pub const QUICK_SCREENING_UNITS: u32 = 670;
/// Quick: the refinement budget in units.
pub const QUICK_REFINEMENT_UNITS: u32 = 0;
/// Quick: the most solves refinement may spend.
pub const QUICK_REFINEMENT_SOLVES: u32 = 0;
/// Quick: the final scoring budget in units, at the default rating range.
pub const QUICK_FINAL_SCORING_UNITS: u32 = 2_030;
/// Quick: the total optics in units at the default rating range, base included.
pub const QUICK_TOTAL_UNITS: u32 = 3_000;
/// Quick: the total optics in units when the tilt is rated over the wide range.
pub const QUICK_TOTAL_UNITS_WIDE: u32 = 6_400;

/// Standard: the most families tried.
pub const STANDARD_FAMILIES: usize = 12;
/// Standard: the most seeds per family.
pub const STANDARD_SEEDS_PER_FAMILY: usize = 20;
/// Standard: seeds kept per family after screening.
pub const STANDARD_KEEP_PER_FAMILY: usize = 2;
/// Standard: refinement evaluations per kept seed.
pub const STANDARD_REFINE_EVALUATIONS: usize = 60;
/// Standard: seeds per family that get a probe refinement in step 1.
///
/// Start value until the calibration.
pub const STANDARD_PROBE_PER_FAMILY: usize = 4;
/// Standard: evaluations of one probe refinement.
///
/// Start value until the calibration.
pub const STANDARD_PROBE_EVALUATIONS: usize = 20;
/// Standard: the tiers a refinement may vary.
///
/// Start value until the calibration.
pub const STANDARD_REFINE_SCOPE: RefineScope = RefineScope::Blocks;
/// Standard: the most structural moves of one path in a run.
///
/// Start value until the calibration.
pub const STANDARD_STEPS: usize = 3;
/// Standard: the designs carried on after steps 1 to 4.
///
/// Start value until the calibration.
pub const STANDARD_CARRY: [usize; MAX_STEPS - 1] = [6, 4, 0, 0];
/// Standard: seeds per family when a carried design is expanded in step 2 or later.
///
/// Start value until the calibration.
pub const STANDARD_LATER_SEEDS_PER_FAMILY: usize = 8;
/// Standard: probe refinements per carried design in step 2 or later.
///
/// Start value until the calibration.
pub const STANDARD_LATER_PROBE_PER_DESIGN: usize = 6;
/// Standard: children kept per carried design in step 2 or later.
///
/// Start value until the calibration.
pub const STANDARD_LATER_KEEP_PER_DESIGN: usize = 2;
/// Standard: the most gate checks.
///
/// Start value until the calibration. Step 1 keeps 18 seeds per family at 12 families: the
/// earlier 240 checks less a reserve of 12 * 2 = 24 for the kept seeds leave 216. Each probe result
/// and each finished refinement is gated once, so the reserve is now 12 * (4 + 2) = 72, and 216 + 72
/// = 288.
pub const STANDARD_GATE_CHECKS: usize = 288;
/// Standard: the screening budget in units.
pub const STANDARD_SCREENING_UNITS: u32 = 3_360;
/// Standard: the refinement budget in units, step 1 with its probes.
///
/// 1,920 solves of 14 units: 12 * 4 probes of 20 evaluations and 12 * 2 kept seeds of 40 more.
pub const STANDARD_REFINEMENT_UNITS: u32 = 26_880;
/// Standard: the most solves refinement may spend in step 1.
pub const STANDARD_REFINEMENT_SOLVES: u32 = 1_920;
/// Standard: the final scoring budget in units, at the default rating range (30 finalists).
pub const STANDARD_FINAL_SCORING_UNITS: u32 = 10_140;
/// Standard: the total optics in units at the default rating range, every step included.
///
/// [`ExploreBudget::estimated_units`] gives 86,896.
pub const STANDARD_TOTAL_UNITS: u32 = 87_000;
/// Standard: the total optics in units when the tilt is rated over the wide range.
///
/// [`ExploreBudget::estimated_units`] gives 106,699.
pub const STANDARD_TOTAL_UNITS_WIDE: u32 = 107_000;

/// Thorough: the most families tried.
pub const THOROUGH_FAMILIES: usize = 12;
/// Thorough: the most seeds per family.
pub const THOROUGH_SEEDS_PER_FAMILY: usize = 40;
/// Thorough: seeds kept per family after screening.
pub const THOROUGH_KEEP_PER_FAMILY: usize = 3;
/// Thorough: refinement evaluations per kept seed.
pub const THOROUGH_REFINE_EVALUATIONS: usize = 150;
/// Thorough: seeds per family that get a probe refinement in step 1.
///
/// Start value until the calibration.
pub const THOROUGH_PROBE_PER_FAMILY: usize = 6;
/// Thorough: evaluations of one probe refinement.
///
/// Start value until the calibration.
pub const THOROUGH_PROBE_EVALUATIONS: usize = 30;
/// Thorough: the tiers a refinement may vary.
///
/// Start value until the calibration.
pub const THOROUGH_REFINE_SCOPE: RefineScope = RefineScope::Blocks;
/// Thorough: the most structural moves of one path in a run.
///
/// Start value until the calibration.
pub const THOROUGH_STEPS: usize = 5;
/// Thorough: the designs carried on after steps 1 to 4.
///
/// Start value until the calibration.
pub const THOROUGH_CARRY: [usize; MAX_STEPS - 1] = [8, 6, 4, 2];
/// Thorough: seeds per family when a carried design is expanded in step 2 or later.
///
/// Start value until the calibration.
pub const THOROUGH_LATER_SEEDS_PER_FAMILY: usize = 12;
/// Thorough: probe refinements per carried design in step 2 or later.
///
/// Start value until the calibration.
pub const THOROUGH_LATER_PROBE_PER_DESIGN: usize = 8;
/// Thorough: children kept per carried design in step 2 or later.
///
/// Start value until the calibration.
pub const THOROUGH_LATER_KEEP_PER_DESIGN: usize = 2;
/// Thorough: the most gate checks.
///
/// Start value until the calibration. Step 1 keeps 37 seeds per family at 12 families: the earlier
/// 480 checks less a reserve of 12 * 3 = 36 leave 444. The reserve is now 12 * (6 + 3) = 108, and
/// 444 + 108 = 552.
pub const THOROUGH_GATE_CHECKS: usize = 552;
/// Thorough: the screening budget in units.
pub const THOROUGH_SCREENING_UNITS: u32 = 6_720;
/// Thorough: the refinement budget in units, step 1 with its probes.
///
/// 6,480 solves of 14 units: 12 * 6 probes of 30 evaluations and 12 * 3 kept seeds of 120 more.
pub const THOROUGH_REFINEMENT_UNITS: u32 = 90_720;
/// Thorough: the most solves refinement may spend in step 1.
pub const THOROUGH_REFINEMENT_SOLVES: u32 = 6_480;
/// Thorough: the final scoring budget in units, at the default rating range (48 finalists).
pub const THOROUGH_FINAL_SCORING_UNITS: u32 = 16_224;
/// Thorough: the total optics in units at the default rating range, every step included.
///
/// [`ExploreBudget::estimated_units`] gives 297,876.
pub const THOROUGH_TOTAL_UNITS: u32 = 298_000;
/// Thorough: the total optics in units when the tilt is rated over the wide range.
///
/// [`ExploreBudget::estimated_units`] gives 331,203.
pub const THOROUGH_TOTAL_UNITS_WIDE: u32 = 331_000;

/// The three run sizes of blueprint 4.5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BudgetPreset {
    /// At most six families, no refinement.
    Quick,
    /// All families, the default.
    Standard,
    /// All families, more seeds and a longer refinement.
    Thorough,
}

impl BudgetPreset {
    /// The numbers of the preset.
    #[must_use]
    pub const fn budget(self) -> ExploreBudget {
        match self {
            Self::Quick => ExploreBudget::quick(),
            Self::Standard => ExploreBudget::standard(),
            Self::Thorough => ExploreBudget::thorough(),
        }
    }
}

/// The most structural moves one path may hold in a run.
pub const MAX_STEPS: usize = 5;

/// The designs carried on after step 1 when a budget without any asks for more steps.
///
/// Start value until the calibration.
pub const CARRY_START: usize = 6;

/// The fewest designs a deeper step carries on while the carry shrinks.
///
/// Start value until the calibration.
pub const CARRY_FLOOR: usize = 2;

/// `units` rounded to the nearest 1,000.
const fn round_to_thousand(units: u32) -> u32 {
    units.saturating_add(500) / 1_000 * 1_000
}

/// Which tiers a refinement may vary.
///
/// The tiers a move made or changed keep the full span of the refinement; the other tiers a wider
/// scope adds get a narrower one. Anchored tiers vary about their hinges in every scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RefineScope {
    /// The seed's own refinement tiers: the new or changed tiers and their direct meet partners.
    Seed,
    /// The seed's tiers plus every variable tier of the blocks the move touched (crown, pavilion,
    /// girdle).
    Blocks,
    /// Every variable tier of the stone; Advanced only, no preset uses it.
    Stone,
}

/// How much one run may spend (blueprint 4.5). The Advanced interface shows and edits the numbers.
///
/// A unit is one core pose of 900 traces. All figures are start values until the owner's
/// calibration sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExploreBudget {
    /// The most move families tried.
    pub families: usize,
    /// The most seeds per family.
    pub seeds_per_family: usize,
    /// Seeds kept per family after screening (never fewer than one per family with a survivor).
    pub keep_per_family: usize,
    /// Seeds per family that get a probe refinement in step 1; 0 means none.
    pub probe_per_family: usize,
    /// Evaluations of one probe refinement.
    pub probe_evaluations: usize,
    /// Refinement evaluations per kept seed in total, the probe included; 0 skips refinement.
    pub refine_evaluations: usize,
    /// The tiers a refinement may vary.
    pub refine_scope: RefineScope,
    /// The most structural moves of one path in this run, 1 to [`MAX_STEPS`].
    pub steps: usize,
    /// The designs carried on after steps 1 to 4; entries past `steps - 1` are 0.
    pub carry: [usize; MAX_STEPS - 1],
    /// Seeds per family of a carried design in step 2 and later.
    pub later_seeds_per_family: usize,
    /// Probe refinements per carried design in step 2 and later.
    pub later_probe_per_design: usize,
    /// Children kept per carried design in step 2 and later.
    pub later_keep_per_design: usize,
    /// The most gate checks, one solve and one meet walk each.
    pub gate_checks: usize,
    /// The screening budget in units.
    pub screening_units: u32,
    /// The refinement budget in units, step 1 with its probes.
    pub refinement_units: u32,
    /// The most solves refinement may spend in step 1.
    pub refinement_solves: u32,
    /// The final scoring budget in units, at the default rating range.
    pub final_scoring_units: u32,
    /// The total optics in units at the default rating range, the base design included.
    pub total_units: u32,
    /// The total optics in units when the tilt is rated over the wide range.
    pub total_units_wide: u32,
}

impl ExploreBudget {
    /// The Quick preset.
    #[must_use]
    pub const fn quick() -> Self {
        Self {
            families: QUICK_FAMILIES,
            seeds_per_family: QUICK_SEEDS_PER_FAMILY,
            keep_per_family: QUICK_KEEP_PER_FAMILY,
            probe_per_family: QUICK_PROBE_PER_FAMILY,
            probe_evaluations: QUICK_PROBE_EVALUATIONS,
            refine_evaluations: QUICK_REFINE_EVALUATIONS,
            refine_scope: QUICK_REFINE_SCOPE,
            steps: QUICK_STEPS,
            carry: QUICK_CARRY,
            later_seeds_per_family: QUICK_LATER_SEEDS_PER_FAMILY,
            later_probe_per_design: QUICK_LATER_PROBE_PER_DESIGN,
            later_keep_per_design: QUICK_LATER_KEEP_PER_DESIGN,
            gate_checks: QUICK_GATE_CHECKS,
            screening_units: QUICK_SCREENING_UNITS,
            refinement_units: QUICK_REFINEMENT_UNITS,
            refinement_solves: QUICK_REFINEMENT_SOLVES,
            final_scoring_units: QUICK_FINAL_SCORING_UNITS,
            total_units: QUICK_TOTAL_UNITS,
            total_units_wide: QUICK_TOTAL_UNITS_WIDE,
        }
    }

    /// The Standard preset, the default.
    #[must_use]
    pub const fn standard() -> Self {
        Self {
            families: STANDARD_FAMILIES,
            seeds_per_family: STANDARD_SEEDS_PER_FAMILY,
            keep_per_family: STANDARD_KEEP_PER_FAMILY,
            probe_per_family: STANDARD_PROBE_PER_FAMILY,
            probe_evaluations: STANDARD_PROBE_EVALUATIONS,
            refine_evaluations: STANDARD_REFINE_EVALUATIONS,
            refine_scope: STANDARD_REFINE_SCOPE,
            steps: STANDARD_STEPS,
            carry: STANDARD_CARRY,
            later_seeds_per_family: STANDARD_LATER_SEEDS_PER_FAMILY,
            later_probe_per_design: STANDARD_LATER_PROBE_PER_DESIGN,
            later_keep_per_design: STANDARD_LATER_KEEP_PER_DESIGN,
            gate_checks: STANDARD_GATE_CHECKS,
            screening_units: STANDARD_SCREENING_UNITS,
            refinement_units: STANDARD_REFINEMENT_UNITS,
            refinement_solves: STANDARD_REFINEMENT_SOLVES,
            final_scoring_units: STANDARD_FINAL_SCORING_UNITS,
            total_units: STANDARD_TOTAL_UNITS,
            total_units_wide: STANDARD_TOTAL_UNITS_WIDE,
        }
    }

    /// The Thorough preset.
    #[must_use]
    pub const fn thorough() -> Self {
        Self {
            families: THOROUGH_FAMILIES,
            seeds_per_family: THOROUGH_SEEDS_PER_FAMILY,
            keep_per_family: THOROUGH_KEEP_PER_FAMILY,
            probe_per_family: THOROUGH_PROBE_PER_FAMILY,
            probe_evaluations: THOROUGH_PROBE_EVALUATIONS,
            refine_evaluations: THOROUGH_REFINE_EVALUATIONS,
            refine_scope: THOROUGH_REFINE_SCOPE,
            steps: THOROUGH_STEPS,
            carry: THOROUGH_CARRY,
            later_seeds_per_family: THOROUGH_LATER_SEEDS_PER_FAMILY,
            later_probe_per_design: THOROUGH_LATER_PROBE_PER_DESIGN,
            later_keep_per_design: THOROUGH_LATER_KEEP_PER_DESIGN,
            gate_checks: THOROUGH_GATE_CHECKS,
            screening_units: THOROUGH_SCREENING_UNITS,
            refinement_units: THOROUGH_REFINEMENT_UNITS,
            refinement_solves: THOROUGH_REFINEMENT_SOLVES,
            final_scoring_units: THOROUGH_FINAL_SCORING_UNITS,
            total_units: THOROUGH_TOTAL_UNITS,
            total_units_wide: THOROUGH_TOTAL_UNITS_WIDE,
        }
    }

    /// This budget with `steps` structural moves per path, kept between 1 and [`MAX_STEPS`].
    ///
    /// Carry entries past the preset's last non-zero one continue the shrink with
    /// `max(2, previous * 2 / 3)`; a preset without any (Quick) starts at 6. Entries at or past
    /// `steps - 1` are 0. Later-step counts that are 0 take Standard's values when `steps` is
    /// above 1. When the depth changes, the stored totals follow [`Self::estimated_units`],
    /// rounded to the nearest 1,000.
    #[must_use]
    pub const fn with_steps(mut self, steps: usize) -> Self {
        let before = self;
        let steps = if steps < 1 {
            1
        } else if steps > MAX_STEPS {
            MAX_STEPS
        } else {
            steps
        };
        self.steps = steps;
        let last = MAX_STEPS - 1;
        let mut filled = 0;
        let mut at = 0;
        while at < last {
            if self.carry[at] > 0 {
                filled = at + 1;
            }
            at += 1;
        }
        if filled == 0 && steps > 1 {
            self.carry[0] = CARRY_START;
            filled = 1;
        }
        if filled > 0 {
            let mut at = filled;
            while at < last {
                let shrunk = self.carry[at - 1] * 2 / 3;
                self.carry[at] = if shrunk < CARRY_FLOOR {
                    CARRY_FLOOR
                } else {
                    shrunk
                };
                at += 1;
            }
        }
        let mut at = 0;
        while at < last {
            if at + 1 >= steps {
                self.carry[at] = 0;
            }
            at += 1;
        }
        if steps > 1 {
            if self.later_seeds_per_family == 0 {
                self.later_seeds_per_family = STANDARD_LATER_SEEDS_PER_FAMILY;
            }
            if self.later_probe_per_design == 0 {
                self.later_probe_per_design = STANDARD_LATER_PROBE_PER_DESIGN;
            }
            if self.later_keep_per_design == 0 {
                self.later_keep_per_design = STANDARD_LATER_KEEP_PER_DESIGN;
            }
        }
        if !self.same_depth(&before) {
            self.total_units =
                round_to_thousand(self.estimated_units(PATHS_TILT_RATING_DEFAULT_DEG));
            self.total_units_wide = round_to_thousand(self.estimated_units(TILT_RATING_WIDE_DEG));
        }
        self
    }

    /// Whether `other` has the same depth: steps, carry and the later-step counts.
    const fn same_depth(&self, other: &Self) -> bool {
        if self.steps != other.steps
            || self.later_seeds_per_family != other.later_seeds_per_family
            || self.later_probe_per_design != other.later_probe_per_design
            || self.later_keep_per_design != other.later_keep_per_design
        {
            return false;
        }
        let mut at = 0;
        while at < MAX_STEPS - 1 {
            if self.carry[at] != other.carry[at] {
                return false;
            }
            at += 1;
        }
        true
    }

    /// The total optics in units for a run that rates the tilt over `tilt_rating_range_deg`.
    #[must_use]
    pub const fn total_units_for(&self, tilt_rating_range_deg: u16) -> u32 {
        if tilt_rating_range_deg >= TILT_RATING_WIDE_DEG {
            self.total_units_wide
        } else {
            self.total_units
        }
    }
}

/// The request of one run (blueprint 7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExploreConfig {
    /// The run seed; per-candidate seeds are derived from it (splitmix64 of seed, family, seed index).
    pub seed: u64,
    /// What the run may spend.
    pub budget: ExploreBudget,
    /// The most paths returned, 1 to [`MAX_PATHS`].
    pub max_paths: usize,
    /// The range of the rated tilt: 30 (the default) or 90 degrees from table-up.
    pub tilt_rating_range_deg: u16,
    /// The most lanes; `None` takes the count the app gives Optimize.
    pub max_lanes: Option<usize>,
    /// The lighting every rating is made under; callers pass the grading tray.
    pub lighting: LightingPreset,
}

impl ExploreConfig {
    /// A request with the given `budget`, the default path count and rating range, and the tray.
    #[must_use]
    pub const fn new(seed: u64, budget: ExploreBudget) -> Self {
        Self {
            seed,
            budget,
            max_paths: DEFAULT_MAX_PATHS,
            tilt_rating_range_deg: PATHS_TILT_RATING_DEFAULT_DEG,
            max_lanes: None,
            lighting: CANONICAL_LIGHTING_PRESET,
        }
    }

    /// The Quick run.
    #[must_use]
    pub const fn quick(seed: u64) -> Self {
        Self::new(seed, ExploreBudget::quick())
    }

    /// The Standard run, the default.
    #[must_use]
    pub const fn standard(seed: u64) -> Self {
        Self::new(seed, ExploreBudget::standard())
    }

    /// The Thorough run.
    #[must_use]
    pub const fn thorough(seed: u64) -> Self {
        Self::new(seed, ExploreBudget::thorough())
    }

    /// This request with the number of paths set, kept between 1 and [`MAX_PATHS`].
    #[must_use]
    pub const fn with_max_paths(mut self, max_paths: usize) -> Self {
        self.max_paths = if max_paths < 1 {
            1
        } else if max_paths > MAX_PATHS {
            MAX_PATHS
        } else {
            max_paths
        };
        self
    }

    /// This request with the rating range set: 90 stays 90, anything else is the default of 30.
    #[must_use]
    pub const fn with_tilt_rating_range(mut self, range_deg: u16) -> Self {
        self.tilt_rating_range_deg = if range_deg == TILT_RATING_WIDE_DEG {
            TILT_RATING_WIDE_DEG
        } else {
            PATHS_TILT_RATING_DEFAULT_DEG
        };
        self
    }
}

impl Default for ExploreConfig {
    fn default() -> Self {
        Self::standard(0)
    }
}

/// What a run may do to the design (blueprint 7.2); the switches of the Paths form.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the five switches of the Paths form, one per option the user sees"
)]
pub struct ExploreOptions {
    /// May add facets (M1, M2, M4, M7).
    pub add_facets: bool,
    /// May remove or merge tiers (M9, M10).
    pub remove_or_merge: bool,
    /// May change the table and the crown (M3).
    pub change_table_and_crown: bool,
    /// Keeps the girdle outline: M8 is not tried.
    pub keep_outline: bool,
    /// Keeps the meet points: the gate refuses more floating tiers than the base has.
    pub keep_meet_points: bool,
    /// Only this block: pavilion or crown.
    pub block: Option<Block>,
    /// Only these families (the CLI and tests); `None` lets the other options decide.
    pub families: Option<BTreeSet<MoveFamily>>,
}

impl Default for ExploreOptions {
    fn default() -> Self {
        Self {
            add_facets: true,
            remove_or_merge: true,
            change_table_and_crown: true,
            keep_outline: true,
            keep_meet_points: true,
            block: None,
            families: None,
        }
    }
}

impl ExploreOptions {
    /// Whether the switches and the family list allow `family` to be tried.
    ///
    /// The controls (M5, M6, M11) and the index turn (M12) are always allowed by the switches; M8
    /// needs "Keep the outline" off. A family list, when set, is the last word.
    #[must_use]
    pub fn allows(&self, family: MoveFamily) -> bool {
        if self
            .families
            .as_ref()
            .is_some_and(|only| !only.contains(&family))
        {
            return false;
        }
        match family {
            MoveFamily::Culet | MoveFamily::Split | MoveFamily::Star | MoveFamily::BreakFacets => {
                self.add_facets
            }
            MoveFamily::Merge | MoveFamily::Remove => self.remove_or_merge,
            MoveFamily::Table => self.change_table_and_crown,
            MoveFamily::Girdle => !self.keep_outline,
            MoveFamily::Crown | MoveFamily::Pavilion | MoveFamily::Pair | MoveFamily::Turn => true,
        }
    }

    /// The gate rules these options ask for.
    #[must_use]
    pub const fn gate_rules(&self) -> GateRules {
        GateRules {
            keep_meet_points: self.keep_meet_points,
        }
    }
}

/// The stage a run is in, in order (blueprint 4.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ExploreStage {
    /// "Looking at your design": sensing the base.
    Sensing,
    /// "Trying moves": seeds are built, gated and screened.
    Trying,
    /// "Refining": the kept seeds are refined.
    Refining,
    /// "Scoring": the finalists are scored in full.
    Scoring,
    /// "Choosing paths": the selection.
    Choosing,
}

/// Counted progress of a run: the stage and how far it is (blueprint 4.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExploreProgress {
    /// The stage.
    pub stage: ExploreStage,
    /// The family at work, when the stage is about one.
    pub family: Option<MoveFamily>,
    /// Work done in this stage.
    pub done: usize,
    /// Work in this stage; known per stage.
    pub total: usize,
    /// The step of the run this report belongs to, counted from 1.
    pub step: usize,
    /// The steps the run goes up to; 1 for a run of single moves.
    pub steps: usize,
}

/// What the caller hands a run to watch and to stop it (blueprint 7.2).
#[derive(Clone, Copy)]
pub struct ExploreHooks<'a> {
    /// Polled between seeds, refine evaluations and poses; `true` stops the run.
    pub cancel: &'a (dyn Fn() -> bool + Sync),
    /// Called with counted progress.
    pub on_progress: &'a (dyn Fn(ExploreProgress) + Sync),
    /// Called when stage 1 ended: the weakness rows and the base tile can show.
    pub on_base: &'a (dyn Fn(&SenseResult) + Sync),
}

/// A hook that never cancels.
const fn never_cancelled() -> bool {
    false
}

/// A progress hook that ignores its argument.
const fn ignore_progress(_progress: ExploreProgress) {}

/// A base hook that ignores its argument.
const fn ignore_base(_base: &SenseResult) {}

/// The cancel hook of [`ExploreHooks::none`].
const NEVER: &(dyn Fn() -> bool + Sync) = &never_cancelled;

/// The progress hook of [`ExploreHooks::none`].
const NO_PROGRESS: &(dyn Fn(ExploreProgress) + Sync) = &ignore_progress;

/// The base hook of [`ExploreHooks::none`].
const NO_BASE: &(dyn Fn(&SenseResult) + Sync) = &ignore_base;

impl ExploreHooks<'static> {
    /// Hooks that never cancel and report nowhere, for the CLI and tests.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            cancel: NEVER,
            on_progress: NO_PROGRESS,
            on_base: NO_BASE,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The run result
// ---------------------------------------------------------------------------------------------

/// The identity of a path within one result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PathId(pub u32);

/// A figure a path is guarded on (blueprint 4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cost {
    /// The figure.
    pub figure: GuardedFigure,
    /// How much worse it got, in the figure's own unit, before the free band.
    pub worsening: f32,
    /// The cost in utility units: the worsening past the free band over the figure's scale.
    pub cost: f32,
}

/// One structural move of a path and the design it led to.
#[derive(Debug, Clone, PartialEq)]
pub struct PathStep {
    /// The family of the move.
    pub family: MoveFamily,
    /// What the move did.
    pub params: MoveParams,
    /// The design after this step.
    pub design: Design,
    /// The path utility of the design against the run's base.
    pub utility: f32,
    /// Whether `utility` comes from a full score (else from screening).
    pub full_figures: bool,
    /// The figures of the design, when it was scored in full.
    pub figures: Option<PathFigures>,
}

/// One continuation a run found (blueprint 7.2).
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    /// The id within the result.
    pub id: PathId,
    /// The path this one was explored from, when the run started from a path.
    pub parent: Option<PathId>,
    /// The family of the last move.
    pub family: MoveFamily,
    /// What the last move did.
    pub params: MoveParams,
    /// Every move from the first run's base to this path, the last one included.
    pub chain: Vec<MoveParams>,
    /// One entry per move of THIS run; a one-step path has one.
    ///
    /// `chain` keeps its meaning (every move since the first run's base); `params` and `family`
    /// name the last step.
    pub steps: Vec<PathStep>,
    /// The complete design, applied through a replacement edit.
    pub design: Design,
    /// The weakness the path addresses.
    pub addresses: WeaknessKind,
    /// The figures of the path.
    pub figures: PathFigures,
    /// The figures of the base design of this run.
    pub base_figures: PathFigures,
    /// What the gate found.
    pub gated: Gated,
    /// The path utility (blueprint 4.3).
    pub utility: f32,
    /// What the path costs, figure by figure.
    pub costs: Vec<Cost>,
}

/// The base design of a run as the result shows it.
#[derive(Debug, Clone, PartialEq)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FamilyTried {
    /// The family.
    pub family: MoveFamily,
    /// Why it was not tried, or `None` when it was.
    pub not_tried: Option<NotTried>,
    /// Seeds the family emitted.
    pub seeds: usize,
    /// Seeds that failed the gate, by the kind of failure.
    pub gate_failures: BTreeMap<GateFailureKind, usize>,
    /// Seeds dropped by the cutting-error test (blueprint 5.4, rule 4).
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

/// What a run tried, per family, in the order of [`MoveFamily::ALL`] (blueprint 4.4).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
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

/// Where the final scoring ran: one place per run (blueprint 7.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScoredOn {
    /// On this computer.
    ThisComputer,
    /// On the named render server.
    Worker(String),
}

/// What a run returns (blueprint 7.2).
#[derive(Debug, Clone, PartialEq)]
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

/// The counts of the warnings of one tier that the gate compares (blueprint 3.3, step 6 and 8).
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
