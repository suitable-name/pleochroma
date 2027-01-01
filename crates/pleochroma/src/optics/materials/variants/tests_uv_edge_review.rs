//! Every strong UV-edge band of the shipped color variants is either pinned to the
//! reference spectrum its fit record cites (`REVIEWED`) or marked `stand_in` with the reason no
//! spectrum can review it (`UNREVIEWED`). The reader that rebuilds the references lives in
//! `tests_uv_edge_rows`.

use super::{
    data,
    tests_data_file_rules::{FILES, variant},
    tests_uv_edge_rows::{UV_EDGE_ROWS, UvEdgeRow, collected_uv_edges, edge_band, tails},
    validate::check_band_bounds,
};

/// A reviewed band: entry key, ray, centre and the model / reference ratios at 380 to 430 nm
/// (`None` where the reference spectrum does not reach the wavelength).
type Reviewed = (&'static str, &'static str, f32, [Option<f32>; 6]);

/// The bands whose tail follows the spectrum their fit record builds the ray from.
const REVIEWED: &[Reviewed] = &[
    (
        "tanzanite.unheated",
        "e_ray",
        365.88,
        [None, None, None, Some(0.985), Some(0.998), Some(1.003)],
    ),
    (
        "sapphire.green",
        "o_ray",
        312.0,
        [
            Some(1.403),
            Some(0.844),
            Some(1.009),
            Some(0.997),
            Some(1.010),
            Some(0.990),
        ],
    ),
    (
        "alexandrite.sri_lankan",
        "beta_ray",
        343.7,
        [
            Some(1.042),
            Some(1.001),
            Some(1.001),
            Some(0.998),
            Some(1.003),
            Some(1.002),
        ],
    ),
    (
        "citrine.madeira",
        "o_ray",
        334.06,
        [
            Some(1.001),
            Some(0.979),
            Some(0.971),
            Some(0.963),
            Some(0.981),
            Some(0.993),
        ],
    ),
    (
        "citrine.madeira",
        "e_ray",
        334.06,
        [
            Some(1.001),
            Some(0.979),
            Some(0.971),
            Some(0.963),
            Some(0.981),
            Some(0.993),
        ],
    ),
    (
        "sapphire.yellow",
        "o_ray",
        250.0,
        [
            Some(0.749),
            Some(0.762),
            Some(0.824),
            Some(0.910),
            Some(0.992),
            Some(1.042),
        ],
    ),
    (
        "sapphire.golden_yellow",
        "o_ray",
        250.0,
        [
            Some(0.749),
            Some(0.762),
            Some(0.824),
            Some(0.910),
            Some(0.992),
            Some(1.042),
        ],
    ),
    (
        "emerald.heliodor",
        "o_ray",
        295.5,
        [
            Some(0.985),
            Some(1.029),
            Some(1.038),
            Some(1.038),
            Some(1.049),
            Some(1.010),
        ],
    ),
    (
        "aquamarine.heliodor",
        "o_ray",
        295.5,
        [
            Some(0.985),
            Some(1.029),
            Some(1.038),
            Some(1.038),
            Some(1.049),
            Some(1.010),
        ],
    ),
    (
        "morganite.heliodor",
        "o_ray",
        295.5,
        [
            Some(0.985),
            Some(1.029),
            Some(1.038),
            Some(1.038),
            Some(1.049),
            Some(1.010),
        ],
    ),
    (
        "aquamarine.santa_maria",
        "o_ray",
        340.0,
        [
            None,
            Some(1.006),
            Some(1.010),
            Some(1.004),
            Some(1.004),
            Some(0.983),
        ],
    ),
    (
        "morganite.pink",
        "o_ray",
        295.5,
        [
            Some(0.985),
            Some(1.029),
            Some(1.038),
            Some(1.038),
            Some(1.049),
            Some(1.009),
        ],
    ),
    (
        "morganite.peach",
        "o_ray",
        295.5,
        [
            Some(0.984),
            Some(1.029),
            Some(1.038),
            Some(1.038),
            Some(1.048),
            Some(1.009),
        ],
    ),
    (
        "topaz.sky",
        "e_ray",
        285.0,
        [
            Some(1.035),
            Some(1.056),
            Some(1.070),
            Some(1.050),
            Some(1.017),
            Some(1.016),
        ],
    ),
    (
        "topaz.swiss",
        "e_ray",
        300.0,
        [
            Some(1.001),
            Some(1.007),
            Some(1.016),
            Some(1.006),
            Some(0.992),
            Some(0.985),
        ],
    ),
    (
        "topaz.swiss",
        "beta_ray",
        300.0,
        [
            Some(0.956),
            Some(1.003),
            Some(1.033),
            Some(0.996),
            Some(0.996),
            Some(0.994),
        ],
    ),
    (
        "topaz.london",
        "e_ray",
        300.0,
        [
            Some(1.001),
            Some(1.007),
            Some(1.016),
            Some(1.006),
            Some(0.992),
            Some(0.985),
        ],
    ),
    (
        "topaz.london",
        "beta_ray",
        300.0,
        [
            Some(0.956),
            Some(1.003),
            Some(1.033),
            Some(0.996),
            Some(0.996),
            Some(0.994),
        ],
    ),
    (
        "andalusite.greener",
        "beta_ray",
        297.8,
        [
            Some(0.912),
            Some(1.060),
            Some(0.954),
            Some(0.980),
            Some(1.052),
            Some(1.034),
        ],
    ),
    (
        "andalusite.vanadian",
        "e_ray",
        283.5,
        [
            Some(0.992),
            Some(1.001),
            Some(1.039),
            Some(0.979),
            Some(1.008),
            Some(0.956),
        ],
    ),
    (
        "andalusite.vanadian",
        "beta_ray",
        286.1,
        [
            Some(0.883),
            Some(0.912),
            Some(1.028),
            Some(1.105),
            Some(1.103),
            Some(1.021),
        ],
    ),
    (
        "peridot.deep_green",
        "o_ray",
        345.0,
        [
            Some(1.003),
            Some(1.024),
            Some(0.915),
            Some(1.023),
            Some(1.011),
            Some(0.980),
        ],
    ),
    (
        "peridot.deep_green",
        "beta_ray",
        341.0,
        [
            Some(0.970),
            Some(0.984),
            Some(0.960),
            Some(1.072),
            Some(1.043),
            Some(0.972),
        ],
    ),
    (
        "tanzanite.green_zoisite",
        "beta_ray",
        362.81,
        [
            Some(1.457),
            Some(1.022),
            Some(0.975),
            Some(0.999),
            Some(0.980),
            Some(1.020),
        ],
    ),
];

