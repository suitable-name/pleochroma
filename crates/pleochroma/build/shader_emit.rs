//! Assembly can publish to `OUT_DIR` or to an in-memory sink for host tests.

use std::collections::BTreeMap;

use super::{
    bisect::Operations,
    cie_tables::{emit_standalone_units, tables_unit},
    echo::generate_echo_shaders,
    shader_inputs::{
        EW_KERNELS, TRANSPORT_BOUNCE_PIECES, TRANSPORT_FUNCTIONS_PIECES, TRANSPORT_PHYSICS_PIECES,
        WHITTED_PIECES,
    },
    shader_output::sha256,
    source_hash::{FNV_OFFSET_BASIS, fnv1a_update},
    zoning::zoned_bounce_shared,
};

pub struct Report {
    pub requested: Vec<String>,
    pub applied: Vec<(&'static str, usize)>,
    pub event_hash: u64,
    pub whitted_hash: u64,
}

impl Report {
    /// Whether this build requested a diagnostic WGSL substitution.
    #[must_use]
    pub const fn diagnostic(&self) -> bool {
        !self.requested.is_empty()
    }
}

/// Assembles every generated WGSL unit of `request`'s configuration and hands each to `emit`.
///
/// # Errors
///
/// A message when `request` is invalid or a requested substitution matched no shader text.
pub fn generate(
    read: &dyn Fn(&str) -> String,
    emit: &mut dyn FnMut(&str, String),
    gpu: bool,
    request: &str,
) -> Result<Report, String> {
    let mut operations = Operations::parse(request)?;
    let tables = tables_unit();
    let mut prelude = tables.clone();
    prelude.push('\n');
    prelude.push_str(&operations.apply(concat(read, TRANSPORT_PHYSICS_PIECES)));
    let bounce = {
        let base = concat(read, TRANSPORT_BOUNCE_PIECES);
        operations.apply(zoned_bounce_shared(read, &base))
    };
    let applied = operations.applied()?;
    let common = read("event_wavefront/00_common.wgsl");
    let whitted_tools = concat(
        read,
        &[
            "transport_physics/10_concave_tools.wgsl",
            "transport_physics/10b_concave_carve.wgsl",
        ],
    );
    let whitted = concat(read, WHITTED_PIECES);
    let whitted_parts = [whitted_tools.as_str(), "\n", &whitted];
    let whitted_hash = legacy_hash(FNV_OFFSET_BASIS, &whitted_parts);
    let event_hash = event_wavefront(read, emit, gpu, &prelude, &bounce, &common);

    if gpu {
        emit("whitted.generated.wgsl", whitted_parts.concat());
        emit_standalone_units(read, emit, &tables);
        emit("cie_tables.generated.wgsl", tables);
        transport(read, emit, &prelude, &bounce);
        sorted(read, emit, &prelude, &bounce, &common);
        generate_echo_shaders(read, emit);
    }

    Ok(Report {
        requested: operations.requested,
        applied,
        event_hash,
        whitted_hash,
    })
}

/// The generated unit names and the SHA-256 digests of their final bytes.
pub type UnitDigests = BTreeMap<String, String>;

/// [`generate`] with the digest of every unit it emits: the identity a build publishes as
/// `SHADER_UNIT_DIGESTS` and a harness record carries.
///
/// # Errors
///
/// As [`generate`].
pub fn generate_with_digests(
    read: &dyn Fn(&str) -> String,
    emit: &mut dyn FnMut(&str, &str),
    gpu: bool,
    request: &str,
) -> Result<(Report, UnitDigests), String> {
    let mut digests = UnitDigests::new();
    let report = generate(
        read,
        &mut |name, source| {
            digests.insert(name.to_owned(), sha256(source.as_bytes()));
            emit(name, &source);
        },
        gpu,
        request,
    )?;
    Ok((report, digests))
}

fn concat(read: &dyn Fn(&str) -> String, files: &[&str]) -> String {
    files.iter().map(|file| read(file)).collect()
}

/// Legacy hashes normalize line endings and remain available to CPU-side protocol consumers.
fn legacy_hash(mut hash: u64, parts: &[&str]) -> u64 {
    let mut pending_cr = false;
    for part in parts {
        // Keep the CR at a part boundary pending until we can see the next byte.
        if part.is_empty() {
            continue;
        }
        let bytes = part.as_bytes();
        if pending_cr && bytes[0] != b'\n' {
            hash = fnv1a_update(hash, b"\r");
        }
        pending_cr = bytes.last() == Some(&b'\r');
        let bytes = &bytes[..bytes.len() - usize::from(pending_cr)];
        if !bytes.contains(&b'\r') {
            hash = fnv1a_update(hash, bytes);
            continue;
        }
        let mut start = 0;
        for (index, pair) in bytes.windows(2).enumerate() {
            if pair == b"\r\n" {
                hash = fnv1a_update(hash, &bytes[start..index]);
                start = index + 1;
            }
        }
        hash = fnv1a_update(hash, &bytes[start..]);
    }
    if pending_cr {
        hash = fnv1a_update(hash, b"\r");
    }
    hash
}

fn event_wavefront(
    read: &dyn Fn(&str) -> String,
    emit: &mut dyn FnMut(&str, String),
    gpu: bool,
    prelude: &str,
    bounce: &str,
    common: &str,
) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for &path in EW_KERNELS {
        let file = path.strip_prefix("event_wavefront/").expect("event shader");
        let body = read(path);
        let header = format!(
            "// GENERATED by build.rs: shaders/transport_physics.wgsl + \
             shaders/transport_bounce.wgsl + shaders/event_wavefront/00_common.wgsl + \
             shaders/event_wavefront/{file}.\n\
             // Do not edit this file -- edit the sources above instead.\n\n"
        );
        let parts = [
            header.as_str(),
            prelude,
            "\n",
            bounce,
            "\n",
            common,
            "\n",
            &body,
        ];
        hash = legacy_hash(hash, &parts);
        if gpu {
            emit(&output_name(file), parts.concat());
        }
    }
    hash
}

