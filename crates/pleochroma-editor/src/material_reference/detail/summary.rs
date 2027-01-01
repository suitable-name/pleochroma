//! The Durability and Cutting card, the weight comparison, the header and the sources.

use super::{
    ColorPair, ColorsDetail, DetailChip, DetailHeader, DetailRow, DurabilityDetail, EN_DASH,
    MIDDOT, RefractiveIndexDetail, SourceGroup, WeightDetail, birefringence_at_d, mm_text,
};
use crate::material_reference::{
    facts::{CustomGemData, GemFacts, NOT_GRADED, NOT_RECORDED},
    rows::{Origin, usable_sg},
    text::{NONE_TEXT, dispersion_chip_text, family_line_with_data, sg_basis_note},
};
use pleochroma::optics::{
    dispersion::{LINE_B_NM, LINE_G_NM},
    materials::{
        GemMaterial, OpticalCharacter, optics_provenance,
        variants::{ColorVariant, VariantProvenance},
    },
};
use pleochroma_cut_core::{
    carat_weight,
    material::{GemField, MaterialLookup, built_in_gem_data, built_in_specific_gravity},
};

/// The tooltip of a missing built-in value.
const TIP_NO_SOURCE: &str = "No gemological source gives this value.";
/// The tooltip of a toughness no source grades.
const TIP_NOT_GRADED: &str = "No published toughness grade for this material.";
/// The tooltip of a custom material's empty value.
pub(super) const TIP_NOT_ENTERED: &str = "You have not entered this value.";

pub(super) fn missing_row(label: &str, value: &str, tooltip: &str) -> DetailRow {
    DetailRow {
        label: label.to_owned(),
        value: value.to_owned(),
        tooltip: tooltip.to_owned(),
        missing: true,
        ..DetailRow::default()
    }
}

pub(super) fn durability_detail(
    material: &GemMaterial,
    built_in: bool,
    facts: GemFacts,
) -> DurabilityDetail {
    let data = built_in
        .then(|| built_in_gem_data(&material.name))
        .flatten();
    let tip = if built_in {
        TIP_NO_SOURCE
    } else {
        TIP_NOT_ENTERED
    };
    let field_note = |field: GemField| -> String {
        data.map_or_default(|d| {
            d.notes
                .iter()
                .filter(|n| n.field == field)
                .map(|n| n.text)
                .collect::<Vec<_>>()
                .join(" ")
        })
    };
    let with_note = |mut row: DetailRow, field: GemField| {
        row.note = field_note(field);
        row
    };

    let mut rows = Vec::new();
    rows.push(with_note(
        facts.hardness_line().map_or_else(
            || missing_row("Hardness", NOT_RECORDED, tip),
            |v| DetailRow::new("Hardness", v),
        ),
        GemField::Hardness,
    ));
    rows.push(with_note(
        facts.toughness.as_deref().map_or_else(
            || {
                if built_in && data.is_some() {
                    missing_row("Toughness", NOT_GRADED, TIP_NOT_GRADED)
                } else {
                    missing_row("Toughness", NOT_RECORDED, tip)
                }
            },
            |v| DetailRow::new("Toughness", v),
        ),
        GemField::Toughness,
    ));
    rows.push(with_note(
        facts.cleavage.as_deref().map_or_else(
            || missing_row("Cleavage", NOT_RECORDED, tip),
            |v| DetailRow::new("Cleavage", v),
        ),
        GemField::Cleavage,
    ));
    if let Some(parting) = facts.parting.as_deref() {
        rows.push(with_note(
            DetailRow::new("Parting", parting),
            GemField::Parting,
        ));
    }
    rows.push(with_note(
        facts.fracture.as_deref().map_or_else(
            || missing_row("Fracture", NOT_RECORDED, tip),
            |v| DetailRow::new("Fracture", v),
        ),
        GemField::Fracture,
    ));

    let row_notes: Vec<&str> = data.map_or_default(|d| d.notes.iter().map(|n| n.text).collect());
    let notes: Vec<String> = facts
        .notes
        .iter()
        .filter(|n| !row_notes.contains(&n.as_str()))
        .cloned()
        .collect();
    let sources = if facts.sources.is_empty() {
        String::new()
    } else if facts.user_entered {
        format!("Sources: {}.", facts.sources.join("; "))
    } else {
        format!(
            "Sources: {}. Values are typical for the species.",
            facts.sources.join("; ")
        )
    };
    DurabilityDetail {
        mohs_range: facts.hardness_range,
        mohs_fill: facts
            .hardness_range
            .map(|(_, hi)| (hi / 10.0).clamp(0.0, 1.0)),
        care: facts.care.join(" "),
        facts,
        rows,
        notes,
        sources,
    }
}

