//! [`SheetLayout`]: the blocks of a printed cutting sheet as plain data, in the order of the
//! official cutting-instructions template -- header, Facet Data, Size Data, Design Data, the
//! four views, comments, then a Pavilion and a Crown section of rows.
//!
//! The HTML sheet ([`super::html`]), the PDF sheet ([`super::pdf`]) and the plain-text sheet
//! ([`SheetLayout::to_text`]) are all written from this one value, so they cannot disagree
//! about a count, a ratio or a row. Building it is pure: no clock, no file, no dialog.

use super::{
    SheetError, SheetMaterials, check_solve,
    details::SheetDetails,
    summary::{CARAT_CAVEAT, StoneSummary},
};
use crate::ri_range::{RiSource, RiStatement, range_text};
use pleochroma::geometry::{
    meet_solver::{Block, SolvedTier, classify_blocks},
    stone_metrics::SolidMetrics,
};
use pleochroma_cut_core::{
    CrystalOrientation, CutSheetRow, CuttingSheet, Design,
    cutting_sheet::{PreparedDrawing, PreparedSheet},
    design::TierRef,
    format_sheet_indices_on_gear, with_typed_note,
};
use std::fmt::Write as _;

/// The physical width behind every tool ratio. The calipers set the scale, while
/// the tool resolver measures across the stone's axes, even on a turned stone.
fn axis_width_mm(metrics: &SolidMetrics, scale: f64) -> Option<f64> {
    let width_mm = metrics.width_axis * scale;
    (width_mm.is_finite() && width_mm > 0.0).then_some(width_mm)
}

/// Cutting Mode has the sheet rows but no layout. Measure once for the whole plan,
/// only when it has a tool and a usable scale anchor. The yield estimate can fall
/// back to the flat stone on a failed carve, which cannot size a tool on the sheet.
pub fn tool_width_mm(design: &Design, solved: &[SolvedTier]) -> Option<f64> {
    let girdle_mm = design.girdle_diameter_mm?;
    if design.concave_tiers.is_empty()
        || design.tiers.is_empty()
        || !girdle_mm.is_finite()
        || girdle_mm <= 0.0
        || !crate::solve_policy::usable_geometry(design, solved)
    {
        return None;
    }
    let metrics = design.measure_from_solved_geom(solved).ok()??;
    let anchor = pleochroma::render_setup::anchor_width_of(&metrics)?;
    let scale = pleochroma_cut_core::yield_metrics::mm_per_unit(girdle_mm, anchor)?;
    axis_width_mm(&metrics, scale)
}

/// The heading a sheet gets when its design has no title.
pub const UNTITLED_HEADING: &str = "Cutting instructions";

/// The code of the table tier (see `Design::tier_codes`).
const TABLE_CODE: &str = "T";

/// How many tiers and facets one block of the stone has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BlockCount {
    /// Tiers in the block.
    pub tiers: usize,
    /// Facets in the block: one per index of a tier, one for a tier with no index list.
    pub facets: usize,
}

/// The "Facet Data" block: facet and tier counts per block, and the totals.
///
/// A tier with an empty index list is one facet, otherwise it is one facet per index. A
/// concave tier counts its placements on its own side. The culet is a pavilion facet. The
/// table is counted apart, so the crown reads `N+1`: its facets plus the table.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FacetData {
    /// Pavilion tiers, including the culet and the concave tiers on the pavilion side.
    pub pavilion: BlockCount,
    /// Girdle tiers.
    pub girdle: BlockCount,
    /// Crown tiers without the table, including the concave tiers on the crown side.
    pub crown: BlockCount,
    /// The table: zero tiers and facets when the design has none.
    pub table: BlockCount,
}

impl FacetData {
    /// Counts the facets of `rows`, each paired with its block in `blocks`.
    #[must_use]
    pub fn count(rows: &[CutSheetRow], blocks: &[Block]) -> Self {
        let mut data = Self::default();
        for (row, &block) in rows.iter().zip(blocks) {
            let facets = row.indices.len().max(1);
            let is_table = block == Block::Crown && row.concave.is_none() && row.code == TABLE_CODE;
            let slot = if is_table {
                &mut data.table
            } else {
                match block {
                    Block::Pavilion => &mut data.pavilion,
                    Block::Girdle => &mut data.girdle,
                    Block::Crown => &mut data.crown,
                }
            };
            slot.tiers += 1;
            slot.facets += facets;
        }
        data
    }

