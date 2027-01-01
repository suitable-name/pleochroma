//! The strong UV-edge bands of the shipped color variants against the reference spectra
//! their fit records cite. The reader here rebuilds each ray's reference from the CSVs and
//! prints the tail of the edge band at 380 to 430 nm.

use super::{
    ColorVariant, data,
    tests_data_file_rules::{FILES, variant},
};
use crate::optics::absorption::AbsorptionBand;

/// The reference spectra the UV-edge entries cite, embedded by file name.
const SPECTRA: [(&str, &str); 18] = [
    (
        "variant_chrysoberyl_yellow_grr171_beta_1p193mm.csv",
        include_str!(
            "../../../../data/reference_spectra/variant_chrysoberyl_yellow_grr171_beta_1p193mm.csv"
        ),
    ),
    (
        "gia_dubinsky2020_corundum_six_chromophores_sigma_1nm.csv",
        include_str!(
            "../../../../data/reference_spectra/gia_dubinsky2020_corundum_six_chromophores_sigma_1nm.csv"
        ),
    ),
    (
        "variant_tanzanite_unheated_gamma.csv",
        include_str!("../../../../data/reference_spectra/variant_tanzanite_unheated_gamma.csv"),
    ),
    (
        "caltech_chrysoberyl_grr874_beta_ch874a_0p717mm.csv",
        include_str!(
            "../../../../data/reference_spectra/caltech_chrysoberyl_grr874_beta_ch874a_0p717mm.csv"
        ),
    ),
    (
        "citrine_annealed_amethyst.csv",
        include_str!("../../../../data/reference_spectra/citrine_annealed_amethyst.csv"),
    ),
    (
        "variant_heliodor_golden_grr309_eperpc.csv",
        include_str!(
            "../../../../data/reference_spectra/variant_heliodor_golden_grr309_eperpc.csv"
        ),
    ),
    (
        "variant_aquamarine_santa_maria_grr1780_eperpc.csv",
        include_str!(
            "../../../../data/reference_spectra/variant_aquamarine_santa_maria_grr1780_eperpc.csv"
        ),
    ),
    (
        "variant_topaz_blue_natural_gia3828_gamma.csv",
        include_str!(
            "../../../../data/reference_spectra/variant_topaz_blue_natural_gia3828_gamma.csv"
        ),
    ),
    (
        "variant_topaz_blue_natural_gia3828_beta.csv",
        include_str!(
            "../../../../data/reference_spectra/variant_topaz_blue_natural_gia3828_beta.csv"
        ),
    ),
    (
        "variant_topaz_blue_irradiated_grr1632_gamma.csv",
        include_str!(
            "../../../../data/reference_spectra/variant_topaz_blue_irradiated_grr1632_gamma.csv"
        ),
    ),
    (
        "variant_topaz_blue_irradiated_grr1632_beta.csv",
        include_str!(
            "../../../../data/reference_spectra/variant_topaz_blue_irradiated_grr1632_beta.csv"
        ),
    ),
    (
        "variant_tourmaline_yellow_grr1935_yellow_eparc.csv",
        include_str!(
            "../../../../data/reference_spectra/variant_tourmaline_yellow_grr1935_yellow_eparc.csv"
        ),
    ),
    (
        "variant_andalusite_fe_ti_brazil_light_zone_beta.csv",
        include_str!(
            "../../../../data/reference_spectra/variant_andalusite_fe_ti_brazil_light_zone_beta.csv"
        ),
    ),
    (
        "variant_andalusite_v_cr_llano_gamma.csv",
        include_str!("../../../../data/reference_spectra/variant_andalusite_v_cr_llano_gamma.csv"),
    ),
    (
        "variant_andalusite_v_cr_llano_beta.csv",
        include_str!("../../../../data/reference_spectra/variant_andalusite_v_cr_llano_beta.csv"),
    ),
    (
        "caltech_olivine_grr418_alpha.csv",
        include_str!("../../../../data/reference_spectra/caltech_olivine_grr418_alpha.csv"),
    ),
    (
        "caltech_olivine_grr418_beta.csv",
        include_str!("../../../../data/reference_spectra/caltech_olivine_grr418_beta.csv"),
    ),
    (
        "variant_zoisite_green_beta.csv",
        include_str!("../../../../data/reference_spectra/variant_zoisite_green_beta.csv"),
    ),
];

