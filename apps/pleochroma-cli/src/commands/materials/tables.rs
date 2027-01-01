//! Selection, ordering and output of the Material Reference tables.

use super::{
    abbe_text, all_rows, block_of, field_name, gem_data_json, gem_sources, hex_of_rgb, optics_json,
    origin_word, sg_text,
};
use crate::{
    args::{
        MarkdownTable, MaterialColumn, MaterialFilter, MaterialScale, MaterialsArgs,
        MaterialsFormat,
    },
    format::{Align, csv_line, json_text, table},
    materials::Catalogue,
};
use pleochroma::optics::materials::{GemMaterial, OpticalCharacter};
use pleochroma_cut_core::{
    built_in_gem_data, built_in_specific_gravity,
    material::{GemBasis, GemSource},
};
use pleochroma_editor::material_reference::{
    Column, DispersionScale, Filter, GemFacts, ReferenceRow, filter_rows, sort_rows,
    text::{DASH, column_label, sg_basis_note},
};
use serde_json::{Value, json};
use std::fmt::Write as _;

pub(super) fn table_report(catalogue: &Catalogue, args: &MaterialsArgs) -> String {
    let rows = selected_rows(catalogue, args);
    match args.format {
        MaterialsFormat::Text => text_table(&rows, args.scale),
        MaterialsFormat::Csv => csv_table(&rows, args.scale),
        MaterialsFormat::Json => json_table(catalogue, rows, args),
        MaterialsFormat::Markdown(MarkdownTable::Optics) => {
            markdown_optics(catalogue, &rows, args.scale)
        }
        MaterialsFormat::Markdown(MarkdownTable::GemData) => markdown_gem_data(&rows),
        MaterialsFormat::Markdown(MarkdownTable::BuiltIn) => markdown_built_in(catalogue, &rows),
        MaterialsFormat::Markdown(MarkdownTable::Sources) => markdown_sources(&rows),
    }
}

/// The view model's column for a `--sort` word.
const fn column_of(column: MaterialColumn) -> Column {
    match column {
        MaterialColumn::Name => Column::Name,
        MaterialColumn::CrystalSystem => Column::CrystalSystem,
        MaterialColumn::OpticCharacter => Column::OpticCharacter,
        MaterialColumn::Ri => Column::Ri,
        MaterialColumn::Birefringence => Column::Birefringence,
        MaterialColumn::Dispersion => Column::Dispersion,
        MaterialColumn::SpecificGravity => Column::SpecificGravity,
        MaterialColumn::Hardness => Column::Hardness,
        MaterialColumn::Toughness => Column::Toughness,
        MaterialColumn::Cleavage => Column::Cleavage,
    }
}

/// The view model's filter for a `--filter` word.
const fn filter_of(filter: MaterialFilter) -> Filter {
    match filter {
        MaterialFilter::All => Filter::All,
        MaterialFilter::Natural => Filter::Natural,
        MaterialFilter::Synthetic => Filter::Synthetic,
        MaterialFilter::Glass => Filter::Glass,
        MaterialFilter::Custom => Filter::Custom,
    }
}

/// The view model's dispersion scale for a `--dispersion` word.
const fn scale_of(scale: MaterialScale) -> DispersionScale {
    match scale {
        MaterialScale::Bg => DispersionScale::BG,
        MaterialScale::Fc => DispersionScale::FC,
    }
}

/// The dispersion text of `row` in `scale`.
const fn dispersion_text(row: &ReferenceRow, scale: MaterialScale) -> &String {
    match scale {
        MaterialScale::Bg => &row.dispersion_bg_text,
        MaterialScale::Fc => &row.dispersion_fc_text,
    }
}

/// The dispersion of `gem` in `scale`.
fn dispersion_figure(gem: &GemMaterial, scale: MaterialScale) -> f32 {
    match scale {
        MaterialScale::Bg => gem.dispersion.delta_b_g(),
        MaterialScale::Fc => gem.dispersion.delta_f_c(),
    }
}

/// `text`, or the dash when it is absent.
fn or_dash(text: Option<&String>) -> String {
    text.cloned().unwrap_or_else(|| DASH.to_string())
}