    /// All tiers of the stone, the table included.
    #[must_use]
    pub const fn total_tiers(&self) -> usize {
        self.pavilion.tiers + self.girdle.tiers + self.crown.tiers + self.table.tiers
    }

    /// All facets of the stone, the table included.
    #[must_use]
    pub const fn total_facets(&self) -> usize {
        self.pavilion.facets + self.girdle.facets + self.crown.facets + self.table.facets
    }

    /// The crown's tier count as printed: `3`, or `3+1` when the design has a table.
    #[must_use]
    pub fn crown_tiers_text(&self) -> String {
        with_table(self.crown.tiers, self.table.tiers)
    }

    /// The crown's facet count as printed: `32`, or `32+1` when the design has a table.
    #[must_use]
    pub fn crown_facets_text(&self) -> String {
        with_table(self.crown.facets, self.table.facets)
    }

    /// The Facet Data block as the template prints it: four rows of `(facet label, facets,
    /// tier label, tiers)` -- pavilion, girdle, crown (`N+1` with a table) and the totals.
    #[must_use]
    pub fn template_rows(&self) -> [(&'static str, String, &'static str, String); 4] {
        [
            (
                "Pavilion facets",
                self.pavilion.facets.to_string(),
                "Pavilion tiers",
                self.pavilion.tiers.to_string(),
            ),
            (
                "Girdle facets",
                self.girdle.facets.to_string(),
                "Girdle tiers",
                self.girdle.tiers.to_string(),
            ),
            (
                "Crown facets",
                self.crown_facets_text(),
                "Crown tiers",
                self.crown_tiers_text(),
            ),
            (
                "Total facets",
                self.total_facets().to_string(),
                "Total tiers",
                self.total_tiers().to_string(),
            ),
        ]
    }
}

/// `count`, or `count+table` when there is a table.
fn with_table(count: usize, table: usize) -> String {
    if table == 0 {
        count.to_string()
    } else {
        format!("{count}+{table}")
    }
}

/// The "Size Data" block: the six ratios a cutter compares against a printed diagram.
///
/// All are over the stone width `W` (the smaller axis-aligned horizontal extent, `width_axis`),
/// measured on the closed solid. `None` prints as `-`: the design does not measure, or has no
/// live girdle to take crown and pavilion from.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SizeData {
    /// Length over width.
    pub length_to_width: Option<f64>,
    /// Total height over width.
    pub height_to_width: Option<f64>,
    /// Volume over width cubed.
    pub volume_to_width_cubed: Option<f64>,
    /// Pavilion depth over width.
    pub pavilion_to_width: Option<f64>,
    /// Crown height over width.
    pub crown_to_width: Option<f64>,
    /// Pavilion depth over crown height, `(P/W) / (C/W)`.
    pub pavilion_to_crown: Option<f64>,
}

impl SizeData {
    /// Measures `design` from its `solved` masts. All `None` for a design with no tiers (a
    /// bare preform is not a stone), unusable masts, an open solid or a zero width.
    #[must_use]
    pub fn measure(design: &Design, solved: &[SolvedTier]) -> Self {
        if design.tiers.is_empty() || !crate::solve_policy::usable_geometry(design, solved) {
            return Self::default();
        }
        Self::from_metrics(
            design
                .measure_from_solved_geom(solved)
                .ok()
                .flatten()
                .as_ref(),
        )
    }

    /// The six ratios of `metrics` over the axis width `width_axis`. All `None` without metrics
    /// or for a zero width.
    #[must_use]
    pub(super) fn from_metrics(metrics: Option<&SolidMetrics>) -> Self {
        let Some(metrics) = metrics else {
            return Self::default();
        };
        let width = metrics.width_axis;
        if width <= 1e-9 {
            return Self::default();
        }
        let pavilion = metrics.pavilion_depth.map(|depth| depth / width);
        let crown = metrics.crown_height.map(|height| height / width);
        Self {
            length_to_width: Some(metrics.length_axis / width),
            height_to_width: Some(metrics.total_height / width),
            volume_to_width_cubed: Some(metrics.volume / (width * width * width)),
            pavilion_to_width: pavilion,
            crown_to_width: crown,
            pavilion_to_crown: Option::zip(pavilion, crown)
                .filter(|&(_, crown)| crown > 1e-9)
                .map(|(pavilion, crown)| pavilion / crown),
        }
    }

