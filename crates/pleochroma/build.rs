//! Computes a stable content hash of the files this crate's build reads (its module files, the
//! files their literal includes name, and the shader sources this script reads) and exposes it
//! to `lib.rs` as `PLEOCHROMA_SOURCE_HASH` (`pleochroma::SOURCE_HASH`), and a hash of the crate version as `PLEOCHROMA_BUILD_ID`
//! (`pleochroma::BUILD_ID`). Both feed the handshake identity (see
//! `pleochroma-net`'s `handshake` module): `BUILD_ID` is the primary, always-enforced
//! check; `SOURCE_HASH` travels in HELLO and WELCOME for diagnostics only and is never
//! compared, so builds of the same version from different machines pair normally.
//!
//! # Why this exists
//!
//! `pleochroma-net`'s wire protocol handshake refuses to pair a viewer and a remote
//! worker whose `pleochroma` builds disagree -- see `pleochroma-net`'s `handshake`
//! module. Mixing samples traced by two different physics implementations produces a
//! silently, plausibly wrong image: no crash, just numbers that look like a render and
//! aren't. `BUILD_ID` alone can't fully catch this on its own: it's a hash of the crate
//! VERSION, so it only catches a mismatch when the release rule below ("bump the
//! version whenever the physics changes") was actually followed. `SOURCE_HASH`, being a
//! content hash of the actual source tree, catches a physics-affecting edit that never
//! bumped the version at all. A plain "protocol
//! version" field could never catch either case (the wire format didn't change, the
//! *physics* did).
//!
//! # Why a content hash, not `git describe`
//!
//! A content hash works regardless of VCS state. Unlike a commit hash, it also flags
//! uncommitted local edits, which a `git`-based check would treat as the last commit.
//!
//! # Why not `DefaultHasher`
//!
//! `DefaultHasher` is not guaranteed stable across Rust versions, so two toolchains could
//! disagree on the same source. FNV-1a is fully specified: the same bytes always give the
//! same hash, on any platform or toolchain.
//!
//! # Determinism
//!
//! - Only files the build reads count: `build/source_files.rs` follows the `mod`
//!   declarations and literal includes from `src/lib.rs`, from this script and from the root of
//!   the `pleochroma-build` crate (`build/lib.rs`, the shared build code), and
//!   `build/shader_inputs.rs` enumerates sources for every supported shader configuration. The
//!   files of the build crate are read from its own folder: the published `pleochroma` has no
//!   `build/`, and it hashes the same files under the same names.
//!   A file that merely lies in the tree (a stale module, editor backup or runtime test table)
//!   changes nothing. The walk ignores `cfg`, so what unit test code includes counts too; a test
//!   therefore reads a doc, a run record, a script, a bench or a manifest at run time, and every
//!   input lies under `src/`, `build/` or `data/`, or is this script
//!   (`build/source_files/inventory_tests.rs` holds that). So the text of `Cargo.toml` changes
//!   nothing: comments and metadata change no traced sample (the version is `BUILD_ID`), and
//!   `cargo publish` rewrites it. The locked
//!   identity of the selected `glam` package is an input (`build/lock_file.rs`): the SIMD twins
//!   mirror `glam`'s `DMat3` determinant and inverse bit for bit (the workspace pins `=0.34.1`).
//!   When the lock cannot identify an immutable source for that package, the hash carries an
//!   unverified marker and the build reports that status separately. Features are reported
//!   separately from the source hash.
//! - Files are sorted and hashed by POSIX-normalized relative path (`/`, not `\`), so the
//!   hash does not depend on directory-listing order or the path separator.
//! - The relative path itself is hashed alongside each file's contents, so renaming a
//!   file changes the id even if no byte of any file's content changed.
//! - Line endings are normalized (`\r\n` -> `\n`) before hashing, so an identical
//!   checkout differing only by CRLF/LF (e.g. Windows author, Linux worker) hashes
//!   identically.