/// The constant a fit record removes from a recorded spectrum before it scales it.
#[derive(Clone, Copy)]
enum Baseline {
    /// Decadic absorbance, removed from the recorded value (the corundum and garnet records, the
    /// calibration records).
    Absorbance(f32),
    /// Napierian per mm, removed after the conversion (the beryl / topaz / tourmaline /
    /// andalusite record states its constants in mm^-1).
    PerMm(f32),
}

impl Baseline {
    /// True for the absorbance baseline 0, the only one an alpha or sigma table takes.
    fn is_none(self) -> bool {
        matches!(self, Self::Absorbance(b) if b == 0.0)
    }
}

/// One measured part of a row's reference: the CSV, its value column, the constant the fit
/// record removes from it and the factor the fit record states, into the entry's per-mm unit.
pub(super) struct Part {
    csv: &'static str,
    column: &'static str,
    baseline: Baseline,
    factor: f32,
}

const fn part(csv: &'static str, column: &'static str, baseline: Baseline, factor: f32) -> Part {
    Part {
        csv,
        column,
        baseline,
        factor,
    }
}

/// One strong UV-edge band and the reference its fit record builds for that ray.
pub(super) struct UvEdgeRow {
    pub(super) material: &'static str,
    pub(super) key: &'static str,
    pub(super) ray: &'static str,
    pub(super) centre: f32,
    /// The measured parts; empty when no spectrum determines that ray.
    pub(super) parts: &'static [Part],
    /// Centres of bands of that ray which the fit record adds from another source than `parts`
    /// (an estimated chromophore part); the row's model leaves them out.
    added: &'static [f32],
}

const fn edge(
    material: &'static str,
    key: &'static str,
    ray: &'static str,
    centre: f32,
    parts: &'static [Part],
) -> UvEdgeRow {
    UvEdgeRow {
        material,
        key,
        ray,
        centre,
        parts,
        added: &[],
    }
}

/// Face-up path of a 7 mm stone in mm (fit records, "Path used"), the value of
/// `face_up_swatch_path(PerMm, 7.0)`; a `const` is needed for the factors below.
const FACE_UP_MM: f32 = 9.905;
/// Corundum / chrysoberyl record, "Convention of the strengths": a Caltech strength is an optical
/// depth over 0.88 cm, stored per mm of the face-up path.
const CALTECH_088: f32 = 8.8 / FACE_UP_MM;
/// The same record: 1 ppma cm of a GIA cross section (cm^2) per mm of the face-up path
/// (1 ppma = 1.178e17 cm^-3).
const GIA_PPMA_CM: f32 = 1.178e17 / FACE_UP_MM;

const GIA_SIGMA: &str = "gia_dubinsky2020_corundum_six_chromophores_sigma_1nm.csv";
const CITRINE: &str = "citrine_annealed_amethyst.csv";
const HELIODOR_CSV: &str = "variant_heliodor_golden_grr309_eperpc.csv";
const TOPAZ_3828_GAMMA: &str = "variant_topaz_blue_natural_gia3828_gamma.csv";
const TOPAZ_3828_BETA: &str = "variant_topaz_blue_natural_gia3828_beta.csv";
const TOPAZ_1632_GAMMA: &str = "variant_topaz_blue_irradiated_grr1632_gamma.csv";
const TOPAZ_1632_BETA: &str = "variant_topaz_blue_irradiated_grr1632_beta.csv";
const ANDALUSITE_V_GAMMA: &str = "variant_andalusite_v_cr_llano_gamma.csv";
const ANDALUSITE_V_BETA: &str = "variant_andalusite_v_cr_llano_beta.csv";

/// The golden heliodor spectrum (E perp c) of fit record F2 (`helio309_o`) at `factor`.
const fn heliodor_o(factor: f32) -> Part {
    part(HELIODOR_CSV, "A", Baseline::PerMm(0.028), factor)
}

