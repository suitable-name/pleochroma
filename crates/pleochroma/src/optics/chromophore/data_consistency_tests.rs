//! Consistency rules of `data/chromophores.toml` and of the nanosital entry: one model for the
//! andradite end member in both garnet hosts, the small inconsistencies that were fixed
//! in the data, and the parser reading both line endings and the integer literals of the
//! float fields.

use super::*;
use crate::optics::materials::variants::{VariantProvenance, built_in_variants};

fn cat() -> &'static ChromophoreCatalogue {
    ChromophoreCatalogue::global()
}

fn chromophore<'a>(host: &'a HostData, id: &str) -> &'a ChromophoreData {
    host.chromophores
        .iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no chromophore {id} in {}", host.id))
}

fn host(id: &str) -> &'static HostData {
    cat()
        .host(id)
        .unwrap_or_else(|| panic!("no host {id} in the catalogue"))
}

/// The fields of a band that decide the color it gives.
type BandKey = (
    f64,
    Option<f64>,
    Option<String>,
    Option<f64>,
    Vec<(String, u64)>,
);

fn band_keys(c: &ChromophoreData) -> Vec<BandKey> {
    c.bands
        .iter()
        .map(|b| {
            (
                b.centre_nm,
                b.fwhm_cm1,
                b.shape.clone(),
                b.peak_coeff,
                b.pol
                    .iter()
                    .map(|(k, w)| (k.clone(), w.to_bits()))
                    .collect(),
            )
        })
        .collect()
}

/// The andradite end member is one model. The andradite host and the andradite component
/// of the grossular host hold the same eight bands (the fit of the measured topazolite variant),
/// so 50 % andradite does not color differently depending on the host the recipe starts from.
#[test]
fn the_andradite_end_member_is_one_model_in_both_garnet_hosts() {
    let own = chromophore(host("garnet_andradite"), "Fe3+ (andradite)");
    let component = chromophore(host("garnet_grossular"), "Fe3+ (andradite component)");
    assert_eq!(own.bands.len(), 8, "the eight bands of the topazolite fit");
    assert_eq!(band_keys(own), band_keys(component));
    // The Report's 861 nm band is gone from the andradite host.
    assert!(
        own.bands
            .iter()
            .all(|b| (b.centre_nm - 861.0).abs() > 1.0 && (b.centre_nm - 380.0).abs() > 1.0),
        "no stand-in edge at 380 nm and no 861 nm band"
    );
    assert_eq!(own.end_member, component.end_member);
}

/// An `excludes` entry that is the exact id of a chromophore of the host is listed on
/// both sides (the resolver and the editor match relations by id only). Entries that are no id
/// are notes and are not checked.
#[test]
fn an_exclusion_that_names_a_chromophore_id_is_listed_on_both_sides() {
    let mut named = 0;
    for h in &cat().hosts {
        for c in &h.chromophores {
            for text in &c.excludes {
                let Some(other) = h.chromophores.iter().find(|o| &o.id == text) else {
                    continue;
                };
                named += 1;
                assert!(
                    other.excludes.contains(&c.id),
                    "{}: {:?} excludes {:?}, which does not list it back",
                    h.id,
                    c.id,
                    other.id
                );
            }
        }
    }
    assert!(named >= 20, "the data names {named} exclusions by id");
}

/// The pyralspite pair band excludes the chromophore id `Cr3+`, not a label that is no id.
#[test]
fn the_pyralspite_pair_excludes_the_cr3_chromophore_by_its_id() {
    let h = host("garnet_pyralspite");
    let pair = chromophore(h, "Fe2+-Fe3+ IVCT");
    assert_eq!(pair.excludes, vec!["Cr3+".to_string()]);
    assert!(chromophore(h, "Cr3+").excludes.contains(&pair.id));
}

/// The cubic zirconia dopant chromophore lists the three elements its id names.
#[test]
fn the_cubic_zirconia_dopant_id_lists_exactly_its_elements() {
    let c = chromophore(
        host("cubic_zirconia"),
        "Cu, V, Ti dopants (commercial, unverified)",
    );
    assert_eq!(c.elements, vec!["Cu", "V", "Ti"]);
    assert!(!c.id.contains("Mn") && !c.id.contains("Ni"), "{}", c.id);
}

/// The zircon reducing anneal needs uranium like the blue centre it makes: without U the
/// treatment is skipped with a warning, with U it is applied.
#[test]
fn the_zircon_anneal_is_skipped_without_uranium() {
    let skipped = |with_uranium: bool| {
        let mut recipe = ColorRecipe::new("zircon", cat().data_version);
        if with_uranium {
            assert!(recipe.set_amount("U", 50.0));
        }
        recipe.treatments.push("reducing_anneal_900".to_string());
        let (_, warnings) = resolve(&recipe, cat()).expect("resolves");
        warnings.iter().any(|w| {
            matches!(w, ResolveWarning::TreatmentSkipped { id, .. } if id == "reducing_anneal_900")
        })
    };
    assert!(skipped(false), "no uranium: the anneal is skipped");
    assert!(!skipped(true), "with uranium the anneal applies");
    let zircon = host("zircon");
    let blue = chromophore(zircon, "blue centre (heat-treated)");
    let treatment = zircon
        .treatments
        .iter()
        .find(|t| t.id == "reducing_anneal_900")
        .expect("the zircon anneal");
    for requirement in &blue.requires {
        assert!(
            treatment
                .requires
                .iter()
                .any(|r| r == species_element(requirement)),
            "the anneal does not require {requirement}'s element"
        );
    }
}