    /// The six `(label, text)` cells in print order, three decimals, `-` when not measured.
    #[must_use]
    pub fn cells(&self) -> [(&'static str, String); 6] {
        let text =
            |value: Option<f64>| value.map_or_else(|| "-".to_string(), |v| format!("{v:.3}"));
        [
            ("L/W", text(self.length_to_width)),
            ("H/W", text(self.height_to_width)),
            ("V/W\u{b3}", text(self.volume_to_width_cubed)),
            ("P/W", text(self.pavilion_to_width)),
            ("C/W", text(self.crown_to_width)),
            ("P/C", text(self.pavilion_to_crown)),
        ]
    }
}

/// A millimetre figure as every sheet prints it: two decimals with the unit (`6.50 mm`).
pub(super) fn mm_text(mm: f64) -> String {
    format!("{mm:.2} mm")
}

/// A carat figure: two decimals, three under a tenth of a carat (where two would print a small
/// stone as `0.02` or `0.01`). The unit is added by the caller.
pub(super) fn carat_number(carat: f64) -> String {
    if carat < 0.1 {
        format!("{carat:.3}")
    } else {
        format!("{carat:.2}")
    }
}

/// Print the authored name or mark an inferred preset with a question mark.
/// A typed index alone carries no species. The summary and the RI row share
/// the editor badge's decision about when an index can suggest a material.
#[must_use]
pub(super) fn material_label(design: &Design, n_d: f64) -> Option<String> {
    use crate::material_lookup::{explicit_name, inferred_material};

    if let Some(name) = explicit_name(&design.material) {
        return Some(name.to_owned());
    }
    inferred_material(design, n_d).map(|(name, _)| format!("{name}?"))
}

/// What a Design Data cell prints when there is nothing to print: never a guess.
pub const NO_VALUE: &str = "-";

/// The separator between explicit lines of a Design Data value.
///
/// The HTML sheet writes it as a `<br>`, the text sheet as a line indented under the value, and
/// the PDF as a second line of the cell at the block's own size.
pub const LINE_BREAK: char = '\n';

/// The "RI range" value: whoever stated the range decides how it prints, and the material always
/// stays on the row.
///
/// With no statement it is the design's own index with its material (`1.768 (Sapphire)`), one
/// line. With a statement it is two lines joined by [`LINE_BREAK`]: the range as
/// [`range_text`] words it (`1.63 and up`), then the material and the design's own index in
/// brackets, `(Sapphire 1.768)` for the designer's own range and
/// `(Pleochroma estimate; Sapphire 1.768)` for the estimate. A material that is only a guess
/// keeps its question mark (`(Quartz? 1.540)`); with no material it is the index alone.
///
/// The preview of the RI range row shows the same text on one line.
#[must_use]
pub fn ri_range_text(design: &Design, n_d: f64, statement: Option<RiStatement>) -> String {
    let material = material_label(design, n_d);
    let Some(statement) = statement else {
        return material.map_or_else(
            || format!("{n_d:.3}"),
            |material| format!("{n_d:.3} ({material})"),
        );
    };
    let own = material.map_or_else(
        || format!("{n_d:.3}"),
        |material| format!("{material} {n_d:.3}"),
    );
    let second = match statement.source {
        RiSource::Designer => format!("({own})"),
        RiSource::Estimate => format!("(Pleochroma estimate; {own})"),
    };
    format!("{}{LINE_BREAK}{second}", range_text(&statement))
}

/// The Design Data rows as `(label, value)`, the template's five rows in its order:
///
/// - RI range: the stated range with its source and the material on a second line, else the
///   design's own index with its material (`1.540 (Quartz?)`), see [`ri_range_text`];
/// - Size range: the design's own size, its girdle width (`6.50 mm`), else `-`; a girdle width
///   that is not a finite positive number is not a size and prints `-` too;
/// - Symmetry: `8-fold, mirror` or `8-fold`;
/// - Index gear: `96 Index`;
/// - Shape: the given shape, else `-`.
fn design_data(design: &Design, n_d: f64, details: &SheetDetails) -> Vec<(String, String)> {
    let ri = ri_range_text(design, n_d, details.ri_range);
    let size = design
        .girdle_diameter_mm
        .filter(|mm| mm.is_finite() && *mm > 0.0)
        .map_or_else(|| NO_VALUE.to_string(), mm_text);
    let shape = details.shape.trim();
    vec![
        ("RI range".to_string(), ri),
        ("Size range".to_string(), size),
        (
            "Symmetry".to_string(),
            format!(
                "{}-fold{}",
                design.meta.symmetry_order,
                if design.meta.mirror { ", mirror" } else { "" }
            ),
        ),
        (
            "Index gear".to_string(),
            format!("{} Index", design.meta.gear_teeth_abs()),
        ),
        (
            "Shape".to_string(),
            if shape.is_empty() {
                NO_VALUE.to_string()
            } else {
                shape.to_string()
            },
        ),
    ]
}

/// One printed line of a Pavilion or Crown section of the template: its four columns and its
/// band.
///
/// A flat tier is one line: code, angle, index list (`Table` for the table) and instruction. A
/// concave tier is two: its facet line, then its tool line (`CYL`, `+10.00°`, the displacement,
/// the tool's size and motion), both in the tier's band.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionLine {
    /// The code column (`P1`, `T`, a tool's `CYL`).
    pub code: String,
    /// The angle column, two decimals with a degree sign (`40.00°`; a tool line's θ, `+10.00°`).
    pub angle: String,
    /// The index column (`96-24-48-72`, `Table`; a tool line's displacement).
    pub indices: String,
    /// The instruction column (`Meet P1, P2, G1`; a tool line's `D/W = 0.400, reciprocating`).
    pub instruction: String,
    /// Whether the line sits on a grey band: the first tier of a section is shaded, then every
    /// other tier, and a concave tier's two lines share one band.
    pub shaded: bool,
    /// Whether this is the tool line of a concave tier.
    pub tool: bool,
}

