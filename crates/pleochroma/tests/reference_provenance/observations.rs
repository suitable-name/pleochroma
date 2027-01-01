use super::table::{Table, parse_table, read, source_digest};
use std::collections::{BTreeMap, BTreeSet};

type AliasPair<'a> = (&'a str, &'a str);

#[derive(Clone, Copy, PartialEq, Eq)]
enum AliasReview {
    VerifiedCommonSource,
    UnresolvedDependent,
}

fn alias_review(
    pair: AliasPair<'_>,
    reviewed: &BTreeMap<AliasPair<'_>, AliasReview>,
) -> Result<AliasReview, &'static str> {
    reviewed
        .get(&pair)
        .copied()
        .ok_or("undocumented numeric alias")
}

#[test]
fn test_d02_andalusite_gamma_alias_is_quarantined() {
    let dark = "data/reference_spectra/variant_andalusite_fe_ti_brazil_dark_zone_gamma.csv";
    let light = "data/reference_spectra/variant_andalusite_fe_ti_brazil_light_zone_gamma.csv";
    let review = BTreeMap::from([((dark, light), AliasReview::UnresolvedDependent)]);

    let checked = read("data/provenance/spectra-v1.tsv");
    let mut digests = BTreeMap::new();
    let mut aliases = BTreeSet::new();
    for line in checked.lines().skip(1) {
        let path = line.split('\t').next().unwrap();
        let raw = read(path);
        let table = parse_table(path, &raw).unwrap();
        if let Some(first) = digests.insert(table.numeric_digest(), path) {
            assert!(
                alias_review((first, path), &review).is_ok(),
                "{first}, {path}"
            );
            aliases.insert((first, path));
        }
    }
    assert_eq!(aliases, BTreeSet::from([(dark, light)]));

    let dark_raw = read(dark);
    let light_raw = read(light);
    let dark_table = parse_table(dark, &dark_raw).unwrap();
    let light_table = parse_table(light, &light_raw).unwrap();
    assert_ne!(source_digest(&dark_raw), source_digest(&light_raw));
    assert_ne!(
        dark_table.metadata("# source: "),
        light_table.metadata("# source: ")
    );
    for (table, zone) in [(&dark_table, "dark"), (&light_table, "light")] {
        assert!(
            table
                .metadata("# sample: ")
                .contains(&format!("{zone} zone; E parallel a = gamma"))
        );
        assert!(
            table
                .metadata("# source: ")
                .contains(&format!("_{zone}_zone.a.txt"))
        );
        assert_eq!(table.metadata("# path_cm: "), "1.0");
        assert!(
            table
                .metadata("# caltech_header: ")
                .contains("normalized from 0.79 mm")
        );
        assert!(table.metadata("# note: ").contains("lineage is unresolved"));
        assert_eq!(table.rows.len(), 431);
    }
    assert_eq!(dark_table.rows, light_table.rows);
    assert!(matches!(
        alias_review((dark, light), &review),
        Ok(AliasReview::UnresolvedDependent)
    ));

    let copy_raw = dark_raw.replace("dark zone; E parallel a", "third zone; E parallel a");
    let copy = parse_table("copied.csv", &copy_raw).unwrap();
    assert_eq!(copy.numeric_digest(), dark_table.numeric_digest());
    assert!(alias_review((dark, "copied.csv"), &review).is_err());
    let synthetic_review =
        BTreeMap::from([((dark, "copied.csv"), AliasReview::VerifiedCommonSource)]);
    assert!(matches!(
        alias_review((dark, "copied.csv"), &synthetic_review),
        Ok(AliasReview::VerifiedCommonSource)
    ));
}

fn retained_counts(table: &Table<'_>, axis: &str, full: usize, window: usize) -> bool {
    let sample = table.metadata("# sample: ");
    let expected_note =
        format!("Retained {axis} rows: {full} full; {window} in [380, 1300] nm inclusive.");
    let sample_axis = if axis == "E perpendicular c" {
        "E perp c"
    } else {
        axis
    };
    sample.contains(sample_axis)
        && table.metadata("# note: ").starts_with(&expected_note)
        && table.rows.len() == full
        && table.count_in(380.0, 1300.0) == window
}