/// The Mn3+ bands the morganite fits add to the heliodor edge (red beryl fit, no UV edge).
const MORGANITE_MN: &[f32] = &[495.9, 554.6];
/// The Mn3+ bands the andalusite.greener estimate adds to the Fe-Ti fit.
const ANDALUSITE_MN: &[f32] = &[426.0, 455.0, 702.0];

/// The strong UV-edge bands: material, entry key, ray, centre and the measured
/// parts the entry's fit record builds that ray's reference from (an empty slice: no spectrum
/// determines that ray). Each row's reference follows the fit record line named in its comment.
pub(super) const UV_EDGE_ROWS: &[UvEdgeRow] = &[
    // Fit record F3-20, lines 739-740: 1.3 x (A - 0.046) of the gamma file.
    edge(
        "Tanzanite",
        "tanzanite.unheated",
        "e_ray",
        365.88,
        &[part(
            "variant_tanzanite_unheated_gamma.csv",
            "A",
            Baseline::Absorbance(0.046),
            1.3,
        )],
    ),
    // Entry sources line 288, fit record lines 8 and 225: the GIA Fe2+-Ti4+ cross section at
    // 7 ppma cm plus the Fe3+ cross section at 1800 ppma cm.
    edge(
        "Sapphire",
        "sapphire.green",
        "o_ray",
        312.0,
        &[
            part(
                GIA_SIGMA,
                "FeTi_perp",
                Baseline::Absorbance(0.0),
                7.0 * GIA_PPMA_CM,
            ),
            part(
                GIA_SIGMA,
                "Fe3_perp",
                Baseline::Absorbance(0.0),
                1800.0 * GIA_PPMA_CM,
            ),
        ],
    ),
    // Fit record line 471: the alpha ray is unmeasured (built from the gamma ray), no spectrum.
    edge("Alexandrite", "alexandrite.sri_lankan", "o_ray", 295.7, &[]),
    // Fit record lines 8, 471 and 515: 0.06 x (A_874beta - 0.1108) + 0.35 x (A_171beta - 0.2618),
    // each over the 0.88 cm convention.
    edge(
        "Alexandrite",
        "alexandrite.sri_lankan",
        "beta_ray",
        343.7,
        &[
            part(
                "caltech_chrysoberyl_grr874_beta_ch874a_0p717mm.csv",
                "A_beta",
                Baseline::Absorbance(0.1108),
                0.06 * CALTECH_088,
            ),
            part(
                "variant_chrysoberyl_yellow_grr171_beta_1p193mm.csv",
                "A",
                Baseline::Absorbance(0.2618),
                0.35 * CALTECH_088,
            ),
        ],
    ),
    // Entry sources line 98, fit record line 156: 7.0 x the unpolarised table, both rays.
    edge(
        "Citrine",
        "citrine.madeira",
        "o_ray",
        334.06,
        &[part(CITRINE, "unpolarised", Baseline::Absorbance(0.0), 7.0)],
    ),
    edge(
        "Citrine",
        "citrine.madeira",
        "e_ray",
        334.06,
        &[part(CITRINE, "unpolarised", Baseline::Absorbance(0.0), 7.0)],
    ),
    // Entry sources (toml:63), fit record F1:84 and F1:8: the GIA Fe3+ cross section at 1.7 ppma cm.
    edge(
        "Sapphire",
        "sapphire.yellow",
        "o_ray",
        250.0,
        &[part(
            GIA_SIGMA,
            "hFe3_perp",
            Baseline::Absorbance(0.0),
            1.7 * GIA_PPMA_CM,
        )],
    ),
    // Entry sources (toml:88), fit record F1:103: the same cross section at 3.4 ppma cm.
    edge(
        "Sapphire",
        "sapphire.golden_yellow",
        "o_ray",
        250.0,
        &[part(
            GIA_SIGMA,
            "hFe3_perp",
            Baseline::Absorbance(0.0),
            3.4 * GIA_PPMA_CM,
        )],
    ),
    // Fit record F2:27 (`helio309_o`) and F2:222: 2.296 x the golden heliodor file (0.028 per mm).
    edge(
        "Emerald",
        "emerald.heliodor",
        "o_ray",
        295.5,
        &[heliodor_o(2.296)],
    ),
    edge(
        "Aquamarine",
        "aquamarine.heliodor",
        "o_ray",
        295.5,
        &[heliodor_o(2.296)],
    ),
    edge(
        "Morganite",
        "morganite.heliodor",
        "o_ray",
        295.5,
        &[heliodor_o(2.296)],
    ),
    // Fit record F2:342 and F2:344: 0.5 x (A - 0.16) of the Santa Maria file.
    edge(
        "Aquamarine",
        "aquamarine.santa_maria",
        "o_ray",
        340.0,
        &[part(
            "variant_aquamarine_santa_maria_grr1780_eperpc.csv",
            "A",
            Baseline::Absorbance(0.16),
            0.5,
        )],
    ),
    // Fit record F2:27 and F2:437: the heliodor edge at 0.1752 / 2; the two Mn3+ bands come from
    // the red beryl fit and are not in the heliodor trace.
    UvEdgeRow {
        added: MORGANITE_MN,
        ..edge(
            "Morganite",
            "morganite.pink",
            "o_ray",
            295.5,
            &[heliodor_o(0.0876)],
        )
    },
    // Fit record F2:27 and F2:480 (second factor): the heliodor edge at 0.6199 / 2.
    UvEdgeRow {
        added: MORGANITE_MN,
        ..edge(
            "Morganite",
            "morganite.peach",
            "o_ray",
            295.5,
            &[heliodor_o(0.31)],
        )
    },
    // Fit record F2:676 and F2:678: 1.5 x the gamma file with the constant -0.006 per mm.
    edge(
        "Topaz",
        "topaz.sky",
        "e_ray",
        285.0,
        &[part(TOPAZ_3828_GAMMA, "A", Baseline::PerMm(-0.006), 1.5)],
    ),
    // Fit record F2:723 and F2:725, calibration record 339 and 341: 0.46 x (A - 0.035) of the
    // gamma file and 0.46 x (A - 0.014) of the beta file.
    edge(
        "Topaz",
        "topaz.swiss",
        "e_ray",
        300.0,
        &[part(
            TOPAZ_1632_GAMMA,
            "A",
            Baseline::Absorbance(0.035),
            0.46,
        )],
    ),
    edge(
        "Topaz",
        "topaz.swiss",
        "beta_ray",
        300.0,
        &[part(
            TOPAZ_1632_BETA,
            "A",
            Baseline::Absorbance(0.014),
            0.46,
        )],
    ),
    // Fit record F2:775 and F2:777, calibration record 341: the same files at 0.85.
    edge(
        "Topaz",
        "topaz.london",
        "e_ray",
        300.0,
        &[part(
            TOPAZ_1632_GAMMA,
            "A",
            Baseline::Absorbance(0.035),
            0.85,
        )],
    ),
    edge(
        "Topaz",
        "topaz.london",
        "beta_ray",
        300.0,
        &[part(
            TOPAZ_1632_BETA,
            "A",
            Baseline::Absorbance(0.014),
            0.85,
        )],
    ),
    // Fit record F2:59 (`andfeti_b`) and F2:1207 (first factor): the Fe-Ti fit at 0.25; the Mn3+
    // bands are the estimated part (F2:1202) and have no spectrum.
    UvEdgeRow {
        added: ANDALUSITE_MN,
        ..edge(
            "Andalusite",
            "andalusite.greener",
            "beta_ray",
            297.8,
            &[part(
                "variant_andalusite_fe_ti_brazil_light_zone_beta.csv",
                "A",
                Baseline::PerMm(0.024),
                0.25,
            )],
        )
    },
    // Fit record F2:63 (`andv_g`), F2:62 (`andv_b`) and F2:1266.
    edge(
        "Andalusite",
        "andalusite.vanadian",
        "e_ray",
        283.5,
        &[part(
            ANDALUSITE_V_GAMMA,
            "A",
            Baseline::PerMm(0.769),
            0.03159,
        )],
    ),
    edge(
        "Andalusite",
        "andalusite.vanadian",
        "beta_ray",
        286.1,
        &[part(
            ANDALUSITE_V_BETA,
            "A",
            Baseline::PerMm(0.846),
            0.03159,
        )],
    ),
    // Calibration record 155, 157 and 554: 1.4 x the GRR 418 crystal per mm, no baseline stated.
    edge(
        "Peridot",
        "peridot.deep_green",
        "o_ray",
        345.0,
        &[part(
            "caltech_olivine_grr418_alpha.csv",
            "A_alpha",
            Baseline::Absorbance(0.0),
            1.4,
        )],
    ),
    edge(
        "Peridot",
        "peridot.deep_green",
        "beta_ray",
        341.0,
        &[part(
            "caltech_olivine_grr418_beta.csv",
            "A_beta",
            Baseline::Absorbance(0.0),
            1.4,
        )],
    ),
    // Fit record F3:793 and F3:794: 1.5 x (A - 0.075) of the green zoisite beta file.
    edge(
        "Tanzanite",
        "tanzanite.green_zoisite",
        "beta_ray",
        362.81,
        &[part(
            "variant_zoisite_green_beta.csv",
            "A",
            Baseline::Absorbance(0.075),
            1.5,
        )],
    ),
    // Unreviewed, fit record F2:41 (`blue3828_b`) and F2:678: the trace's zero is not known to the
    // 0.01 per mm of the comparison.
    edge(
        "Topaz",
        "topaz.sky",
        "beta_ray",
        285.0,
        &[part(TOPAZ_3828_BETA, "A", Baseline::PerMm(-0.010), 1.5)],
    ),
    // Unreviewed, fit record F2:57 (`yellow_e`) and F2:1169: the constant lies above the trace.
    edge(
        "Tourmaline",
        "tourmaline.yellow",
        "e_ray",
        367.9,
        &[part(
            "variant_tourmaline_yellow_grr1935_yellow_eparc.csv",
            "A",
            Baseline::PerMm(-0.006),
            10.04,
        )],
    ),
    // No spectrum: a recipe of the growth chemistry; the charge transfer band is derived.
    edge("Sapphire", "sapphire.cobalt_green", "o_ray", 333.3, &[]),
    edge("Sapphire", "sapphire.cobalt_green", "e_ray", 333.3, &[]),
    // No spectrum: GIA prints figure 8C without coefficients; the strength is the cubic zirconia
    // Pr row's.
    edge(
        "Nanosital",
        "nanosital.pr_yellow_green",
        "o_ray",
        368.45,
        &[],
    ),
    edge(
        "Nanosital",
        "nanosital.pr_yellow_green",
        "e_ray",
        368.45,
        &[],
    ),
];

