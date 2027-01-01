//! The commands that report on a design or a material: `info`, `materials`, `sapphire`, `solve`,
//! `metrics` and `validate`.

use super::{MaterialArg, ReportFormat};
use crate::args::sky::SkyOptions;
use pleochroma::optics::LightingPreset;
use std::path::PathBuf;

/// `info`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfoArgs {
    /// The design file.
    pub design: PathBuf,
    /// Print JSON instead of text.
    pub json: bool,
    /// Write the report here instead of printing it.
    pub out: Option<PathBuf>,
    /// A design library, for its custom materials.
    pub db: Option<PathBuf>,
}

/// The column `materials --sort` orders the table by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaterialColumn {
    /// The material's name.
    Name,
    /// The crystal system.
    CrystalSystem,
    /// The optic character.
    OpticCharacter,
    /// The refractive index (`n_D`).
    Ri,
    /// The birefringence.
    Birefringence,
    /// The dispersion, in the scale `--dispersion` names.
    Dispersion,
    /// The specific gravity.
    SpecificGravity,
    /// The Mohs hardness (the low end first).
    Hardness,
    /// The toughness.
    Toughness,
    /// The cleavage, best quality first.
    Cleavage,
}

/// The materials `materials --filter` keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaterialFilter {
    /// Every material.
    All,
    /// Natural gem materials.
    Natural,
    /// Laboratory-grown materials.
    Synthetic,
    /// The glasses and the glass-ceramic.
    Glass,
    /// The custom materials of the `--db` library.
    Custom,
}

/// The dispersion figure `materials` prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaterialScale {
    /// n(430.8 nm) - n(686.7 nm), the figure gem references print.
    Bg,
    /// n(486.1 nm) - n(656.3 nm), the optical figure the Material Editor takes.
    Fc,
}

/// A table of the manual that `materials --markdown` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkdownTable {
    /// The render-materials table of Appendix C: optical character, `n_D`, birefringence,
    /// dispersion (B-G) and the Abbe number.
    Optics,
    /// The gem data table of Appendix C: Mohs, toughness, cleavage, parting, fracture, SG.
    GemData,
    /// The built-in material list of the materials chapter: `n_D`, birefringence, optical
    /// character, SG and hardness.
    BuiltIn,
    /// The source list of Appendix C: every source the gem data cites, with its address, and
    /// the notes where sources differ.
    Sources,
}

/// How `materials` prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaterialsFormat {
    /// Aligned text for a person.
    Text,
    /// JSON with sorted keys, full citations and addresses.
    Json,
    /// One header line and one row per material.
    Csv,
    /// A table of the manual as Markdown.
    Markdown(MarkdownTable),
}

/// `materials`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialsArgs {
    /// The one material to describe; the table of every material when absent.
    pub name: Option<String>,
    /// How to print.
    pub format: MaterialsFormat,
    /// The column to order the table by; the catalogue order when absent.
    pub sort: Option<MaterialColumn>,
    /// Order the table from the largest to the smallest value.
    pub descending: bool,
    /// Which materials the table lists.
    pub filter: MaterialFilter,
    /// Which dispersion figure the table and the CSV show.
    pub scale: MaterialScale,
    /// With a name: list the absorption bands of every ray too.
    pub bands: bool,
    /// With a name: write the refractive index of every direction against wavelength here, as CSV.
    pub curves: Option<PathBuf>,
    /// Write the report here instead of printing it.
    pub out: Option<PathBuf>,
    /// A design library, for its custom materials.
    pub db: Option<PathBuf>,
}

/// An anneal that sets the conditions of a grown sapphire again (`--anneal`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anneal {
    /// The reducing anneal.
    Reducing,
    /// The oxidizing anneal.
    Oxidizing,
    /// Beryllium diffusion.
    Beryllium,
}