#[test]
fn test_d03_counts_distinguish_full_and_inclusive_retained_axes() {
    let cases = [
        (
            "variant_heliodor_grr226_eparc.csv",
            "E parallel c",
            133,
            133,
        ),
        (
            "variant_heliodor_grr226_eperpc.csv",
            "E perpendicular c",
            93,
            88,
        ),
        (
            "variant_heliodor_golden_grr309_eparc.csv",
            "E parallel c",
            147,
            147,
        ),
        (
            "variant_heliodor_golden_grr309_eperpc.csv",
            "E perpendicular c",
            118,
            114,
        ),
        (
            "variant_emerald_colombian_proxy_grr3570_eparc.csv",
            "E parallel c",
            1300,
            1250,
        ),
        (
            "variant_emerald_colombian_proxy_grr3570_eperpc.csv",
            "E perpendicular c",
            1300,
            1250,
        ),
    ];
    for (name, axis, full, window) in cases {
        let raw = read(&format!("data/reference_spectra/{name}"));
        let mut table = parse_table(name, &raw).unwrap();
        assert!(retained_counts(&table, axis, full, window), "{name}");
        table.rows.pop();
        assert!(!retained_counts(&table, axis, full, window), "{name}");
        let wrong_note = raw.replace(&format!("{full} full;"), &format!("{} full;", full + 1));
        assert!(!retained_counts(
            &parse_table(name, &wrong_note).unwrap(),
            axis,
            full,
            window
        ));
        let other_axis = if axis == "E parallel c" {
            "E perpendicular c"
        } else {
            "E parallel c"
        };
        assert!(!retained_counts(
            &parse_table(name, &raw).unwrap(),
            other_axis,
            full,
            window
        ));
    }

    let inclusive = parse_table("fixture", "nm,A\n379.99,0\n380,1\n1300,2\n1300.01,3\n").unwrap();
    let moved = parse_table("fixture", "nm,A\n379.99,0\n380,1\n1300.001,2\n1300.01,3\n").unwrap();
    assert_eq!(inclusive.count_in(380.0, 1300.0), 2);
    assert_eq!(moved.count_in(380.0, 1300.0), 1);
}

fn observation(table: &Table<'_>, nm: f64, column: usize) -> f64 {
    let index = table
        .rows
        .binary_search_by(|row| Table::nm(row).total_cmp(&nm))
        .unwrap();
    table.rows[index][column].unwrap()
}

fn decadic_transmittance(absorbance: f64) -> f64 {
    10.0_f64.powf(-absorbance)
}

fn ruby_extremum_is_labelled(table: &Table<'_>) -> bool {
    let [left, middle, right] = [472.4, 474.2, 475.99].map(|nm| observation(table, nm, 1));
    let [low_left, high_mid, low_right] = [left, middle, right].map(decadic_transmittance);
    middle < left
        && middle < right
        && high_mid > low_left
        && high_mid > low_right
        && table
            .metadata("# note: ")
            .contains("local decadic transmittance maximum")
}

struct ZirconAlignment {
    visible: Vec<[f64; 3]>,
    nir_count: usize,
    matched: usize,
    parallel_only: Vec<f64>,
    perpendicular_only: Vec<f64>,
    max_delta: f64,
}

fn zircon_alignment(parallel: &Table<'_>, perpendicular: &Table<'_>) -> ZirconAlignment {
    const ABSORBANCE_TOLERANCE: f64 = 1.0e-7;
    let mut result = ZirconAlignment {
        visible: Vec::new(),
        nir_count: 0,
        matched: 0,
        parallel_only: Vec::new(),
        perpendicular_only: Vec::new(),
        max_delta: 0.0,
    };
    let mut left = parallel
        .rows
        .iter()
        .filter(|row| Table::nm(row) > 440.0)
        .peekable();
    let mut right = perpendicular
        .rows
        .iter()
        .filter(|row| Table::nm(row) > 440.0)
        .peekable();
    while let (Some(a), Some(b)) = (left.peek(), right.peek()) {
        let (nm, other_nm) = (Table::nm(a), Table::nm(b));
        match nm.total_cmp(&other_nm) {
            std::cmp::Ordering::Less => {
                result.parallel_only.push(nm);
                left.next();
            }
            std::cmp::Ordering::Greater => {
                result.perpendicular_only.push(other_nm);
                right.next();
            }
            std::cmp::Ordering::Equal => {
                result.matched += 1;
                let (p, s) = (a[1].unwrap(), b[1].unwrap());
                let delta = (p - s).abs();
                result.max_delta = result.max_delta.max(delta);
                if delta > ABSORBANCE_TOLERANCE {
                    if nm <= 780.0 {
                        result.visible.push([nm, p, s]);
                    } else {
                        result.nir_count += 1;
                    }
                }
                left.next();
                right.next();
            }
        }
    }
    result.parallel_only.extend(left.map(|row| Table::nm(row)));
    result
        .perpendicular_only
        .extend(right.map(|row| Table::nm(row)));
    result
}

