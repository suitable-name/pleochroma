//! The whole input set of `PLEOCHROMA_SOURCE_HASH`, reconciled with
//! inventories that do not come from the module walk.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use super::{crate_files, hash_inputs};
use crate::source_hash::normalize_crlf;

mod history;

/// The reviewed inputs that are neither a Rust file under `src/` or `build/`, `build.rs`, nor a
/// shader under `src/renderer/shaders/`: the targets of the crate's literal includes. A new or
/// removed include is approved by changing this list.
const OTHER_INPUTS: &[&str] = &[
    "data/chromophores.toml",
    "data/cie_illum_leds_5nm.csv",
    "data/color_variants.toml",
    "data/color_variants/beryl_topaz_tourmaline_andalusite.toml",
    "data/color_variants/corundum_spinel_chrysoberyl.toml",
    "data/color_variants/diamond.toml",
    "data/color_variants/garnet_peridot_zircon_benitoite_tanzanite.toml",
    "data/color_variants/nanosital.toml",
    "data/color_variants/quartz_diamond_opal_synthetics_glass.toml",
    "data/reference_spectra/alexandrite_natural_russian.csv",
    "data/reference_spectra/amethyst_80ppmw_fe.csv",
    "data/reference_spectra/caltech_chrysoberyl_grr874_5nm.csv",
    "data/reference_spectra/caltech_chrysoberyl_grr874_beta_ch874a_0p717mm.csv",
    "data/reference_spectra/caltech_emerald_grr3570_5nm.csv",
    "data/reference_spectra/caltech_olivine_grr418_alpha.csv",
    "data/reference_spectra/caltech_olivine_grr418_beta.csv",
    "data/reference_spectra/caltech_olivine_grr418_gamma.csv",
    "data/reference_spectra/caltech_quartz_amethyst_ameth_bo_5nm.csv",
    "data/reference_spectra/caltech_ruby_grr1843_eperpc_0p787mm.csv",
    "data/reference_spectra/caltech_sapphire_grr1020a_eparc_4p289mm.csv",
    "data/reference_spectra/caltech_sapphire_grr1020a_eperpc_4p289mm.csv",
    "data/reference_spectra/caltech_zoisite_grr1265_5nm.csv",
    "data/reference_spectra/caltech_zoisite_grr2292_blue_digest_10nm.csv",
    "data/reference_spectra/citrine_annealed_amethyst.csv",
    "data/reference_spectra/corundum_v_0p26wt_v2o3.csv",
    "data/reference_spectra/emerald_colombian_muzo.csv",
    "data/reference_spectra/gia_cr3plus_sample1110_sigma.csv",
    "data/reference_spectra/gia_dubinsky2020_corundum_six_chromophores_sigma_1nm.csv",
    "data/reference_spectra/gia_v3plus_fe2plus_ti4plus_sigma_5nm.csv",
    "data/reference_spectra/peridot_fo90.csv",
    "data/reference_spectra/ruby2_synthesised_0p25wt.csv",
    "data/reference_spectra/ruby_r1_synthetic_verneuil_0p05wt.csv",
    "data/reference_spectra/ruby_r2_synthetic_flux_0p25wt.csv",
    "data/reference_spectra/ruby_r3_mogok_0p72wt.csv",
    "data/reference_spectra/sapphire2_moderate_4mm.csv",
    "data/reference_spectra/sapphire_s_bas_basaltic.csv",
    "data/reference_spectra/sapphire_s_met_metamorphic.csv",
    "data/reference_spectra/tanzanite_heated_0p38wt_v2o3.csv",
    "data/reference_spectra/tanzanite_natural_0p38v_0p12ti.csv",
    "data/reference_spectra/variant_andalusite_fe_ti_brazil_light_zone_beta.csv",
    "data/reference_spectra/variant_andalusite_v_cr_llano_beta.csv",
    "data/reference_spectra/variant_andalusite_v_cr_llano_gamma.csv",
    "data/reference_spectra/variant_aquamarine_santa_maria_grr1780_eperpc.csv",
    "data/reference_spectra/variant_chrysoberyl_yellow_grr171_beta_1p193mm.csv",
    "data/reference_spectra/variant_heliodor_golden_grr309_eperpc.csv",
    "data/reference_spectra/variant_tanzanite_unheated_gamma.csv",
    "data/reference_spectra/variant_topaz_blue_irradiated_grr1632_beta.csv",
    "data/reference_spectra/variant_topaz_blue_irradiated_grr1632_gamma.csv",
    "data/reference_spectra/variant_topaz_blue_natural_gia3828_beta.csv",
    "data/reference_spectra/variant_topaz_blue_natural_gia3828_gamma.csv",
    "data/reference_spectra/variant_tourmaline_yellow_grr1935_yellow_eparc.csv",
    "data/reference_spectra/variant_zoisite_green_beta.csv",
    "src/optics/raytracer/environment/tests_baseline_bits.txt",
];

