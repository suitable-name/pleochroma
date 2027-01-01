//! The recipe catalogue and the color variants describe the same physics: the diamond C centre,
//! the Cape bands, the blue topaz O- centre, the pink tourmaline entry and the YAG Nd3+, Cr3+
//! and Ce3+ variants; and the edge rows whose source
//! quotes a different onset than the field they hold.

use super::*;
use crate::optics::{absorption::AbsorptionBand, materials::variants::built_in_variants};

fn cat() -> &'static ChromophoreCatalogue {
    ChromophoreCatalogue::global()
}

fn variant(material: &str, key: &str) -> crate::optics::materials::variants::ColorVariant {
    built_in_variants(material)
        .into_iter()
        .find(|v| v.key == key)
        .unwrap_or_else(|| panic!("no built-in variant {key} of {material}"))
}

fn total_at(bands: &[AbsorptionBand], nm: f32) -> f64 {
    bands.iter().map(|b| f64::from(b.evaluate(nm))).sum()
}

fn peak_near(bands: &[AbsorptionBand], nm: f32) -> f64 {
    bands
        .iter()
        .find(|b| (b.center_nm - nm).abs() < 1.0)
        .map_or_else(|| panic!("no band near {nm} nm"), |b| f64::from(b.peak))
}

/// The diamond C centre of the recipe catalogue gives the strength of `diamond.canary` for
/// the same amount of isolated nitrogen (9.5 ppm Ns0 at 270 nm and 425 nm), not a thousandth of
/// it, so a type Ib recipe can be built yellow.
#[test]
fn diamond_c_centre_matches_the_canary_variant_per_ppm() {
    let mut recipe = ColorRecipe::new("diamond", cat().data_version);
    assert!(recipe.set_amount("N", 9.5));
    recipe
        .treatments
        .push("isolated_nitrogen_type_ib".to_string());
    let tensor = super::resolve::resolve_unbudgeted(&recipe, cat()).expect("resolves");
    let canary = variant("Diamond", "diamond.canary");
    for nm in [270.0_f32, 425.0] {
        let got = total_at(&tensor.o_ray, nm);
        let want = total_at(&canary.absorption.o_ray, nm);
        assert!(
            (got / want - 1.0).abs() < 0.1,
            "alpha({nm} nm): recipe {got:.4} mm^-1 against the canary variant {want:.4} mm^-1"
        );
    }
}

/// The diamond Cape bands sit at the published absorptions of the Cape Yellow record (385 and
/// 450 nm), not on the 415.2 and 478 nm lines, and none lies above the 478 nm line.
#[test]
fn the_cape_bands_sit_at_the_published_absorptions_of_the_cape_yellow_record() {
    let host = cat().host("diamond").expect("diamond host");
    let cape = host
        .chromophores
        .iter()
        .find(|c| c.id == "N3/N2 Cape series (A aggregates + vacancies)")
        .expect("Cape chromophore");
    for b in &cape.bands {
        assert!(
            (b.centre_nm - 415.2).abs() >= 1.0 && (b.centre_nm - 478.0).abs() >= 1.0,
            "band on a zero-phonon line at {} nm",
            b.centre_nm
        );
        assert!(
            b.centre_nm <= 478.0,
            "band above the line at {} nm",
            b.centre_nm
        );
    }
    let record = variant("Diamond", "diamond.cape_yellow");
    for (fwhm, centre) in [(1500.0, 385.0), (2500.0, 450.0)] {
        let b = cape
            .bands
            .iter()
            .find(|b| b.fwhm_cm1 == Some(fwhm))
            .unwrap_or_else(|| panic!("no band with FWHM {fwhm}"));
        assert!(
            (b.centre_nm - centre).abs() <= 0.01,
            "centre {} against {centre}",
            b.centre_nm
        );
        let found = record
            .absorption
            .o_ray
            .iter()
            .any(|r| (f64::from(r.center_nm) - centre).abs() <= 0.01);
        assert!(found, "no o-ray band of diamond.cape_yellow at {centre} nm");
    }
}

/// The recipe-built blue topaz centre is strongest along alpha, then gamma, then beta, the
/// order of the GRR 1632 fit (`{ a = 1.0, b = 0.05, g = 0.2 }`), as `topaz.sky` has it.
#[test]
fn blue_topaz_620_band_is_strongest_along_alpha() {
    let mut recipe = ColorRecipe::new("topaz", cat().data_version);
    recipe.treatments.push("irradiation_250".to_string());
    let tensor = super::resolve::resolve_unbudgeted(&recipe, cat()).expect("resolves");
    let alpha = peak_near(&tensor.o_ray, 620.0);
    let gamma = peak_near(&tensor.e_ray, 620.0);
    let beta = peak_near(
        tensor
            .beta_ray
            .as_ref()
            .expect("biaxial host has a beta ray"),
        620.0,
    );
    assert!(alpha > 0.0, "the treatment creates the centre");
    assert!(
        (gamma / alpha - 0.2).abs() < 0.01 && (beta / alpha - 0.05).abs() < 0.01,
        "gamma/alpha {:.4}, beta/alpha {:.4}",
        gamma / alpha,
        beta / alpha
    );
    // The variants fitted to the measured spectra agree on the direction.
    let sky = variant("Topaz", "topaz.sky");
    assert!(peak_near(&sky.absorption.o_ray, 660.6) > peak_near(&sky.absorption.e_ray, 633.7));
}