/// The bands no spectrum can review, each with the reason; every one carries `stand_in = true`.
const UNREVIEWED: &[(&str, &str, f32, &str)] = &[
    (
        "alexandrite.sri_lankan",
        "o_ray",
        295.7,
        "the alpha ray is unmeasured: no alpha spectrum exists on the Caltech server; the ray is built from the gamma ray (fit record, Alexandrite Material Default)",
    ),
    (
        "sapphire.cobalt_green",
        "o_ray",
        333.3,
        "no spectrum: a recipe of the growth chemistry; the charge transfer band is derived (3.72 eV level, width of the Ni3+ band; fit record, Sapphire Cobalt Green (Lab))",
    ),
    (
        "sapphire.cobalt_green",
        "e_ray",
        333.3,
        "no spectrum: a recipe of the growth chemistry; the charge transfer band is derived (3.72 eV level, width of the Ni3+ band; fit record, Sapphire Cobalt Green (Lab))",
    ),
    (
        "nanosital.pr_yellow_green",
        "o_ray",
        368.45,
        "no spectrum: GIA prints figure 8C without absorption coefficients and nothing was digitised; the edge strength is the cubic zirconia Pr row's (calibration record, Nanosital)",
    ),
    (
        "nanosital.pr_yellow_green",
        "e_ray",
        368.45,
        "no spectrum: GIA prints figure 8C without absorption coefficients and nothing was digitised; the edge strength is the cubic zirconia Pr row's (calibration record, Nanosital)",
    ),
    (
        "topaz.sky",
        "beta_ray",
        285.0,
        "model / reference 0.595 0.431 0.294 0.202 0.130 0.082 against the fit's constant; the trace's zero is not known to 0.01 per mm",
    ),
    (
        "tourmaline.yellow",
        "e_ray",
        367.9,
        "model / reference 0.956 0.966 1.026 1.122 1.506, 1.51 at 420 nm; the fit's constant lies above the trace from 440 to 600 nm",
    ),
];

/// A band as `(entry key, ray, centre)`.
type Band<'a> = (&'a str, &'a str, f32);

/// Whether two bands are the same: key and ray equal, centres within 0.01 nm.
fn is_band(a: Band, b: Band) -> bool {
    a.0 == b.0 && a.1 == b.1 && (a.2 - b.2).abs() < 0.01
}

/// The row of `UV_EDGE_ROWS` of a listed band.
fn row_of(key: &str, ray: &str, centre: f32) -> &'static UvEdgeRow {
    let found: Vec<_> = UV_EDGE_ROWS
        .iter()
        .filter(|r| is_band((r.key, r.ray, r.centre), (key, ray, centre)))
        .collect();
    assert_eq!(found.len(), 1, "{key} {ray} {centre}: rows in UV_EDGE_ROWS");
    found[0]
}

/// Every collected band is in exactly one list, every listed band was collected, and the lists
/// and `UV_EDGE_ROWS` hold the same bands.
fn assert_lists_match_the_collection() {
    let owned = collected_uv_edges();
    let collected: Vec<Band> = owned.iter().map(|(k, r, c)| (k.as_str(), *r, *c)).collect();
    let reviewed = REVIEWED.iter().map(|r| (r.0, r.1, r.2));
    let unreviewed = UNREVIEWED.iter().map(|r| (r.0, r.1, r.2));
    let listed: Vec<Band> = reviewed.chain(unreviewed).collect();
    for &band in &collected {
        let n = listed.iter().filter(|&&l| is_band(l, band)).count();
        let (key, ray, centre) = band;
        assert_eq!(n, 1, "collected band {key} {ray} {centre} is in {n} lists");
    }
    for &(key, ray, centre) in &listed {
        assert!(
            collected.iter().any(|&c| is_band(c, (key, ray, centre))),
            "listed band {key} {ray} {centre} is not collected (stale row)"
        );
        row_of(key, ray, centre);
    }
    for row in UV_EDGE_ROWS {
        let n = listed
            .iter()
            .filter(|l| is_band(**l, (row.key, row.ray, row.centre)))
            .count();
        assert_eq!(
            n, 1,
            "{} {} {}: row is in {n} lists",
            row.key, row.ray, row.centre
        );
    }
}

