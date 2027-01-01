//! The parsed command line: one typed argument struct per command, the [`Command`] that holds
//! them and the words the flags take.
//!
//! The argument structs are grouped by command: `metrics` (the reports), `explore` (changing and
//! searching designs), `jobs` (pictures) and `calibrate` (the hidden collection command).

mod calibrate;
mod explore;
mod jobs;
mod metrics;

pub use calibrate::CalibratePrecisionArgs;
pub use explore::{
    CensusArgs, CensusBuiltins, CensusOutput, ExploreArgs, ExportArgs, ExportFormat, Mode,
    OptimizeArgs, RetargetArgs, SnapLimit, SnapMeetsArgs, SweepArgs,
};
#[cfg(feature = "adaptive-sampling")]
pub use jobs::AdaptiveArgs;
pub use jobs::{Exposure, ImageCompareArgs, JobCommandKind, PathCacheArgs, RenderJobArgs};
pub use metrics::{
    Anneal, InfoArgs, MarkdownTable, MaterialColumn, MaterialFilter, MaterialScale, MaterialsArgs,
    MaterialsFormat, MetricsArgs, SapphireArgs, SolveArgs, ValidateArgs,
};

use pleochroma::optics::LightingPreset;
use pleochroma_cut_core::{
    ObjectivePreset,
    explore::{BudgetPreset, MoveFamily},
};
use std::path::{Path, PathBuf};

/// The names `--lighting` takes, and the preset each stands for.
#[cfg(not(feature = "physical-color"))]
pub const LIGHTING_NAMES: [(&str, LightingPreset); 14] = [
    ("daylight", LightingPreset::Daylight),
    ("incandescent", LightingPreset::Incandescent),
    ("ring", LightingPreset::RingLights),
    ("spotlight", LightingPreset::DarkSpotlight),
    ("iso", LightingPreset::IsoHemisphere),
    // An alias of "iso"; `lighting_name` answers "iso" for it.
    ("grading", LightingPreset::IsoHemisphere),
    ("tent", LightingPreset::LightTent),
    ("dome", LightingPreset::DaylightDome),
    ("sun", LightingPreset::DaylightSun),
    ("tray", LightingPreset::WhiteTray),
    ("shop", LightingPreset::ShopLights),
    ("window", LightingPreset::WindowDaylight),
    ("illuminant-a", LightingPreset::IlluminantA),
    ("aset", LightingPreset::Aset),
];

/// The names `--lighting` takes, and the preset each stands for; the `physical-color` build adds
/// the two UV lamps.
#[cfg(feature = "physical-color")]
pub const LIGHTING_NAMES: [(&str, LightingPreset); 16] = [
    ("daylight", LightingPreset::Daylight),
    ("incandescent", LightingPreset::Incandescent),
    ("ring", LightingPreset::RingLights),
    ("spotlight", LightingPreset::DarkSpotlight),
    ("iso", LightingPreset::IsoHemisphere),
    // An alias of "iso"; `lighting_name` answers "iso" for it.
    ("grading", LightingPreset::IsoHemisphere),
    ("tent", LightingPreset::LightTent),
    ("dome", LightingPreset::DaylightDome),
    ("sun", LightingPreset::DaylightSun),
    ("tray", LightingPreset::WhiteTray),
    ("shop", LightingPreset::ShopLights),
    ("window", LightingPreset::WindowDaylight),
    ("illuminant-a", LightingPreset::IlluminantA),
    ("aset", LightingPreset::Aset),
    ("uv365", LightingPreset::UvLamp365),
    ("uv395", LightingPreset::UvLamp395),
];

/// The names `--preset` takes, and the objective each stands for.
pub const PRESET_NAMES: [(&str, ObjectivePreset); 7] = [
    ("balanced", ObjectivePreset::Balanced),
    ("brilliance", ObjectivePreset::Brilliance),
    ("low-windowing", ObjectivePreset::LowWindowing),
    ("low-extinction", ObjectivePreset::LowExtinction),
    ("keep-weight", ObjectivePreset::KeepWeight),
    ("lighten-dark", ObjectivePreset::LightenDark),
    ("intensify-pale", ObjectivePreset::IntensifyPale),
];