use std::{
    fs,
    path::{Path, PathBuf},
};

use pleochroma_build::{
    cie_tables, lock_file, private_spectra, shader_emit, shader_output,
    source_files::{hash_inputs, input_path},
    source_hash::{FNV_OFFSET_BASIS, fnv1a_update, hash_input},
};

/// Reports the selected dependency versions and returns glam's immutable lock identity.
fn report_dependencies(manifest_dir: &Path) -> Option<String> {
    let resolution = lock_file::resolve(manifest_dir);
    for input in &resolution.inputs {
        println!("cargo:rerun-if-changed={}", input.display());
    }
    let package_version = env!("CARGO_PKG_VERSION");
    let glam = resolution.selected(package_version, "glam");
    let glam_version = glam.as_ref().map_or("unknown", |package| package.version);
    println!("cargo:rustc-env=PLEOCHROMA_GLAM_VERSION={glam_version}");
    let glam_requirement = resolution
        .dependency_requirement("glam")
        .unwrap_or("unknown");
    println!("cargo:rustc-env=PLEOCHROMA_GLAM_REQUIREMENT={glam_requirement}");
    let record = glam.and_then(|package| package.verified_record());
    let verified = u8::from(record.is_some());
    println!("cargo:rustc-env=PLEOCHROMA_NUMERICAL_DEPENDENCY_VERIFIED={verified}");
    if record.is_none() {
        let lock = resolution.lock_path.as_ref().map_or_else(
            || "no governing lock".to_owned(),
            |path| path.display().to_string(),
        );
        println!("cargo:warning=glam dependency identity is unverified ({lock})");
    }
    if std::env::var_os("CARGO_FEATURE_GPU").is_some() {
        let version = resolution
            .selected(package_version, "wgpu")
            .map_or("unknown", |package| package.version);
        println!("cargo:rustc-env=PLEOCHROMA_WGPU_VERSION={version}");
    }
    record
}

fn write_artifact(out_dir: &Path, name: &str, content: &str) {
    shader_output::write_if_changed(out_dir, name, content)
        .unwrap_or_else(|error| panic!("cannot write {}: {error}", out_dir.join(name).display()));
}

fn report_shaders(manifest_dir: &Path, out_dir: &Path) {
    let request = match std::env::var("PLEOCHROMA_WGSL_BISECT") {
        Ok(request) => request,
        Err(std::env::VarError::NotPresent) => String::new(),
        Err(error) => panic!("invalid PLEOCHROMA_WGSL_BISECT: {error}"),
    };
    // The generated `CieTables` struct declares fixed row counts; both table files must hold them.
    cie_tables::verify_table_files(manifest_dir);
    let shader_dir = manifest_dir.join("src/renderer/shaders");
    let read = |name: &str| {
        let path = shader_dir.join(name);
        fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
    };
    // Cargo shares this build script's outputs between a GPU library and its unit tests.
    // Plain GPU unit tests also include the generated self-check shaders. CPU unit tests
    // assemble those same units from embedded inputs in memory.
    let gpu = std::env::var_os("CARGO_FEATURE_GPU").is_some();
    let (report, digests) = shader_emit::generate_with_digests(
        &read,
        &mut |name, source| write_artifact(out_dir, name, source),
        gpu,
        &request,
    )
    .unwrap_or_else(|error| panic!("{error}"));
    let diagnostic = report.diagnostic();
    let shader_identity = format!(
        "/// Whether this build requested a diagnostic WGSL substitution.\n\
         pub const SHADER_DIAGNOSTIC: bool = {diagnostic};\n\
         /// Canonical requested WGSL substitutions. The key `all` selects every operation.\n\
         pub const SHADER_REQUESTED_TRANSFORMS: &[&str] = &{:?};\n\
         /// Applied WGSL substitutions and their hit counts in the shared source pieces.\n\
         pub const SHADER_APPLIED_TRANSFORMS: &[(&str, usize)] = &{:?};\n\
         /// Generated WGSL file names and SHA-256 digests of their final bytes, sorted by name.\n\
         pub const SHADER_UNIT_DIGESTS: &[(&str, &str)] = &{:?};\n",
        report.requested,
        report.applied,
        digests.iter().collect::<Vec<_>>(),
    );
    write_artifact(out_dir, "shader_identity.rs", &shader_identity);
    for (name, value, file) in [
        (
            "KERNEL_SET_HASH",
            report.event_hash,
            "ew_kernel_set_hash.rs",
        ),
        (
            "WHITTED_KERNEL_HASH",
            report.whitted_hash,
            "whitted_kernel_hash.rs",
        ),
    ] {
        write_artifact(
            out_dir,
            file,
            &format!("pub const {name}: &str = \"{value:016x}\";\n"),
        );
    }
    for (key, hits) in report.applied {
        println!("cargo:warning=WGSL bisect: {key} reverted at {hits} site(s)");
    }
}

