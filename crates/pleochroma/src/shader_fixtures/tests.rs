use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use crate::renderer::buffers::{KERNEL_SET_HASH, whitted::WHITTED_KERNEL_HASH};

use pleochroma_build::{
    shader_emit::{self, Report},
    shader_inputs, shader_output,
    source_hash::{FNV_OFFSET_BASIS, fnv1a_update, hash_input},
};

const EVENT_COMMON: &str = "event_wavefront/00_common.wgsl";
/// The scatter carry is stored negative (`-pdf`, the documented `pending_light_mis` encoding).
const MIS_ANCHOR: &str = "        (*s).pending_light_mis = -mis_phase;";
const BOUNCE_SCATTER: &str = "transport_bounce/08b_extend_scatter.wgsl";

// Independent inventory of generated include consumers. The event dispatcher and its
// tests consume the first group. The renderer and GPU self-checks consume the second.
// The CIE-layout test also includes the standalone binding definition.
const EVENT_UNITS: &[&str] = &[
    "ew_arm_frosted.generated.wgsl",
    "ew_arm_generic.generated.wgsl",
    "ew_arm_tir.generated.wgsl",
    "ew_arm_uni_entry.generated.wgsl",
    "ew_arm_uni_entry_finish.generated.wgsl",
    "ew_arm_uni_entry_transmit.generated.wgsl",
    "ew_arm_uni_internal.generated.wgsl",
    "ew_arm_uni_internal_transmit.generated.wgsl",
    "ew_extend.generated.wgsl",
    "ew_finalize.generated.wgsl",
    "ew_generate.generated.wgsl",
    "ew_nee_hg.generated.wgsl",
    "ew_scatter.generated.wgsl",
    "ew_scatter_oriented.generated.wgsl",
    "ew_split_resolve.generated.wgsl",
    "ew_surface.generated.wgsl",
    "ew_tail.generated.wgsl",
    "ew_zoned_absorb.generated.wgsl",
];
const OTHER_UNITS: &[&str] = &[
    "cie_tables.generated.wgsl",
    "environment.generated.wgsl",
    "furnace.generated.wgsl",
    "layout_echo.generated.wgsl",
    "phase1_layout_echo.generated.wgsl",
    "phase2_layout_echo.generated.wgsl",
    "sorted_prepare.generated.wgsl",
    "sorted_wavefront.generated.wgsl",
    "spectral_transport.generated.wgsl",
    "spectral_transport_staged.generated.wgsl",
    "transport_functions.generated.wgsl",
    "wavefront_transport.generated.wgsl",
    "whitted.generated.wgsl",
    "zone_kernel_echo.generated.wgsl",
    "zone_table_echo.generated.wgsl",
];

#[derive(Default, Debug)]
struct Work {
    units: usize,
    assembled_bytes: usize,
}

struct Fixture {
    report: Report,
    units: BTreeMap<String, String>,
    source: u64,
    work: Work,
}

fn fixture(
    gpu: bool,
    request: &str,
    replace: impl Fn(&str) -> Option<String>,
) -> Result<Fixture, String> {
    let read =
        |name: &str| replace(name).unwrap_or_else(|| shader_inputs::embedded(name).to_owned());
    let mut inputs: Vec<_> = shader_inputs::paths().collect();
    inputs.sort_unstable();
    let source = inputs.into_iter().fold(FNV_OFFSET_BASIS, |hash, name| {
        hash_input(hash, name, read(name).as_bytes())
    });
    let mut work = Work::default();
    let mut units = BTreeMap::new();
    let report = shader_emit::generate(
        &read,
        &mut |name, source| {
            work.units += 1;
            work.assembled_bytes += source.len();
            assert!(units.insert(name.to_owned(), source).is_none());
        },
        gpu,
        request,
    )?;
    Ok(Fixture {
        report,
        units,
        source,
        work,
    })
}

fn unmodified(gpu: bool, request: &str) -> Fixture {
    fixture(gpu, request, |_| None).expect("shipped inputs and valid request")
}

// Digest the recording independently. Feed a different partitioning than the build script.
fn digest_reference(source: &str) -> String {
    let mut digest = Sha256::new();
    for piece in source.as_bytes().chunks(173) {
        digest.update(piece);
    }
    let hex = b"0123456789abcdef";
    digest
        .finalize()
        .into_iter()
        .flat_map(|byte| {
            [
                char::from(hex[usize::from(byte >> 4)]),
                char::from(hex[usize::from(byte & 15)]),
            ]
        })
        .collect()
}

fn differs(before: &Fixture, after: &Fixture) -> Vec<String> {
    assert!(before.units.keys().eq(after.units.keys()));
    before
        .units
        .iter()
        .filter(|(name, source)| digest_reference(source) != digest_reference(&after.units[*name]))
        .map(|(name, _)| name.clone())
        .collect()
}

