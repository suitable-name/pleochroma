//! The Material Details page of the design's material.

use pleochroma_editor::{
    material_lookup::EditorMaterialLookup,
    material_reference::{DetailContext, MaterialDetail, detail::DetailRow, material_detail},
};

use crate::app_state::AppState;

/// One curve of the Material Details page: a refractive-index curve or the absorption of one ray.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailCurve {
    /// The direction's label (`α`, `ω (ordinary)`, `nβ 1.7427`).
    pub label: String,
    /// The palette position of the line: 0 cyan, 1 amber, 2 purple.
    pub ink: i32,
    /// The curve as path data in a 0..100 square.
    pub path: String,
    /// The direction's daylight color for its chip; `None` for an index curve.
    pub swatch: Option<[u8; 3]>,
}

/// A labelled gridline position of the spectrum chart.
#[derive(Debug, Clone, PartialEq)]
pub struct DetailTick {
    /// The label (`500 nm`).
    pub text: String,
    /// The horizontal position in the 0..100 square.
    pub position: f32,
}

/// One row of the Color by Light card: a direction (or the face-up color) in both lights.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailColor {
    /// The direction's label, or `Face up`.
    pub label: String,
    /// The color in daylight, sRGB bytes.
    pub daylight: [u8; 3],
    /// The color under a 3200 K lamp, sRGB bytes.
    pub incandescent: [u8; 3],
    /// Whether this is the face-up row.
    pub face_up: bool,
}

/// One labelled value of a card of the details page (Durability and Cutting, Optics, Variants,
/// Sources).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailLine {
    /// The label (`Hardness`).
    pub label: String,
    /// The value (`8.5 (Mohs)`, or `Not recorded`).
    pub value: String,
    /// A note about the value (a disagreement of sources); empty when there is none.
    pub note: String,
}

/// What the Stone tab's Material Details page shows for the design's material.
///
/// One column, in the order of the shared details page: the header chips, Durability and
/// Cutting, Optics, Refractive Index, Absorption Spectrum, Color by Light, Variants and
/// Sources.
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialDetailsView {
    /// The material's name.
    pub title: String,
    /// The crystal family line (`Chrysoberyl · Orthorhombic · biaxial (+) · built-in`).
    pub subtitle: String,
    /// The header chips (refractive index, birefringence, dispersion, Mohs, `Color change`);
    /// the specific gravity is a row of Durability and Cutting instead, because a chip cannot
    /// carry its range.
    pub chips: Vec<String>,
    /// One absorption curve per ray, all on one scale.
    pub rays: Vec<DetailCurve>,
    /// The wavelength gridlines of the spectrum.
    pub spectrum_ticks: Vec<DetailTick>,
    /// The band summary under the spectrum.
    pub spectrum_summary: String,
    /// One row per direction, then the face-up row.
    pub colors: Vec<DetailColor>,
    /// What the color change and the face-up color assume; empty when there is nothing to say.
    pub color_note: String,
    /// Durability and Cutting: hardness, toughness, cleavage, parting, fracture and one
    /// specific-gravity row (`3.53 (3.49–3.57) · about 1.9 ct at 7 mm`, the weight part only
    /// while the design is solved and has a stone width), as the desktop details page words them.
    pub gem_rows: Vec<DetailLine>,
    /// The Optics card: crystal system, optic character, birefringence, critical angle and the
    /// rest of the shared rows.
    pub optics_rows: Vec<DetailLine>,
    /// The color variants beyond Material Default, with where each comes from; empty when the
    /// material has only its own color.
    pub variants: Vec<DetailLine>,
    /// The citations, one entry per group (`Optics`, `Color`, `Gem data`, ...); the value holds
    /// one line per citation.
    pub source_groups: Vec<DetailLine>,
    /// The care notes as one paragraph; empty when there are none.
    pub care: String,
    /// The citations line, empty when there are none.
    pub sources: String,
    /// One refractive-index curve per direction.
    pub ri_curves: Vec<DetailCurve>,
    /// The index readout under the curves (`nD 1.7427 (β) · Dispersion B–G 0.0171, ...`).
    pub ri_readout: String,
    /// The index at the top edge of the index plot, three decimals.
    pub ri_top: String,
    /// The index at the bottom edge of the index plot, three decimals.
    pub ri_bottom: String,
}

/// The Material Details page for the design's material, `None` while the design names no material
/// the catalogue knows.
///
/// Works out the spectra and curves of the shared details model, so ask only when the page opens
/// or the material, the custom materials or the stone width change.
#[must_use]
pub fn material_details(state: &AppState) -> Option<MaterialDetailsView> {
    let design = &state.session.design;
    let name = design.material.name.as_deref()?;
    let custom_sg = state.props.custom_specific_gravity();
    let lookup =
        EditorMaterialLookup::new(&state.props.custom_materials).with_specific_gravity(&custom_sg);
    // The finished volume of the solved design at its stone width, for the weight estimate of
    // the specific-gravity row; none while no solve matches the design or no width is set.
    let generation = state.session.current_generation();
    let design_volume = state.solve.current_tiers(generation).and_then(|solved| {
        design
            .yield_report_with(solved, &lookup)
            .finished_volume_mm3
    });
    let context = DetailContext {
        stone_width_mm: design.girdle_diameter_mm.unwrap_or(0.0),
        custom_sg: custom_sg
            .iter()
            .find(|(own, _)| own.eq_ignore_ascii_case(name))
            .map(|(_, specific_gravity)| *specific_gravity),
        design_volume,
        ..DetailContext::default()
    };
    material_detail(name, &lookup, &context)
        .ok()
        .map(|detail| details_view(&detail))
}