fn zircon_labels_are_valid(p: &Table<'_>, s: &Table<'_>) -> bool {
    p.metadata("# sample: ").contains("E parallel to c")
        && s.metadata("# sample: ").contains("E perp c")
        && s.metadata("# note: ").contains("12 visible differences")
        && !s.metadata("# note: ").contains("identical above 440")
}

#[test]
fn test_d04_ruby_transmittance_and_aligned_zircon_differences() {
    let path = "data/reference_spectra/variant_ruby_thai_grr1843_eperpc_0p758mm_27c.csv";
    let raw = read(path);
    let ruby = parse_table(path, &raw).unwrap();
    assert_eq!(
        [472.4, 474.2, 475.99].map(|nm| observation(&ruby, nm, 1)),
        [0.2278, 0.2147, 0.2249]
    );
    assert!(ruby_extremum_is_labelled(&ruby));
    let mislabeled = raw.replace("transmittance maximum", "transmittance minimum");
    assert!(!ruby_extremum_is_labelled(
        &parse_table(path, &mislabeled).unwrap()
    ));

    let p_path = "data/reference_spectra/variant_zircon_redbrown_eparc.csv";
    let s_path = "data/reference_spectra/variant_zircon_redbrown_eperpc.csv";
    let p_raw = read(p_path);
    let s_raw = read(s_path);
    let p = parse_table(p_path, &p_raw).unwrap();
    let s = parse_table(s_path, &s_raw).unwrap();
    assert!(zircon_labels_are_valid(&p, &s));
    assert!(!zircon_labels_are_valid(&s, &p));
    let false_claim = s_raw.replace("12 visible differences", "identical above 440");
    assert!(!zircon_labels_are_valid(
        &p,
        &parse_table(s_path, &false_claim).unwrap()
    ));

    let points = [
        [440.0175, 0.531_531_8, 0.554_986_1],
        [440.6148, 0.531_449_3, 0.554_231_2],
        [441.2121, 0.531_243_7, 0.553_210_6],
        [441.8094, 0.531_167_2, 0.552_632_3],
        [442.4068, 0.530_914_1, 0.551_714_2],
        [443.0041, 0.530_691_6, 0.550_903_9],
        [443.6014, 0.530_734_7, 0.550_219_6],
        [444.1987, 0.530_889_5, 0.549_565_2],
        [444.796, 0.530_841, 0.548_900_5],
        [445.3933, 0.530_927_2, 0.548_114_8],
        [445.9906, 0.530_835_3, 0.547_452_7],
        [446.5879, 0.530_841, 0.546_850_7],
    ];
    let alignment = zircon_alignment(&p, &s);
    assert_eq!(alignment.visible, points);
    assert_eq!((alignment.matched, alignment.nir_count), (1106, 415));
    assert_eq!(alignment.parallel_only, [] as [f64; 0]);
    assert_eq!(alignment.perpendicular_only, [542.0862, 852.7092, 853.3044]);
    assert!((alignment.max_delta - 0.030_483_6).abs() < 1.0e-12);
}

fn unclassified_jumps(table: &Table<'_>, column: usize, reviewed: &[[f64; 2]]) -> Vec<[f64; 2]> {
    table
        .rows
        .windows(2)
        .filter_map(|pair| {
            let delta = (pair[0][column]? - pair[1][column]?).abs();
            let edge = [Table::nm(&pair[0]), Table::nm(&pair[1])];
            (delta >= 0.8 && !reviewed.contains(&edge)).then_some(edge)
        })
        .collect()
}