/// The REVIEWED ratios: recomputed with the row, pinned within 0.02 and inside 0.67..=1.5
/// wherever the reference is above 0.01 per mm.
fn assert_reviewed_ratios() {
    for &(key, ray, centre, pins) in REVIEWED {
        let row = row_of(key, ray, centre);
        assert!(
            !row.parts.is_empty(),
            "{key} {ray}: a reviewed row has a spectrum"
        );
        let tails = tails(row);
        assert_eq!(tails.len(), pins.len());
        for (tail, pin) in tails.iter().zip(pins) {
            let at = format!("{key} {ray} {} nm", tail.nm);
            match (pin, tail.ratio()) {
                (None, None) => {}
                (Some(pinned), Some(ratio)) => {
                    assert!(
                        (ratio - pinned).abs() <= 0.02,
                        "{at}: ratio {ratio}, pinned {pinned}"
                    );
                    if tail.measured.is_some_and(|m| m > 0.01) {
                        assert!(
                            (0.67..=1.5).contains(&ratio),
                            "{at}: ratio {ratio} out of range"
                        );
                    }
                }
                (pin, ratio) => panic!("{at}: pinned {pin:?}, recomputed {ratio:?}"),
            }
        }
    }
}

/// The stand-in flags: every UNREVIEWED band carries `stand_in = true` and still keeps the
/// bounds; every flagged band centred below 380 nm is listed (a flag cannot hide an edge).
fn assert_stand_in_flags() {
    let mut owned = Vec::new();
    for (name, src) in FILES {
        owned.extend(data::stand_in_bands(src).unwrap_or_else(|e| panic!("{name}: {e}")));
    }
    let flagged: Vec<Band> = owned.iter().map(|(k, r, c)| (k.as_str(), *r, *c)).collect();
    for &(key, ray, centre, reason) in UNREVIEWED {
        assert!(!reason.is_empty(), "{key} {ray}: a reason");
        assert!(
            flagged.iter().any(|&f| is_band(f, (key, ray, centre))),
            "{key} {ray} {centre}: not marked stand_in"
        );
        let band = edge_band(row_of(key, ray, centre));
        assert!(
            check_band_bounds(&band).is_ok(),
            "{key} {ray} {centre}: a stand_in edge keeps the bounds"
        );
    }
    for &(key, ray, centre) in flagged.iter().filter(|f| f.2 < 380.0) {
        assert!(
            UNREVIEWED
                .iter()
                .any(|u| is_band((u.0, u.1, u.2), (key, ray, centre))),
            "{key} {ray} {centre}: a flagged UV edge is not in UNREVIEWED"
        );
    }
}

/// The six listed bands are collected; the canary band is below the floor and is not.
fn assert_leaf_bands() {
    let owned = collected_uv_edges();
    let collected: Vec<Band> = owned.iter().map(|(k, r, c)| (k.as_str(), *r, *c)).collect();
    let has = |key: &str, ray: &str, centre: f32| {
        collected.iter().any(|&c| is_band(c, (key, ray, centre)))
    };
    assert!(has("tanzanite.unheated", "e_ray", 365.88));
    assert!(has("sapphire.green", "o_ray", 312.0));
    assert!(has("alexandrite.sri_lankan", "o_ray", 295.7));
    assert!(has("alexandrite.sri_lankan", "beta_ray", 343.7));
    assert!(has("citrine.madeira", "o_ray", 334.06));
    assert!(has("citrine.madeira", "e_ray", 334.06));
    for ray in ["o_ray", "e_ray"] {
        assert!(!has("diamond.canary", ray, 270.0), "diamond.canary {ray}");
    }
    let canary = variant("Diamond", "diamond.canary");
    for bands in [&canary.absorption.o_ray, &canary.absorption.e_ray] {
        let band = bands
            .iter()
            .find(|b| (b.center_nm - 270.0).abs() < 0.01)
            .expect("the canary 270 nm band");
        assert!(
            band.evaluate(380.0) < 0.01,
            "the canary band is below the floor at 380 nm"
        );
    }
}

/// Every strong UV-edge band is reviewed against its reference spectrum or marked as a
/// stand-in with a reason.
#[test]
fn every_strong_uv_edge_follows_its_reference_spectrum_or_is_a_marked_stand_in() {
    assert_lists_match_the_collection();
    assert_reviewed_ratios();
    assert_stand_in_flags();
    assert_leaf_bands();
}