fn output_name(name: &str) -> String {
    name.replace(".wgsl", ".generated.wgsl")
}

fn transport(
    read: &dyn Fn(&str) -> String,
    emit: &mut dyn FnMut(&str, String),
    prelude: &str,
    bounce: &str,
) {
    for name in [
        "spectral_transport.wgsl",
        "transport_functions.wgsl",
        "wavefront_transport.wgsl",
        "spectral_transport_staged.wgsl",
    ] {
        let generated = if name == "transport_functions.wgsl" {
            let body = concat(read, TRANSPORT_FUNCTIONS_PIECES);
            format!(
                "// GENERATED by build.rs: shaders/transport_physics.wgsl + shaders/{name}.\n\
                 // Do not edit this file -- edit the two sources above instead.\n\n{prelude}\n{body}"
            )
        } else {
            let body = read(name);
            format!(
                "// GENERATED by build.rs: shaders/transport_physics.wgsl + \
                 shaders/transport_bounce.wgsl + shaders/{name}.\n\
                 // Do not edit this file -- edit the sources above instead.\n\n\
                 {prelude}\n{bounce}\n{body}"
            )
        };
        emit(&output_name(name), generated);
    }
}

fn sorted(
    read: &dyn Fn(&str) -> String,
    emit: &mut dyn FnMut(&str, String),
    prelude: &str,
    bounce: &str,
    common: &str,
) {
    let queues = read("sorted_queues.wgsl");
    let surface = read("event_wavefront/ew_surface.wgsl");
    let kernels = read("sorted_wavefront.wgsl");
    let transport = format!(
        "// GENERATED by build.rs: shaders/transport_physics.wgsl + \
         shaders/transport_bounce.wgsl + shaders/event_wavefront/00_common.wgsl + \
         shaders/event_wavefront/ew_surface.wgsl + shaders/sorted_queues.wgsl + \
         shaders/sorted_wavefront.wgsl.\n\
         // Do not edit this file -- edit the sources above instead.\n\n\
         {prelude}\n{bounce}\n{common}\n{surface}\n{queues}\n{kernels}"
    );
    emit("sorted_wavefront.generated.wgsl", transport);
    let prepare_kernels = read("sorted_prepare.wgsl");
    let prepare = format!(
        "// GENERATED by build.rs: shaders/sorted_queues.wgsl + shaders/sorted_prepare.wgsl.\n\
         // Do not edit this file -- edit the sources above instead.\n\n\
         {queues}\n{prepare_kernels}"
    );
    emit("sorted_prepare.generated.wgsl", prepare);
}