/// The rows the options select, in the order they ask for.
fn selected_rows(catalogue: &Catalogue, args: &MaterialsArgs) -> Vec<ReferenceRow> {
    let mut rows = all_rows(catalogue);
    if let Some(column) = args.sort {
        sort_rows(
            &mut rows,
            column_of(column),
            args.descending,
            scale_of(args.scale),
        );
    } else if args.descending {
        sort_rows(&mut rows, Column::Name, true, scale_of(args.scale));
    }
    let kept: Vec<String> = filter_rows(&rows, filter_of(args.filter), "")
        .into_iter()
        .map(|row| row.name.clone())
        .collect();
    rows.retain(|row| kept.contains(&row.name));
    rows
}

/// The table as aligned text.
fn text_table(rows: &[ReferenceRow], scale: MaterialScale) -> String {
    let headings = [
        column_label(Column::Name),
        column_label(Column::CrystalSystem),
        column_label(Column::OpticCharacter),
        column_label(Column::Ri),
        column_label(Column::Birefringence),
        scale_of(scale).column_label(),
        column_label(Column::SpecificGravity),
        column_label(Column::Hardness),
        column_label(Column::Toughness),
        column_label(Column::Cleavage),
    ];
    let aligns = [
        Align::Left,
        Align::Left,
        Align::Left,
        Align::Right,
        Align::Right,
        Align::Right,
        Align::Right,
        Align::Right,
        Align::Left,
        Align::Left,
    ];
    let cells: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            vec![
                row.name.clone(),
                row.crystal_system.clone(),
                row.optic_character.clone(),
                row.ri_text.clone(),
                row.birefringence_text.clone(),
                dispersion_text(row, scale).clone(),
                row.sg_text.clone(),
                or_dash(row.gem.hardness.as_ref()),
                or_dash(row.gem.toughness.as_ref()),
                or_dash(row.gem.cleavage.as_ref()),
            ]
        })
        .collect();
    let mut text = table(&headings, &aligns, &cells);
    let _ = writeln!(
        text,
        "\n{} materials. Values are typical for each species; a dash means not recorded.",
        rows.len()
    );
    text
}

/// The table as CSV: one line per material with the full gem facts.
fn csv_table(rows: &[ReferenceRow], scale: MaterialScale) -> String {
    let dispersion = match scale {
        MaterialScale::Bg => "dispersion_bg",
        MaterialScale::Fc => "dispersion_fc",
    };
    let mut text = csv_line(&[
        "name",
        "origin",
        "species",
        "crystal_system",
        "optic_character",
        "refractive_index",
        "birefringence",
        dispersion,
        "specific_gravity",
        "mohs",
        "toughness",
        "cleavage",
        "parting",
        "fracture",
    ]);
    for row in rows {
        text.push_str(&csv_line(&[
            row.name.as_str(),
            origin_word(row.origin),
            row.species.as_str(),
            row.crystal_system.as_str(),
            row.optic_character.as_str(),
            row.ri_text.as_str(),
            row.birefringence_text.as_str(),
            dispersion_text(row, scale).as_str(),
            row.sg_text.as_str(),
            row.gem.hardness.as_deref().unwrap_or(""),
            row.gem.toughness.as_deref().unwrap_or(""),
            row.gem.cleavage.as_deref().unwrap_or(""),
            row.gem.parting.as_deref().unwrap_or(""),
            row.gem.fracture.as_deref().unwrap_or(""),
        ]));
    }
    text
}

/// The table as JSON: every row with its numbers, gem data, sources and addresses.
fn json_table(catalogue: &Catalogue, rows: Vec<ReferenceRow>, args: &MaterialsArgs) -> String {
    let count = rows.len();
    let materials: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            let optics = catalogue
                .lookup_exact(&row.name)
                .as_ref()
                .map_or(Value::Null, optics_json);
            let (name, swatch) = (row.name.clone(), hex_of_rgb(row.swatch));
            let origin = origin_word(row.origin);
            let (system, character) = (row.crystal_system.clone(), row.optic_character.clone());
            let block = block_of(row, None);
            json!({
                "name": name,
                "origin": origin,
                "swatch": swatch,
                "crystal_system": system,
                "optic_character": character,
                "optics": optics,
                "gem_data": gem_data_json(&block),
            })
        })
        .collect();
    json_text(&json!({
        "count": count,
        "dispersion_scale": match args.scale {
            MaterialScale::Bg => "bg",
            MaterialScale::Fc => "fc",
        },
        "materials": materials,
    }))
}

