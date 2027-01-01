//! Checks the research spectra of `docs/chromophores/research-2026-10-polarized-spectra*.md`
//! against their own stated CIELAB, using the body-color code.
//!
//! The tables are secondary: their CIELAB is not a fit target (the recipes are fitted to the
//! primary data, see `primary_data_tests`).
//!
//! Every tabulated spectrum is a fixture in `data/reference_spectra/*.csv` (metadata header,
//! `lambda_nm` plus one Napierian alpha column per polarisation, and `# lab:` lines with the
//! research's measured CIELAB). A spectrum is turned into a color exactly as the forward model
//! does: `T = exp(-alpha * L)`, D65 or A (Planckian 2856 K), 380-780 nm at 1 nm, the CIE
//! 1931 2 degree observer, Lab relative to the illuminant's own white.
//!
//! Handling of the sparse lines: a few rows are single points of a narrow line (ruby at 692.8,
//! 694.0 and 694.3 nm, alexandrite at 678.5 and 680.4 nm, emerald at 683.5 nm). Interpolating
//! them linearly with their neighbours would turn a 1 nm line into a triangle 20-80 nm wide.
//! The line-aware reading removes those rows from the continuum, interpolates the continuum
//! linearly, and puts back a Gaussian (in energy) of the stated linewidth with the tabulated
//! excess as peak. The raw (naive) reading is reported next to it.
//! Unpolarised colors: a uniaxial `mean_uniax` is `(2 T_o + T_e) / 3`; a `mean(a,b)` spec is the
//! plain mean of the named columns (light along b of a biaxial crystal vibrates along a and c,
//! so `(T_alpha + T_gamma) / 2`); the three-mode mean (`mean3`) is evaluated next to it for
//! alexandrite.

use crate::color::body_color::{Illuminant, body_color, delta_e_2000};

/// All reference fixtures `(file stem, text)`.
pub(super) const FIXTURES: &[(&str, &str)] = &[
    (
        "alexandrite_natural_russian",
        include_str!("../../../data/reference_spectra/alexandrite_natural_russian.csv"),
    ),
    (
        "amethyst_80ppmw_fe",
        include_str!("../../../data/reference_spectra/amethyst_80ppmw_fe.csv"),
    ),
    (
        "citrine_annealed_amethyst",
        include_str!("../../../data/reference_spectra/citrine_annealed_amethyst.csv"),
    ),
    (
        "corundum_v_0p26wt_v2o3",
        include_str!("../../../data/reference_spectra/corundum_v_0p26wt_v2o3.csv"),
    ),
    (
        "emerald_colombian_muzo",
        include_str!("../../../data/reference_spectra/emerald_colombian_muzo.csv"),
    ),
    (
        "peridot_fo90",
        include_str!("../../../data/reference_spectra/peridot_fo90.csv"),
    ),
    (
        "ruby2_synthesised_0p25wt",
        include_str!("../../../data/reference_spectra/ruby2_synthesised_0p25wt.csv"),
    ),
    (
        "ruby_r1_synthetic_verneuil_0p05wt",
        include_str!("../../../data/reference_spectra/ruby_r1_synthetic_verneuil_0p05wt.csv"),
    ),
    (
        "ruby_r2_synthetic_flux_0p25wt",
        include_str!("../../../data/reference_spectra/ruby_r2_synthetic_flux_0p25wt.csv"),
    ),
    (
        "ruby_r3_mogok_0p72wt",
        include_str!("../../../data/reference_spectra/ruby_r3_mogok_0p72wt.csv"),
    ),
    (
        "sapphire2_moderate_4mm",
        include_str!("../../../data/reference_spectra/sapphire2_moderate_4mm.csv"),
    ),
    (
        "sapphire_s_bas_basaltic",
        include_str!("../../../data/reference_spectra/sapphire_s_bas_basaltic.csv"),
    ),
    (
        "sapphire_s_met_metamorphic",
        include_str!("../../../data/reference_spectra/sapphire_s_met_metamorphic.csv"),
    ),
    (
        "tanzanite_heated_0p38wt_v2o3",
        include_str!("../../../data/reference_spectra/tanzanite_heated_0p38wt_v2o3.csv"),
    ),
    (
        "tanzanite_natural_0p38v_0p12ti",
        include_str!("../../../data/reference_spectra/tanzanite_natural_0p38v_0p12ti.csv"),
    ),
];