#[test]
fn mis_substitution_changes_only_the_dependent_final_digests() {
    let ordinary = unmodified(true, "");
    let diagnostic = unmodified(true, "nee_carry_off");
    assert_eq!(ordinary.source, diagnostic.source);
    assert!(!ordinary.report.diagnostic());
    assert!(diagnostic.report.diagnostic());
    assert_eq!(ordinary.report.requested.len(), 0);
    assert_eq!(ordinary.report.applied.len(), 0);
    assert_eq!(diagnostic.report.requested, ["nee_carry_off"]);
    assert_eq!(diagnostic.report.applied, [("nee_carry_off", 1)]);
    assert_ne!(ordinary.report.event_hash, diagnostic.report.event_hash);
    assert_eq!(ordinary.report.whitted_hash, diagnostic.report.whitted_hash);

    let expected: Vec<_> = EVENT_UNITS
        .iter()
        .copied()
        .chain([
            "sorted_wavefront.generated.wgsl",
            "spectral_transport.generated.wgsl",
            "spectral_transport_staged.generated.wgsl",
            "wavefront_transport.generated.wgsl",
        ])
        .collect();
    assert_eq!(differs(&ordinary, &diagnostic), expected);
    for &name in EVENT_UNITS {
        let expected =
            ordinary.units[name].replace(MIS_ANCHOR, "        (*s).pending_light_mis = 0.0;");
        assert_eq!(diagnostic.units[name], expected);
    }
    for (name, source) in &diagnostic.units {
        assert_eq!(
            shader_output::sha256(source.as_bytes()),
            digest_reference(source),
            "{name}"
        );
    }
}

#[test]
fn canonical_requests_reject_unknown_and_inactive_keys() {
    let first = unmodified(true, "nee_carry_off, finish");
    let reordered = unmodified(true, " finish , nee_carry_off, finish");
    assert_eq!(first.report.requested, ["finish", "nee_carry_off"]);
    assert_eq!(first.report.requested, reordered.report.requested);
    assert_eq!(first.report.applied, reordered.report.applied);
    assert_eq!(first.units, reordered.units);
    assert_eq!(differs(&first, &reordered).len(), 0);

    let unknown = fixture(true, "all, unknown_key", |_| None);
    assert!(matches!(unknown, Err(message) if message.contains("unknown key")));
    let empty = fixture(true, " , , ", |_| None);
    assert!(matches!(empty, Err(message) if message.contains("expected at least one key")));
    let inactive = fixture(true, "nee_carry_off", |name| {
        (name == BOUNCE_SCATTER).then(|| shader_inputs::embedded(name).replace(MIS_ANCHOR, ""))
    });
    assert!(matches!(inactive, Err(message) if message.contains("matched no shader text")));
    let blank = unmodified(true, " \t");
    let ordinary = unmodified(true, "");
    assert!(!blank.report.diagnostic());
    assert_eq!(blank.units, ordinary.units);
}

#[test]
fn build_identity_matches_the_published_shader_bytes() {
    let executed_gpu = cfg!(feature = "gpu");
    let built = unmodified(executed_gpu, &crate::SHADER_REQUESTED_TRANSFORMS.join(","));
    assert_eq!(crate::SHADER_DIAGNOSTIC, built.report.diagnostic());
    assert_eq!(crate::SHADER_REQUESTED_TRANSFORMS, built.report.requested);
    assert_eq!(crate::SHADER_APPLIED_TRANSFORMS, built.report.applied);
    assert_eq!(crate::SHADER_UNIT_DIGESTS.len(), built.units.len());
    for &(name, digest) in crate::SHADER_UNIT_DIGESTS {
        let built_path = std::path::Path::new(env!("OUT_DIR")).join(name);
        let source = std::fs::read_to_string(built_path).expect("emitted shader bytes");
        assert_eq!(digest, digest_reference(&source));
        assert_eq!(source, built.units[name]);
    }
    assert_eq!(KERNEL_SET_HASH, format!("{:016x}", built.report.event_hash));
    assert_eq!(
        WHITTED_KERNEL_HASH,
        format!("{:016x}", built.report.whitted_hash)
    );
}

#[test]
fn cpu_gpu_and_host_inventories_preserve_dependencies() {
    let cpu = unmodified(false, "");
    let gpu = unmodified(true, "");
    let mut expected = [EVENT_UNITS, OTHER_UNITS].concat();
    expected.sort_unstable();
    assert_eq!(
        gpu.units.keys().map(String::as_str).collect::<Vec<_>>(),
        expected
    );
    assert!(cpu.units.is_empty());
    assert_eq!(cpu.work.units, 0);
    assert_eq!(cpu.work.assembled_bytes, 0);
    assert_eq!(cpu.source, gpu.source);
    assert_eq!(cpu.report.event_hash, gpu.report.event_hash);
    assert_eq!(cpu.report.whitted_hash, gpu.report.whitted_hash);
    #[cfg(not(feature = "gpu"))]
    {
        let host = unmodified(true, &crate::SHADER_REQUESTED_TRANSFORMS.join(","));
        assert_eq!(host.units, *super::generated());
    }

    let independent_event = [
        "generate",
        "extend",
        "scatter",
        "scatter_oriented",
        "nee_hg",
        "surface",
        "zoned_absorb",
        "arm_frosted",
        "arm_tir",
        "arm_uni_entry",
        "arm_uni_entry_transmit",
        "arm_uni_entry_finish",
        "arm_uni_internal",
        "arm_uni_internal_transmit",
        "arm_generic",
        "split_resolve",
        "tail",
        "finalize",
    ]
    .into_iter()
    .fold(FNV_OFFSET_BASIS, |hash, name| {
        let unit = &gpu.units[&format!("ew_{name}.generated.wgsl")];
        fnv1a_update(hash, unit.replace("\r\n", "\n").as_bytes())
    });
    assert_eq!(cpu.report.event_hash, independent_event);
    let whitted = gpu.units["whitted.generated.wgsl"].replace("\r\n", "\n");
    assert_eq!(
        cpu.report.whitted_hash,
        fnv1a_update(FNV_OFFSET_BASIS, whitted.as_bytes())
    );
}