/// The word `--lighting` takes for `preset`.
#[must_use]
pub fn lighting_name(preset: LightingPreset) -> &'static str {
    LIGHTING_NAMES
        .iter()
        .find(|(_, known)| *known == preset)
        .map_or("custom", |(name, _)| name)
}

/// The word `--preset` takes for `preset`.
#[must_use]
pub fn preset_name(preset: ObjectivePreset) -> &'static str {
    PRESET_NAMES
        .iter()
        .find(|(_, known)| *known == preset)
        .map_or("custom", |(name, _)| name)
}

/// The words `--moves` takes, and the move family each stands for (M1 to M12,
/// in that order). `M1` to `M12` are taken too.
pub const FAMILY_NAMES: [(&str, MoveFamily); 12] = [
    ("culet", MoveFamily::Culet),
    ("split", MoveFamily::Split),
    ("table", MoveFamily::Table),
    ("star", MoveFamily::Star),
    ("crown", MoveFamily::Crown),
    ("pavilion", MoveFamily::Pavilion),
    ("break", MoveFamily::BreakFacets),
    ("girdle", MoveFamily::Girdle),
    ("merge", MoveFamily::Merge),
    ("remove", MoveFamily::Remove),
    ("pair", MoveFamily::Pair),
    ("turn", MoveFamily::Turn),
];

/// The words `--budget` takes for `explore`, and the run size each stands for.
pub const BUDGET_NAMES: [(&str, BudgetPreset); 3] = [
    ("quick", BudgetPreset::Quick),
    ("standard", BudgetPreset::Standard),
    ("thorough", BudgetPreset::Thorough),
];

/// The word `--moves` takes for `family`.
#[must_use]
pub fn family_word(family: MoveFamily) -> &'static str {
    FAMILY_NAMES
        .iter()
        .find(|(_, known)| *known == family)
        .map_or("custom", |(word, _)| word)
}

/// The word `--budget` takes for `preset`.
#[must_use]
pub fn budget_word(preset: BudgetPreset) -> &'static str {
    BUDGET_NAMES
        .iter()
        .find(|(_, known)| *known == preset)
        .map_or("custom", |(word, _)| word)
}

/// Which help page to print.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    /// The command list.
    Root,
    /// `info`.
    Info,
    /// `materials`.
    Materials,
    /// `solve`.
    Solve,
    /// `metrics`.
    Metrics,
    /// `validate`.
    Validate,
    /// `optimize`.
    Optimize,
    /// `explore`.
    Explore,
    /// `retarget`.
    Retarget,
    /// `sweep`.
    Sweep,
    /// `snap-meets`.
    SnapMeets,
    /// `export`.
    Export,
    /// `census`.
    Census,
    /// `render`.
    Render,
    /// `tilt-video`.
    TiltVideo,
    /// `image-compare`.
    ImageCompare,
    /// `sapphire`.
    Sapphire,
    /// `calibrate-precision`, which the command list leaves out.
    CalibratePrecision,
}

impl Topic {
    /// The topic a command word names; [`Topic::Root`] for anything else.
    #[must_use]
    pub fn of(word: &str) -> Self {
        match word {
            "info" => Self::Info,
            "materials" => Self::Materials,
            "solve" => Self::Solve,
            "metrics" => Self::Metrics,
            "validate" => Self::Validate,
            "optimize" => Self::Optimize,
            "explore" => Self::Explore,
            "retarget" => Self::Retarget,
            "sweep" => Self::Sweep,
            "snap-meets" => Self::SnapMeets,
            "export" => Self::Export,
            "census" => Self::Census,
            "render" => Self::Render,
            "tilt-video" => Self::TiltVideo,
            "image-compare" => Self::ImageCompare,
            "sapphire" => Self::Sapphire,
            "calibrate-precision" => Self::CalibratePrecision,
            _ => Self::Root,
        }
    }
}