/// The value column `column` of a reference CSV as `(nm, value per mm)` pairs; rows whose cell
/// is empty or does not parse are skipped. The unit comes from the file's `# units:` line:
/// * `decadic absorbance` A over `# path_cm:` (d in mm) becomes `(A - b).max(0) * ln(10) / d`
///   for an `Absorbance(b)` baseline and `(A * ln(10) / d - c).max(0)` for a `PerMm(c)` baseline;
/// * `alpha in cm^-1` (Napierian) is divided by 10 (no baseline);
/// * `sigma in cm^2` stays as it is (no baseline); the row's factor carries density and path.
///
/// The baseline is the fit record's (mean absorbance at 740 to 780 nm, or the record's stated
/// constant), clipped at 0 like the fit.
fn reference_per_mm(csv: &str, column: &str, baseline: Baseline) -> Vec<(f32, f32)> {
    let (mut decadic, mut alpha_per_cm, mut sigma, mut path_cm) = (false, false, false, None);
    let mut index = None;
    let mut pairs = Vec::new();
    for line in csv.lines() {
        if let Some(comment) = line.strip_prefix('#') {
            let comment = comment.trim();
            if let Some(units) = comment.strip_prefix("units:") {
                decadic = units.contains("decadic absorbance");
                alpha_per_cm = units.contains("alpha in cm^-1");
                sigma = units.contains("sigma in cm^2");
            } else if let Some(path) = comment.strip_prefix("path_cm:") {
                path_cm = path.trim().parse::<f32>().ok();
            }
            continue;
        }
        let Some(column_index) = index else {
            let found = line.split(',').position(|c| c.trim() == column);
            index = Some(found.unwrap_or_else(|| panic!("the CSV has no column {column}")));
            continue;
        };
        let cells: Vec<&str> = line.split(',').collect();
        let (Some(nm), Some(value)) = (cells.first(), cells.get(column_index)) else {
            continue;
        };
        let (Ok(nm), Ok(value)) = (nm.trim().parse::<f32>(), value.trim().parse::<f32>()) else {
            continue;
        };
        let per_mm = if decadic {
            let d = path_cm.expect("a path_cm line") * 10.0;
            match baseline {
                Baseline::Absorbance(b) => (value - b).max(0.0) * std::f32::consts::LN_10 / d,
                Baseline::PerMm(c) => (value * std::f32::consts::LN_10 / d - c).max(0.0),
            }
        } else if alpha_per_cm {
            assert!(baseline.is_none(), "an alpha table has no baseline");
            value / 10.0
        } else {
            assert!(
                sigma,
                "the CSV states neither absorbance, alpha per cm nor sigma"
            );
            assert!(baseline.is_none(), "a sigma table has no baseline");
            value
        };
        pairs.push((nm, per_mm));
    }
    pairs
}

