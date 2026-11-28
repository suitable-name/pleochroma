//! Computes a stable content hash of this crate's own `src/**/*.rs` and `src/**/*.wgsl`
//! tree (plus every file under `data/` and `build/`, `build.rs` and `Cargo.toml`) and exposes it to `lib.rs` as `PLEOCHROMA_SOURCE_HASH`
//! (`pleochroma::SOURCE_HASH`), and a hash of the crate version as `PLEOCHROMA_BUILD_ID`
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
//! - Files are sorted by path components and hashed by POSIX-normalized path (`/`, not
//!   `\`), so the hash does not depend on directory-listing order or the path separator.
//! - The relative path itself is hashed alongside each file's contents, so renaming a
//!   file changes the id even if no byte of any file's content changed.
//! - Line endings are normalized (`\r\n` -> `\n`) before hashing, so an identical
//!   checkout differing only by CRLF/LF (e.g. Windows author, Linux worker) hashes
//!   identically.

use std::{
    fs,
    path::{Path, PathBuf},
};

#[path = "build/bisect.rs"]
mod bisect;
#[path = "build/echo.rs"]
mod echo;
#[path = "build/zoning.rs"]
mod zoning;

use bisect::{BISECT_PATCHES, bisect, bisect_keys, bisect_report};
use echo::generate_echo_shaders;
use zoning::zoned_bounce_shared;

/// The 64-bit FNV-1a offset basis and prime. See
/// <https://en.wikipedia.org/wiki/Fowler%E2%80%93Noll%E2%80%93Vo_hash_function>.
const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn fnv1a_update(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// Recursively collects every file under `dir`, returned as paths relative to `root`.
/// An unreadable directory or entry fails the build: a file that drops out of the list
/// would change the hash without a message.
fn collect_files(dir: &Path, root: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).unwrap_or_else(|e| {
        panic!(
            "cannot read directory {} for the source hash: {e}",
            dir.display()
        )
    });
    for entry in entries {
        let entry = entry.unwrap_or_else(|e| {
            panic!(
                "cannot read an entry of {} for the source hash: {e}",
                dir.display()
            )
        });
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, root, out);
        } else if let Ok(rel) = path.strip_prefix(root) {
            out.push(rel.to_path_buf());
        }
    }
}