/// A material named on the command line.
#[derive(Debug, Clone, PartialEq)]
pub enum MaterialArg {
    /// `--material NAME`: a built-in preset or a custom material of the `--db` library.
    Named(String),
    /// `--ri N`: a bare refractive index, a flat (non-dispersive) material.
    Ri(f64),
}

/// How a report is printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportFormat {
    /// Aligned text for a person.
    Text,
    /// JSON with sorted keys.
    Json,
    /// One header line and one row of values.
    Csv,
}

/// How the reports of several designs are put together on standard output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportStyle {
    /// Text: each report under a `==> FILE <==` line, a blank line between them.
    Text,
    /// JSON: the reports one after the other, each a complete document.
    Json,
    /// CSV: one header line, then the rows of every design.
    Csv,
}

impl ReportStyle {
    /// [`ReportStyle::Json`] when `json`, else [`ReportStyle::Text`].
    #[must_use]
    pub const fn json_or_text(json: bool) -> Self {
        if json { Self::Json } else { Self::Text }
    }
}

/// A command line that names several design files: the command for each one, in the order
/// given. A line with one design is the plain command, never a batch.
#[derive(Debug, Clone, PartialEq)]
pub struct Batch {
    /// The single-design command of every file. None of them is itself a batch.
    pub items: Vec<Command>,
    /// The folder `--out-dir` names (it must exist when the batch runs).
    pub out_dir: Option<PathBuf>,
    /// How the reports are put together.
    pub style: ReportStyle,
}

/// A parsed command line.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Several design files, one command each.
    Batch(Batch),
    /// Print a help page.
    Help(Topic),
    /// Print the version.
    Version,
    /// Print the license of the program and the license of its font.
    Licenses,
    /// `info`.
    Info(InfoArgs),
    /// `materials`.
    Materials(MaterialsArgs),
    /// `solve`.
    Solve(SolveArgs),
    /// `metrics`.
    Metrics(MetricsArgs),
    /// `validate`.
    Validate(ValidateArgs),
    /// `optimize`.
    Optimize(OptimizeArgs),
    /// `explore`.
    Explore(ExploreArgs),
    /// `retarget`.
    Retarget(RetargetArgs),
    /// `sweep`.
    Sweep(SweepArgs),
    /// `snap-meets`.
    SnapMeets(SnapMeetsArgs),
    /// `export`.
    Export(ExportArgs),
    /// `census`.
    Census(CensusArgs),
    /// `render`.
    Render(RenderJobArgs),
    /// `tilt-video`.
    TiltVideo(RenderJobArgs),
    /// `image-compare`.
    ImageCompare(ImageCompareArgs),
    /// `sapphire`.
    Sapphire(SapphireArgs),
    /// `calibrate-precision`.
    CalibratePrecision(CalibratePrecisionArgs),
}

impl Command {
    /// The design file a single-design command works on; `None` for help, the version, the
    /// render commands (they take a job file) and a batch.
    #[must_use]
    pub fn design(&self) -> Option<&Path> {
        match self {
            Self::Info(args) => Some(&args.design),
            Self::Solve(args) => Some(&args.design),
            Self::Metrics(args) => Some(&args.design),
            Self::Validate(args) => Some(&args.design),
            Self::Optimize(args) => Some(&args.design),
            Self::Explore(args) => Some(&args.design),
            Self::Retarget(args) => Some(&args.design),
            Self::Sweep(args) => Some(&args.design),
            Self::SnapMeets(args) => Some(&args.design),
            Self::Export(args) => Some(&args.design),
            Self::Batch(_)
            | Self::Census(_)
            | Self::Help(_)
            | Self::Materials(_)
            | Self::Version
            | Self::Licenses
            | Self::Render(_)
            | Self::TiltVideo(_)
            | Self::ImageCompare(_)
            | Self::Sapphire(_)
            | Self::CalibratePrecision(_) => None,
        }
    }
}
