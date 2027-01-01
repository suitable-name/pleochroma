//! The Color by Direction and Light card and the Absorption Spectrum card.

use super::{
    BandRow, COLOR_CHANGE_DELTA_E, ColorRow, ColorsDetail, SpectrumDetail, SpectrumSeries,
    absorption_at, mm_text, ray_bands, ray_colors, ray_labels, variants::first_source_line,
};
use crate::{
    lch_color::{color_family, lch_of_body_color},
    material_reference::{
        curves::{SPECTRUM_STEPS, spectrum_path, spectrum_wavelength, wavelength_ticks},
        text::count_text,
    },
};
use pleochroma::{
    cast::f64_to_f32,
    color::{
        body_color::{BodyColor, BodyColors, Illuminant, body_colors, color_change_delta_e},
        principal_axes::{PrincipalFrame, face_up_body_color},
    },
    optics::{
        absorption::{AbsorptionBand, BandShape},
        materials::{
            GemMaterial, optics_provenance,
            variants::{
                ColorVariant, TensorRank, VariantProvenance, face_up_swatch, face_up_swatch_path,
                tensor_rank,
            },
        },
    },
};

/// Headroom above the strongest absorption on the spectrum chart.
const ABSORPTION_HEADROOM: f32 = 1.05;

/// The four colors the page needs of one tensor.
struct ColorSet {
    d65: BodyColors,
    lamp: BodyColors,
    face_up_d65: BodyColor,
    face_up_lamp: BodyColor,
}

fn color_set(host: &GemMaterial, variant: &ColorVariant, width: f64) -> ColorSet {
    let path = face_up_swatch_path(variant.unit, f64_to_f32(width));
    let lamp_light = Illuminant::Planckian(3200.0);
    let frame = variant
        .absorption
        .pleochroic()
        .then(|| PrincipalFrame::of_material(host));
    ColorSet {
        d65: body_colors(&variant.absorption, path, Illuminant::D65),
        lamp: body_colors(&variant.absorption, path, lamp_light),
        face_up_d65: face_up_swatch(&variant.absorption, variant.unit, width, host),
        face_up_lamp: face_up_body_color(&variant.absorption, frame.as_ref(), path, lamp_light),
    }
}

pub(super) fn colors_detail(
    host: &GemMaterial,
    variant: &ColorVariant,
    width: f64,
    built_in: bool,
) -> ColorsDetail {
    let set = color_set(host, variant, width);
    let rank = tensor_rank(&variant.absorption);
    let mut rows = Vec::new();
    if rank != TensorRank::Isotropic {
        let labels = ray_labels(host, rank, built_in);
        for ((label, day), lamp) in labels
            .into_iter()
            .zip(ray_colors(&set.d65, rank))
            .zip(ray_colors(&set.lamp, rank))
        {
            rows.push(ColorRow {
                label,
                daylight: day.into(),
                incandescent: lamp.into(),
                face_up: false,
            });
        }
    }
    rows.push(ColorRow {
        label: "Face up".to_owned(),
        daylight: set.face_up_d65.into(),
        incandescent: set.face_up_lamp.into(),
        face_up: true,
    });

    let delta_e = color_change_delta_e(&set.d65, &set.lamp);
    let color_change = delta_e >= COLOR_CHANGE_DELTA_E;
    let assumption = format!(
        "The face-up color assumes the default axis and a {} mm stone; a larger stone is deeper in color.",
        mm_text(width)
    );
    let note = if color_change {
        let daylight = color_family(lch_of_body_color(&set.face_up_d65)).map(str::to_lowercase);
        let warm = color_family(lch_of_body_color(&set.face_up_lamp)).map(str::to_lowercase);
        match (daylight, warm) {
            (Some(day), Some(warm)) => format!(
                "Color change: {day} in daylight, {warm} under incandescent light (3200 K). \
                 {assumption}"
            ),
            _ => format!(
                "Color change in daylight and under incandescent light (3200 K). {assumption}"
            ),
        }
    } else {
        assumption
    };
    ColorsDetail {
        rows,
        delta_e,
        color_change,
        note,
    }
}