/// Single-point lines `(file stem prefix, nm, FWHM in cm^-1)` of the sparse rows.
const LINE_POINTS: &[(&str, f64, f64)] = &[
    ("ruby_r", 692.8, 16.0),
    ("ruby_r", 694.3, 18.0),
    ("ruby2_", 694.0, 18.0),
    ("alexandrite_", 678.5, 12.0),
    ("alexandrite_", 680.4, 12.0),
    ("emerald_", 683.5, 15.0),
];

/// One measured color of the research: the polarisation spec, illuminant, path and Lab.
#[derive(Debug, Clone)]
pub(super) struct LabRef {
    pub spec: String,
    pub illuminant: Illuminant,
    pub illuminant_name: String,
    pub path_cm: f64,
    pub lab: [f64; 3],
}

/// A parsed fixture.
#[derive(Debug, Clone)]
pub(super) struct Spectrum {
    pub name: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<f64>>,
    pub labs: Vec<LabRef>,
    pub header: Vec<String>,
}

/// Parses a fixture CSV.
pub(super) fn parse(name: &str, text: &str) -> Spectrum {
    let (mut header, mut labs, mut columns, mut rows) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        if let Some(rest) = line.strip_prefix("# lab:") {
            let p: Vec<&str> = rest.split('|').map(str::trim).collect();
            let num = |i: usize| p[i].parse::<f64>().expect("lab number");
            let (illuminant, illuminant_name) = match p[1] {
                "D65" => (Illuminant::D65, "D65"),
                "A" => (Illuminant::Planckian(2856.0), "A"),
                other => panic!("unknown illuminant {other}"),
            };
            labs.push(LabRef {
                spec: p[0].to_string(),
                illuminant,
                illuminant_name: illuminant_name.to_string(),
                path_cm: num(2),
                lab: [num(3), num(4), num(5)],
            });
        } else if line.starts_with('#') {
            header.push(line.to_string());
        } else if columns.is_empty() {
            columns = line.split(',').skip(1).map(str::to_string).collect();
        } else {
            rows.push(
                line.split(',')
                    .map(|v| v.parse().expect("number"))
                    .collect(),
            );
        }
    }
    Spectrum {
        name: name.to_string(),
        columns,
        rows,
        labs,
        header,
    }
}

/// All fixtures parsed.
pub(super) fn all() -> Vec<Spectrum> {
    FIXTURES.iter().map(|(n, t)| parse(n, t)).collect()
}

/// Metadata value of a `# key: value` header line.
pub(super) fn meta<'a>(s: &'a Spectrum, key: &str) -> Option<&'a str> {
    s.header
        .iter()
        .find_map(|l| l.strip_prefix(&format!("# {key}:")))
        .map(str::trim)
}

fn energy_gauss(lambda: f64, centre_nm: f64, fwhm_cm1: f64, peak: f64) -> f64 {
    let d = 1e7 / lambda - 1e7 / centre_nm;
    peak * (-4.0 * std::f64::consts::LN_2 * (d / fwhm_cm1).powi(2)).exp()
}

impl Spectrum {
    fn column(&self, name: &str) -> usize {
        self.columns
            .iter()
            .position(|c| c == name)
            .unwrap_or_else(|| panic!("{}: no column {name}", self.name))
    }

    fn line_rows(&self) -> Vec<(f64, f64)> {
        LINE_POINTS
            .iter()
            .filter(|(prefix, _, _)| self.name.starts_with(prefix))
            .map(|&(_, nm, fw)| (nm, fw))
            .collect()
    }