/// The instruction column of `row` on the template, without the tier's name in front.
///
/// It is the meet instruction with its frosting note ([`CutSheetRow::instruction_on_gear`]),
/// followed by the tier's typed note ([`with_typed_note`]);
/// the template has no name column, the name is printed in the HTML sheet's mast table. The
/// frosted list is written as the printed sheet writes the index column on a gear of
/// `gear_teeth` teeth: index 0 is the tooth count, so the row and its frosted list agree; a
/// gear of zero teeth keeps `00`.
#[must_use]
pub fn template_instruction_on_gear(row: &CutSheetRow, gear_teeth: u32) -> String {
    let full = row.instruction_on_gear(gear_teeth);
    let unnamed = row
        .descriptive_name()
        .and_then(|name| full.strip_prefix(&format!("{name}: ")))
        .unwrap_or(&full);
    with_typed_note(unnamed, row.note.as_deref())
}

/// One [`Block`] per row of `design`'s cutting sheet, in the sheet's own row order.
///
/// The rows of every design, planar or concave, follow `cutting_order()`: a flat row takes
/// its tier's classification (the solver's own, by stored index), a concave row the side its
/// angle is on (a concave tier is never a girdle, its angle is strictly inside `(-90, 90)`).
#[must_use]
pub fn row_blocks(design: &Design) -> Vec<Block> {
    let blocks = classify_blocks(&design.meet_tier_inputs());
    design
        .cutting_order()
        .into_iter()
        .map(|tier_ref| match tier_ref {
            TierRef::Flat(i) => blocks.get(i).copied().unwrap_or(Block::Girdle),
            TierRef::Concave(i) => {
                if design.concave_tiers[i].is_crown_side() {
                    Block::Crown
                } else {
                    Block::Pavilion
                }
            }
        })
        .collect()
}

