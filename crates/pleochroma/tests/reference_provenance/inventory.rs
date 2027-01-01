use super::table::{Table, crate_root, files_under, parse_table, read, source_digest};
use std::{collections::BTreeSet, path::Path};

const LED_1: &str = "data/CIE_illum_LEDs_1nm.csv";
const LED_5: &str = "data/cie_illum_leds_5nm.csv";
const CIE_ID: &str = "CIE 015:2018 / 10.25039/CIE.DS.dhcw57sd";
const CIE_UNITS: &str = "wavelength nm; relative spectral power for nine LED illuminants";

fn hex(value: &str) -> u64 {
    u64::from_str_radix(value, 16).unwrap()
}

fn validate(path: &str, raw: &str, expected: &[&str; 14]) -> Result<usize, String> {
    let table = parse_table(path, raw)?;
    let [
        _,
        rows,
        first_nm,
        last_nm,
        missing,
        columns,
        axis,
        sample,
        units,
        origin,
        notice,
        path_cm,
        source,
        numerical,
    ] = *expected;
    let actual_missing = table
        .rows
        .iter()
        .flatten()
        .filter(|cell| cell.is_none())
        .count();
    let bounds = (
        Table::nm(&table.rows[0]),
        Table::nm(table.rows.last().unwrap()),
    );
    let (actual_axis, actual_sample, actual_units, actual_origin) =
        if [LED_1, LED_5].contains(&path) {
            (
                "nine relative SPD channels",
                "CIE 15:2018 LED illuminants",
                CIE_UNITS,
                CIE_ID,
            )
        } else {
            (
                table.metadata("# host: "),
                table.metadata("# sample: "),
                table.metadata("# units: "),
                table.metadata("# source: "),
            )
        };
    if table.header != columns || actual_axis != axis || actual_sample != sample {
        return Err("columns, physical axes or sample identity changed".into());
    }
    let actual_notice = if path == LED_5 {
        let start = table
            .comments
            .iter()
            .position(|line| line.starts_with("# Licence: "))
            .ok_or("missing LED terms record")?;
        let (first, rest) = table.comments[start..].split_first().unwrap();
        std::iter::once(first.strip_prefix("# Licence: ").unwrap())
            .chain(rest.iter().map_while(|line| line.strip_prefix("#   ")))
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        table.metadata("# license: ").to_owned()
    };
    if actual_units != units
        || actual_origin != origin
        || actual_notice != notice
        || table.metadata("# path_cm: ") != path_cm
    {
        return Err("source metadata changed".into());
    }
    if table.rows.len() != rows.parse::<usize>().unwrap()
        || bounds != (first_nm.parse().unwrap(), last_nm.parse().unwrap())
        || actual_missing != missing.parse::<usize>().unwrap()
    {
        return Err("row count, range or missing-value count changed".into());
    }
    if table.numeric_digest() != hex(numerical) {
        return Err("numeric values, measured grid or missing-value positions changed".into());
    }
    if source_digest(raw) != hex(source) {
        return Err("source text changed".into());
    }
    Ok(table.rows.len())
}

#[cfg(not(pleochroma_reduced_spectral_fixtures))]
fn downsample_matches(full: &Table<'_>, reduced: &Table<'_>) -> bool {
    full.rows.len() == 401
        && reduced.rows.len() == 81
        && full
            .rows
            .iter()
            .enumerate()
            .all(|(index, row)| Table::nm(row) == 380.0 + index as f64)
        && full.rows.iter().step_by(5).eq(&reduced.rows)
}

#[cfg(pleochroma_reduced_spectral_fixtures)]
pending_checks!(test_d01_reference_inventory_and_led_channels);

#[cfg(not(pleochroma_reduced_spectral_fixtures))]
#[test]
fn test_d01_reference_inventory_and_led_channels() {
    let records = read("data/provenance/spectra-v1.tsv");
    let mut paths = BTreeSet::new();
    let mut count = 0;
    for line in records.lines().skip(1) {
        let expected: [&str; 14] = line.split('\t').collect::<Vec<_>>().try_into().unwrap();
        let path = expected[0];
        assert!(
            paths.insert(path.to_owned()),
            "duplicate inventory row {path}"
        );
        count += validate(path, &read(path), &expected)
            .unwrap_or_else(|error| panic!("{path}: {error}"));
    }
    let actual: BTreeSet<_> = files_under(&crate_root().join("data"))
        .into_iter()
        .filter(|path| {
            Path::new(path)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("csv"))
        })
        .collect();
    assert_eq!(paths, actual, "spectral input directory drift");
    assert_eq!((paths.len(), count), (151, 145_967));

    let full = read(LED_1);
    let reduced = read(LED_5);
    let full = parse_table(LED_1, &full).unwrap();
    let mut reduced = parse_table(LED_5, &reduced).unwrap();
    assert!(downsample_matches(&full, &reduced));
    validate_cie_publisher_samples(&full);
    reduced.rows[22].swap(1, 2);
    assert!(!downsample_matches(&full, &reduced));
}