    /// Napierian alpha (cm^-1) of column `col` at `lambda`, linear interpolation of the
    /// tabulated points; `line_aware` removes single-point lines from the continuum and adds
    /// them back as Gaussians.
    pub(super) fn alpha(&self, col: &str, lambda: f64, line_aware: bool) -> f64 {
        let c = self.column(col) + 1;
        let lines = if line_aware {
            self.line_rows()
        } else {
            Vec::new()
        };
        let is_line = |nm: f64| lines.iter().any(|(l, _)| (l - nm).abs() < 0.05);
        let pts: Vec<(f64, f64)> = self
            .rows
            .iter()
            .filter(|r| !is_line(r[0]))
            .map(|r| (r[0], r[c]))
            .collect();
        let continuum = |x: f64| -> f64 {
            if x <= pts[0].0 {
                return pts[0].1;
            }
            for w in pts.windows(2) {
                if x <= w[1].0 {
                    let t = (x - w[0].0) / (w[1].0 - w[0].0);
                    let rise = t * (w[1].1 - w[0].1);
                    return w[0].1 + rise;
                }
            }
            pts[pts.len() - 1].1
        };
        let mut a = continuum(lambda);
        for (nm, fwhm) in &lines {
            let row = self.rows.iter().find(|r| (r[0] - nm).abs() < 0.05);
            if let Some(r) = row {
                let excess = (r[c] - continuum(*nm)).max(0.0);
                a += energy_gauss(lambda, *nm, *fwhm, excess);
            }
        }
        a
    }

    /// Body color of a polarisation spec at path `path_cm` (see the module docs).
    pub(super) fn lab(
        &self,
        spec: &str,
        ill: Illuminant,
        path_cm: f64,
        line_aware: bool,
    ) -> [f64; 3] {
        let cols: Vec<String> = if spec == "mean_uniax" {
            vec!["E_perp_c".into(), "E_par_c".into()]
        } else if let Some(inner) = spec.strip_prefix("mean(") {
            inner
                .trim_end_matches(')')
                .split(',')
                .map(str::to_string)
                .collect()
        } else if spec == "mean3" {
            vec![
                "alpha_par_c".into(),
                "beta_par_b".into(),
                "gamma_par_a".into(),
            ]
        } else {
            vec![spec.to_string()]
        };
        let weights: Vec<f64> = if spec == "mean_uniax" {
            vec![2.0 / 3.0, 1.0 / 3.0]
        } else {
            vec![1.0 / cols.len() as f64; cols.len()]
        };
        let path_mm = path_cm * 10.0;
        // body_color takes alpha per mm; the (possibly polarisation-averaged) transmittance is
        // expressed as the equivalent alpha so the very same colorimetry code runs.
        let eq_alpha = |lambda: f64| -> f64 {
            let t: f64 = cols
                .iter()
                .zip(&weights)
                .map(|(c, w)| w * (-self.alpha(c, lambda, line_aware) * path_cm).exp())
                .sum();
            -t.max(1e-300).ln() / path_mm
        };
        body_color(eq_alpha, path_mm, ill).lab
    }
}

/// `(sample, spec, illuminant, path_cm, dE00 with lines handled, dE00 raw)` for every measured
/// color of every fixture.
pub(super) fn validation_table() -> Vec<(String, LabRef, f64, f64)> {
    let mut out = Vec::new();
    for s in all() {
        for l in &s.labs {
            let aware = delta_e_2000(l.lab, s.lab(&l.spec, l.illuminant, l.path_cm, true));
            let raw = delta_e_2000(l.lab, s.lab(&l.spec, l.illuminant, l.path_cm, false));
            out.push((s.name.clone(), l.clone(), aware, raw));
        }
    }
    out
}

#[cfg(test)]
mod tests;