/// The value of `pairs` at `nm` by linear interpolation; `None` outside the measured range.
fn interpolated(pairs: &[(f32, f32)], nm: f32) -> Option<f32> {
    pairs.windows(2).find_map(|w| {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        (x0..=x1)
            .contains(&nm)
            .then_some(y0 + (y1 - y0) * (nm - x0) / (x1 - x0))
    })
}

/// The reference of a row at `nm`: the sum over its parts of `factor * value`; `None` when the
/// row has no parts or a part has no value at `nm`.
fn measured_at(parts: &[Part], tables: &[Vec<(f32, f32)>], nm: f32) -> Option<f32> {
    if parts.is_empty() {
        return None;
    }
    parts
        .iter()
        .zip(tables)
        .map(|(part, table)| interpolated(table, nm).map(|v| part.factor * v))
        .sum()
}

/// The strong UV-edge bands of every entry of `FILES`: `(entry key, ray, centre)` of each band
/// centred below 380 nm whose peak is at least 5 x the largest peak of the same ray centred in
/// 380..=780 nm (a ray without such a band counts 0) and whose own value at 380 nm is at least
/// 0.01 per mm, the floor of the comparison: a weaker band has no tail into the visible.
pub(super) fn collected_uv_edges() -> Vec<(String, &'static str, f32)> {
    let mut found = Vec::new();
    for (name, src) in FILES {
        let entries = data::parse(src).unwrap_or_else(|e| panic!("{name}: {e}"));
        for entry in entries {
            let rays = [
                ("o_ray", Some(&entry.absorption.o_ray)),
                ("e_ray", Some(&entry.absorption.e_ray)),
                ("beta_ray", entry.absorption.beta_ray.as_ref()),
            ];
            for (ray, bands) in rays {
                let Some(bands) = bands else { continue };
                let visible = bands
                    .iter()
                    .filter(|b| (380.0..=780.0).contains(&b.center_nm))
                    .map(|b| b.peak)
                    .fold(0.0_f32, f32::max);
                for band in bands {
                    if band.center_nm < 380.0
                        && band.peak >= 5.0 * visible
                        && band.evaluate(380.0) >= 0.01
                    {
                        found.push((entry.key.clone(), ray, band.center_nm));
                    }
                }
            }
        }
    }
    found
}