/// The inputs the removal of `#[path]` moved, as `(path before, path after)`. The full listing
/// from before the modules moved is compared in [`history`].
const MOVED_INPUTS: &[(&str, &str)] = &[
    ("build/lock_file_tests.rs", "build/lock_file/tests.rs"),
    ("build/shader_fixtures.rs", "src/shader_fixtures.rs"),
    (
        "build/shader_fixtures_tests.rs",
        "src/shader_fixtures/tests.rs",
    ),
    (
        "src/renderer/gpu/path_cache/pass.rs",
        "src/renderer/gpu/frame/cached_pass.rs",
    ),
    (
        "src/renderer/gpu/path_cache/pass_completion.rs",
        "src/renderer/gpu/frame/cached_pass/completion.rs",
    ),
    (
        "src/renderer/gpu/path_cache/pass_submit.rs",
        "src/renderer/gpu/frame/cached_pass/submit.rs",
    ),
    (
        "src/renderer/gpu/path_cache/pass_tests.rs",
        "src/renderer/gpu/frame/cached_pass/tests.rs",
    ),
    (
        "src/renderer/gpu/path_cache/pass_upload_tests.rs",
        "src/renderer/gpu/frame/cached_pass/upload_tests.rs",
    ),
];

fn pleochroma_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the build crate sits in the pleochroma crate directory")
}

/// Every file with `extension` below `root/dir`, read from the directory listing.
fn files_below(root: &Path, dir: &str, extension: &str, out: &mut BTreeSet<String>) {
    for entry in fs::read_dir(root.join(dir)).expect("a directory of the crate") {
        let entry = entry.expect("a directory entry");
        let name = entry.file_name().into_string().expect("a UTF-8 file name");
        let rel = format!("{dir}/{name}");
        if entry.file_type().expect("the entry's type").is_dir() {
            files_below(root, &rel, extension, out);
        } else if Path::new(&name)
            .extension()
            .is_some_and(|found| found == extension)
        {
            out.insert(rel);
        }
    }
}

/// The hash input set equals, in both directions, the Rust files and shaders
/// the directory listing shows plus the reviewed include targets, and every moved input is
/// listed under its new path only. Fails when a module, include or shader input is lost (for
/// example `build/lib.rs` or a `shader_inputs` group left out) or an unreviewed include appears.
#[test]
fn the_hash_inputs_are_the_tree_and_the_reviewed_includes() {
    let root = pleochroma_dir();
    let mut expected: BTreeSet<String> = OTHER_INPUTS.iter().map(|&s| s.to_owned()).collect();
    expected.insert("build.rs".to_owned());
    files_below(root, "src", "rs", &mut expected);
    files_below(root, "build", "rs", &mut expected);
    files_below(root, "src/renderer/shaders", "wgsl", &mut expected);
    let actual = hash_inputs(root);

    let lost: Vec<&String> = expected.difference(&actual).collect();
    let unreviewed: Vec<&String> = actual.difference(&expected).collect();
    assert_eq!(lost, [] as [&String; 0], "inputs the hash does not read");
    assert_eq!(unreviewed, [] as [&String; 0], "inputs nothing approved");

    for &(before, after) in MOVED_INPUTS {
        assert!(!actual.contains(before), "{before} is still an input");
        assert!(actual.contains(after), "{after} (was {before}) is lost");
    }
    let targets: BTreeSet<&str> = MOVED_INPUTS.iter().map(|&(_, after)| after).collect();
    assert_eq!(
        targets.len(),
        MOVED_INPUTS.len(),
        "two inputs share a target"
    );
}

/// Every hash input is `build.rs` or lies under `src/`, `build/` or `data/`.
/// No doc, run record, script, bench, test or file outside the crate counts, so committing the
/// record of a harness run leaves the hash that record has to match unchanged. Fails when
/// library or unit test code names such a file in a literal include.
#[test]
fn no_hash_input_is_a_doc_a_run_record_or_outside_the_crate() {
    let inputs = hash_inputs(pleochroma_dir());
    let foreign: Vec<&str> = inputs
        .iter()
        .map(String::as_str)
        .filter(|&path| {
            path != "build.rs"
                && !["src/", "build/", "data/"]
                    .iter()
                    .any(|folder| path.starts_with(folder))
        })
        .collect();
    assert_eq!(foreign, [] as [&str; 0]);
}

/// One row of a fixture's approved inventory: an earlier input, where it now is and what it now
/// holds.
struct Approved {
    old: &'static str,
    new: &'static str,
    contents: &'static str,
}

const fn row(old: &'static str, new: &'static str, contents: &'static str) -> Approved {
    Approved { old, new, contents }
}

const TABLE_BEFORE: &str = "pub const T: &str = include_str!(\"table.txt\");\n";
const TABLE_AFTER: &str = "pub const T: &str = include_str!(\"table.txt\");\nmod pass;\n";

/// The preserved fixture before the move.
const BEFORE: &[Approved] = &[
    row("src/lib.rs", "src/lib.rs", "mod table;\nmod pass;\n"),
    row("src/pass.rs", "src/pass.rs", "// pass\n"),
    row("src/table.rs", "src/table.rs", TABLE_BEFORE),
    row("src/table.txt", "src/table.txt", "1 2 3\n"),
];