#[test]
fn common_input_invalidates_only_its_dependents() {
    let before = unmodified(true, "");
    let changed = |name: &str| {
        (name == EVENT_COMMON).then(|| format!("{}\n// test edit\n", shader_inputs::embedded(name)))
    };
    let after = fixture(true, "", changed).expect("common input changed");
    let cpu = fixture(false, "", changed).expect("CPU fingerprints the same inputs");
    let expected: Vec<_> = EVENT_UNITS
        .iter()
        .copied()
        .chain(["sorted_wavefront.generated.wgsl"])
        .collect();
    assert_eq!(differs(&before, &after), expected);
    assert_ne!(before.source, after.source);
    assert_eq!(after.source, cpu.source);
    assert_ne!(before.report.event_hash, after.report.event_hash);
    assert_eq!(before.report.whitted_hash, after.report.whitted_hash);
    assert_eq!(after.report.event_hash, cpu.report.event_hash);
    assert!(cpu.units.is_empty());

    let common_lf = shader_inputs::embedded(EVENT_COMMON).replace("\r\n", "\n");
    let common_crlf = common_lf.replace('\n', "\r\n");
    let lf = fixture(true, "", |name| {
        (name == EVENT_COMMON).then(|| common_lf.clone())
    })
    .expect("common input with LF line endings");
    let crlf = fixture(true, "", |name| {
        (name == EVENT_COMMON).then(|| common_crlf.clone())
    })
    .expect("common input with CRLF line endings");
    assert_eq!(lf.source, crlf.source);
    assert_eq!(lf.report.event_hash, crlf.report.event_hash);
    assert_eq!(lf.report.whitted_hash, crlf.report.whitted_hash);
    assert_eq!(differs(&lf, &crlf), expected);
}

#[test]
fn cold_and_warm_builds_write_only_changed_bytes() {
    struct Temporary(std::path::PathBuf);
    impl Drop for Temporary {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let clean = unmodified(true, "");
    let path = std::env::temp_dir().join(format!(
        "pleochroma-build-fixture-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("valid clock")
            .as_nanos(),
    ));
    std::fs::create_dir(&path).expect("fresh output directory");
    let temporary = Temporary(path);
    let write = |fixture: &Fixture| {
        fixture
            .units
            .iter()
            .filter(|(name, source)| {
                shader_output::write_if_changed(&temporary.0, name, source).expect("write fixture")
            })
            .count()
    };
    assert_eq!(write(&clean), EVENT_UNITS.len() + OTHER_UNITS.len());
    assert_eq!(write(&clean), 0);
    let changed = fixture(true, "", |name| {
        (name == EVENT_COMMON)
            .then(|| format!("{}\n// dependency edit\n", shader_inputs::embedded(name)))
    })
    .expect("common input changed");
    assert_eq!(write(&changed), EVENT_UNITS.len() + 1);
    assert_eq!(write(&changed), 0);
    assert_eq!(write(&unmodified(false, "")), 0);
}

#[test]
fn leaf_changes_only_its_unit_and_unrelated_files_change_nothing() {
    let source = unmodified(true, "");
    let also_unrelated = fixture(true, "", |name| {
        (name == "unrelated-fixture.wgsl").then(|| "// unrelated input".to_owned())
    })
    .expect("an unrelated file does not affect the build");
    assert_eq!(source.source, also_unrelated.source);
    assert_eq!(source.units, also_unrelated.units);
    assert_eq!(source.report.event_hash, also_unrelated.report.event_hash);

    let one_leaf = fixture(true, "", |name| {
        (name == "event_wavefront/ew_generate.wgsl")
            .then(|| format!("{}\n// one test leaf\n", shader_inputs::embedded(name)))
    })
    .expect("leaf input changed");
    assert_ne!(source.source, one_leaf.source);
    assert_eq!(differs(&source, &one_leaf), ["ew_generate.generated.wgsl"]);
    assert_ne!(source.report.event_hash, one_leaf.report.event_hash);
    assert_eq!(source.report.whitted_hash, one_leaf.report.whitted_hash);
}
