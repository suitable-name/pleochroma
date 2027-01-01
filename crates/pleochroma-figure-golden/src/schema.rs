//! The form of the record and the rules a record must satisfy by itself.

use serde::{Deserialize, Serialize};

/// The version of the record's form.
pub const FORMAT: u32 = 1;
/// The figure model the record is measured with.
pub const MODEL: u32 = 2;

/// The azimuths, in degrees, of the four tilt axes.
pub const AZIMUTHS_DEG: [f32; 4] = [0.0, 45.0, 90.0, 135.0];
/// The tilts, in degrees from table-up, read on every axis. Table-up itself is in the figures.
pub const TILTS_DEG: [f32; 12] = [
    -60.0, -45.0, -30.0, -20.0, -10.0, -5.0, 5.0, 10.0, 20.0, 30.0, 45.0, 60.0,
];
/// The ids of the six stones of the record.
pub const CASE_IDS: [&str; 6] = [
    "plate",
    "roof",
    "pentalume_sapphire",
    "peridot_trefoil",
    "emerald_estuary",
    "round_brilliant_zircon",
];
/// The names of the five zones, in the order of a cell's shares.
pub const ZONES: [&str; 5] = ["red_pct", "green_pct", "blue_pct", "leak_pct", "lost_pct"];

/// How a figure is compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A sum of light over all leaves, in points: 0.05 points.
    Energy,
    /// A share of the cells, in percent: two cells.
    Area,
    /// Contrast, Fire, Scintillation and the rock difference: 0.5.
    Score,
    /// Doubling, in arc-minutes: 0.1.
    Arcmin,
}

impl Kind {
    /// The unit the record states for a figure of this kind.
    #[must_use]
    pub const fn unit(self) -> &'static str {
        match self {
            Self::Energy => "points of light",
            Self::Area => "percent of cells",
            Self::Score => "score",
            Self::Arcmin => "arc-minutes",
        }
    }

    /// The largest difference a figure of this kind may show on a view of `samples` cells.
    #[must_use]
    pub fn limit(self, samples: u32) -> f64 {
        match self {
            Self::Energy => 0.05,
            Self::Area => two_cells(samples),
            Self::Score => 0.5,
            Self::Arcmin => 0.1,
        }
    }
}

/// Two cells of a view of `samples` cells, in percent.
#[must_use]
pub fn two_cells(samples: u32) -> f64 {
    200.0 / f64::from(samples.max(1))
}

/// Every figure of the table-up view, in the order the record holds them.
pub const FIGURES: [(&str, Kind); 34] = [
    ("brilliance_pct", Kind::Energy),
    ("glare_pct", Kind::Energy),
    ("brightness_pct", Kind::Energy),
    ("head_shadow_pct", Kind::Energy),
    ("unresolved_pct", Kind::Energy),
    ("budget.brilliance_pct", Kind::Energy),
    ("budget.glare_pct", Kind::Energy),
    ("budget.head_shadow_pct", Kind::Energy),
    ("budget.leak_pct", Kind::Energy),
    ("budget.dark_sky_pct", Kind::Energy),
    ("budget.unresolved_pct", Kind::Energy),
    ("ladder.brilliance.0", Kind::Energy),
    ("ladder.brilliance.1", Kind::Energy),
    ("ladder.brilliance.2", Kind::Energy),
    ("ladder.brilliance.3", Kind::Energy),
    ("ladder.brilliance.4", Kind::Energy),
    ("ladder.glare.0", Kind::Energy),
    ("ladder.glare.1", Kind::Energy),
    ("ladder.glare.2", Kind::Energy),
    ("ladder.glare.3", Kind::Energy),
    ("ladder.glare.4", Kind::Energy),
    ("ladder.sky_brightness.0", Kind::Energy),
    ("ladder.sky_brightness.1", Kind::Energy),
    ("ladder.sky_brightness.2", Kind::Energy),
    ("fire_unpaired_pct", Kind::Energy),
    ("windowing_pct", Kind::Area),
    ("extinction_pct", Kind::Area),
    ("lit_pct", Kind::Area),
    ("extinct_by_head_pct", Kind::Area),
    ("contrast", Kind::Score),
    ("fire_index", Kind::Score),
    ("scintillation_pct", Kind::Score),
    ("rock_difference", Kind::Score),
    ("doubling_arcmin", Kind::Arcmin),
];

/// The whole record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Golden {
    /// The version of this form.
    pub format: u32,
    /// The figure model the values were measured with.
    pub model: u32,
    /// The target triple the values were measured on.
    pub target: String,
    /// Cells a side of every view.
    pub grid: u16,
    /// The six stones.
    pub designs: Vec<Design>,
}