fn band_row(ray: &str, band: &AbsorptionBand) -> BandRow {
    let (width_text, shape) = match band.shape {
        BandShape::GaussianEnergy => (
            format!("FWHM {:.0} cm\u{207b}\u{b9}", band.width_nm * 2.354_82),
            "Gaussian in energy",
        ),
        BandShape::GaussianWavelength => (
            format!("\u{3c3} {:.0} nm", band.width_nm),
            "Gaussian in wavelength",
        ),
    };
    BandRow {
        ray: ray.to_owned(),
        center_nm: band.center_nm,
        width_text,
        peak: band.peak,
        peak_text: format!("{:.2}", band.peak),
        shape: shape.to_owned(),
    }
}

pub(super) fn spectrum_detail(
    host: &GemMaterial,
    variant: &ColorVariant,
    width: f64,
    built_in: bool,
) -> SpectrumDetail {
    let tensor = &variant.absorption;
    let rank = tensor_rank(tensor);
    let labels = ray_labels(host, rank, built_in);
    let sets = ray_bands(tensor, rank);
    let path_length = face_up_swatch_path(variant.unit, f64_to_f32(width));
    let swatches = ray_colors(&body_colors(tensor, path_length, Illuminant::D65), rank);

    let curves: Vec<Vec<f32>> = sets
        .iter()
        .map(|bands| {
            (0..=SPECTRUM_STEPS)
                .map(|s| absorption_at(bands, spectrum_wavelength(s)))
                .collect()
        })
        .collect();
    let peak_max = curves
        .iter()
        .flatten()
        .copied()
        .fold(0.0_f32, f32::max)
        .max(f32::MIN_POSITIVE);
    let scale = peak_max * ABSORPTION_HEADROOM;
    let path_f32 = pleochroma::cast::f64_to_f32(path_length);

    let mut series = Vec::new();
    let mut all_bands: Vec<BandRow> = Vec::new();
    for (i, ((label, bands), curve)) in labels.iter().zip(&sets).zip(&curves).enumerate() {
        let absorption: Vec<f32> = curve.iter().map(|a| a / scale).collect();
        let transmission: Vec<f32> = curve.iter().map(|a| (-a * path_f32).exp()).collect();
        let mut rows: Vec<BandRow> = bands.iter().map(|b| band_row(label, b)).collect();
        rows.sort_by(|a, b| b.peak.total_cmp(&a.peak));
        all_bands.extend(rows.iter().cloned());
        series.push(SpectrumSeries {
            label: label.clone(),
            swatch: swatches[i.min(swatches.len() - 1)].srgb,
            ink: i,
            absorption_path: spectrum_path(&absorption),
            transmission_path: spectrum_path(&transmission),
            bands: rows,
        });
    }

    let unit_text = match variant.unit {
        pleochroma::optics::materials::AbsorptionUnit::ModelUnit => "per unit of path at 7 mm",
        pleochroma::optics::materials::AbsorptionUnit::PerMm => "per mm of path",
    };
    let summary = if all_bands.is_empty() {
        "No absorption bands: this material is colorless.".to_owned()
    } else {
        let per = sets.first().map_or(0, |s| s.len());
        let equal = sets.iter().all(|s| s.len() == per);
        let bands = count_text(all_bands.len(), "band", "bands");
        let count = if equal && sets.len() > 1 {
            format!("{bands} ({per} per direction)")
        } else {
            bands
        };
        all_bands.sort_by(|a, b| b.peak.total_cmp(&a.peak));
        let strongest: Vec<String> = all_bands
            .iter()
            .take(4)
            .map(|b| {
                format!(
                    "{} {:.1} nm ({}, {})",
                    b.ray, b.center_nm, b.width_text, b.peak_text
                )
            })
            .collect();
        format!("{count}, {unit_text}. Strongest: {}.", strongest.join(", "))
    };

    let (provenance, estimated) = match &variant.provenance {
        VariantProvenance::MaterialDefault => optics_provenance(&host.name)
            .filter(|_| built_in)
            .map_or((String::new(), false), |p| {
                (p.absorption.to_owned(), p.absorption_estimated)
            }),
        VariantProvenance::BuiltIn {
            sources, estimated, ..
        } => (
            first_source_line(sources).unwrap_or_default().to_owned(),
            *estimated,
        ),
        VariantProvenance::User => ("Saved by you.".to_owned(), false),
    };

    SpectrumDetail {
        series,
        x_ticks: wavelength_ticks(),
        summary,
        provenance,
        estimated,
        variant_label: variant.label.clone(),
        stone_width_mm: width,
        transmission_tooltip: format!(
            "Light that passes through a stone {} mm wide, along each direction.",
            mm_text(width)
        ),
    }
}
