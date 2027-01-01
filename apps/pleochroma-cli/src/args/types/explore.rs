//! The commands that change or search designs: `optimize`, `explore`, `retarget`, `sweep`,
//! `snap-meets`, `export` and `census`.

use super::{MaterialArg, ReportFormat};
use pleochroma_cut_core::{
    ObjectivePreset, ShareView,
    explore::{BudgetPreset, ExploreOptions},
};
use pleochroma_editor::retarget::CrownShift;
use pleochroma_formats::native::design::DESIGN_EXTENSION;
use std::path::PathBuf;

/// Which algorithm `retarget` runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The Shift (the dialog's default): the pavilion moves only as far as safety asks.
    Shift,
    /// The shift, then a search around it.
    Optimize,
}

/// What `export` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    /// `GemCAD` cutting instructions, the file the editor's Export writes: CRLF line ends
    /// (the library-entry footnote the desktop adds is left out).
    Asc,
    /// A self-contained `.psdd` design file.
    Psdd,
    /// A Gem Cut Studio file, with the design's frosted tiers and facets.
    Gcs,
    /// The cutting sheet as a web page.
    Html,
    /// The cutting sheet as a PDF (the official template, US Letter).
    Pdf,
}

impl ExportFormat {
    /// The format a file name's extension names, if it names one.
    #[must_use]
    pub fn from_file_name(name: &str) -> Option<Self> {
        let lower = name.to_ascii_lowercase();
        let extension = lower.rsplit_once('.').map(|(_, extension)| extension)?;
        match extension {
            "asc" => Some(Self::Asc),
            DESIGN_EXTENSION => Some(Self::Psdd),
            "gcs" => Some(Self::Gcs),
            "html" | "htm" => Some(Self::Html),
            "pdf" => Some(Self::Pdf),
            _ => None,
        }
    }

    /// The extension of the file this format is written as (without the dot).
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Asc => "asc",
            Self::Psdd => DESIGN_EXTENSION,
            Self::Gcs => "gcs",
            Self::Html => "html",
            Self::Pdf => "pdf",
        }
    }
}

/// `optimize`.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the flags are independent command-line switches of a public argument type"
)]
pub struct OptimizeArgs {
    /// The design file.
    pub design: PathBuf,
    /// What the search favours.
    pub preset: ObjectivePreset,
    /// Evaluations of the coordinate stage.
    pub budget: usize,
    /// How many starting arrangements the search tries, 1 to 32.
    pub starts: usize,
    /// The search seed.
    pub seed: u64,
    /// Turn pinned (scale-reference) tiers about their girdle edges too.
    pub vary_anchored: bool,
    /// How many ranked candidates to keep.
    pub candidates: usize,
    /// Keep the design's look: fine-tune angles only (`--keep-look`).
    pub keep_look: bool,
    /// How much of itself a facet's share may change (`--share-tolerance`); the default when
    /// absent. Needs `keep_look`.
    pub share_tolerance: Option<f64>,
    /// The absolute allowance on a share, as a fraction of its zone (`--share-floor`); the
    /// default when absent. Needs `keep_look`.
    pub share_floor: Option<f64>,
    /// The view the shares are measured in (`--share-view`); the default when absent. Needs
    /// `keep_look`.
    pub share_view: Option<ShareView>,
    /// Search over coordinated row moves first (`--row-search`). Needs `keep_look`.
    pub row_search: bool,
    /// The part of the budget the row search may spend (`--row-share`), which also turns the
    /// row search on; the default share when absent. Needs `keep_look`.
    pub row_share: Option<f64>,
    /// Print JSON instead of text.
    pub json: bool,
    /// Save the best candidate here as a `.psdd` file.
    pub out: Option<PathBuf>,
    /// A design library, for its custom materials.
    pub db: Option<PathBuf>,
}

/// `explore`.
#[derive(Debug, Clone, PartialEq)]
pub struct ExploreArgs {
    /// The design file.
    pub design: PathBuf,
    /// Score in this material instead of the design's own.
    pub material: Option<MaterialArg>,
    /// The run size.
    pub budget: BudgetPreset,
    /// The most moves of one path, 1 to 5 (`--steps`); the run size's own when absent.
    pub steps: Option<usize>,
    /// The range the tilt is rated over, in degrees from table up: 30 or 90 (`--rate-tilt`).
    pub rate_tilt_deg: u16,
    /// The most paths to return, 1 to 10.
    pub paths: usize,
    /// The run seed.
    pub seed: u64,
    /// What the run may do: the switches, the block and the move types (`--moves`).
    pub options: ExploreOptions,
    /// How to print.
    pub format: ReportFormat,
    /// Write the report here instead of printing it.
    pub out: Option<PathBuf>,
    /// Write every path as a `.psdd` file into this folder (`--write-designs`).
    pub write_designs: Option<PathBuf>,
    /// Print no progress lines to standard error.
    pub quiet: bool,
    /// A design library, for its custom materials.
    pub db: Option<PathBuf>,
}

