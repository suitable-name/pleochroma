//! Shared fixtures of the primary-data tests (`primary_data_tests`, `primary_data_axis_tests`,
//! `primary_data_caltech_tests`): the parsed reference spectra and the GIA sigma pipeline.

use super::*;
use crate::{
    color::body_color::{Illuminant, body_color},
    optics::absorption::AbsorptionTensor,
};

/// All primary fixtures `(file stem, text)`.
pub(super) const PRIMARY: &[(&str, &str)] = &[
    (
        "caltech_chrysoberyl_grr874_5nm",
        include_str!("../../../data/reference_spectra/caltech_chrysoberyl_grr874_5nm.csv"),
    ),
    (
        "caltech_chrysoberyl_grr874_beta_ch874a_0p717mm",
        include_str!(
            "../../../data/reference_spectra/caltech_chrysoberyl_grr874_beta_ch874a_0p717mm.csv"
        ),
    ),
    (
        "caltech_emerald_grr3570_5nm",
        include_str!("../../../data/reference_spectra/caltech_emerald_grr3570_5nm.csv"),
    ),
    (
        "caltech_olivine_grr418_alpha",
        include_str!("../../../data/reference_spectra/caltech_olivine_grr418_alpha.csv"),
    ),
    (
        "caltech_olivine_grr418_beta",
        include_str!("../../../data/reference_spectra/caltech_olivine_grr418_beta.csv"),
    ),
    (
        "caltech_olivine_grr418_gamma",
        include_str!("../../../data/reference_spectra/caltech_olivine_grr418_gamma.csv"),
    ),
    (
        "caltech_quartz_amethyst_ameth_bo_5nm",
        include_str!("../../../data/reference_spectra/caltech_quartz_amethyst_ameth_bo_5nm.csv"),
    ),
    (
        "caltech_ruby_grr1843_eperpc_0p787mm",
        include_str!("../../../data/reference_spectra/caltech_ruby_grr1843_eperpc_0p787mm.csv"),
    ),
    (
        "caltech_sapphire_grr1020a_eparc_4p289mm",
        include_str!("../../../data/reference_spectra/caltech_sapphire_grr1020a_eparc_4p289mm.csv"),
    ),
    (
        "caltech_sapphire_grr1020a_eperpc_4p289mm",
        include_str!(
            "../../../data/reference_spectra/caltech_sapphire_grr1020a_eperpc_4p289mm.csv"
        ),
    ),
    (
        "caltech_zoisite_grr1265_5nm",
        include_str!("../../../data/reference_spectra/caltech_zoisite_grr1265_5nm.csv"),
    ),
    (
        "caltech_zoisite_grr2292_blue_digest_10nm",
        include_str!(
            "../../../data/reference_spectra/caltech_zoisite_grr2292_blue_digest_10nm.csv"
        ),
    ),
    (
        "gia_cr3plus_sample1110_sigma",
        include_str!("../../../data/reference_spectra/gia_cr3plus_sample1110_sigma.csv"),
    ),
    (
        "gia_v3plus_fe2plus_ti4plus_sigma_5nm",
        include_str!("../../../data/reference_spectra/gia_v3plus_fe2plus_ti4plus_sigma_5nm.csv"),
    ),
];

/// 1 ppma of all atoms in corundum in cm^-3 (GIA 2020 Box A: `5 N_A rho / M`, rho 3.99).
pub(super) const PPMA_CM3: f64 = 1.178e17;
/// Illuminant A.
pub(super) const A: Illuminant = Illuminant::Planckian(2856.0);

/// A parsed primary fixture: header lines, column names (after `lambda_nm`) and numeric rows.
pub(super) struct Table {
    name: String,
    pub(super) header: Vec<String>,
    pub(super) columns: Vec<String>,
    pub(super) rows: Vec<Vec<f64>>,
}

/// One `# appendix2_lab:` line of a GIA fixture: GIA's CALCULATED color.
pub(super) struct Appendix2 {
    pub(super) spec: String,
    pub(super) illuminant: Illuminant,
    pub(super) ppma_cm: f64,
    pub(super) lab: [f64; 3],
}

pub(super) fn table(name: &str) -> Table {
    let (_, text) = PRIMARY
        .iter()
        .find(|(n, _)| *n == name)
        .unwrap_or_else(|| panic!("primary fixture {name}"));
    parse(name, text)
}