#[test]
fn test_d05_zoisite_discontinuities_are_preserved_and_localized() {
    let beta_path = "data/reference_spectra/caltech_zoisite_grr2292_blue_c_beta_3p150mm.csv";
    let gamma_path =
        "data/reference_spectra/caltech_zoisite_grr3045_after_heating_digitized_5p747mm.csv";
    let beta_raw = read(beta_path);
    let gamma_raw = read(gamma_path);
    let mut beta = parse_table(beta_path, &beta_raw).unwrap();
    let gamma = parse_table(gamma_path, &gamma_raw).unwrap();
    assert!(beta.metadata("# sample: ").contains("E||c = beta"));
    assert!(
        beta.metadata("# note: ")
            .contains("Raw ultraviolet spike retained")
    );
    assert!(gamma.header.contains("A_gamma_fig_Eb"));
    assert!(
        gamma
            .metadata("# units: ")
            .contains("digitised from the JPG")
    );
    assert!(gamma.metadata("# note: ").contains("Endpoint retained"));
    assert!(gamma.metadata("# note: ").contains("cross-check only"));

    let beta_nm = [295.03, 295.33, 295.62];
    let gamma_nm = [1094.5, 1096.3];
    assert_eq!(
        beta_nm.map(|nm| observation(&beta, nm, 1)),
        [0.4191, 1.2575, 0.3523]
    );
    assert_eq!(
        gamma_nm.map(|nm| observation(&gamma, nm, 1)),
        [0.239, 2.008]
    );
    let visible = 380.0..=780.0;
    assert!(
        !beta_nm
            .into_iter()
            .chain(gamma_nm)
            .any(|nm| visible.contains(&nm))
    );
    let beta_edges = [[295.03, 295.33], [295.33, 295.62]];
    let gamma_edges = [[1094.5, 1096.3]];
    assert_eq!(unclassified_jumps(&beta, 1, &[]), beta_edges);
    assert_eq!(unclassified_jumps(&gamma, 1, &[]), gamma_edges);
    assert_eq!(
        unclassified_jumps(&beta, 1, &beta_edges),
        [] as [[f64; 2]; 0]
    );
    assert_eq!(
        unclassified_jumps(&gamma, 1, &gamma_edges),
        [] as [[f64; 2]; 0]
    );

    let index = beta
        .rows
        .iter()
        .position(|row| Table::nm(row) >= 500.0)
        .unwrap();
    *beta.rows[index][1].as_mut().unwrap() += 1.0;
    let expected = [
        [
            Table::nm(&beta.rows[index - 1]),
            Table::nm(&beta.rows[index]),
        ],
        [
            Table::nm(&beta.rows[index]),
            Table::nm(&beta.rows[index + 1]),
        ],
    ];
    assert_eq!(unclassified_jumps(&beta, 1, &beta_edges), expected);
}

fn visible_negative_rows(table: &Table<'_>) -> usize {
    table
        .rows
        .iter()
        .filter(|row| {
            (380.0..=780.0).contains(&Table::nm(row)) && row[1].is_some_and(|abs| abs < 0.0)
        })
        .count()
}

#[test]
fn test_d06_signed_reference_is_kept_unclamped_and_unfitted() {
    let p_path = "data/reference_spectra/variant_tourmaline_yellow_grr1935_yellow_eparc.csv";
    let s_path = "data/reference_spectra/variant_tourmaline_yellow_grr1935_yellow_eperpc.csv";
    let p_raw = read(p_path);
    let s_raw = read(s_path);
    let p = parse_table(p_path, &p_raw).unwrap();
    let s = parse_table(s_path, &s_raw).unwrap();
    assert_eq!(
        (visible_negative_rows(&p), visible_negative_rows(&s)),
        (360, 0)
    );
    assert_eq!(p.metadata("# path_cm: "), "0.5353");
    assert_eq!(s.metadata("# path_cm: "), "0.5353");
    assert!(
        p.metadata("# note: ")
            .contains("absorption from these traces is unsupported")
    );
    let signed = observation(&p, 466.69, 1);
    assert_eq!(signed, -0.0609);
    assert!(decadic_transmittance(signed) > 1.0);
    for (path, table) in [(p_path, &p), (s_path, &s)] {
        let inventory = read("data/provenance/spectra-v1.tsv");
        let record = inventory
            .lines()
            .find(|line| line.starts_with(path))
            .unwrap();
        assert_eq!(
            table.numeric_digest(),
            u64::from_str_radix(record.rsplit('\t').next().unwrap(), 16).unwrap()
        );
    }
}