// --- Markdown tables of the manual ---------------------------------------------------------

/// A Markdown table cell: pipes escaped, line breaks folded.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\n', '\r'], " ")
}

/// A Markdown table with a header row and rows of cells.
fn markdown_rows(headings: &[&str], rows: &[Vec<String>]) -> String {
    let mut text = format!("| {} |\n", headings.join(" | "));
    let _ = writeln!(text, "|{}", "---|".repeat(headings.len()));
    for row in rows {
        let cells: Vec<String> = row.iter().map(|text| cell(text)).collect();
        let _ = writeln!(text, "| {} |", cells.join(" | "));
    }
    text
}

/// The birefringence with its sign, as the manual prints it ("+0.0076", with a minus sign for a
/// negative material), and a dash for an isotropic material.
fn signed_birefringence(gem: &GemMaterial) -> String {
    let magnitude = f64::from(gem.birefringence_delta).abs();
    match gem.optical_character {
        OpticalCharacter::Isotropic => DASH.to_string(),
        OpticalCharacter::UniaxialPositive | OpticalCharacter::BiaxialPositive => {
            format!("+{magnitude:.4}")
        }
        OpticalCharacter::UniaxialNegative | OpticalCharacter::BiaxialNegative => {
            format!("\u{2212}{magnitude:.4}")
        }
    }
}

/// The optics table of Appendix C; its dispersion has four places.
fn markdown_optics(catalogue: &Catalogue, rows: &[ReferenceRow], scale: MaterialScale) -> String {
    let heading = match scale {
        MaterialScale::Bg => "Dispersion (B\u{2013}G)",
        MaterialScale::Fc => "Dispersion (F\u{2013}C)",
    };
    let cells: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            let gem = catalogue.lookup_exact(&row.name);
            vec![
                row.name.clone(),
                row.optic_character.clone(),
                row.ri_text.clone(),
                gem.as_ref()
                    .map_or_else(|| row.birefringence_text.clone(), signed_birefringence),
                gem.as_ref().map_or_else(
                    || dispersion_text(row, scale).clone(),
                    |gem| format!("{:.4}", dispersion_figure(gem, scale)),
                ),
                gem.as_ref().map_or_else(|| DASH.to_string(), abbe_text),
            ]
        })
        .collect();
    markdown_rows(
        &[
            "Material",
            "Optical character",
            "n_D",
            "Birefringence (\u{394}n)",
            heading,
            "Abbe V_d",
        ],
        &cells,
    )
}

/// The Mohs figure as the gem data table prints it, with the Knoop figure of a glass.
fn mohs_cell(facts: &GemFacts) -> String {
    match (&facts.hardness, &facts.knoop) {
        (Some(mohs), Some(knoop)) => format!("{mohs}; {knoop}"),
        (Some(mohs), None) => mohs.clone(),
        (None, Some(knoop)) => knoop.clone(),
        (None, None) => "not recorded".to_string(),
    }
}

/// The gem data table of Appendix C.
fn markdown_gem_data(rows: &[ReferenceRow]) -> String {
    let cells: Vec<Vec<String>> =
        rows.iter()
            .map(|row| {
                let built_in = built_in_gem_data(&row.name).is_some();
                let facts = &row.gem;
                let missing = if built_in { "not recorded" } else { DASH };
                let sg = built_in_specific_gravity(&row.name)
                    .map_or_else(|| row.sg_text.clone(), |sg| sg_text(&sg));
                vec![
                    row.name.clone(),
                    mohs_cell(facts),
                    facts.toughness.clone().unwrap_or_else(|| {
                        (if built_in { "not graded" } else { DASH }).to_string()
                    }),
                    facts
                        .cleavage
                        .clone()
                        .unwrap_or_else(|| missing.to_string()),
                    facts.parting.clone().unwrap_or_else(|| DASH.to_string()),
                    facts
                        .fracture
                        .clone()
                        .unwrap_or_else(|| missing.to_string()),
                    sg,
                ]
            })
            .collect();
    markdown_rows(
        &[
            "Material",
            "Mohs",
            "Toughness",
            "Cleavage",
            "Parting",
            "Fracture",
            "SG (range)",
        ],
        &cells,
    )
}

