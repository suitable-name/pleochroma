//! Public distribution checks for the spectral payload and its transitive inputs.

mod gate;

use pleochroma_build::private_spectra;

use std::{collections::BTreeSet, fs, path::Path};

const GRAPH: &str = include_str!("../../data/provenance/distribution-v1.tsv");
const SPECTRA: &str = include_str!("../../data/provenance/spectra-v1.tsv");
const CATALOGUES: &str = include_str!("../../data/provenance/catalogues-v1.tsv");
const SOURCE_CONTENTS: &str = include_str!("../../data/provenance/source-contents-v1.txt");
const SOURCE: &str = "artifact:pleochroma-source";
const BINARY: &str = "artifact:pleochroma-binary";

fn manifest_paths(manifest: &str) -> (&str, Vec<&str>) {
    let mut lines = manifest
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    let mode = match lines.next() {
        Some("source") => SOURCE,
        Some("binary") => BINARY,
        other => panic!("missing spectral distribution channel: {other:?}"),
    };
    (mode, lines.collect())
}

#[test]
fn test_d10_distribution_gate_checks_payload_and_transitive_evidence() {
    let graph = gate::parse(GRAPH);
    let (channel, fixture) = manifest_paths(SOURCE_CONTENTS);
    assert_eq!(channel, SOURCE);
    let catalogue_paths = CATALOGUES
        .lines()
        .skip(1)
        .map(|row| row.split('\t').next().unwrap());
    let spectral_paths = SPECTRA
        .lines()
        .skip(1)
        .map(|row| row.split('\t').next().unwrap());
    let inventory: BTreeSet<_> = catalogue_paths.chain(spectral_paths).collect();
    assert_eq!(inventory.len(), 159);
    assert!(inventory.iter().all(|id| graph.contains_key(id)));
    let all: Vec<_> = graph.keys().copied().collect();
    let closure = gate::closure(&graph, &all).unwrap();
    assert_eq!(closure.len(), graph.len());
    let generated = gate::closure(&graph, &[BINARY]).unwrap();
    assert!(generated.contains("generated:cie_tables.generated.wgsl"));
    assert!(generated.contains("origin:cie-d65"));
    assert!(generated.contains("origin:cie-cmf"));
    assert!(generated.contains("origin:cie-leds"));
    assert!(generated.contains("origin:gia-dubinsky2020-workbook"));

    let crate_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let original = crate_root.join("Cargo.toml.orig");
    let manifest = read_at(&if original.is_file() {
        original
    } else {
        crate_root.join("Cargo.toml")
    });
    let package = manifest.parse::<toml::Table>().unwrap();
    let actual_excludes: BTreeSet<_> = package["package"]["exclude"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry.as_str().unwrap())
        .collect();
    assert!(actual_excludes.contains("/data/reference_spectra/"));
    assert!(actual_excludes.contains("/data/CIE_illum_LEDs_1nm.csv"));
    for id in inventory {
        let excluded =
            id.starts_with("data/reference_spectra/") || id == "data/CIE_illum_LEDs_1nm.csv";
        assert_eq!(graph[id].kind == "private-source", excluded, "{id}");
        assert_eq!(fixture.contains(&id), !excluded, "{id}");
    }
    for id in &fixture {
        assert!(
            Path::new(env!("CARGO_MANIFEST_DIR")).join(id).is_file(),
            "{id}"
        );
    }

    let cie_notice = include_str!("../../data/provenance/cie-attribution-v1.txt");
    let recorded_notices = format!("{cie_notice}\n{}", include_str!("../../LICENSE"));
    for (artifact, contents) in [(SOURCE, fixture.as_slice()), (BINARY, &[][..])] {
        let hold = gate::verify_public(&graph, artifact, contents, &recorded_notices).unwrap_err();
        assert_eq!(
            hold,
            "unresolved distribution evidence for data/chromophores.toml"
        );
    }
    let led = "data/cie_illum_leds_5nm.csv";
    assert!(gate::verify_public(&graph, led, &[], cie_notice).is_ok());
    let stripped = cie_notice.replace("5 nm selection over 380–780 nm, with values unchanged", "");
    assert!(
        gate::verify_public(&graph, led, &[], &stripped)
            .unwrap_err()
            .contains("missing attribution")
    );

    // A caller supplies the staged artifact's complete spectral-content list and actual notice text.
    if let Some(path) = std::env::var_os("PLEOCHROMA_PUBLIC_CONTENTS") {
        let candidate = read_at(Path::new(&path));
        let (root, contents) = manifest_paths(&candidate);
        let notice_path = std::env::var_os("PLEOCHROMA_PUBLIC_NOTICES")
            .expect("supply the staged artifact's public notice file");
        let notices = read_at(Path::new(&notice_path));
        gate::verify_public(&graph, root, &contents, &notices)
            .unwrap_or_else(|error| panic!("public distribution prohibited: {error}"));
    }
}

