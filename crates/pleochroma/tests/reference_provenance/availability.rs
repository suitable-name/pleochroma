//! Says which provenance evidence this checkout can give, in the full and the reduced tree.
//!
//! A reduced source distribution omits the raw spectra. Its audit must not read as a full
//! pass, so the checks that need them stay listed: libtest shows each as ignored with the
//! reason, and [`PENDING_IN_REDUCED`] is checked against the test sources in both modes.

use std::{fs, path::Path};

/// How much of the recorded inventory a tree holds.
#[derive(Debug, PartialEq, Eq)]
enum Coverage {
    /// Every listed input is present, so the provenance checks can prove it.
    Full,
    /// Every public input is present and every owner-only one is absent.
    Reduced { pending_inputs: usize },
    /// A public input is absent, or only a part of the owner-only inputs is present. Only the
    /// public paths are named.
    Incomplete {
        missing_public: Vec<String>,
        missing_owner_only: usize,
    },
    /// The inventory names no owner-only input, so it proves nothing about them.
    NoInventory,
}

/// The checks that need the owner-only spectra, as `(finding, test path)`.
const PENDING_IN_REDUCED: [(&str, &str); 11] = [
    (
        "D01",
        "inventory::test_d01_reference_inventory_and_led_channels",
    ),
    (
        "D02",
        "observations::test_d02_andalusite_gamma_alias_is_quarantined",
    ),
    (
        "D03",
        "observations::test_d03_counts_distinguish_full_and_inclusive_retained_axes",
    ),
    (
        "D04",
        "observations::test_d04_ruby_transmittance_and_aligned_zircon_differences",
    ),
    (
        "D05",
        "observations::test_d05_zoisite_discontinuities_are_preserved_and_localized",
    ),
    (
        "D06",
        "observations::test_d06_signed_reference_is_kept_unclamped_and_unfitted",
    ),
    (
        "D07",
        "calibration::test_d07_vanadium_mass_balance_round_trips_each_denominator",
    ),
    (
        "DA1",
        "spectra_conventions::a_missing_value_in_a_spectrum_is_an_empty_cell",
    ),
    (
        "DA1",
        "spectra_conventions::a_spectrum_has_no_row_below_the_instrument_range",
    ),
    (
        "DA1",
        "spectra_conventions::a_clipped_absorbance_range_is_named_in_the_header",
    ),
    (
        "DA2",
        "spectra_conventions::git_keeps_the_bytes_of_the_csv_data_tables",
    ),
];

fn owner_only(path: &str) -> bool {
    path.starts_with("data/reference_spectra/") || path == "data/CIE_illum_LEDs_1nm.csv"
}

/// The coverage of the tree at `root` for the tab-separated inventories, each with a header
/// row and the input path in its first column.
fn assess(root: &Path, inventories: &[&str]) -> Coverage {
    let paths = inventories
        .iter()
        .flat_map(|text| text.lines().skip(1))
        .filter_map(|row| row.split('\t').next())
        .filter(|path| !path.is_empty());
    let (mut listed, mut present) = (0, 0);
    let mut missing_public = Vec::new();
    for path in paths {
        let found = root.join(path).is_file();
        if owner_only(path) {
            listed += 1;
            present += usize::from(found);
        } else if !found {
            missing_public.push(path.to_owned());
        }
    }
    if listed == 0 {
        Coverage::NoInventory
    } else if missing_public.is_empty() && present == listed {
        Coverage::Full
    } else if missing_public.is_empty() && present == 0 {
        Coverage::Reduced {
            pending_inputs: listed,
        }
    } else {
        Coverage::Incomplete {
            missing_public,
            missing_owner_only: listed - present,
        }
    }
}

/// The names of the `#[test]` functions of `source`; with `gated_only` those that carry the
/// full-checkout condition themselves.
fn test_names(source: &str, gated_only: bool) -> Vec<&str> {
    let (mut test, mut gated) = (false, false);
    let mut names = Vec::new();
    for line in source.lines().map(str::trim) {
        if line == "#[test]" {
            test = true;
        } else if line == "#[cfg(not(pleochroma_reduced_spectral_fixtures))]" {
            gated = true;
        } else if !line.starts_with("#[") && !line.starts_with("///") {
            if test
                && (gated || !gated_only)
                && let Some(name) = line
                    .strip_prefix("fn ")
                    .and_then(|rest| rest.split('(').next())
            {
                names.push(name);
            }
            (test, gated) = (false, false);
        }
    }
    names
}