#[cfg(not(pleochroma_reduced_spectral_fixtures))]
fn validate_cie_publisher_samples(full: &Table<'_>) {
    // Official CIE metadata for DOI 10.25039/CIE.DS.dhcw57sd, validation sampleRow 120.
    let sample = [
        499.0,
        5.278_498_704_028_26,
        5.803_058_267_645_25,
        8.742_842_840_071_22,
        5.515_093_711_330_12,
        7.855_546_180_780_37,
        3.759_595_019_355_51,
        10.308_536_260_525_2,
        9.123_914_990_834_41,
        13.300_291_814_304_1,
    ];
    assert!(full.rows[119].iter().copied().eq(sample.map(Some)));
    let sums = [
        232_580.0,
        3_207.081_506_612_154,
        3_185.679_207_593_404,
        3_155.187_207_030_532,
        3_131.760_739_613_843,
        3_275.632_236_126_906,
        2_896.012_734_492_292,
        3_431.531_168_960_431,
        4_245.739_776_041_789,
        4_058.508_215_676_457,
    ];
    for (column, expected) in sums.into_iter().enumerate() {
        let actual: f64 = full.rows.iter().map(|row| row[column].unwrap()).sum();
        // Nonnegative channels, bounded by one binary64 roundoff allowance per accumulated row.
        let tolerance = f64::EPSILON * full.rows.len() as f64 * expected;
        assert!(
            (actual - expected).abs() <= tolerance,
            "LED column {column}: {actual} vs {expected}"
        );
    }
}

#[test]
fn test_d01_independent_reader_rejects_bad_rows_and_axes() {
    for broken in [
        "lambda_nm,A_o,A_e\n380,1,2\n380,2,3\n",
        "lambda_nm,A_o,A_e\n380,1,2\n381,2\n",
        "lambda_nm,A_o,A_e\n380,1,2\n381,,NaN\n",
        "lambda_nm,A_o,A_e\n,1,2\n",
    ] {
        assert!(parse_table("synthetic.csv", broken).is_err(), "{broken}");
    }
    let valid = "# sample: synthetic\nlambda_nm,A_o,A_e\n380,1,2\n381,0,3\n";
    let source = format!("{:016x}", source_digest(valid));
    let numeric = format!(
        "{:016x}",
        parse_table("synthetic.csv", valid)
            .unwrap()
            .numeric_digest()
    );
    let expected = [
        "synthetic.csv",
        "2",
        "380",
        "381",
        "0",
        "lambda_nm,A_o,A_e",
        "",
        "synthetic",
        "",
        "",
        "",
        "",
        &source,
        &numeric,
    ];
    assert!(validate("synthetic.csv", valid, &expected).is_ok());
    let blank = valid.replace("381,0,3", "381,,3");
    assert_eq!(
        validate("synthetic.csv", &blank, &expected).unwrap_err(),
        "row count, range or missing-value count changed"
    );
    let swap = valid.replace("A_o,A_e", "A_e,A_o");
    assert_eq!(
        validate("synthetic.csv", &swap, &expected).unwrap_err(),
        "columns, physical axes or sample identity changed"
    );
}

#[test]
fn test_d01_catalogue_contains_reviewed_hosts_and_variants() {
    let expected_catalogue = read("data/provenance/catalogues-v1.tsv");
    let mut paths = BTreeSet::new();
    let (mut hosts, mut variants) = (0, 0);
    for line in expected_catalogue.lines().skip(1) {
        let [path, name, key_name, version, digest, keys]: [&str; 6] =
            line.split('\t').collect::<Vec<_>>().try_into().unwrap();
        assert!(paths.insert(path.to_owned()));
        let raw = read(path);
        assert_eq!(source_digest(&raw), hex(digest), "{path}: source digest");
        let doc = raw.parse::<toml::Table>().unwrap();
        if version.is_empty() {
            assert!(doc.get("data_version").is_none(), "{path}");
        } else {
            assert_eq!(
                doc["data_version"].as_integer().unwrap(),
                version.parse::<i64>().unwrap()
            );
        }
        let count = validate_records(path, &doc, name, key_name, keys);
        if name == "host" {
            hosts += count;
        } else {
            variants += count;
        }
    }
    let actual: BTreeSet<_> = files_under(&crate_root().join("data"))
        .into_iter()
        .filter(|path| {
            Path::new(path)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("toml"))
        })
        .collect();
    assert_eq!(paths, actual, "catalogue inputs changed");
    assert_eq!((paths.len(), hosts, variants), (8, 26, 123));
}

fn validate_records(
    path: &str,
    doc: &toml::Table,
    name: &str,
    key_name: &str,
    keys: &str,
) -> usize {
    let actual = doc
        .get(name)
        .map_or(&[][..], |array| array.as_array().unwrap().as_slice());
    let mut identities = BTreeSet::new();
    for row in actual {
        let key = row[key_name].as_str().unwrap();
        assert!(identities.insert(key), "{path}: duplicate {key}");
        if name == "variant" {
            assert!(
                matches!(row["unit"].as_str(), Some("per_mm" | "model_unit")),
                "{key}"
            );
            assert!(row["reference_path_mm"].as_float().unwrap() > 0.0, "{key}");
            assert!(!row["sources"].as_array().unwrap().is_empty(), "{key}");
            assert!(row["absorption"]["o_ray"].is_array(), "{key}");
            assert!(row["absorption"]["e_ray"].is_array(), "{key}");
        }
    }
    let expected: BTreeSet<_> = keys.split(',').filter(|key| !key.is_empty()).collect();
    assert_eq!(identities, expected, "{path}");
    actual.len()
}
