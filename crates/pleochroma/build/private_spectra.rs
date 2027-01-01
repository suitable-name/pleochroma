//! Explicit fixture modes for the full development tree and reduced source distributions.

#[cfg(not(test))]
use std::{fs, io, path::Path};

const PACKAGE_RECORD: &str = "spectral-fixtures = \"omit-private-spectra-v1\"";
const EXPORT_RECORD: &str = "omit-private-spectra-v1";
#[cfg(not(test))]
const EXPORT_MARKER: &str = "data/provenance/source-distribution.txt";

#[cfg(not(test))]
fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Selects reduced mode only for a packaging record or explicitly marked source export.
/// A reduced tree must omit both private fixture groups together.
///
/// # Errors
///
/// A message when the declaration is not recognized or the tree contradicts its mode.
pub fn reduced_mode(
    original_manifest: Option<&str>,
    source_export: Option<&str>,
    has_reference_spectra: bool,
    has_full_led: bool,
) -> Result<bool, &'static str> {
    let packaged = original_manifest
        .is_some_and(|text| text.lines().any(|line| line.trim() == PACKAGE_RECORD));
    if source_export.is_some_and(|text| text.trim() != EXPORT_RECORD) {
        return Err("unrecognized spectral fixture declaration");
    }
    let reduced = packaged || source_export.is_some();
    match (reduced, has_reference_spectra, has_full_led) {
        (true, false, false) => Ok(true),
        (false, true, true) => Ok(false),
        (true, _, _) => Err("reduced distribution still contains private spectral fixtures"),
        (false, _, _) => Err("development tree is missing private spectral fixtures"),
    }
}

/// Selects the fixture mode of the tree at `manifest_dir` and prints its cargo directives.
///
/// # Panics
///
/// When the packaging metadata or the private inventory cannot be read, or the tree contradicts its mode.
#[cfg(not(test))]
pub fn configure(manifest_dir: &Path) {
    let original = manifest_dir.join("Cargo.toml.orig");
    let export = manifest_dir.join(EXPORT_MARKER);
    let spectra = manifest_dir.join("data/reference_spectra");
    let led = manifest_dir.join("data/CIE_illum_LEDs_1nm.csv");
    // Watching the parent also detects creation of an explicitly absent group or marker.
    for path in [
        manifest_dir.join("data"),
        manifest_dir.join("data/provenance"),
    ] {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    // Cargo already watches Cargo.toml and the build script. If Cargo created the original
    // manifest in a source archive, track that file as well.
    if original.is_file() {
        println!("cargo:rerun-if-changed={}", original.display());
    }
    println!("cargo:rustc-check-cfg=cfg(pleochroma_reduced_spectral_fixtures)");
    let original = read_optional(&original).expect("read Cargo package metadata");
    let export = read_optional(&export).expect("read source distribution declaration");
    let reduced = reduced_mode(
        original.as_deref(),
        export.as_deref(),
        spectra.exists(),
        led.exists(),
    )
    .expect("validate spectral fixture layout");
    if reduced {
        println!("cargo:rustc-cfg=pleochroma_reduced_spectral_fixtures");
    } else {
        require_private_inventory(manifest_dir);
    }
}

#[cfg(not(test))]
fn require_private_inventory(manifest_dir: &Path) {
    let inventory = fs::read_to_string(manifest_dir.join("data/provenance/spectra-v1.tsv"))
        .expect("read the private spectral inventory");
    for row in inventory.lines().skip(1) {
        let path = row.split('\t').next().expect("spectral inventory path");
        if path.starts_with("data/reference_spectra/") || path == "data/CIE_illum_LEDs_1nm.csv" {
            assert!(
                manifest_dir.join(path).is_file(),
                "missing private spectral fixture {path}"
            );
        }
    }
}