/// POSIX-normalizes a relative path (`/` separators) so the hash is identical whether
/// computed on Windows or Linux.
fn normalize_path(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Ordered pieces of `shaders/transport_physics/`. Each is a contiguous slice of the shader
/// text and ends with its own newline, so `read_concat` joins them with no separator and
/// reproduces the text exactly. Each piece's leading comment says what it holds.
const TRANSPORT_PHYSICS_PIECES: &[&str] = &[
    "01_prelude_polarization.wgsl",
    "02_biaxial_eigenmodes.wgsl",
    "03_dispersion_absorption_frosted.wgsl",
    "04_scattering.wgsl",
    "05_nee_env_sampling.wgsl",
    "06_uniaxial_fullwave_complex.wgsl",
    "07_uniaxial_fullwave_solve.wgsl",
    "08_exit_splitting.wgsl",
    "09_lighting_presets.wgsl",
    "10_concave_tools.wgsl",
    "11_oriented_scattering.wgsl",
    "12_bragg_domains.wgsl",
    "13_surface_ggx.wgsl",
];

/// Ordered pieces of `shaders/transport_bounce/`, joined as in [`TRANSPORT_PHYSICS_PIECES`].
const TRANSPORT_BOUNCE_PIECES: &[&str] = &[
    "01_header_and_constants.wgsl",
    "02_scene_bindings.wgsl",
    "03_rng_and_spectral_tables.wgsl",
    "04_studio_and_hdr_environment.wgsl",
    "05_intersect_and_edge_rounding.wgsl",
    "06_nee_sampling.wgsl",
    "07_camera_and_mode_selection.wgsl",
    "07b_bounce_phases_types.wgsl",
    "08a_index_setup.wgsl",
    "08b_extend_scatter.wgsl",
    "08c_surface.wgsl",
    "08d_arms_frosted_tir_uni_entry.wgsl",
    "08e_arms_uni_internal_generic.wgsl",
    "08f_dispatch_split_tail_step.wgsl",
    "09_finalize_and_ray_gen.wgsl",
];

/// Ordered pieces of `shaders/transport_functions/`, joined as in [`TRANSPORT_PHYSICS_PIECES`].
const TRANSPORT_FUNCTIONS_PIECES: &[&str] = &[
    "01_polarization_fresnel_tir.wgsl",
    "02_dispersion_absorption_uniaxial_index.wgsl",
    "03_frosted_and_scattering.wgsl",
    "04_biaxial_and_scatter_extinguish.wgsl",
    "05_uniaxial_fullwave_and_exit_splitting.wgsl",
    "06_assigned_mode_and_balance.wgsl",
    "07_env_distribution_sampling.wgsl",
    "08_nee_and_intersect.wgsl",
    "09_oriented_scattering.wgsl",
    "10_bragg.wgsl",
    "11_surface.wgsl",
];

/// Zoned-absorption units under `shaders/zoning/`, in concatenation order. They are appended
/// to the shared bounce text (see [`zoned_bounce_shared`](zoning::zoned_bounce_shared)).
const ZONING_PIECES: &[&str] = &[
    "01_zone_table.wgsl",
    "02_zone_kernel.wgsl",
    "03_zone_absorption.wgsl",
];

/// The event wavefront kernels under `shaders/event_wavefront/`, in dispatch order. This is
/// also the `KERNEL_SET_HASH` input order.
///
/// `ScatterOriented`, `ZonedAbsorb` and `ArmUniEntryTransmit` are split off `Scatter`,
/// `Surface` and `ArmUniEntry` to keep each kernel's browser compile time small;
/// `ArmUniEntryFinish` and `ArmUniInternalTransmit` are split off `ArmUniEntryTransmit` and
/// `ArmUniInternal` because the Adreno 740 driver does not link those whole.
const EW_KERNELS: &[(&str, &str)] = &[
    ("Generate", "ew_generate.wgsl"),
    ("Extend", "ew_extend.wgsl"),
    ("Scatter", "ew_scatter.wgsl"),
    ("ScatterOriented", "ew_scatter_oriented.wgsl"),
    ("NeeHg", "ew_nee_hg.wgsl"),
    ("Surface", "ew_surface.wgsl"),
    ("ZonedAbsorb", "ew_zoned_absorb.wgsl"),
    ("ArmFrosted", "ew_arm_frosted.wgsl"),
    ("ArmTir", "ew_arm_tir.wgsl"),
    ("ArmUniEntry", "ew_arm_uni_entry.wgsl"),
    ("ArmUniEntryTransmit", "ew_arm_uni_entry_transmit.wgsl"),
    ("ArmUniEntryFinish", "ew_arm_uni_entry_finish.wgsl"),
    ("ArmUniInternal", "ew_arm_uni_internal.wgsl"),
    (
        "ArmUniInternalTransmit",
        "ew_arm_uni_internal_transmit.wgsl",
    ),
    ("ArmGeneric", "ew_arm_generic.wgsl"),
    ("SplitResolve", "ew_split_resolve.wgsl"),
    ("Tail", "ew_tail.wgsl"),
    ("Finalize", "ew_finalize.wgsl"),
];

const WHITTED_PIECES: &[&str] = &[
    "00_bindings.wgsl",
    "10_exp.wgsl",
    "20_studio.wgsl",
    "30_environment.wgsl",
    "40_intersect.wgsl",
    "50_chain.wgsl",
    "60_frame.wgsl",
];

/// Concatenates `shaders/transport_physics/` (the shared transport physics functions) ahead
/// of each of `spectral_transport.wgsl`, `transport_functions/`, `wavefront_transport.wgsl`
/// and `spectral_transport_staged.wgsl`, and writes each result into `$OUT_DIR`. WGSL has
/// no `#include`, so every one of those units assumes the prelude's symbols are in scope.
///
/// `shaders/transport_bounce/` -- the scene bindings plus the per-bounce
/// `transport_bounce_step`/`transport_finalize_xyz` functions shared by the megakernel and
/// the wavefront pipeline (see `01_header_and_constants.wgsl`) -- is also concatenated in,
/// for every unit except `transport_functions`. That unit holds the standalone per-function
/// kernels, which call neither shared function nor need the scene bindings.
///
/// Deliberately writes into `$OUT_DIR` (under `target/`), never under `src/`: the
/// content hash below walks `src/**/*.wgsl` on disk, and a generated file leaked into
/// `src/` would either double-count as a redundant hash input or, if `.gitignore`d, go
/// missing on a clean checkout and make the hash nondeterministic across `cargo clean`.
///
/// `include_str!(concat!(env!("OUT_DIR"), "/..."))` reads these generated files back at
/// compile time.
fn generate_transport_shaders(manifest_dir: &Path, out_dir: &Path) {
    let shaders_dir = manifest_dir.join("src").join("renderer").join("shaders");
    let read = |name: &str| -> String {
        fs::read_to_string(shaders_dir.join(name))
            .unwrap_or_else(|e| panic!("failed to read shaders/{name}: {e}"))
    };
    // Reads every named piece under `shaders/<subdir>/` in order and concatenates them
    // with no separator; see `TRANSPORT_PHYSICS_PIECES`.
    let read_concat = |subdir: &str, pieces: &[&str]| -> String {
        pieces
            .iter()
            .map(|piece| {
                let rel = format!("{subdir}/{piece}");
                fs::read_to_string(shaders_dir.join(subdir).join(piece))
                    .unwrap_or_else(|e| panic!("failed to read shaders/{rel}: {e}"))
            })
            .collect()
    };
    let prelude = read_concat("transport_physics", TRANSPORT_PHYSICS_PIECES);
    // The whitted unit has its own hash, separate from the event-wavefront kernel set.
    let whitted_tools = read("transport_physics/10_concave_tools.wgsl");
    let whitted = format!(
        "{}\n{}",
        whitted_tools,
        read_concat("whitted", WHITTED_PIECES)
    );
    fs::write(out_dir.join("whitted.generated.wgsl"), &whitted)
        .expect("write whitted generated shader");
    let whitted_hash = fnv1a_update(FNV_OFFSET_BASIS, whitted.replace("\r\n", "\n").as_bytes());
    fs::write(
        out_dir.join("whitted_kernel_hash.rs"),
        format!("pub const WHITTED_KERNEL_HASH: &str = \"{whitted_hash:016x}\";\n"),
    )
    .expect("write whitted kernel hash");
    let bounce_shared = read_concat("transport_bounce", TRANSPORT_BOUNCE_PIECES);
    // The shared bounce text is its zoned variant (see `zoned_bounce_shared`).
    let bounce_shared = zoned_bounce_shared(&shaders_dir, &bounce_shared);
    // Diagnostic reverts (`PLEOCHROMA_WGSL_BISECT`), none by default.
    let bisect_keys = bisect_keys();
    let mut bisect_hits = vec![0usize; BISECT_PATCHES.len()];
    let prelude = bisect(&prelude, &bisect_keys, &mut bisect_hits);
    let bounce_shared = bisect(&bounce_shared, &bisect_keys, &mut bisect_hits);
    bisect_report(&bisect_keys, &bisect_hits);

    // (body file, whether `transport_bounce` is concatenated between the prelude and the
    // body); see this function's doc comment.
    let units: [(&str, bool); 4] = [
        ("spectral_transport.wgsl", true),
        ("transport_functions.wgsl", false),
        ("wavefront_transport.wgsl", true),
        // The staged megakernel: the same prelude and bounce text, with its own entry point.
        ("spectral_transport_staged.wgsl", true),
    ];

    for (name, needs_bounce_shared) in units {
        // `transport_functions` is a directory of ordered pieces (see
        // `TRANSPORT_FUNCTIONS_PIECES`); the other units are single files.
        let body = if name == "transport_functions.wgsl" {
            read_concat("transport_functions", TRANSPORT_FUNCTIONS_PIECES)
        } else {
            read(name)
        };
        let generated = if needs_bounce_shared {
            format!(
                "// GENERATED by build.rs: shaders/transport_physics.wgsl + \
                 shaders/transport_bounce.wgsl + shaders/{name}.\n\
                 // Do not edit this file -- edit the sources above instead.\n\n\
                 {prelude}\n{bounce_shared}\n{body}"
            )
        } else {
            format!(
                "// GENERATED by build.rs: shaders/transport_physics.wgsl + shaders/{name}.\n\
                 // Do not edit this file -- edit the two sources above instead.\n\n{prelude}\n{body}"
            )
        };
        let out_name = name.replace(".wgsl", ".generated.wgsl");
        fs::write(out_dir.join(&out_name), generated)
            .unwrap_or_else(|e| panic!("failed to write {out_name} to OUT_DIR: {e}"));
    }

    let common = fs::read_to_string(shaders_dir.join("event_wavefront").join("00_common.wgsl"))
        .unwrap_or_else(|e| panic!("failed to read shaders/event_wavefront/00_common.wgsl: {e}"));

    let mut ew_hash = FNV_OFFSET_BASIS;
    for &(_name, file) in EW_KERNELS {
        let kernel_body = fs::read_to_string(shaders_dir.join("event_wavefront").join(file))
            .unwrap_or_else(|e| panic!("failed to read shaders/event_wavefront/{file}: {e}"));
        let generated = format!(
            "// GENERATED by build.rs: shaders/transport_physics.wgsl + \
             shaders/transport_bounce.wgsl + shaders/event_wavefront/00_common.wgsl + \
             shaders/event_wavefront/{file}.\n\
             // Do not edit this file -- edit the sources above instead.\n\n\
             {prelude}\n{bounce_shared}\n{common}\n{kernel_body}"
        );
        let out_name = file.replace(".wgsl", ".generated.wgsl");
        fs::write(out_dir.join(&out_name), &generated)
            .unwrap_or_else(|e| panic!("failed to write {out_name} to OUT_DIR: {e}"));

        let normalized = generated.replace("\r\n", "\n");
        ew_hash = fnv1a_update(ew_hash, normalized.as_bytes());
    }

    write_kernel_set_hash(out_dir, ew_hash);
    generate_sorted_shaders(&shaders_dir, out_dir, &prelude, &bounce_shared, &common);
    generate_echo_shaders(&shaders_dir, out_dir);
}

/// Writes `ew_kernel_set_hash.rs`: `KERNEL_SET_HASH`, the hash of the event wavefront's units.
fn write_kernel_set_hash(out_dir: &Path, ew_hash: u64) {
    let hash_file_content = format!("pub const KERNEL_SET_HASH: &str = \"{ew_hash:016x}\";\n");
    fs::write(out_dir.join("ew_kernel_set_hash.rs"), hash_file_content)
        .unwrap_or_else(|e| panic!("failed to write ew_kernel_set_hash.rs to OUT_DIR: {e}"));
}

/// The sorted wavefront's two units (`renderer::gpu::frame::sorted`). The transport unit is
/// the megakernel's prelude and bounce text, the event wavefront's ray records (`common`, its
/// `00_common.wgsl`) and surface phase (`ew_surface.wgsl`, whose own entry point is never built
/// from this unit), the queue layout and the kernels; the prepare unit is the queue layout and
/// the two one-thread kernels. Neither is an input of `KERNEL_SET_HASH`.
fn generate_sorted_shaders(
    shaders_dir: &Path,
    out_dir: &Path,
    prelude: &str,
    bounce_shared: &str,
    common: &str,
) {
    let read = |rel: &str| -> String {
        fs::read_to_string(shaders_dir.join(rel))
            .unwrap_or_else(|e| panic!("failed to read shaders/{rel}: {e}"))
    };
    let queues = read("sorted_queues.wgsl");
    let surface = read("event_wavefront/ew_surface.wgsl");
    let kernels = read("sorted_wavefront.wgsl");
    let transport = format!(
        "// GENERATED by build.rs: shaders/transport_physics.wgsl + \
         shaders/transport_bounce.wgsl + shaders/event_wavefront/00_common.wgsl + \
         shaders/event_wavefront/ew_surface.wgsl + shaders/sorted_queues.wgsl + \
         shaders/sorted_wavefront.wgsl.\n\
         // Do not edit this file -- edit the sources above instead.\n\n\
         {prelude}\n{bounce_shared}\n{common}\n{surface}\n{queues}\n{kernels}"
    );
    fs::write(out_dir.join("sorted_wavefront.generated.wgsl"), transport)
        .unwrap_or_else(|e| panic!("failed to write sorted_wavefront.generated.wgsl: {e}"));
    let prepare_kernels = read("sorted_prepare.wgsl");
    let prepare = format!(
        "// GENERATED by build.rs: shaders/sorted_queues.wgsl + shaders/sorted_prepare.wgsl.\n\
         // Do not edit this file -- edit the sources above instead.\n\n\
         {queues}\n{prepare_kernels}"
    );
    fs::write(out_dir.join("sorted_prepare.generated.wgsl"), prepare)
        .unwrap_or_else(|e| panic!("failed to write sorted_prepare.generated.wgsl: {e}"));
}

fn main() {
    let manifest_dir = PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo"),
    );
    let src_dir = manifest_dir.join("src");
    let cargo_toml = manifest_dir.join("Cargo.toml");
    let out_dir =
        PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR is set by cargo for build scripts"));

    generate_transport_shaders(&manifest_dir, &out_dir);
    println!("cargo:rerun-if-env-changed=PLEOCHROMA_WGSL_BISECT");
    println!(
        "cargo:rerun-if-changed={}",
        src_dir.join("renderer/shaders/whitted").display()
    );

    let ew_shaders_dir = manifest_dir
        .join("src")
        .join("renderer")
        .join("shaders")
        .join("event_wavefront");
    println!("cargo:rerun-if-changed={}", ew_shaders_dir.display());
    println!(
        "cargo:rerun-if-changed={}",
        ew_shaders_dir.join("00_common.wgsl").display()
    );
    for &(_, file) in EW_KERNELS {
        println!(
            "cargo:rerun-if-changed={}",
            ew_shaders_dir.join(file).display()
        );
    }

    let mut rel_paths = Vec::new();
    if src_dir.is_dir() {
        collect_files(&src_dir, &manifest_dir, &mut rel_paths);
    }
    // .rs and .wgsl both carry physics, so both feed this hash. Two workers with identical
    // Rust but different WGSL would otherwise handshake as identical. It is one hash, not
    // two: `verify_compatible` has no "close enough" tier.
    rel_paths.retain(|p| {
        p.extension()
            .is_some_and(|ext| ext == "rs" || ext == "wgsl")
    });

    // No source files under src/: emit an explicit sentinel rather than a hash of Cargo.toml
    // alone. `parse_build_id` maps any non-16-hex-char string to `UNKNOWN_BUILD_HASH`, which
    // `verify_compatible` always refuses.
    if rel_paths.is_empty() {
        println!("cargo:rerun-if-changed={}", src_dir.display());
        println!("cargo:rustc-env=PLEOCHROMA_SOURCE_HASH=unknown");
        println!("cargo:rustc-env=PLEOCHROMA_BUILD_ID=unknown");
        return;
    }

    // `data/` (chromophore tables, color variants, the LED table, reference spectra) is
    // compiled in with `include_str!` and carries physics, and `build.rs` rewrites shader
    // text, so both feed the hash with `Cargo.toml`.
    let data_dir = manifest_dir.join("data");
    if data_dir.is_dir() {
        collect_files(&data_dir, &manifest_dir, &mut rel_paths);
    }
    // The build script's modules (`build/*.rs`) rewrite shader text too.
    let build_dir = manifest_dir.join("build");
    if build_dir.is_dir() {
        collect_files(&build_dir, &manifest_dir, &mut rel_paths);
    }
    rel_paths.push(PathBuf::from("Cargo.toml"));
    rel_paths.push(PathBuf::from("build.rs"));
    rel_paths.sort();

    let mut hash = FNV_OFFSET_BASIS;
    for rel in &rel_paths {
        let abs = manifest_dir.join(rel);
        let contents = fs::read(&abs)
            .unwrap_or_else(|e| panic!("cannot read {} for the source hash: {e}", abs.display()));
        // Normalize CRLF -> LF before hashing so a Windows checkout and a Linux
        // checkout of byte-identical source hash identically.
        let normalized: Vec<u8> = {
            let mut out = Vec::with_capacity(contents.len());
            let mut i = 0;
            while i < contents.len() {
                if contents[i] == b'\r' && contents.get(i + 1) == Some(&b'\n') {
                    // Drop the \r; the loop picks up the \n on the next iteration.
                } else {
                    out.push(contents[i]);
                }
                i += 1;
            }
            out
        };

        let rel_str = normalize_path(rel);
        hash = fnv1a_update(hash, rel_str.as_bytes());
        hash = fnv1a_update(hash, &[0u8]); // separator between path and contents
        hash = fnv1a_update(hash, &normalized);

        println!("cargo:rerun-if-changed={}", abs.display());
    }
    // Also react to files being added/removed (rerun-if-changed on the directory
    // itself catches that on most platforms/cargo versions).
    println!("cargo:rerun-if-changed={}", src_dir.display());
    println!("cargo:rerun-if-changed={}", data_dir.display());
    println!("cargo:rerun-if-changed={}", build_dir.display());
    println!("cargo:rerun-if-changed={}", cargo_toml.display());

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