/// Every block of a printed cutting sheet, ready to be written as HTML or text.
#[derive(Debug, Clone)]
pub struct SheetLayout {
    /// The header words and the optional RI range, as supplied.
    pub details: SheetDetails,
    /// Facet Data.
    pub facets: FacetData,
    /// Size Data.
    pub sizes: SizeData,
    /// Design Data as `(label, value)` pairs for the template's five rows. Fields may contain
    /// several [`LINE_BREAK`] characters, for example in a supplied shape. The "RI range" row
    /// with a stated range uses one to separate the range from its source.
    pub design_data: Vec<(String, String)>,
    /// The girdle width and carat estimate lines, as `(label, value)`. Empty when the design
    /// has neither. The text sheet prints them after Design Data; the template itself has no
    /// place for them, and the HTML sheet gives the same figures in [`Self::summary`].
    pub extras: Vec<(String, String)>,
    /// The Stone summary of the HTML sheet's additional information: the size in millimetres,
    /// the proportions, the material and the carat estimate with its scaling.
    pub summary: StoneSummary,
    /// The index gear's tooth count, which the index lists print in place of index 0.
    pub gear_teeth: u32,
    /// The cutting sheet: every row in cutting order.
    pub sheet: CuttingSheet,
    /// The block of each row of [`Self::sheet`].
    pub blocks: Vec<Block>,
    /// Millimetres per mast unit, when a girdle width anchors a scale.
    pub mm_per_unit: Option<f64>,
    /// The design's girdle width in millimetres, when set.
    pub girdle_diameter_mm: Option<f64>,
    /// The axis width of Size Data in millimetres, `width_axis * mm_per_unit`: the width the
    /// concave tool ratios are taken of. `None` without a girdle width or when the stone
    /// does not measure.
    pub axis_width_mm: Option<f64>,
}

impl SheetLayout {
    /// Builds the layout of `design` from its solved masts.
    ///
    /// `materials` resolves the refractive index, the orientation and the carat estimate:
    /// the custom catalogue materials supply the printed refractive index, as
    /// [`Design::try_cutting_sheet_with`] does, and the recorded specific gravities the
    /// carat estimate, as [`Design::scale_and_carat_from_solved`] does. A per-design
    /// specific-gravity override still wins.
    ///
    /// # Errors
    ///
    /// [`SheetError::Solve`] for a length mismatch, [`SheetError::Unresolved`] for unusable
    /// masts, [`SheetError::Incomplete`] for interrupted flat reconstruction, [`SheetError::Concave`]
    /// for failed tool placement or carving and [`SheetError::NotClosed`] for an empty carve.
    pub fn build(
        design: &Design,
        solved: &[SolvedTier],
        materials: SheetMaterials<'_>,
        details: &SheetDetails,
    ) -> Result<Self, SheetError> {
        Self::build_with_default(design, solved, materials, None, details)
    }

    /// [`Self::build`] with the stored default orientation of the design's material
    /// (`LibraryMaterial::default_orientation` of its library row), so the Orientation block
    /// prints for a custom material whose cutter set "tilt 0". With `None` it is [`Self::build`].
    ///
    /// # Errors
    ///
    /// See [`Self::build`].
    pub fn build_with_default(
        design: &Design,
        solved: &[SolvedTier],
        materials: SheetMaterials<'_>,
        stored_default: Option<CrystalOrientation>,
        details: &SheetDetails,
    ) -> Result<Self, SheetError> {
        let (layout, drawing) = Self::prepare(design, solved, materials, stored_default, details)?;
        match drawing.mesh {
            Ok(None) if !design.concave_tiers.is_empty() => Err(SheetError::NotClosed),
            Err(error) => Err(SheetError::geometry(design, error)),
            Ok(_) => Ok(layout),
        }
    }

    /// The solve must be usable before any measurements or rows are produced.
    /// Keep a drawing failure with its own layout so HTML can explain the cause.
    pub(super) fn prepare(
        design: &Design,
        solved: &[SolvedTier],
        materials: SheetMaterials<'_>,
        stored_default: Option<CrystalOrientation>,
        details: &SheetDetails,
    ) -> Result<(Self, PreparedDrawing), SheetError> {
        check_solve(design, solved)?;
        let prepared = design.prepare_cutting_sheet(
            solved,
            materials.custom,
            stored_default,
            &materials.lookup(),
        )?;
        Ok(Self::from_metrics(design, materials, details, prepared))
    }