fn main() {
    let manifest_dir = PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo"),
    );
    private_spectra::configure(&manifest_dir);
    let src_dir = manifest_dir.join("src");
    let glam = report_dependencies(&manifest_dir);
    let out_dir =
        PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR is set by cargo for build scripts"));

    println!("cargo:rerun-if-env-changed=PLEOCHROMA_WGSL_BISECT");
    report_shaders(&manifest_dir, &out_dir);

    // No library root: emit an explicit sentinel rather than a hash of nothing.
    // `parse_build_id` maps any non-16-hex-char string to `UNKNOWN_BUILD_HASH`, which
    // `verify_compatible` always refuses.
    if !src_dir.join("lib.rs").is_file() {
        println!("cargo:rerun-if-changed={}", src_dir.display());
        println!("cargo:rustc-env=PLEOCHROMA_SOURCE_HASH=unknown");
        println!("cargo:rustc-env=PLEOCHROMA_BUILD_ID=unknown");
        return;
    }

    // Include shader inputs for every supported feature set, regardless of which units this
    // build emits. Their relative paths are part of the stable hash.
    let inputs = hash_inputs(&manifest_dir);

    let mut hash = FNV_OFFSET_BASIS;
    for rel in &inputs {
        let abs = input_path(&manifest_dir, rel);
        let contents = fs::read(&abs)
            .unwrap_or_else(|e| panic!("cannot read {} for the source hash: {e}", abs.display()));
        hash = hash_input(hash, rel, &contents);
        println!("cargo:rerun-if-changed={}", abs.display());
    }
    let glam = glam
        .as_deref()
        .unwrap_or("cargo-lock-dependency-v1\0glam\0unverified\0");
    let hash = fnv1a_update(hash, glam.as_bytes());

    let source_hash = format!("{hash:016x}");
    println!("cargo:rustc-env=PLEOCHROMA_SOURCE_HASH={source_hash}");

    // The primary handshake identity is the crate VERSION, not the source hash, so builds
    // of one release pair even when their checkouts differ in metadata or platform-only
    // code. That rests on the release rule "bump the version whenever anything under src/
    // that affects a traced sample changes", which nothing enforces. The source hash
    // (`pleochroma::SOURCE_HASH`) travels in the handshake for diagnostics only and is
    // never compared (see `pleochroma-net::handshake`).
    // `CARGO_PKG_VERSION` is already resolved for workspace inheritance. An empty value
    // must not hash into a plausible id, so it falls back to the `unknown` sentinel.
    let build_id = match std::env::var("CARGO_PKG_VERSION") {
        Ok(version) if !version.trim().is_empty() => {
            format!(
                "{:016x}",
                fnv1a_update(FNV_OFFSET_BASIS, version.trim().as_bytes())
            )
        }
        _ => "unknown".to_string(),
    };
    println!("cargo:rustc-env=PLEOCHROMA_BUILD_ID={build_id}");
}
