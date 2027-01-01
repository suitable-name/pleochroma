//! The Refractive Index card: the curves of every principal index, their ticks and the readout.

use std::fmt::Write as _;

use super::{
    ALPHA, BETA, EN_DASH, EPSILON, GAMMA, IndexSample, IndexSeries, Kind, MIDDOT, OMEGA,
    RefractiveIndexDetail, principal_at,
};
use crate::material_reference::curves::{
    CURVE_STEPS, LINE_D_NM, fraunhofer_guides, index_samples_path, index_ticks, index_wavelength,
    shared_index_range, wavelength_ticks, x_of_wavelength,
};
use pleochroma::optics::{dispersion::DispersionModel, materials::GemMaterial};

const fn curve_kind_name(model: &DispersionModel) -> &'static str {
    match model {
        DispersionModel::Cauchy { .. } => "Cauchy",
        DispersionModel::Sellmeier1 { .. } | DispersionModel::Sellmeier3 { .. } => "Sellmeier",
    }
}

pub(super) fn model_line(material: &GemMaterial, kind: Kind) -> String {
    let base = curve_kind_name(&material.dispersion);
    let curves = match kind {
        Kind::Isotropic => format!("{base} curve"),
        Kind::Uniaxial => match material.uniaxial_extraordinary_dispersion {
            Some(e) if curve_kind_name(&e) == base => format!("{base}, per direction"),
            Some(e) => format!(
                "{base} for {OMEGA}, {} for {EPSILON}, per direction",
                curve_kind_name(&e)
            ),
            None => format!("{base} for {OMEGA}; {EPSILON} follows at a constant offset"),
        },
        Kind::Biaxial => match material.biaxial_principal_dispersion {
            Some(pair) if pair.iter().all(|m| curve_kind_name(m) == base) => {
                format!("{base}, per direction")
            }
            Some(_) => format!("{base} for {BETA}; {ALPHA} and {GAMMA} on their own curves"),
            None => format!("{base} for {BETA}; {ALPHA} and {GAMMA} follow at constant offsets"),
        },
    };
    format!(
        "{curves}. These are the model's curves. Lines B to G mark the wavelengths the dispersion figures use."
    )
}

pub(super) fn refractive_index_detail(material: &GemMaterial, kind: Kind) -> RefractiveIndexDetail {
    let labels = kind.labels();
    let per_step: Vec<Vec<f32>> = (0..=CURVE_STEPS)
        .map(|s| principal_at(material, kind, index_wavelength(s)))
        .collect();
    let curves: Vec<Vec<f32>> = (0..labels.len())
        .map(|i| per_step.iter().map(|at| at[i.min(at.len() - 1)]).collect())
        .collect();
    let (bottom, top) = shared_index_range(&curves);
    let at_d = principal_at(material, kind, LINE_D_NM);
    let series = labels
        .iter()
        .zip(&curves)
        .enumerate()
        .map(|(i, (label, samples))| {
            let nd = at_d[i.min(at_d.len() - 1)];
            IndexSeries {
                label: label.clone(),
                nd_text: format!("{nd:.4}"),
                nd,
                path: index_samples_path(samples, bottom, top),
                ink: i,
            }
        })
        .collect();
    let samples = per_step
        .iter()
        .enumerate()
        .map(|(step, indices)| {
            let wavelength_nm = index_wavelength(u16::try_from(step).unwrap_or(0));
            IndexSample {
                wavelength_nm,
                x: x_of_wavelength(wavelength_nm),
                indices: indices.clone(),
            }
        })
        .collect();

    let n_d = material.dispersion.n_d();
    let letter = match kind {
        Kind::Isotropic => String::new(),
        Kind::Uniaxial => format!(" ({OMEGA})"),
        Kind::Biaxial => format!(" ({BETA})"),
    };
    let mut readout = format!(
        "nD {n_d:.4}{letter} {MIDDOT} Dispersion B{EN_DASH}G {:.4}, F{EN_DASH}C {:.4}",
        material.dispersion.delta_b_g(),
        material.dispersion.delta_f_c()
    );
    if let Some(abbe) = material.dispersion.abbe_number() {
        let _ = write!(readout, " {MIDDOT} Abbe {abbe:.1}");
    }

    RefractiveIndexDetail {
        series,
        y_ticks: index_ticks(bottom, top),
        x_ticks: wavelength_ticks(),
        guides: fraunhofer_guides().to_vec(),
        top,
        bottom,
        readout,
        model_line: model_line(material, kind),
        samples,
    }
}