/// `retarget`.
#[derive(Debug, Clone, PartialEq)]
pub struct RetargetArgs {
    /// The design file.
    pub design: PathBuf,
    /// The material to retarget for.
    pub target: MaterialArg,
    /// Shift alone, or shift and search.
    pub mode: Mode,
    /// How far the crown follows the pavilion's shift.
    pub crown: CrownShift,
    /// What the search favours (`--mode optimize`).
    pub preset: ObjectivePreset,
    /// Degrees either side of each angle the search may move; the dialog's default when absent.
    pub range_deg: Option<f64>,
    /// Evaluations of the search; the dialog's default when absent.
    pub budget: Option<usize>,
    /// The search seed.
    pub seed: u64,
    /// Keep the design's look: search only stones that keep it, and penalise options that
    /// drift from the design's table size and crown-to-pavilion ratio (`--mode optimize`;
    /// `--no-keep-look` turns both off).
    pub keep_look: bool,
    /// Let the girdle band grow up to 5 % and then 10 % thicker, never thinner, when the new
    /// angles would pinch it at its corners (`--girdle-allowance`). Off unless asked for, unlike
    /// the dialog's "Allow a Thicker Girdle (up to +10 %)", which is on by default.
    pub girdle_allowance: bool,
    /// Print JSON instead of text.
    pub json: bool,
    /// Save the retargeted design here as a `.psdd` file.
    pub out: Option<PathBuf>,
    /// A design library, for its custom materials.
    pub db: Option<PathBuf>,
}

/// `sweep`.
#[derive(Debug, Clone, PartialEq)]
pub struct SweepArgs {
    /// The design file.
    pub design: PathBuf,
    /// The tier to sweep: its name, or `#N` for the Nth row.
    pub tier: String,
    /// One end of the range, in degrees from flat (a sign in front is ignored: the side of
    /// the girdle comes from the tier).
    pub from_deg: f64,
    /// The other end.
    pub to_deg: f64,
    /// The distance between angles.
    pub step_deg: f64,
    /// Also average the tilt performance of every row. One full sweep took about 29.5 s on the
    /// 16-thread Linux reference system. A row traced on one thread takes longer.
    pub tilt: bool,
    /// Write the rows here as CSV.
    pub csv: Option<PathBuf>,
    /// Print JSON instead of text.
    pub json: bool,
    /// Score in this material instead of the design's own.
    pub material: Option<MaterialArg>,
    /// A design library, for its custom materials.
    pub db: Option<PathBuf>,
}

/// How far `snap-meets` may move the depth of one tier.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SnapLimit {
    /// `--max-move-fraction F`: a share of the finished stone's size (its largest extent).
    /// Without either flag it is `pleochroma_cut_core::DEFAULT_SNAP_MAX_MOVE_FRACTION`.
    Fraction(f64),
    /// `--max-move MM`: millimeters, which only a design with a girdle width can turn into
    /// its own units (the command refuses it otherwise).
    Millimeters(f64),
}

/// `snap-meets`.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapMeetsArgs {
    /// The design file.
    pub design: PathBuf,
    /// How far one tier may move.
    pub limit: SnapLimit,
    /// Report what would move and write nothing, even with `out`.
    pub dry_run: bool,
    /// Save the snapped design here as a `.psdd` file. Always given unless `dry_run`.
    pub out: Option<PathBuf>,
    /// A design library, for its custom materials.
    pub db: Option<PathBuf>,
}

/// `export`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportArgs {
    /// The design file.
    pub design: PathBuf,
    /// What to write.
    pub format: ExportFormat,
    /// Where to write it.
    pub out: PathBuf,
    /// A design library, for its custom materials.
    pub db: Option<PathBuf>,
    /// The date the html or pdf cutting sheet prints beside the author (`October 2026`); `None`
    /// prints no date, which keeps the output the same every time.
    pub date: Option<String>,
}

/// The built-in designs a `census` measures.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CensusBuiltins {
    /// The nine built-in templates.
    pub templates: bool,
    /// The built-in fixtures (the concave fixture and the 1.72 brilliant).
    pub fixtures: bool,
}

/// How a `census` writes its report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CensusOutput {
    /// Add the timing columns (they differ from run to run).
    pub timings: bool,
    /// JSON instead of CSV.
    pub json: bool,
}

/// `census`: the read-only measurement of the meet-preservation gate over many designs.
#[derive(Debug, Clone, PartialEq)]
pub struct CensusArgs {
    /// Design files to measure, in the order given.
    pub files: Vec<PathBuf>,
    /// The built-in templates and fixtures to include.
    pub builtins: CensusBuiltins,
    /// The design library to read (opened read-only).
    pub db: Option<PathBuf>,
    /// Every design of the library.
    pub all: bool,
    /// These library entry ids only.
    pub ids: Vec<i64>,
    /// At most this many library designs (after `offset`).
    pub limit: Option<usize>,
    /// Library designs skipped first.
    pub offset: usize,
    /// The materials every design is retargeted to.
    pub targets: Vec<MaterialArg>,
    /// The algorithms run for each design and target, shift before optimize.
    pub modes: Vec<Mode>,
    /// How far the crown follows the pavilion's shift.
    pub crown: CrownShift,
    /// Evaluations of the search of the optimize mode.
    pub budget: usize,
    /// An experiment of the shift mode: identify meets at this many millionths of the stone
    /// instead of the product's 300.
    pub identify_ppm: Option<f64>,
    /// An experiment: move the pavilion by this part of the whole change of the critical angle
    /// (more than 0, at most 1) instead of the part the Shift's rule gives. A search then
    /// starts from that stone.
    pub shift_part: Option<f64>,
    /// The report format and its optional timing columns.
    pub output: CensusOutput,
    /// Write the report here instead of printing it.
    pub out: Option<PathBuf>,
    /// Write the retargeted `.psdd` of every Valid row into this folder.
    pub out_dir: Option<PathBuf>,
}