/// The bands of one ray of an entry.
fn ray_bands(entry: &ColorVariant, ray: &str) -> Vec<AbsorptionBand> {
    match ray {
        "o_ray" => entry.absorption.o_ray.clone(),
        "e_ray" => entry.absorption.e_ray.clone(),
        "beta_ray" => entry.absorption.beta_ray.clone().expect("a beta ray"),
        other => panic!("no ray {other}"),
    }
}

/// The bands of a row's ray without the ones the fit record adds from another source; every
/// `added` centre must match a band of the ray.
fn row_bands(row: &UvEdgeRow, bands: &[AbsorptionBand]) -> Vec<AbsorptionBand> {
    let matches = |b: &AbsorptionBand, c: f32| (b.center_nm - c).abs() < 0.01;
    for &centre in row.added {
        assert!(
            bands.iter().any(|b| matches(b, centre)),
            "{} {}: no added band at {centre} nm",
            row.key,
            row.ray
        );
    }
    bands
        .iter()
        .filter(|b| !row.added.iter().any(|&c| matches(b, c)))
        .copied()
        .collect()
}

/// The reference tables of a row's parts, in the order of the parts.
fn reference_tables(parts: &[Part]) -> Vec<Vec<(f32, f32)>> {
    parts
        .iter()
        .map(|part| {
            let (_, text) = SPECTRA
                .iter()
                .find(|(file, _)| *file == part.csv)
                .unwrap_or_else(|| panic!("{} is not embedded", part.csv));
            reference_per_mm(text, part.column, part.baseline)
        })
        .collect()
}