/// The approved inventory after `pass.rs` moved below `table`.
const AFTER: &[Approved] = &[
    row("src/lib.rs", "src/lib.rs", "mod table;\n"),
    row("src/pass.rs", "src/table/pass.rs", "// pass\n"),
    row("src/table.rs", "src/table.rs", TABLE_AFTER),
    row("src/table.txt", "src/table.txt", "1 2 3\n"),
];

/// The differences between the hash inputs of the tree at `root` and `approved`.
fn reconcile(approved: &[Approved], root: &Path) -> Vec<String> {
    let inputs = crate_files(root, "src/lib.rs");
    let mut targets = BTreeMap::new();
    let mut differences = Vec::new();
    for Approved { old, new, contents } in approved {
        if let Some(first) = targets.insert(*new, *old) {
            differences.push(format!("duplicate: {first} and {old} both map to {new}"));
        } else if !inputs.contains(*new) {
            differences.push(format!("missing: {new} (was {old})"));
        } else {
            let found = fs::read(root.join(new)).expect("an input of the fixture");
            if normalize_crlf(&found) != contents.as_bytes() {
                differences.push(format!("changed: {new} (was {old})"));
            }
        }
    }
    differences.extend(
        inputs
            .iter()
            .filter(|path| !targets.contains_key(path.as_str()))
            .map(|path| format!("unexpected: {path}")),
    );
    differences
}

/// A fixture crate in a fresh temporary directory, removed on drop.
struct Fixture(PathBuf);

impl Fixture {
    fn new(case: &str, files: &[(&str, &str)]) -> Self {
        let root = std::env::temp_dir().join(format!(
            "pleochroma-hash-inventory-{}-{case}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        for (path, contents) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().expect("a file in a directory"))
                .expect("the fixture directory");
            fs::write(path, contents).expect("a fixture file");
        }
        Self(root)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The files of `approved` as a fixture, with `edits` written over them (a later entry wins).
fn fixture(case: &str, approved: &[Approved], edits: &[(&str, &str)]) -> Fixture {
    let mut files: Vec<(&str, &str)> = approved.iter().map(|r| (r.new, r.contents)).collect();
    files.extend_from_slice(edits);
    Fixture::new(case, &files)
}

/// A preserved tree and the same files at other paths (with CRLF line endings too) reconcile
/// with their approved inventories; a dropped include, replaced bytes, two inputs mapped to one
/// and an added input each give their exact difference, naming the original and current paths.
/// Fails when the walk stops reading includes or nested modules, or when only named canaries are
/// compared.
#[test]
fn a_move_reconciles_and_each_deviation_is_named() {
    let before = fixture("before", BEFORE, &[]);
    assert_eq!(reconcile(BEFORE, &before.0), [] as [String; 0]);
    let moved = fixture("moved", AFTER, &[]);
    assert_eq!(reconcile(AFTER, &moved.0), [] as [String; 0]);
    let crlf = fixture("crlf", AFTER, &[("src/table/pass.rs", "// pass\r\n")]);
    assert_eq!(reconcile(AFTER, &crlf.0), [] as [String; 0]);
    let loose_file = fixture("loose-file", AFTER, &[("src/stale.rs", "// stale\n")]);
    assert_eq!(reconcile(AFTER, &loose_file.0), [] as [String; 0]);

    let dropped = fixture("dropped", AFTER, &[("src/table.rs", "mod pass;\n")]);
    assert_eq!(
        reconcile(AFTER, &dropped.0),
        [
            "changed: src/table.rs (was src/table.rs)",
            "missing: src/table.txt (was src/table.txt)"
        ]
    );
    let replaced = fixture("replaced", AFTER, &[("src/table.txt", "1 2 4\n")]);
    assert_eq!(
        reconcile(AFTER, &replaced.0),
        ["changed: src/table.txt (was src/table.txt)"]
    );
    let added = fixture(
        "added",
        AFTER,
        &[
            ("src/lib.rs", "mod table;\nmod loose;\n"),
            ("src/loose.rs", "// loose\n"),
        ],
    );
    assert_eq!(
        reconcile(AFTER, &added.0),
        [
            "changed: src/lib.rs (was src/lib.rs)",
            "unexpected: src/loose.rs"
        ]
    );
    let doubled = [
        row("src/lib.rs", "src/lib.rs", "mod table;\n"),
        row("src/pass.rs", "src/table/pass.rs", "// pass\n"),
        row("src/copy.rs", "src/table/pass.rs", "// pass\n"),
        row("src/table.rs", "src/table.rs", TABLE_AFTER),
        row("src/table.txt", "src/table.txt", "1 2 3\n"),
    ];
    assert_eq!(
        reconcile(&doubled, &moved.0),
        ["duplicate: src/pass.rs and src/copy.rs both map to src/table/pass.rs"]
    );
}