/// One label, value and note of the shared details model as a page line.
fn row_line(row: &DetailRow) -> DetailLine {
    DetailLine {
        label: row.label.clone(),
        value: row.value.clone(),
        note: row.note.clone(),
    }
}

/// The Durability rows, then one row for the specific gravity: its range, and what the design
/// weighs ("This design: about 1.9 ct at 7 mm" loses its lead-in).
fn durability_lines(detail: &MaterialDetail) -> Vec<DetailLine> {
    let mut gem_rows: Vec<DetailLine> = detail.durability.rows.iter().map(row_line).collect();
    let sg_value = detail.weight.design_line.as_deref().map_or_else(
        || detail.weight.sg_text.clone(),
        |design_line| {
            format!(
                "{} \u{b7} {}",
                detail.weight.sg_text,
                design_line
                    .strip_prefix("This design: ")
                    .unwrap_or(design_line)
            )
        },
    );
    gem_rows.push(DetailLine {
        label: "Specific gravity".to_owned(),
        value: sg_value,
        note: detail.weight.basis_note.clone().unwrap_or_default(),
    });
    gem_rows
}

/// The header chips in plain words; the specific gravity is not one (see the field).
fn header_chips(detail: &MaterialDetail) -> Vec<String> {
    detail
        .header
        .chips
        .iter()
        .filter(|chip| !chip.text.starts_with("SG "))
        .map(|chip| {
            chip.text
                .strip_prefix("Biref. ")
                .map(|rest| format!("Birefringence {rest}"))
                .or_else(|| {
                    chip.text
                        .strip_prefix("Disp. ")
                        .map(|rest| format!("Dispersion {rest}"))
                })
                .unwrap_or_else(|| chip.text.clone())
        })
        .collect()
}

/// The variants list, only when the material has more than one.
fn variant_lines(detail: &MaterialDetail) -> Vec<DetailLine> {
    if detail.variants.len() <= 1 {
        return Vec::new();
    }
    detail
        .variants
        .iter()
        .map(|variant| DetailLine {
            label: variant.label.clone(),
            value: variant.source_line.clone(),
            note: if variant.user {
                "Saved by you".to_owned()
            } else if variant.estimated {
                "Estimate".to_owned()
            } else {
                String::new()
            },
        })
        .collect()
}

/// The phone's one-column form of the shared details model.
fn details_view(detail: &MaterialDetail) -> MaterialDetailsView {
    let ink = |position: usize| i32::try_from(position).unwrap_or(0);

    MaterialDetailsView {
        title: detail.name.clone(),
        subtitle: detail.header.family_line.clone(),
        chips: header_chips(detail),
        rays: detail
            .spectrum
            .series
            .iter()
            .map(|series| DetailCurve {
                label: series.label.clone(),
                ink: ink(series.ink),
                path: series.absorption_path.clone(),
                swatch: Some(series.swatch),
            })
            .collect(),
        spectrum_ticks: detail
            .spectrum
            .x_ticks
            .iter()
            .map(|tick| DetailTick {
                text: tick.text.clone(),
                position: tick.position,
            })
            .collect(),
        spectrum_summary: detail.spectrum.summary.clone(),
        colors: detail
            .colors
            .rows
            .iter()
            .map(|row| DetailColor {
                label: row.label.clone(),
                daylight: row.daylight.srgb,
                incandescent: row.incandescent.srgb,
                face_up: row.face_up,
            })
            .collect(),
        color_note: detail.colors.note.clone(),
        gem_rows: durability_lines(detail),
        optics_rows: detail.optics.rows.iter().map(row_line).collect(),
        variants: variant_lines(detail),
        source_groups: detail
            .sources
            .iter()
            .map(|group| DetailLine {
                label: group.title.clone(),
                value: group.lines.join("\n"),
                note: String::new(),
            })
            .collect(),
        care: detail.durability.care.clone(),
        sources: detail.durability.sources.clone(),
        ri_curves: detail
            .ri
            .series
            .iter()
            .map(|series| DetailCurve {
                label: format!("{} {}", series.label, series.nd_text),
                ink: ink(series.ink),
                path: series.path.clone(),
                swatch: None,
            })
            .collect(),
        ri_readout: detail.ri.readout.clone(),
        ri_top: format!("{:.3}", detail.ri.top),
        ri_bottom: format!("{:.3}", detail.ri.bottom),
    }
}