impl Anneal {
    /// The id of the corundum treatment this anneal stands for.
    #[must_use]
    pub const fn treatment_id(self) -> &'static str {
        match self {
            Self::Reducing => "reducing_anneal",
            Self::Oxidizing => "oxidizing_anneal",
            Self::Beryllium => "beryllium_diffusion",
        }
    }

    /// The word `--anneal` takes for it.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Reducing => "reducing",
            Self::Oxidizing => "oxidizing",
            Self::Beryllium => "beryllium",
        }
    }
}

/// `sapphire`: the growth chemistry of a lab-grown sapphire.
#[derive(Debug, Clone, PartialEq)]
pub struct SapphireArgs {
    /// The dopants and co-dopants: element symbol and amount in ppma of all atoms, in the order
    /// given, each element once.
    pub dopants: Vec<(String, f64)>,
    /// The growth atmosphere.
    pub atmosphere: pleochroma::optics::chromophore::Atmosphere,
    /// The growth method.
    pub growth: pleochroma::optics::chromophore::Growth,
    /// A Fermi level fixed by the user, in eV above the valence band; the dopants set it when
    /// absent.
    pub fermi_ev: Option<f64>,
    /// The anneals after growth, each once, in the order given.
    pub anneals: Vec<Anneal>,
    /// The reference path through the stone, in millimeters.
    pub path_mm: f32,
    /// Print JSON instead of text.
    pub json: bool,
}

/// `solve`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SolveArgs {
    /// The design file.
    pub design: PathBuf,
    /// Print JSON instead of text.
    pub json: bool,
    /// Save the design here as a `.psdd` file.
    pub out: Option<PathBuf>,
    /// A design library, for its custom materials.
    pub db: Option<PathBuf>,
}

/// `metrics`.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the flags are independent command-line switches of a public argument type"
)]
pub struct MetricsArgs {
    /// The design file.
    pub design: PathBuf,
    /// Score in this material instead of the design's own.
    pub material: Option<MaterialArg>,
    /// Also average the tilt performance over the four tilt axes, and report the tilt to window.
    /// One full sweep took about 29.5 s on the 16-thread Linux reference system.
    pub tilt: bool,
    /// The range of the tilt averages in degrees each way from table up (`--tilt-range`): 15,
    /// 20, 30, 45, 60 or 90. `None` without the flag, which is every tilt to 90 degrees and
    /// leaves the range unnamed in the JSON and the CSV. Only with `tilt`.
    pub tilt_range_deg: Option<u8>,
    /// Also print the lightness of every cell of the face-up grid that Contrast is computed
    /// from (the text report only).
    pub aset_grid: bool,
    /// Also trace the range of refractive indices the stone works in (`--ri-range`): the grid
    /// table and both bounds. With `--csv` the report is that table instead of the figures row.
    pub ri_range: bool,
    /// Also report the pattern figures by region (`--pattern`), the dark pocket and the
    /// windowing at small tilts, for the calibration sessions.
    pub pattern: bool,
    /// The sky and head of `--sky`, `--head` and `--hard-head`, whose figures the report adds;
    /// `None` without any of them.
    pub sky: Option<SkyOptions>,
    /// Also report how far each figure moves on the grid shifted by half a cell
    /// (`--precision`).
    pub precision: bool,
    /// How to print.
    pub format: ReportFormat,
    /// The light of the block "In this light"; no rated figure follows it.
    pub lighting: LightingPreset,
    /// Write the report here instead of printing it.
    pub out: Option<PathBuf>,
    /// A design library, for its custom materials.
    pub db: Option<PathBuf>,
}

/// `validate`.
#[derive(Debug, Clone, PartialEq)]
pub struct ValidateArgs {
    /// The design file.
    pub design: PathBuf,
    /// Print JSON instead of text.
    pub json: bool,
    /// Judge the optics in this material instead of the design's own.
    pub material: Option<MaterialArg>,
    /// Write the report here instead of printing it.
    pub out: Option<PathBuf>,
    /// A design library, for its custom materials.
    pub db: Option<PathBuf>,
}