    /// Rows, proportions, scale and finished measurements all belong to this mesh.
    /// A failed carve has only authored values, including in the row instructions.
    fn from_metrics(
        design: &Design,
        materials: SheetMaterials<'_>,
        details: &SheetDetails,
        prepared: PreparedSheet,
    ) -> (Self, PreparedDrawing) {
        let metrics = prepared.finished.as_ref();
        let mm_per_unit = prepared.mm_per_unit;
        let carat_weight = prepared.carat_weight;
        let sheet = prepared.sheet;
        let blocks = row_blocks(design);
        let facets = FacetData::count(&sheet.rows, &blocks);
        let n_d = design.effective_refractive_index_with(materials.custom);

        let mut extras = Vec::new();
        let girdle_diameter_mm = design
            .girdle_diameter_mm
            .filter(|mm| mm.is_finite() && *mm > 0.0);
        if let Some(mm) = girdle_diameter_mm {
            extras.push(("Girdle width".to_string(), mm_text(mm)));
        }
        // The caveat is printed beside the estimate, not only in the docs.
        if let Some(carat) = carat_weight {
            extras.push((
                "Carat weight (estimate)".to_string(),
                format!("{} ct -- {CARAT_CAVEAT}", carat_number(carat)),
            ));
        }
        let sizes = SizeData::from_metrics(metrics);
        let axis_width_mm = metrics
            .zip(mm_per_unit)
            .and_then(|(metrics, scale)| axis_width_mm(metrics, scale));
        let mut summary =
            StoneSummary::from_metrics(design, &sizes, metrics, mm_per_unit, n_d, carat_weight);
        if let Some(proportions) = &prepared.proportions {
            summary = summary.with_proportions(proportions, prepared.level.as_ref());
        }

        let layout = Self {
            details: details.clone(),
            facets,
            sizes,
            design_data: design_data(design, n_d, details),
            extras,
            summary,
            gear_teeth: design.meta.gear_teeth_abs(),
            sheet,
            blocks,
            mm_per_unit,
            girdle_diameter_mm: design.girdle_diameter_mm,
            axis_width_mm,
        };
        (layout, prepared.drawing)
    }

    /// The sheet's heading: the title, else [`UNTITLED_HEADING`].
    #[must_use]
    pub fn heading(&self) -> &str {
        let title = self.details.title.trim();
        if title.is_empty() {
            UNTITLED_HEADING
        } else {
            title
        }
    }

    /// The rows of the Pavilion section, in cutting order: pavilion tiers and the girdle.
    #[must_use]
    pub fn pavilion_rows(&self) -> Vec<(&CutSheetRow, Block)> {
        self.section_rows(|block| block != Block::Crown)
    }

    /// The rows of the Crown section, in cutting order, ending with the table.
    #[must_use]
    pub fn crown_rows(&self) -> Vec<(&CutSheetRow, Block)> {
        self.section_rows(|block| block == Block::Crown)
    }

    fn section_rows(&self, keep: impl Fn(Block) -> bool) -> Vec<(&CutSheetRow, Block)> {
        self.sheet
            .rows
            .iter()
            .zip(self.blocks.iter().copied())
            .filter(|&(_, block)| keep(block))
            .collect()
    }

    /// `row`'s index list as the template prints it: index 0 as the gear's tooth count
    /// (`96-24-48-72`), `-` for an empty list.
    #[must_use]
    pub fn index_text(&self, row: &CutSheetRow) -> String {
        format_sheet_indices_on_gear(&row.indices, self.gear_teeth)
    }

    /// The printed lines of the Pavilion section of the template, in cutting order.
    #[must_use]
    pub fn pavilion_lines(&self) -> Vec<SectionLine> {
        self.section_lines(&self.pavilion_rows())
    }

    /// The printed lines of the Crown section of the template, in cutting order, the table last.
    #[must_use]
    pub fn crown_lines(&self) -> Vec<SectionLine> {
        self.section_lines(&self.crown_rows())
    }

