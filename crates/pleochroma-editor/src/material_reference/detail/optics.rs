//! The Effects card and the Optics card.

use super::{
    ALPHA, DetailRow, EPSILON, EffectsDetail, GAMMA, Kind, MIDDOT, MINUS, OMEGA, OpticsDetail,
    birefringence_at_d,
    index::model_line,
    principal_at,
    summary::{TIP_NOT_ENTERED, missing_row},
};
use crate::material_reference::{
    curves::LINE_D_NM,
    facts::NOT_RECORDED,
    text::{DASH, NONE_TEXT, optic_character_text},
};
use pleochroma::optics::{
    inclusions::{
        bragg::{StructureKind, structure_kind},
        catalogue::presets_for,
    },
    materials::{
        GemMaterial, MaterialLook,
        variants::{ColorVariant, TensorRank, tensor_rank},
    },
};
use pleochroma_cut_core::{critical_angle_deg, material::pattern::typical_patterns};

pub(super) fn effects_detail(name: &str) -> EffectsDetail {
    let inclusion_presets: Vec<String> = presets_for(name)
        .iter()
        .map(|p| p.name.to_owned())
        .collect();
    let look = MaterialLook::of(name);
    let structure_kind = structure_kind(name);
    let structure = structure_kind.map(|k| match k {
        StructureKind::Opal => "Play-of-color".to_owned(),
        StructureKind::Labradorite => "Schiller".to_owned(),
    });
    let sheen = look.inclusion_preset.map(str::to_owned);
    let haze_body = look.haze_sigma_s.map(|_| match structure_kind {
        Some(StructureKind::Opal) => "Milky body".to_owned(),
        Some(StructureKind::Labradorite) => "Translucent body".to_owned(),
        None => "Hazy body".to_owned(),
    });
    let typical_zoning: Vec<String> = typical_patterns(name)
        .iter()
        .map(|p| p.label.to_owned())
        .collect();

    let mut parts: Vec<String> = Vec::new();
    if !inclusion_presets.is_empty() {
        parts.push(format!("Inclusions: {}", inclusion_presets.join(", ")));
    }
    parts.extend(structure.clone());
    if let Some(sheen) = &sheen
        && !inclusion_presets.contains(sheen)
    {
        parts.push(sheen.clone());
    }
    parts.extend(haze_body.clone());
    if !typical_zoning.is_empty() {
        parts.push(format!("Typical zoning: {}", typical_zoning.join(", ")));
    }
    let summary = if parts.is_empty() {
        "No inclusion presets, special looks or typical zoning.".to_owned()
    } else {
        parts.join(&format!(" {MIDDOT} "))
    };
    EffectsDetail {
        inclusion_presets,
        structure,
        sheen,
        haze_body,
        typical_zoning,
        summary,
    }
}

pub(super) fn optics_detail(
    material: &GemMaterial,
    kind: Kind,
    variant: &ColorVariant,
    effects: &EffectsDetail,
    system: &str,
) -> OpticsDetail {
    let at_d = principal_at(material, kind, LINE_D_NM);
    let magnitude = birefringence_at_d(material);
    let birefringence = match kind {
        Kind::Isotropic => NONE_TEXT.to_owned(),
        Kind::Uniaxial => {
            let (n_o, n_e) = (at_d[0], at_d[1]);
            if n_e >= n_o {
                format!("{magnitude:.4} (n{EPSILON} {MINUS} n{OMEGA})")
            } else {
                format!("{magnitude:.4} (n{OMEGA} {MINUS} n{EPSILON})")
            }
        }
        Kind::Biaxial => format!("{magnitude:.4} (n{GAMMA} {MINUS} n{ALPHA})"),
    };
    let critical = critical_angle_text(kind, &at_d);
    let principal = at_d
        .iter()
        .map(|n| format!("{n:.4}"))
        .collect::<Vec<_>>()
        .join(" / ");
    let model = {
        let line = model_line(material, kind);
        line.split(". ").next().unwrap_or_default().to_owned()
    };
    let default_axis = if kind == Kind::Isotropic {
        "Not applicable (isotropic)".to_owned()
    } else {
        let c = material.c_axis.try_normalize().unwrap_or(glam::Vec3::Y);
        let tilt = c.y.abs().clamp(0.0, 1.0).acos().to_degrees();
        if tilt < 1.0 {
            "Through the table".to_owned()
        } else if tilt > 89.0 {
            "In the table plane".to_owned()
        } else {
            format!("Tilted {tilt:.0}\u{b0} from the table normal")
        }
    };
    let pleochroism = match tensor_rank(&variant.absorption) {
        TensorRank::Isotropic => NONE_TEXT,
        TensorRank::Uniaxial => "Dichroic (two colors)",
        TensorRank::Biaxial => "Trichroic (three colors)",
    };
    let list_or = |items: &[String], none: &str| {
        if items.is_empty() {
            none.to_owned()
        } else {
            items.join(", ")
        }
    };
    OpticsDetail {
        rows: vec![
            if system == NOT_RECORDED {
                missing_row("Crystal system", system, TIP_NOT_ENTERED)
            } else {
                DetailRow::new("Crystal system", system)
            },
            DetailRow::new(
                "Optic character",
                optic_character_text(material.optical_character),
            ),
            DetailRow::new("Birefringence", birefringence),
            DetailRow::new("Critical angle", critical),
            DetailRow::new("Principal indices", principal),
            DetailRow::new("Dispersion model", model),
            DetailRow::new("Default axis", default_axis),
            DetailRow::new("Pleochroism", pleochroism),
            DetailRow::new("Inclusions", list_or(&effects.inclusion_presets, NONE_TEXT)),
            DetailRow::new(
                "Color pattern",
                list_or(&effects.typical_zoning, "No typical zoning"),
            ),
        ],
    }
}

/// The Optics card's critical-angle cell: the critical angle at the lowest principal index
/// (`asin(1 / n)` of that index).
///
/// Light polarized along the direction of the lowest index leaves the stone first, so its
/// critical angle is the largest; a pavilion angle two degrees over it is safe for every ray.
/// A birefringent stone names that index beside the angle; an isotropic one is just the angle.
fn critical_angle_text(kind: Kind, at_d: &[f32]) -> String {
    let lowest = at_d
        .iter()
        .copied()
        .enumerate()
        .min_by(|(_, first), (_, second)| first.total_cmp(second));
    let Some((index, lowest)) = lowest else {
        return DASH.to_owned();
    };
    let n = f64::from(lowest);
    if n <= 1.0 {
        return DASH.to_owned();
    }
    let angle = critical_angle_deg(n);
    if kind == Kind::Isotropic {
        return format!("{angle:.1}\u{b0}");
    }
    let labels = kind.labels();
    let label = labels.get(index).map_or("n", String::as_str);
    format!("{angle:.1}\u{b0} (from {label} {n:.4}, the lowest index)")
}