/// One stone and what was read from it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Design {
    /// What is measured.
    pub inputs: Inputs,
    /// What was read.
    pub reading: Reading,
}

/// What a measurement needs, and nothing a driver has to look up elsewhere.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Inputs {
    /// The stone's id.
    pub id: String,
    /// Where its planes come from and why it is in the record.
    pub source: String,
    /// What it is made of.
    pub material: Material,
    /// Whether Doubling must be above zero.
    pub birefringent: bool,
    /// The facet planes as `[nx, ny, nz, d]` of `n . x + d <= 0`, in the digits that read
    /// back bit for bit.
    pub planes: Vec<[f32; 4]>,
}

/// A material by its name, or a colorless material of one index.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Material {
    /// The built-in material's name, or the name of the colorless one.
    pub name: String,
    /// The refractive index of a colorless material; `None` for a built-in one.
    pub index: Option<f32>,
    /// The optic axis in the stone's frame.
    pub c_axis: [f32; 3],
}

/// What one stone gave.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    /// The cells of the table-up view on the stone (M).
    pub on_stone: u32,
    /// Those the figures are a mean of.
    pub samples: u32,
    /// The figures of [`FIGURES`].
    pub figures: Vec<Figure>,
    /// The zone shares of the view, in the order of [`ZONES`], in percent.
    pub zone_shares: [f32; 5],
    /// What each cell adds to the zones, row by row; `None` off the stone.
    pub cells: Vec<Option<[f32; 5]>>,
    /// The tilt points, axis by axis of [`AZIMUTHS_DEG`], each in the order of [`TILTS_DEG`].
    pub tilt: Vec<TiltPoint>,
}

/// One figure.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Figure {
    /// Its name in [`FIGURES`].
    pub name: String,
    /// Its unit.
    pub unit: String,
    /// Its value.
    pub value: f32,
}

/// One pose of the tilt sweep.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TiltPoint {
    /// The azimuth of the axis in degrees.
    pub azimuth_deg: f32,
    /// The tilt from table-up in degrees.
    pub tilt_deg: f32,
    /// The cells of the pose on the stone (M).
    pub on_stone: u32,
    /// Those the figures are a mean of.
    pub samples: u32,
    /// Brilliance in points.
    pub brilliance_pct: f32,
    /// Windowing in percent of cells.
    pub windowing_pct: f32,
    /// Extinction in percent of cells.
    pub extinction_pct: f32,
}

/// The share of the zone `zone` that the cells of `reading` add up to, in percent.
#[must_use]
pub fn share_of_cells(reading: &Reading, zone: usize) -> f64 {
    let sum: f64 = reading
        .cells
        .iter()
        .flatten()
        .map(|cell| f64::from(cell[zone]))
        .sum();
    100.0 * sum / f64::from(reading.samples.max(1))
}

/// What is wrong with `golden` by itself, each sentence with `label`, the stone and the field.
/// Empty when nothing is.
#[must_use]
pub fn validate(label: &str, golden: &Golden) -> Vec<String> {
    let mut problems = Vec::new();
    if golden.format != FORMAT {
        problems.push(format!(
            "{label}: format is {}, expected {FORMAT}",
            golden.format
        ));
    }
    if golden.model != MODEL {
        problems.push(format!(
            "{label}: model is {}, expected {MODEL}",
            golden.model
        ));
    }
    if golden.designs.is_empty() {
        problems.push(format!("{label}: designs: none"));
    }
    let cells = usize::from(golden.grid) * usize::from(golden.grid);
    for (at, design) in golden.designs.iter().enumerate() {
        let id = design.inputs.id.as_str();
        if golden.designs[..at]
            .iter()
            .any(|other| other.inputs.id == id)
        {
            problems.push(format!("{label}: {id}: duplicate id"));
        }
        validate_design(&format!("{label} {id}"), design, cells, &mut problems);
    }
    problems
}

/// What is wrong with a record as the golden of the six stones.
#[must_use]
pub fn require_cases(golden: &Golden) -> Vec<String> {
    let mut problems: Vec<String> = CASE_IDS
        .iter()
        .filter(|id| !golden.designs.iter().any(|d| d.inputs.id == **id))
        .map(|id| format!("golden: {id}: missing"))
        .collect();
    if golden.designs.len() != CASE_IDS.len() {
        problems.push(format!(
            "golden: designs: {} stones, expected {}",
            golden.designs.len(),
            CASE_IDS.len()
        ));
    }
    let zircon = golden
        .designs
        .iter()
        .find(|d| d.inputs.id == "round_brilliant_zircon");
    if zircon.is_some_and(|d| !d.inputs.birefringent) {
        problems.push("golden: round_brilliant_zircon: birefringent is off".to_owned());
    }
    problems
}