    /// The template lines of `rows`: one per flat tier, two per concave tier, banded per tier.
    fn section_lines(&self, rows: &[(&CutSheetRow, Block)]) -> Vec<SectionLine> {
        let mut lines = Vec::new();
        for (position, &(row, block)) in rows.iter().enumerate() {
            let shaded = position % 2 == 0;
            let is_table = block == Block::Crown && row.concave.is_none() && row.code == TABLE_CODE;
            lines.push(SectionLine {
                code: row.label().to_string(),
                angle: format!("{:.2}\u{b0}", row.angle_deg.abs()),
                indices: if is_table {
                    "Table".to_string()
                } else {
                    self.index_text(row)
                },
                instruction: template_instruction_on_gear(row, self.gear_teeth),
                shaded,
                tool: false,
            });
            if let Some(concave) = &row.concave {
                let [code, theta, displacement, details] = concave.second_line_fields();
                lines.push(SectionLine {
                    code,
                    angle: theta,
                    indices: displacement,
                    instruction: details,
                    shaded,
                    tool: true,
                });
            }
        }
        lines
    }

    /// Whether any row carries a cheater/azimuth offset (then the table gets its column).
    #[must_use]
    pub fn has_cheater_column(&self) -> bool {
        self.sheet
            .rows
            .iter()
            .any(|row| row.cheater_offset_deg.is_some())
    }

    /// The sheet as plain text: the same blocks as the HTML sheet, with plain headings. The
    /// four diagram views are pictures and appear only on the web page and in the PDF. The index
    /// lists print index 0 as the gear's tooth count, as the template does.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "{}", self.heading());
        let details = &self.details;
        if !details.subtitle.trim().is_empty() {
            let _ = writeln!(out, "{}", details.subtitle.trim());
        }
        if !details.author.trim().is_empty() {
            let _ = writeln!(out, "by {}", details.author.trim());
        }
        if !details.date_text.trim().is_empty() {
            let _ = writeln!(out, "{}", details.date_text.trim());
        }

        out.push_str("\nFacet Data\n");
        for (name, tiers, facets) in [
            (
                "Pavilion",
                self.facets.pavilion.tiers.to_string(),
                self.facets.pavilion.facets.to_string(),
            ),
            (
                "Girdle",
                self.facets.girdle.tiers.to_string(),
                self.facets.girdle.facets.to_string(),
            ),
            (
                "Crown",
                self.facets.crown_tiers_text(),
                self.facets.crown_facets_text(),
            ),
            (
                "Total",
                self.facets.total_tiers().to_string(),
                self.facets.total_facets().to_string(),
            ),
        ] {
            let _ = writeln!(out, "  {name:<9} tiers {tiers:<5} facets {facets}");
        }

        out.push_str("\nSize Data\n  ");
        let cells: Vec<String> = self
            .sizes
            .cells()
            .into_iter()
            .map(|(label, value)| format!("{label} {value}"))
            .collect();
        out.push_str(&cells.join("   "));
        out.push('\n');

        out.push_str("\nDesign Data\n");
        for (label, value) in self.design_data.iter().chain(&self.extras) {
            // Further lines of the value stay under the first, past the label.
            let indent = " ".repeat(label.chars().count() + 4);
            for (position, text) in value.split(LINE_BREAK).enumerate() {
                if position == 0 {
                    let _ = writeln!(out, "  {label}: {text}");
                } else {
                    let _ = writeln!(out, "{indent}{text}");
                }
            }
        }

        // How the rough must sit, for a stone whose crystal axis is set; nothing otherwise.
        if let Some(block) = &self.sheet.orientation {
            let mut lines = block.lines().into_iter();
            if let Some(heading) = lines.next() {
                let _ = writeln!(out, "\n{heading}");
            }
            for line in lines {
                let _ = writeln!(out, "  {line}");
            }
        }

        if !details.comments.is_empty() {
            out.push_str("\nComments\n");
            for comment in &details.comments {
                let _ = writeln!(out, "  {comment}");
            }
        }

        for (heading, rows) in [
            ("Pavilion", self.pavilion_rows()),
            ("Crown", self.crown_rows()),
        ] {
            if rows.is_empty() {
                continue;
            }
            let _ = writeln!(out, "\n{heading}");
            for (row, _) in rows {
                row.write_text_on_gear(&mut out, self.gear_teeth);
            }
        }
        out
    }
}