fn read_at(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

#[test]
fn test_d10_distribution_gate_rejects_missing_notices_and_unreviewed_outputs() {
    let approved = "\
id\tkind\tdecision\tbasis\tevidence\treviewer\tnotice\tparents\n\
origin:fixture\toriginal\tapproved\tOriginal test spectrum\tFixture record 1\tTest reviewer\tFixture spectrum by Author\t\n\
data/approved.csv\tembedded\tderived\tDerived test spectrum\t\t\t\torigin:fixture\n\
artifact:pleochroma-source\tartifact\tderived\tSource fixture\t\t\t\tdata/approved.csv\n";
    let graph = gate::parse(approved);
    let contents = ["data/approved.csv"];
    let notice = "Fixture spectrum by Author";
    assert!(gate::verify_public(&graph, SOURCE, &contents, notice).is_ok());
    assert!(
        gate::verify_public(&graph, SOURCE, &[], notice)
            .unwrap_err()
            .contains("omits")
    );
    assert!(
        gate::verify_public(&graph, SOURCE, &contents, "")
            .unwrap_err()
            .contains("attribution")
    );
    let added = ["data/approved.csv", "data/unreviewed-derived.csv"];
    assert!(
        gate::verify_public(&graph, SOURCE, &added, notice)
            .unwrap_err()
            .contains("unclassified")
    );

    let held = approved.replace("approved\tOriginal", "held\tOriginal");
    assert!(
        gate::verify_public(&gate::parse(&held), SOURCE, &contents, notice)
            .unwrap_err()
            .contains("unresolved distribution evidence for origin:fixture")
    );
    let undocumented = approved.replace("Fixture record 1\tTest reviewer", "\t");
    assert!(
        gate::verify_public(&gate::parse(&undocumented), SOURCE, &contents, notice)
            .unwrap_err()
            .contains("missing approval evidence")
    );
    let no_notice = approved.replace("Fixture spectrum by Author", "");
    assert!(
        gate::verify_public(&gate::parse(&no_notice), SOURCE, &contents, notice)
            .unwrap_err()
            .contains("missing approval evidence or notice")
    );
    let untraceable = approved.replace("\t\t\t\torigin:fixture", "\t\t\t\t");
    assert!(
        gate::verify_public(&gate::parse(&untraceable), SOURCE, &contents, notice)
            .unwrap_err()
            .contains("untraceable")
    );
    let unknown = approved.replace("embedded\tderived", "unknown\tderived");
    assert!(
        gate::verify_public(&gate::parse(&unknown), SOURCE, &contents, notice)
            .unwrap_err()
            .contains("unknown distribution node kind")
    );
    let private = approved.replace("embedded\tderived", "private-source\theld");
    assert!(
        gate::verify_public(&gate::parse(&private), SOURCE, &contents, notice)
            .unwrap_err()
            .contains("private-source payload")
    );
}

#[test]
fn test_d10_reduced_fixture_mode_requires_explicit_declaration_and_absence() {
    let package = Some("spectral-fixtures = \"omit-private-spectra-v1\"\n");
    let export = Some("omit-private-spectra-v1\n");
    assert_eq!(
        private_spectra::reduced_mode(None, None, true, true),
        Ok(false)
    );
    assert_eq!(
        private_spectra::reduced_mode(package, None, false, false),
        Ok(true)
    );
    assert_eq!(
        private_spectra::reduced_mode(None, export, false, false),
        Ok(true)
    );
    assert!(private_spectra::reduced_mode(None, Some("typo"), false, false).is_err());
    assert!(private_spectra::reduced_mode(Some("other metadata"), None, false, false).is_err());
    for present in [(true, true), (true, false), (false, true)] {
        assert!(private_spectra::reduced_mode(package, None, present.0, present.1).is_err());
    }
    for missing in [(false, false), (true, false), (false, true)] {
        assert!(private_spectra::reduced_mode(None, None, missing.0, missing.1).is_err());
    }
}