/// No host rule talks about a "non-luminescent" display that the program does not have.
#[test]
fn no_host_rule_mentions_non_luminescent() {
    let mut scanned = 0_usize;
    for h in &cat().hosts {
        for rule in &h.rules {
            scanned += 1;
            let lower = rule.to_ascii_lowercase();
            assert!(
                !lower.contains("non-luminescent") && !lower.contains("non luminescent"),
                "{}: {rule}",
                h.id
            );
        }
    }
    assert!(scanned > 0, "the host rules were read");
}

/// An `intensity` chromophore has no per-ppm coefficient, so none of its band sources
/// quotes one ("cm-1/ppm" belongs to the chromophores with a ppm unit).
#[test]
fn an_intensity_chromophore_quotes_no_per_ppm_coefficient() {
    let mut intensity = 0;
    for h in &cat().hosts {
        for c in h.chromophores.iter().filter(|c| c.conc_unit == "intensity") {
            intensity += 1;
            for b in &c.bands {
                let source = b.source.as_deref().unwrap_or_default();
                assert!(
                    !source.contains("/ppm") && !source.contains("per ppm"),
                    "{}/{}: {source}",
                    h.id,
                    c.id
                );
            }
        }
    }
    assert!(intensity >= 5, "the data has {intensity} intensity centres");
}

/// The nanosital Colorless entry is marked an estimate like the other colorless entries.
#[test]
fn the_nanosital_colorless_entry_is_an_estimate() {
    let colorless = built_in_variants("Nanosital")
        .into_iter()
        .find(|v| v.key == "nanosital.colorless")
        .expect("nanosital.colorless");
    assert!(matches!(
        colorless.provenance,
        VariantProvenance::BuiltIn {
            estimated: true,
            ..
        }
    ));
}

/// An isotropic host reads one polarization weight, `o`, and a missing key counts 1, so
/// `{ o = 1.0 }`, `{ o = 1.0, e = 1.0 }` and no `pol` at all give the same bands.
#[test]
fn isotropic_hosts_resolve_the_same_for_every_pol_style() {
    let host_with = |id: &str, pol: &str| {
        format!(
            "[[host]]\nid = \"{id}\"\nname = \"{id}\"\nformula = \"Y\"\noptical = \"isotropic\"\n\
             materials = [\"{id}\"]\ndensity_g_cm3 = 4.0\nformula_weight_g_mol = 100.0\n\
             sites_per_fu = 1.0\ncation_site_density_cm3 = 1.0e22\ntotal_atom_density_cm3 = 5.0e22\n\
             [[host.chromophore]]\nid = \"ion\"\nkind = \"ion\"\nelements = [\"Cr\"]\n\
             conc_unit = \"ppm_site\"\n[[host.chromophore.band]]\ncentre_nm = 500.0\n\
             fwhm_cm1 = 3000.0\npeak_coeff = 1.0\n{pol}\n"
        )
    };
    let src = format!(
        "data_version = 1\n{}{}{}",
        host_with("iso_none", ""),
        host_with("iso_o", "pol = { o = 1.0 }"),
        host_with("iso_oe", "pol = { o = 1.0, e = 1.0 }"),
    );
    let toy = ChromophoreCatalogue::from_toml(&src).expect("the toy catalogue loads");
    let resolved = |id: &str| {
        let mut recipe = ColorRecipe::new(id, toy.data_version);
        assert!(recipe.set_amount("Cr", 10.0));
        resolve(&recipe, &toy).expect("resolves").0
    };
    let none = resolved("iso_none");
    assert!(!none.o_ray.is_empty(), "the band shows");
    assert_eq!(none, resolved("iso_o"));
    assert_eq!(none, resolved("iso_oe"));
}

/// The reader accepts CRLF text, which a user's own file may have: the shipped catalogue
/// reads the same from LF and from CRLF text. The shipped file has LF endings (see
/// `the_shipped_data_files_are_lf_with_float_literals`).
#[test]
fn the_catalogue_reads_lf_and_crlf_text_alike() {
    let shipped = include_str!("../../../data/chromophores.toml");
    let lf = shipped.replace("\r\n", "\n");
    let crlf = lf.replace('\n', "\r\n");
    let from_lf = ChromophoreCatalogue::from_toml(&lf).expect("LF text loads");
    let from_crlf = ChromophoreCatalogue::from_toml(&crlf).expect("CRLF text loads");
    assert_eq!(from_lf, from_crlf);
    assert_eq!(&from_lf, cat());
}