pub(super) fn weight_detail(
    material: &GemMaterial,
    built_in: bool,
    lookup: &dyn MaterialLookup,
    ctx: &super::DetailContext,
    width: f64,
) -> WeightDetail {
    let (sg, range, basis_note) = if built_in {
        let shown = built_in_specific_gravity(&material.name)
            .and_then(|s| usable_sg(Some(s.representative)).map(|sg| (sg, s.range)));
        match shown {
            Some((sg, range)) => (Some(sg), Some(range), sg_basis_note(&material.name)),
            None => (None, None, None),
        }
    } else {
        let sg = usable_sg(
            ctx.custom_sg
                .or_else(|| lookup.specific_gravity(&material.name)),
        );
        (sg, sg.map(|s| (s, s)), None)
    };
    let Some(sg) = sg else {
        return WeightDetail {
            sg_text: NOT_RECORDED.to_owned(),
            sg: None,
            vs_diamond_percent: None,
            line: NOT_RECORDED.to_owned(),
            basis_note,
            design_line: None,
        };
    };
    let sg_text = match range {
        Some((lo, hi)) if (hi - lo).abs() > 1e-9 => {
            format!("{sg:.2} ({lo:.2}{EN_DASH}{hi:.2})")
        }
        _ => format!("{sg:.2}"),
    };
    let diamond = usable_sg(built_in_specific_gravity("Diamond").map(|d| d.representative));
    let percent =
        diamond.map(|diamond| pleochroma::cast::f64_to_i32(((sg / diamond - 1.0) * 100.0).round()));
    let comparison = percent.map(|p| match p {
        0 => "the same weight as diamond at the same size".to_owned(),
        p if p > 0 => format!("{p} % heavier than diamond at the same size"),
        p => format!("{} % lighter than diamond at the same size", -p),
    });
    let design_line = ctx.design_volume.filter(|v| *v > 0.0).map(|volume| {
        format!(
            "This design: about {:.2} ct at {} mm",
            carat_weight(volume, sg),
            mm_text(width)
        )
    });
    WeightDetail {
        line: comparison.map_or_else(
            || sg_text.clone(),
            |comparison| format!("{sg_text}: {comparison}"),
        ),
        sg_text,
        sg: Some(sg),
        vs_diamond_percent: percent,
        basis_note,
        design_line,
    }
}

pub(super) fn header_detail(
    material: &GemMaterial,
    built_in: bool,
    ri: &RefractiveIndexDetail,
    colors: &ColorsDetail,
    durability: &DurabilityDetail,
    weight: &WeightDetail,
    custom: Option<&CustomGemData>,
) -> DetailHeader {
    let pair = ColorPair::of(colors);
    let data = built_in
        .then(|| built_in_gem_data(&material.name))
        .flatten();
    let origin = Origin::of(!built_in, data);
    let mut family = family_line_with_data(material, origin, custom);
    if let Some(d) = data
        && !d.species.eq_ignore_ascii_case(&material.name)
    {
        family = format!("{} {MIDDOT} {family}", d.species);
    }

    let lowest = ri.series.iter().map(|s| s.nd).fold(f32::INFINITY, f32::min);
    let highest = ri
        .series
        .iter()
        .map(|s| s.nd)
        .fold(f32::NEG_INFINITY, f32::max);
    let ri_text = if (highest - lowest).abs() < 0.0005 {
        format!("RI {lowest:.3}")
    } else {
        format!("RI {lowest:.3}{EN_DASH}{highest:.3}")
    };
    let biref = if material.optical_character == OpticalCharacter::Isotropic {
        NONE_TEXT.to_owned()
    } else {
        format!("{:.3}", birefringence_at_d(material))
    };
    let chip = |text: String, tooltip: &str| DetailChip {
        text,
        tooltip: tooltip.to_owned(),
        highlight: false,
    };
    let mut chips = vec![
        chip(
            ri_text,
            "Principal refractive indices at the D line (the model's curve).",
        ),
        chip(format!("Biref. {biref}"), ""),
        chip(
            format!("Disp. {} (B{EN_DASH}G)", dispersion_chip_text(material)),
            &format!(
                "Dispersion: n at {LINE_G_NM} nm minus n at {LINE_B_NM} nm, from this material's index curve."
            ),
        ),
    ];
    if weight.sg.is_some() {
        chips.push(chip(format!("SG {:.2}", weight.sg.unwrap_or_default()), ""));
    }
    if let Some(hardness) = durability.facts.hardness.as_deref() {
        chips.push(chip(format!("Mohs {hardness}"), ""));
    }
    if pair.color_change {
        chips.push(DetailChip {
            text: "Color change".to_owned(),
            tooltip: colors.note.clone(),
            highlight: true,
        });
    }
    DetailHeader {
        name: material.name.clone(),
        family_line: family,
        swatch_daylight: pair.daylight,
        swatch_incandescent: pair.lamp,
        chips,
        color_change: pair.color_change,
    }
}

pub(super) fn source_groups(
    material: &GemMaterial,
    built_in: bool,
    variant: &ColorVariant,
    durability: &DurabilityDetail,
    weight: &WeightDetail,
) -> Vec<SourceGroup> {
    let mut groups = Vec::new();
    let provenance = optics_provenance(&material.name).filter(|_| built_in);
    if let Some(p) = provenance {
        groups.push(SourceGroup {
            title: "Optics".to_owned(),
            lines: vec![format!("Refractive index: {}", p.dispersion)],
        });
    }
    let color_lines: Vec<String> = match &variant.provenance {
        VariantProvenance::MaterialDefault => provenance.map_or_default(|p| {
            let mut line = format!("Absorption: {}", p.absorption);
            if p.absorption_estimated {
                line.push_str(" (partly estimated)");
            }
            vec![line]
        }),
        VariantProvenance::BuiltIn {
            sources, estimated, ..
        } => {
            let mut lines: Vec<String> = sources.clone();
            if *estimated {
                lines.push("Estimated, not a fit to a measured spectrum.".to_owned());
            }
            lines
        }
        VariantProvenance::User => vec!["Saved by you.".to_owned()],
    };
    if !color_lines.is_empty() {
        groups.push(SourceGroup {
            title: "Color".to_owned(),
            lines: color_lines,
        });
    }
    if !durability.facts.sources.is_empty() {
        groups.push(SourceGroup {
            title: "Gem data".to_owned(),
            lines: durability.facts.sources.clone(),
        });
    }
    if let Some(note) = &weight.basis_note {
        groups.push(SourceGroup {
            title: "Specific gravity".to_owned(),
            lines: vec![note.clone()],
        });
    }
    groups
}
