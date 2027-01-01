//! Text and JSON reports for one material.

use super::{Detail, gem_data_json, gem_lines, optics_json, weight_line};
use crate::format::json_number32;
use pleochroma::optics::materials::GemMaterial;
use serde_json::{Value, json};
use std::fmt::Write as _;

/// The text of one material's report.
pub(super) fn detail_text(detail: &Detail, with_bands: bool) -> String {
    let mut text = format!("{}\n{}\n", detail.name, detail.family);
    text.push_str("\nOptics\n");
    for (label, value) in &detail.optics {
        let _ = writeln!(text, "  {:<29}{value}", format!("{label}:"));
    }
    for (label, value) in &detail.optics_sources {
        let _ = writeln!(text, "  {:<29}{value}", format!("Source, {label}:"));
    }
    text.push_str("\nColors (7 mm stone, face up)\n");
    let width = detail
        .colors
        .iter()
        .map(|(label, _, _)| label.chars().count())
        .max()
        .unwrap_or(0);
    let _ = writeln!(
        text,
        "  {:<width$}  {:<9}  Incandescent (3200 K)",
        "", "Daylight"
    );
    for (label, day, lamp) in &detail.colors {
        let _ = writeln!(text, "  {label:<width$}  {day:<9}  {lamp}");
    }
    if !detail.variants.is_empty() {
        text.push_str("\nColor variants\n");
        for (label, swatch, source, estimated) in &detail.variants {
            let estimate = if *estimated { " (estimated)" } else { "" };
            let source = if source.is_empty() {
                String::new()
            } else {
                format!("  {source}")
            };
            let _ = writeln!(text, "  {label}  {swatch}{estimate}{source}");
        }
    }
    if !detail.effects.is_empty() {
        text.push_str("\nEffects\n");
        for (label, value) in &detail.effects {
            let _ = writeln!(text, "  {:<18}{value}", format!("{label}:"));
        }
    }
    if with_bands {
        text.push_str("\nAbsorption bands\n");
        for (label, bands) in &detail.bands {
            let _ = writeln!(text, "  {label}");
            if bands.is_empty() {
                text.push_str("    none\n");
            }
            for (center, width, peak) in bands {
                let _ = writeln!(text, "    {center:.1} nm  {width}  peak {peak:.4}");
            }
        }
    }
    text.push_str("\nDurability and weight\n");
    for (label, value) in gem_lines(&detail.block) {
        let _ = writeln!(text, "  {:<10}{value}", format!("{label}:"));
    }
    if let Some(sg) = &detail.block.sg_row
        && let Some(line) = weight_line(sg)
    {
        let _ = writeln!(text, "  {:<10}{line}", "Weight:");
    }
    text
}

/// The JSON of one material's report.
pub(super) fn detail_json(detail: &Detail, gem: &GemMaterial, with_bands: bool) -> Value {
    let pair = |entries: &[(String, String)]| -> Value {
        Value::Array(
            entries
                .iter()
                .map(|(label, value)| json!({ "label": label, "value": value }))
                .collect(),
        )
    };
    let bands: Value = if with_bands {
        Value::Array(
            detail
                .bands
                .iter()
                .map(|(ray, bands)| {
                    json!({
                        "ray": ray,
                        "bands": bands
                            .iter()
                            .map(|(center, width, peak)| json!({
                                "center_nm": json_number32(*center, 2),
                                "width": width,
                                "peak": json_number32(*peak, 5),
                            }))
                            .collect::<Vec<_>>(),
                    })
                })
                .collect(),
        )
    } else {
        Value::Null
    };
    json!({
        "name": detail.name,
        "family": detail.family,
        "optics": pair(&detail.optics),
        "optics_figures": optics_json(gem),
        "optics_sources": pair(&detail.optics_sources),
        "colors": detail
            .colors
            .iter()
            .map(|(ray, daylight, incandescent)| json!({
                "ray": ray,
                "daylight": daylight,
                "incandescent": incandescent,
            }))
            .collect::<Vec<_>>(),
        "variants": detail
            .variants
            .iter()
            .map(|(label, swatch, source, estimated)| json!({
                "label": label,
                "swatch": swatch,
                "source": source,
                "estimated": estimated,
            }))
            .collect::<Vec<_>>(),
        "effects": detail
            .effects
            .iter()
            .map(|(label, value)| json!({ "label": label, "value": value }))
            .collect::<Vec<_>>(),
        "bands": bands,
        "gem_data": gem_data_json(&detail.block),
    })
}