/// Every band of `tourmaline.pink`, the UV edge rows included, is 0.2208 times the
/// matching rubellite band ("one factor over every band, the edge included").
#[test]
fn pink_tourmaline_scales_the_edge_with_the_bands() {
    let rubellite = variant("Tourmaline", "tourmaline.rubellite");
    let pink = variant("Tourmaline", "tourmaline.pink");
    for (rays, name) in [
        ((&rubellite.absorption.o_ray, &pink.absorption.o_ray), "o"),
        ((&rubellite.absorption.e_ray, &pink.absorption.e_ray), "e"),
    ] {
        assert_eq!(rays.0.len(), rays.1.len(), "{name} ray band count");
        for (r, p) in rays.0.iter().zip(rays.1.iter()) {
            assert!((r.center_nm - p.center_nm).abs() < 0.01, "{name} centers");
            let factor = f64::from(p.peak) / f64::from(r.peak);
            assert!(
                (factor - 0.2208).abs() < 0.003,
                "{name} band at {} nm: factor {factor:.4}",
                r.center_nm
            );
        }
    }
}

/// The YAG recipes of the variants' amounts resolve to the bands of `yag.nd_lilac` (below 780 nm),
/// `yag.cr_green` and `yag.ce_yellow`: centre within 1 nm, peak and width within 1 %.
#[test]
fn yag_variants_resolve_from_the_catalogue_rows() {
    for (chromophore, amount, key) in [
        ("Nd3+", 2250.0, "yag.nd_lilac"),
        ("Cr3+", 750.0, "yag.cr_green"),
        ("Ce3+", 30.0, "yag.ce_yellow"),
    ] {
        let row = cat()
            .host("yag")
            .expect("yag host")
            .chromophores
            .iter()
            .find(|c| c.id == chromophore)
            .expect("yag chromophore");
        let typical = row.conc_typical.expect("conc_typical");
        assert!(
            (typical[0]..=typical[1]).contains(&amount),
            "{chromophore}: {amount} ppma lies outside {typical:?}"
        );
        // A recipe holds element amounts: the row's one element carries the chromophore.
        let [element] = row.elements.as_slice() else {
            panic!("{chromophore}: one element, got {:?}", row.elements);
        };
        let mut recipe = ColorRecipe::new("yag", cat().data_version);
        assert!(recipe.set_amount(element, amount), "{chromophore}");
        let tensor = super::resolve::resolve_unbudgeted(&recipe, cat()).expect("resolves");
        let record = variant("YAG", key);
        for want in record
            .absorption
            .o_ray
            .iter()
            .filter(|b| b.center_nm < 780.0)
        {
            let got = tensor
                .o_ray
                .iter()
                .find(|b| (b.center_nm - want.center_nm).abs() < 1.0)
                .unwrap_or_else(|| panic!("{key}: no band near {} nm", want.center_nm));
            assert!(
                (got.peak / want.peak - 1.0).abs() < 0.01,
                "{key} {} nm: peak {} against {}",
                want.center_nm,
                got.peak,
                want.peak
            );
            assert!(
                (got.width_nm / want.width_nm - 1.0).abs() < 0.01,
                "{key} {} nm: sigma {} against {}",
                want.center_nm,
                got.width_nm,
                want.width_nm
            );
        }
    }
}

/// The first number after `key` in `text`.
fn number_after(text: &str, key: &str) -> f64 {
    let rest = text
        .split(key)
        .nth(1)
        .unwrap_or_else(|| panic!("no {key:?} in {text:?}"));
    let digits: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    digits
        .parse()
        .unwrap_or_else(|_| panic!("no number after {key:?} in {text:?}"))
}

/// The loader reads `centre_nm` of an `edge` row as the wavelength where `peak_coeff` is
/// reached, not as the onset a Report quotes. Every edge row whose source quotes another onset
/// says so and names the `centre_nm` it holds, and the loaded band does reach `peak_coeff`
/// exactly there (the Pr cubic zirconia, iron glass and selenium ruby rows).
#[test]
fn edge_rows_that_differ_from_the_quoted_onset_say_what_centre_nm_is() {
    let mut checked = 0;
    for band in cat()
        .hosts
        .iter()
        .flat_map(|h| &h.chromophores)
        .flat_map(|c| &c.bands)
        .filter(|b| b.shape_original.as_deref() == Some("edge"))
    {
        let source = band.source.as_deref().unwrap_or_default();
        if !source.contains("the Report gives an onset of") {
            continue;
        }
        assert!(
            source.contains("is the wavelength at which peak_coeff is reached"),
            "an edge row with a quoted onset must state what centre_nm is: {source}"
        );
        let onset = number_after(source, "the Report gives an onset of ");
        let held = number_after(source, "centre_nm ");
        assert!(
            held < onset,
            "centre_nm {held} against the onset {onset} nm: {source}"
        );
        // The loaded Gaussian has twice the written peak and half of it at the written centre.
        let fwhm = band
            .fwhm_cm1
            .expect("an edge row has a width after loading");
        let sigma = fwhm / (2.0 * (2.0_f64 * std::f64::consts::LN_2).sqrt());
        let dnu = 1e7 / held - 1e7 / band.centre_nm;
        let peak = band.peak_coeff.expect("an edge row has a peak");
        let at_held = peak * (-0.5 * (dnu / sigma).powi(2)).exp();
        assert!(
            (at_held - peak / 2.0).abs() < 1e-9 * peak,
            "the loaded edge must reach the written peak at {held} nm: {at_held} of {peak}"
        );
        checked += 1;
    }
    assert!(checked >= 3, "only {checked} edge rows quote an onset");
}