/// The built-in material list of the materials chapter.
fn markdown_built_in(catalogue: &Catalogue, rows: &[ReferenceRow]) -> String {
    let cells: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            let gem = catalogue.lookup_exact(&row.name);
            vec![
                row.name.clone(),
                row.ri_text.clone(),
                gem.as_ref()
                    .map_or_else(|| row.birefringence_text.clone(), signed_birefringence),
                row.optic_character.clone(),
                row.sg_text.clone(),
                or_dash(row.gem.hardness.as_ref()),
            ]
        })
        .collect();
    markdown_rows(
        &[
            "Material",
            "n_D",
            "Birefringence (\u{394}n)",
            "Optical character",
            "SG",
            "Hardness (Mohs)",
        ],
        &cells,
    )
}

/// The source list of Appendix C: each source the gem data cites with its address, then the
/// notes where sources differ and the basis notes of values taken from a species or derived.
fn markdown_sources(rows: &[ReferenceRow]) -> String {
    let mut sources: Vec<GemSource> = Vec::new();
    for row in rows {
        if let Some(data) = built_in_gem_data(&row.name) {
            for source in gem_sources(data) {
                if !sources.contains(&source) {
                    sources.push(source);
                }
            }
        }
    }
    let cells: Vec<Vec<String>> = sources
        .iter()
        .map(|source| {
            vec![
                source.citation(),
                source.url().unwrap_or_else(|| DASH.to_string()),
            ]
        })
        .collect();
    let mut text = markdown_rows(&["Source", "Address"], &cells);
    let mut notes = String::new();
    for row in rows {
        let Some(data) = built_in_gem_data(&row.name) else {
            continue;
        };
        for note in data.notes {
            let _ = writeln!(
                notes,
                "- **{}**, {}: {}",
                row.name,
                field_name(note.field),
                note.text
            );
        }
        match data.basis {
            GemBasis::Species => {}
            GemBasis::Inferred(note) | GemBasis::Derived(note) => {
                let _ = writeln!(notes, "- **{}**: {note}", row.name);
            }
        }
        if let Some(note) = sg_basis_note(&row.name) {
            let _ = writeln!(notes, "- **{}**, specific gravity: {note}", row.name);
        }
    }
    if !notes.is_empty() {
        text.push_str("\nNotes where sources differ or a value is derived:\n\n");
        text.push_str(&notes);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{Catalogue, MaterialScale, all_rows, markdown_optics};

    #[test]
    fn markdown_optics_uses_stored_text_when_the_catalogue_has_no_material() {
        let catalogue = Catalogue::default();
        let mut row = all_rows(&catalogue)
            .into_iter()
            .find(|row| row.name == "Diamond")
            .expect("a catalogue reference row");
        let name = "Uncatalogued reference material";
        assert!(catalogue.lookup_exact(name).is_none());
        row.name = name.to_owned();
        row.birefringence_text = "\u{2212}0.012345".to_owned();
        row.dispersion_bg_text = "0.043210".to_owned();
        row.dispersion_fc_text = "0.021234".to_owned();

        for (scale, dispersion) in [
            (MaterialScale::Bg, "0.043210"),
            (MaterialScale::Fc, "0.021234"),
        ] {
            let text = markdown_optics(&catalogue, std::slice::from_ref(&row), scale);
            let mut rows = text.lines().skip(2);
            let line = rows
                .next()
                .and_then(|line| line.strip_prefix("| "))
                .and_then(|line| line.strip_suffix(" |"))
                .expect("one Markdown data row");
            let cells: Vec<_> = line.split(" | ").collect();
            assert_eq!(
                cells,
                [
                    name,
                    row.optic_character.as_str(),
                    row.ri_text.as_str(),
                    "\u{2212}0.012345",
                    dispersion,
                    "\u{2014}",
                ],
                "{text}"
            );
            assert_eq!(rows.next(), None, "{text}");
        }
    }
}