/// The rules of one stone's inputs and reading; `cells` is the number of cells of a view.
fn validate_design(who: &str, design: &Design, cells: usize, problems: &mut Vec<String>) {
    let Design { inputs, reading } = design;
    if inputs.planes.is_empty() || !inputs.planes.iter().flatten().all(|v| v.is_finite()) {
        problems.push(format!("{who}: planes: empty or not finite"));
    }
    if reading.on_stone == 0 {
        problems.push(format!("{who}: on_stone: empty mask"));
    }
    if reading.samples != reading.on_stone {
        problems.push(format!(
            "{who}: samples: {} of {} cells on the stone",
            reading.samples, reading.on_stone
        ));
    }
    if reading.cells.len() != cells {
        problems.push(format!(
            "{who}: cells: {} cells, expected {cells}",
            reading.cells.len()
        ));
    }
    let masked = reading.cells.iter().flatten().count();
    if usize::try_from(reading.on_stone).ok() != Some(masked) {
        problems.push(format!(
            "{who}: on_stone: {} but the mask has {masked} cells",
            reading.on_stone
        ));
    }
    if !reading
        .cells
        .iter()
        .flatten()
        .flatten()
        .all(|v| v.is_finite())
    {
        problems.push(format!("{who}: cells: a zone share is not finite"));
    }
    validate_figures(who, design, problems);
    validate_zones(who, reading, problems);
    validate_tilt(who, reading, problems);
}

/// The figures are exactly those of [`FIGURES`], finite and in their units.
fn validate_figures(who: &str, design: &Design, problems: &mut Vec<String>) {
    let figures = &design.reading.figures;
    for (name, kind) in FIGURES {
        match figures
            .iter()
            .filter(|f| f.name == name)
            .collect::<Vec<_>>()[..]
        {
            [figure] => {
                if !figure.value.is_finite() {
                    problems.push(format!("{who}: {name}: not finite"));
                }
                if figure.unit != kind.unit() {
                    problems.push(format!("{who}: {name}: unit {:?}", figure.unit));
                }
            }
            [] => problems.push(format!("{who}: {name}: missing")),
            _ => problems.push(format!("{who}: {name}: listed twice")),
        }
    }
    for figure in figures {
        if !FIGURES.iter().any(|(name, _)| *name == figure.name) {
            problems.push(format!("{who}: {}: unknown figure", figure.name));
        }
    }
    let doubles = figures
        .iter()
        .any(|f| f.name == "doubling_arcmin" && f.value > 0.0);
    if design.inputs.birefringent && !doubles {
        problems.push(format!("{who}: doubling_arcmin: not above zero"));
    }
}

/// The stored zone shares are those its cells add up to.
fn validate_zones(who: &str, reading: &Reading, problems: &mut Vec<String>) {
    for (zone, name) in ZONES.iter().enumerate() {
        let stored = f64::from(reading.zone_shares[zone]);
        if !stored.is_finite() {
            problems.push(format!("{who}: zones.{name}: not finite"));
        } else if (stored - share_of_cells(reading, zone)).abs() > 0.01 {
            problems.push(format!("{who}: zones.{name}: not the sum of its cells"));
        }
    }
}

/// The tilt points are the 48 of the axes and tilts, in order, with cells and finite values.
fn validate_tilt(who: &str, reading: &Reading, problems: &mut Vec<String>) {
    let expected = AZIMUTHS_DEG
        .iter()
        .flat_map(|&azimuth| TILTS_DEG.iter().map(move |&tilt| (azimuth, tilt)));
    let count = AZIMUTHS_DEG.len() * TILTS_DEG.len();
    if reading.tilt.len() != count {
        problems.push(format!(
            "{who}: tilt: {} points, expected {count}",
            reading.tilt.len()
        ));
    }
    for (at, (point, (azimuth, tilt))) in reading.tilt.iter().zip(expected).enumerate() {
        if (point.azimuth_deg, point.tilt_deg) != (azimuth, tilt) {
            problems.push(format!(
                "{who}: tilt[{at}]: is ({}, {}), expected ({azimuth}, {tilt})",
                point.azimuth_deg, point.tilt_deg
            ));
        }
        if point.on_stone == 0 || point.samples != point.on_stone {
            problems.push(format!(
                "{who}: tilt[{at}]: on_stone: empty mask or unread cells"
            ));
        }
        let values = [
            point.brilliance_pct,
            point.windowing_pct,
            point.extinction_pct,
        ];
        if !values.iter().all(|v| v.is_finite()) {
            problems.push(format!("{who}: tilt[{at}]: not finite"));
        }
    }
}
