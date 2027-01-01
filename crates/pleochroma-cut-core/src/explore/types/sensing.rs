//! What sensing finds: the weaknesses, the material facts and the figures the detectors read.

use crate::{
    design::{CutMeets, girdle_level::GirdleLevel},
    manufacturability::ManufacturabilityWarning,
    yield_metrics::YieldReport,
};
use pleochroma::{
    color::metrics::{
        AsetAreaShares, GemOpticalMetrics, PatternFigures, TiltMeans, TiltWindow,
    },
    optics::materials::{GemMaterial, OpticalCharacter},
};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------------------------
// Sensing
// ---------------------------------------------------------------------------------------------

/// The twelve detectors S1 to S12, in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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

    /// The short id that the command line takes and prints: "S1" to "S12".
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
            absorbs: material.absorbs(),
        }
    }
}

/// The table-up figures of one stone: [`GemOpticalMetrics`] as plain, comparable data.
///
/// `GemOpticalMetrics` has no `PartialEq`, and a path must compare equal run to run, so the figures
/// a path keeps are copied into this.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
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
    /// Whether fire and scintillation were computed (a core pass has neutral values for them,
    /// and a stone with no geometry has placeholders for every figure).
    pub fire_and_scintillation_measured: bool,
    /// `true` when the figures come from a trace; `false` for the placeholders of a stone with
    /// no geometry. A filter, gate or score skips a result with this `false`.
    pub measured: bool,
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
            // A stone with no geometry carries placeholder figures: none of them counts as
            // traced, which the flag below states for fire and scintillation.
            fire_and_scintillation_measured: metrics.measured
                && metrics.fire_and_scintillation_measured,
            measured: metrics.measured,
        }
    }
}

/// The shape and cutting figures of a solved stone.
///
/// Everything the gate can read from one solid mesh, so a candidate costs no second solid. The two
/// yield figures stay `None` until [`Self::with_yield`] fills them from a [`YieldReport`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShapeFigures {
    /// Finished volume over preform volume.
    pub volumetric_yield: Option<f64>,
    /// The estimated weight in carat, when a girdle width is set.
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
    /// The side of a square of the smallest facet's area, in millimetres, when a girdle width is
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

/// Every figure one path or the base design is rated by.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PathFigures {
    /// The table-up pose, full pass.
    pub table_up: TableUpFigures,
    /// The pattern figures of the reported grid (64).
    pub pattern: PatternFigures,
    /// The pattern figures of the grid shifted by half a cell.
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

/// Everything the detectors read.
///
/// The pattern stack itself is not kept: its one figure that needs the whole stack, the dark pocket,
/// is in [`PathFigures::dark_pocket_pct`]. So the detectors run on a stored path as well as on a
/// fresh sensing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SenseResult {
    /// What the detectors read.
    pub inputs: SenseInputs,
    /// The weaknesses, most severe first.
    pub weaknesses: Vec<Weakness>,
}