pub(super) fn parse(name: &str, text: &str) -> Table {
    let (mut header, mut columns, mut rows) = (Vec::new(), Vec::new(), Vec::new());
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        if line.starts_with('#') {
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
    Table {
        name: name.to_string(),
        header,
        columns,
        rows,
    }
}

impl Table {
    pub(super) fn meta(&self, key: &str) -> Option<&str> {
        self.header
            .iter()
            .find_map(|l| l.strip_prefix(&format!("# {key}:")))
            .map(str::trim)
    }

    pub(super) fn col(&self, name: &str) -> usize {
        self.columns
            .iter()
            .position(|c| c == name)
            .unwrap_or_else(|| panic!("{}: no column {name}", self.name))
            + 1
    }

    /// Column `col` (index into a row) at `lambda`, linearly interpolated, held at the ends.
    pub(super) fn at(&self, col: usize, lambda: f64) -> f64 {
        let r = &self.rows;
        if lambda <= r[0][0] {
            return r[0][col];
        }
        for w in r.windows(2) {
            if lambda <= w[1][0] {
                let t = (lambda - w[0][0]) / (w[1][0] - w[0][0]);
                let step = t * (w[1][col] - w[0][col]);
                return w[0][col] + step;
            }
        }
        r[r.len() - 1][col]
    }

    pub(super) fn appendix2(&self) -> Vec<Appendix2> {
        self.header
            .iter()
            .filter_map(|l| l.strip_prefix("# appendix2_lab:"))
            .map(|l| {
                let p: Vec<&str> = l.split('|').map(str::trim).collect();
                let n = |i: usize| p[i].parse::<f64>().expect("number");
                Appendix2 {
                    spec: p[0].to_string(),
                    illuminant: match p[1] {
                        "D65" => Illuminant::D65,
                        "A" => A,
                        other => panic!("unknown illuminant {other}"),
                    },
                    ppma_cm: n(2),
                    lab: [n(3), n(4), n(5)],
                }
            })
            .collect()
    }
}

pub(super) fn cat() -> &'static ChromophoreCatalogue {
    ChromophoreCatalogue::global()
}

pub(super) fn hue_deg(lab: [f64; 3]) -> f64 {
    lab[2].atan2(lab[1]).to_degrees().rem_euclid(360.0)
}

/// Equivalent absorption coefficient (per mm) of the unpolarised mix `(2 T_o + T_e) / 3`.
fn mix_alpha(alpha_o: f64, alpha_e: f64, path_mm: f64) -> f64 {
    let t_o2 = 2.0 * (-alpha_o * path_mm).exp();
    let t = (t_o2 + (-alpha_e * path_mm).exp()) / 3.0;
    -t.ln() / path_mm
}

/// color of a GIA sigma column pair (`o` / `e` column index or both) at `ppma_cm` ppma*cm of
/// absorbers over a 10 mm path. `which`: `"E_perp_c"`, `"E_par_c"` or `"both"`.
pub(super) fn sigma_lab(
    t: &Table,
    cols: (usize, usize),
    which: &str,
    ppma_cm: f64,
    ill: Illuminant,
) -> [f64; 3] {
    let n = ppma_cm * PPMA_CM3; // 1 cm path: ppma*cm / cm
    let alpha_mm = |l: f64, c: usize| t.at(c, l) * n / 10.0;
    match which {
        "E_perp_c" => body_color(|l| alpha_mm(l, cols.0), 10.0, ill).lab,
        "E_par_c" => body_color(|l| alpha_mm(l, cols.1), 10.0, ill).lab,
        _ => {
            body_color(
                |l| mix_alpha(alpha_mm(l, cols.0), alpha_mm(l, cols.1), 10.0),
                10.0,
                ill,
            )
            .lab
        }
    }
}

/// The corundum Cr recipe of `ppma_cm` ppma*cm of Cr over a 10 mm path (wt% `Cr2O3` through the
/// catalogue's number density).
pub(super) fn cr_recipe(ppma_cm: f64) -> ColorRecipe {
    let n_wt = cat()
        .host("corundum")
        .expect("corundum")
        .n_site_for_unit("wt_pct_oxide:Cr2O3");
    let mut r = ColorRecipe::new("corundum", cat().data_version);
    assert!(r.set_amount("Cr", ppma_cm * PPMA_CM3 / n_wt));
    r
}

pub(super) fn tensor(r: &ColorRecipe) -> AbsorptionTensor {
    resolve(r, cat()).expect("resolves").0
}

/// Absorption coefficient (cm^-1) of the chromophore `id` of `host` for the pol key `pol` at
/// `lambda_nm` and concentration `conc` in the chromophore's unit, straight from the data.
pub(super) fn data_alpha(host: &str, id: &str, pol: &str, lambda_nm: f64, conc: f64) -> f64 {
    let c = cat()
        .host(host)
        .expect("host")
        .chromophores
        .iter()
        .find(|c| c.id == id)
        .expect("chromophore");
    c.usable_bands()
        .map(|b| {
            let w = b.pol.get(pol).copied().unwrap_or(0.0);
            let d = 1e7 / lambda_nm - 1e7 / b.centre_nm;
            let g = (-4.0 * std::f64::consts::LN_2 * (d / b.fwhm_cm1.expect("fwhm")).powi(2)).exp();
            let linear = b.peak_coeff.expect("peak") * conc;
            let quadratic = b.quadratic_coeff.unwrap_or(0.0) * conc * conc;
            w * (linear + quadratic) * g
        })
        .sum()
}

fn ray_alpha(t: &AbsorptionTensor, ray: char, lambda_nm: f64) -> f64 {
    let bands = match ray {
        'o' => &t.o_ray,
        'e' => &t.e_ray,
        _ => t.beta_ray.as_ref().expect("beta ray"),
    };
    f64::from(
        bands
            .iter()
            .map(|b| b.evaluate(crate::cast::f64_to_f32(lambda_nm)))
            .sum::<f32>(),
    )
}

/// color of one ray of `t` over `path_mm`.
pub(super) fn ray_lab(t: &AbsorptionTensor, ray: char, path_mm: f64, ill: Illuminant) -> [f64; 3] {
    body_color(|l| ray_alpha(t, ray, l), path_mm, ill).lab
}