/// The wavelengths of the tail comparison, in nm.
pub(super) const TAIL_NM: [f32; 6] = [380.0, 390.0, 400.0, 410.0, 420.0, 430.0];

/// One wavelength of a row's tail comparison.
pub(super) struct Tail {
    pub(super) nm: f32,
    /// The row's summed bands of the ray (per mm).
    pub(super) model: f32,
    /// The reference (per mm); `None` where the row has no value.
    pub(super) measured: Option<f32>,
    /// The share of the model that the edge band alone gives.
    pub(super) edge_share: f32,
}

impl Tail {
    /// Model over reference; `None` where the row has no reference value.
    pub(super) fn ratio(&self) -> Option<f32> {
        self.measured.map(|m| self.model / m)
    }
}

/// The edge band of a row, as the entry stores it.
pub(super) fn edge_band(row: &UvEdgeRow) -> AbsorptionBand {
    let (key, ray) = (row.key, row.ray);
    ray_bands(&variant(row.material, key), ray)
        .into_iter()
        .find(|b| (b.center_nm - row.centre).abs() < 0.01)
        .unwrap_or_else(|| panic!("{key} {ray}: no band at {} nm", row.centre))
}

/// The six tail comparisons of one row at `TAIL_NM`; the print and the review test share it.
pub(super) fn tails(row: &UvEdgeRow) -> Vec<Tail> {
    let all = ray_bands(&variant(row.material, row.key), row.ray);
    let edge = edge_band(row);
    let bands = row_bands(row, &all);
    let tables = reference_tables(row.parts);
    TAIL_NM
        .into_iter()
        .map(|nm| {
            let model: f32 = bands.iter().map(|b| b.evaluate(nm)).sum();
            Tail {
                nm,
                model,
                measured: measured_at(row.parts, &tables, nm),
                edge_share: edge.evaluate(nm) / model,
            }
        })
        .collect()
}

/// Prints the six tail lines of one row.
fn print_row(row: &UvEdgeRow) {
    let (key, ray) = (row.key, row.ray);
    for t in tails(row) {
        let (nm, model, share) = (t.nm, t.model, t.edge_share);
        match (t.measured, t.ratio()) {
            (Some(m), Some(ratio)) => println!(
                "UV edge {key} {ray} {nm} model {model:.4} measured {m:.4} ratio {ratio:.3} edge_share {share:.3}"
            ),
            _ => println!(
                "UV edge {key} {ray} {nm} model {model:.4} measured n/a ratio n/a edge_share {share:.3}"
            ),
        }
    }
}

/// Prints the tail of every strong UV-edge band against its reference spectrum
/// at 380 to 430 nm: the entry's summed bands of that ray (per mm), the measured value
/// (per mm), their ratio and the share of the model that the edge band alone gives. `n/a`
/// where the spectrum does not reach the wavelength or the entry cites none.
#[test]
#[ignore = "UV-edge review print; run on request"]
fn print_the_uv_edge_tails_against_their_reference_spectra() {
    for row in UV_EDGE_ROWS {
        print_row(row);
    }
    for (key, ray, centre) in collected_uv_edges() {
        let known = UV_EDGE_ROWS
            .iter()
            .any(|r| r.key == key && r.ray == ray && (r.centre - centre).abs() < 0.01);
        let new = if known { "" } else { " NEW" };
        println!("UV edge collected {key} {ray} {centre}{new}");
    }
}