/// The audit always says what this checkout proves. Fails when a reduced tree
/// reads as full, when a full tree lacks an input, and when the compiled mode and the tree
/// disagree.
#[test]
fn test_d00_the_checkout_reports_which_evidence_it_can_give() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let spectra = fs::read_to_string(root.join("data/provenance/spectra-v1.tsv"))
        .expect("the public spectral inventory");
    let catalogues = fs::read_to_string(root.join("data/provenance/catalogues-v1.tsv"))
        .expect("the public catalogue inventory");
    let coverage = assess(root, &[&spectra, &catalogues]);
    if cfg!(pleochroma_reduced_spectral_fixtures) {
        let Coverage::Reduced { pending_inputs } = coverage else {
            panic!("a reduced build needs a reduced tree: {coverage:?}");
        };
        println!(
            "REDUCED CHECKOUT, not a full provenance pass: {pending_inputs} owner-only inputs \
             absent, {} checks pending",
            PENDING_IN_REDUCED.len()
        );
        for (finding, test) in PENDING_IN_REDUCED {
            println!("pending {finding}: {test}");
        }
    } else {
        assert_eq!(coverage, Coverage::Full);
    }
}

/// The list of pending checks is the list of gated tests, in both directions.
/// Fails when a check is added, renamed or compiled away without its row.
#[test]
fn test_d00_every_gated_check_is_listed_as_pending() {
    let sources = [
        ("inventory", test_names(include_str!("inventory.rs"), true)),
        (
            "observations",
            test_names(include_str!("observations.rs"), false),
        ),
        (
            "calibration",
            test_names(include_str!("calibration.rs"), true),
        ),
        (
            "spectra_conventions",
            test_names(include_str!("../spectra_conventions.rs"), true),
        ),
    ];
    let found: Vec<String> = sources
        .iter()
        .flat_map(|(module, names)| names.iter().map(move |name| format!("{module}::{name}")))
        .collect();
    let listed: Vec<String> = PENDING_IN_REDUCED
        .iter()
        .map(|(_, test)| (*test).to_owned())
        .collect();
    assert_eq!(found, listed);
    let findings: std::collections::BTreeSet<&str> = PENDING_IN_REDUCED
        .iter()
        .map(|(finding, _)| *finding)
        .collect();
    assert_eq!(
        findings.into_iter().collect::<Vec<_>>(),
        [
            "D01", "D02", "D03", "D04", "D05", "D06", "D07", "DA1", "DA2"
        ]
    );
}

/// Only a complete inventory counts. Fails when a missing, partial or absent
/// set of inputs is assessed as full.
#[test]
fn test_d00_only_a_complete_inventory_is_full() {
    let root = std::env::temp_dir().join(format!(
        "pleochroma-provenance-availability-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    let inventory = "path\trows\n\
        data/reference_spectra/a.csv\t1\n\
        data/reference_spectra/b.csv\t1\n\
        data/public.csv\t1\n";
    let write = |path: &str| {
        let file = root.join(path);
        fs::create_dir_all(file.parent().expect("a folder")).expect("create the folder");
        fs::write(file, "x").expect("write the input");
    };
    let partial = |missing_public: &[&str], missing_owner_only| Coverage::Incomplete {
        missing_public: missing_public
            .iter()
            .map(|path| (*path).to_owned())
            .collect(),
        missing_owner_only,
    };

    fs::create_dir_all(&root).expect("create the fixture");
    assert_eq!(
        assess(&root, &[inventory]),
        partial(&["data/public.csv"], 2)
    );
    write("data/public.csv");
    assert_eq!(
        assess(&root, &[inventory]),
        Coverage::Reduced { pending_inputs: 2 }
    );
    write("data/reference_spectra/a.csv");
    assert_eq!(assess(&root, &[inventory]), partial(&[], 1));
    write("data/reference_spectra/b.csv");
    assert_eq!(assess(&root, &[inventory]), Coverage::Full);
    fs::remove_file(root.join("data/public.csv")).expect("remove the public input");
    assert_eq!(
        assess(&root, &[inventory]),
        partial(&["data/public.csv"], 0)
    );
    assert_eq!(
        assess(&root, &["path\trows\ndata/public.csv\t1\n"]),
        Coverage::NoInventory
    );
    let _ = fs::remove_dir_all(&root);
}
