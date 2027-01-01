//! Bit-exact pins of [`hybrid::cpu_accumulate`], the CPU estimator.
//!
//! The estimator's output must not change by one bit. Each pin is one FNV-1a hash of every
//! output pixel's XYZ, taken over `f32::to_bits`, so the check is exact bit-pattern equality,
//! not a float comparison. Two fixed scenes (24x16 px, 3 spp, at sample offsets 0 and 5, so the
//! Cranley-Patterson rotation and the hero-wavelength draw see more than sample index 0):
//! a Diamond round brilliant under the Light tent preset (all-`Polished` facets), and a
//! birefringent Zircon round brilliant with a frosted girdle under the Daylight preset.

use glam::Vec3;

use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{BACKDROP_GREY, Camera, FacetFinish, LightingPreset, build_plane_soa},
    },
    renderer::cpu_frame::{scatter_interleaved, trace_pixels_interleaved},
};

use super::{
    estimator_check::bruted_girdle_finishes, frame::GpuFrameScene, hybrid::cpu_accumulate,
};

const WIDTH: u32 = 24;
const HEIGHT: u32 = 16;

/// FNV-1a (64-bit) over the little-endian `f32::to_bits` bytes of every accumulated
/// pixel's X, Y, Z in order -- an exact bit-pattern digest, not a float comparison.
fn fnv1a_hash_xyz(buf: &[Vec3]) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

    let mut hash = FNV_OFFSET;
    for pixel in buf {
        for component in [pixel.x, pixel.y, pixel.z] {
            for byte in component.to_bits().to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(FNV_PRIME);
            }
        }
    }
    hash
}

/// Renders `scene` with [`cpu_accumulate`] into a fresh zeroed buffer and hashes it.
fn hash_cpu_accumulate(scene: &GpuFrameScene<'_>, sample_offset: u32, spp: u32) -> u64 {
    let num_pixels = scene.width as usize * scene.height as usize;
    let mut accum = vec![Vec3::ZERO; num_pixels];
    cpu_accumulate(scene, sample_offset, spp, &mut accum);
    fnv1a_hash_xyz(&accum)
}

/// Diamond round brilliant, all-`Polished` facets, Light tent preset: an isotropic material
/// with no frosted-bounce branch.
const fn diamond_scene<'a>(
    camera: &'a Camera,
    planes: &'a [crate::geometry::GpuFacetPlane],
    material: &'a GemMaterial,
) -> GpuFrameScene<'a> {
    GpuFrameScene {
        camera,
        width: WIDTH,
        height: HEIGHT,
        planes,
        facet_finishes: &[],
        material,
        max_bounces: 8,
        environment: LightingPreset::LightTent
            .studio(1.0, 0.4, 0.35)
            .with_backdrop(BACKDROP_GREY),
    }
}

/// Zircon (uniaxial birefringent) round brilliant with a frosted girdle band, Daylight preset:
/// exercises the ordinary/extraordinary eigenmode split and the `apply_frosted_bounce` branch.
const fn zircon_frosted_scene<'a>(
    camera: &'a Camera,
    planes: &'a [crate::geometry::GpuFacetPlane],
    finishes: &'a [FacetFinish],
    material: &'a GemMaterial,
) -> GpuFrameScene<'a> {
    GpuFrameScene {
        camera,
        width: WIDTH,
        height: HEIGHT,
        planes,
        facet_finishes: finishes,
        material,
        max_bounces: 8,
        environment: LightingPreset::Daylight
            .studio(1.0, 0.5, 0.6)
            .with_backdrop(BACKDROP_GREY),
    }
}

// The pinned hashes of each fixture at sample offsets 0 and 5, of x86_64
// Linux with glibc under the server's test profile (opt-level 3 for this crate, no target-cpu
// flag).
const DIAMOND_PINS: [u64; 2] = [0x0a9d_8b50_c0d4_d544, 0xfcf3_0205_e23a_297d];
const ZIRCON_PINS: [u64; 2] = [0x70b9_5e8f_7eeb_b89f, 0xda07_65a6_09a9_e73c];

/// `cpu_accumulate`'s output for the diamond fixture must not change by one bit.
///
/// The studio sampler rounds a few ULP differently between an unoptimised and an optimised
/// build, so the pinned hashes are those of the optimised test profile, which a release build
/// matches.
///
/// The hashes depend on the platform math library: the studio sampler's `exp` runs through it
/// once per sample, and other math libraries round some arguments differently from glibc. The
/// hashes are those of x86_64 Linux with glibc; any other platform is ignored and prints its
/// hashes with `--ignored`.
#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu", target_arch = "x86_64")),
    ignore = "pinned on x86_64 Linux with glibc: scripts/run_pins.sh"
)]
fn cpu_accumulate_diamond_light_tent_pin() {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Diamond").expect("Diamond is a built-in material");
    let scene = diamond_scene(&camera, &planes, &material);
    assert_pinned("diamond, light tent", &scene, &DIAMOND_PINS);
    report_linux_pin_reached();
}

/// `cpu_accumulate`'s output for the frosted, birefringent Zircon fixture must not change by one
/// bit. The platform note of [`cpu_accumulate_diamond_light_tent_pin`] applies here too.
///
/// Zircon's absorption bands (`optics/materials/zircon_through_topaz.rs`) make this pin sensitive
/// to the absorption model, which the diamond pin is not.
#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu", target_arch = "x86_64")),
    ignore = "pinned on x86_64 Linux with glibc: scripts/run_pins.sh"
)]
fn cpu_accumulate_zircon_frosted_daylight_pin() {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let finishes = bruted_girdle_finishes(planes.len());
    let material = GemMaterial::by_name("Zircon").expect("Zircon is a built-in material");
    let scene = zircon_frosted_scene(&camera, &planes, &finishes, &material);
    assert_pinned("zircon, frosted girdle, daylight", &scene, &ZIRCON_PINS);
    report_linux_pin_reached();
}

const PIN_OFFSETS: [u32; 2] = [0, 5];

fn pin_measurements(scene: &GpuFrameScene<'_>) -> [(u32, u64); 2] {
    PIN_OFFSETS.map(|offset| (offset, hash_cpu_accumulate(scene, offset, 3)))
}

fn pin_problems(expected: &[u64; 2], actual: &[(u32, u64)]) -> Vec<String> {
    let mut problems = Vec::new();
    for (offset, pinned) in PIN_OFFSETS.into_iter().zip(*expected) {
        let mut found = actual.iter().filter(|(index, _)| *index == offset);
        match (found.next(), found.next()) {
            (None, _) => problems.push(format!("sample_offset={offset}: missing measurement")),
            (Some(_), Some(_)) => problems.push(format!("sample_offset={offset}: duplicate measurement")),
            (Some(&(_, observed)), None) if observed != pinned => {
                problems.push(format!("sample_offset={offset}: pinned {pinned:#018x}, observed {observed:#018x}"));
            }
            (Some(_), None) => {}
        }
    }
    for &(offset, _) in actual {
        if !PIN_OFFSETS.contains(&offset) {
            problems.push(format!("sample_offset={offset}: unexpected measurement"));
        }
    }
    problems
}

fn assert_pinned(label: &str, scene: &GpuFrameScene<'_>, expected: &[u64; 2]) {
    let actual = pin_measurements(scene);
    for ((offset, observed), pinned) in actual.into_iter().zip(*expected) {
        println!("PIN cpu_accumulate({label}, spp=3), sample_offset={offset}: pinned {pinned:#018x}, observed {observed:#018x}");
    }
    let problems = pin_problems(expected, &actual);
    assert!(
        problems.is_empty(),
        "cpu_accumulate({label}, spp=3): {}",
        problems.join("; ")
    );
}

fn report_linux_pin_reached() {
    if cfg!(all(target_os = "linux", target_env = "gnu", target_arch = "x86_64")) {
        super::test_support::report_signoff_reached();
    }
}

/// A changed or missing measurement fails at its own offset, even when the other one matches.
#[test]
fn a_mismatch_at_the_second_offset_is_reported() {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Diamond").expect("Diamond is a built-in material");
    let scene = diamond_scene(&camera, &planes, &material);
    let actual = pin_measurements(&scene);
    let expected = actual.map(|(_, hash)| hash);
    assert_eq!(pin_problems(&expected, &actual), [] as [String; 0]);

    let mut wrong_pin = expected;
    wrong_pin[1] ^= 1;
    let [first, second] = actual;
    let diagnosis = format!(
        "sample_offset=5: pinned {:#018x}, observed {:#018x}",
        wrong_pin[1], second.1
    );
    assert_eq!(
        pin_problems(&wrong_pin, &actual).as_slice(),
        std::slice::from_ref(&diagnosis)
    );
    // The assertion only borrows the scene and renders into fresh, local buffers.
    // The panic cannot leave shared scene data partially updated.
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        assert_pinned("diamond, light tent", &scene, &wrong_pin);
    }))
    .expect_err("the real assertion must reject the one-bit error");
    let message = panic.downcast::<String>().expect("a formatted pin failure");
    assert_eq!(*message, format!("cpu_accumulate(diamond, light tent, spp=3): {diagnosis}"));

    assert_eq!(
        pin_problems(&expected, &[first]),
        ["sample_offset=5: missing measurement"]
    );
    assert_eq!(
        pin_problems(&expected, &[first, second, second]),
        ["sample_offset=5: duplicate measurement"]
    );
    assert_eq!(
        pin_problems(&expected, &[first, second, (6, second.1)]),
        ["sample_offset=6: unexpected measurement"]
    );
    assert_eq!(pin_problems(&expected, &[second, first]), [] as [String; 0]);
    assert_ne!(first.1, second.1, "the offsets must measure different hashes");
    assert_eq!(
        pin_problems(&expected, &[(first.0, second.1), (second.0, first.1)]),
        [
            format!("sample_offset=0: pinned {:#018x}, observed {:#018x}", first.1, second.1),
            format!("sample_offset=5: pinned {:#018x}, observed {:#018x}", second.1, first.1),
        ]
    );
}

/// The two estimator pin tests by name.
const PIN_TESTS: [&str; 2] = [
    "cpu_accumulate_diamond_light_tent_pin",
    "cpu_accumulate_zircon_frosted_daylight_pin",
];

/// A compilation target as the `cfg` predicates of the pin attributes read it.
#[derive(Clone, Copy)]
struct Target {
    os: &'static str,
    env: &'static str,
    arch: &'static str,
}

const WINDOWS: Target = Target {
    os: "windows",
    env: "msvc",
    arch: "x86_64",
};
const LINUX: Target = Target {
    os: "linux",
    env: "gnu",
    arch: "x86_64",
};
const MACOS: Target = Target {
    os: "macos",
    env: "",
    arch: "aarch64",
};

/// The arguments of a predicate list, split at the commas outside parentheses.
fn arguments(list: &str) -> Vec<&str> {
    let (mut depth, mut start, mut out) = (0_usize, 0_usize, Vec::new());
    for (at, c) in list.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(list[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    out.push(list[start..].trim());
    out.retain(|argument| !argument.is_empty());
    out
}

/// Whether the `cfg` predicate `text` holds on `target`; a predicate this reader does not know
/// fails the test.
fn holds(text: &str, target: Target) -> bool {
    let text = text.trim();
    let inner = |name: &str| {
        text.strip_prefix(name)
            .and_then(|rest| rest.trim_start().strip_prefix('('))
            .and_then(|rest| rest.strip_suffix(')'))
    };
    if let Some(list) = inner("not") {
        return !holds(list, target);
    }
    if let Some(list) = inner("any") {
        return arguments(list).iter().any(|a| holds(a, target));
    }
    if let Some(list) = inner("all") {
        return arguments(list).iter().all(|a| holds(a, target));
    }
    let Some((key, value)) = text.split_once('=') else {
        panic!("unknown cfg predicate `{text}`")
    };
    let value = value.trim().trim_matches('"');
    match key.trim() {
        "target_os" => value == target.os,
        "target_env" => value == target.env,
        "target_arch" => value == target.arch,
        other => panic!("unknown cfg key `{other}`"),
    }
}

/// The attributes written above `fn name(` in `source`, each as one string.
fn attributes_of(source: &str, name: &str) -> Vec<String> {
    let declaration = source
        .find(&format!("\nfn {name}("))
        .unwrap_or_else(|| panic!("no fn `{name}`"));
    let head = &source[..declaration];
    let block = &head[head.rfind("\n\n").map_or(0, |at| at + 2)..];
    let mut attributes: Vec<String> = Vec::new();
    let mut open = 0_i32;
    for line in block.lines().map(str::trim) {
        if open == 0 && !line.starts_with("#[") {
            continue;
        }
        if open == 0 {
            attributes.push(String::new());
        }
        if let Some(attribute) = attributes.last_mut() {
            attribute.push_str(line);
        }
        for c in line.chars() {
            open += i32::from(c == '[') - i32::from(c == ']');
        }
    }
    attributes
}

/// Whether the pin test `name` of `source` is compiled and not ignored on `target`.
fn runs_on(source: &str, name: &str, target: Target) -> bool {
    let attributes = attributes_of(source, name);
    let mut is_test = false;
    for attribute in &attributes {
        let body = attribute
            .strip_prefix("#[")
            .and_then(|rest| rest.strip_suffix(']'))
            .expect("an attribute");
        if body == "test" {
            is_test = true;
        } else if let Some(predicate) = body
            .strip_prefix("cfg(")
            .and_then(|rest| rest.strip_suffix(')'))
        {
            if !holds(predicate, target) {
                return false;
            }
        } else if let Some(list) = body
            .strip_prefix("cfg_attr(")
            .and_then(|rest| rest.strip_suffix(')'))
        {
            let parts = arguments(list);
            let ignores = parts.iter().skip(1).any(|part| part.starts_with("ignore"));
            if ignores && holds(parts[0], target) {
                return false;
            }
        } else if body.starts_with("ignore") {
            return false;
        }
    }
    is_test
}

/// The test names `libtest` lists for this binary with `flags`.
fn listed(flags: &[&str]) -> String {
    let module = module_path!();
    let module = module.split_once("::").map_or(module, |(_, path)| path);
    let output = std::process::Command::new(std::env::current_exe().expect("the test binary"))
        .arg(format!("{module}::"))
        .arg("--list")
        .args(flags)
        .output()
        .expect("the test list runs");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).expect("test names are UTF-8")
}

/// Both estimator pins are active on x86_64 Linux glibc and
/// ignored elsewhere, and on this target the built binary lists them accordingly. Fails when
/// either pin is ignored or compiled out on the pinned target.
#[test]
fn the_cpu_pins_run_on_the_pinned_platform_only() {
    // A checkout may hold the file with either line ending.
    let source = &include_str!("pin_tests.rs").replace("\r\n", "\n");
    for name in PIN_TESTS {
        assert!(runs_on(source, name, LINUX), "{name} on x86_64 Linux glibc");
        assert!(
            !runs_on(source, name, WINDOWS),
            "{name} has no Windows pins"
        );
        assert!(!runs_on(source, name, MACOS), "{name} has no macOS pins");
    }
    // The reader sees a one-platform ignore.
    let linux_ignored = source.replacen(
        "\nfn cpu_accumulate_diamond_light_tent_pin(",
        "\n#[cfg_attr(target_os = \"linux\", ignore)]\nfn cpu_accumulate_diamond_light_tent_pin(",
        1,
    );
    assert!(!runs_on(&linux_ignored, PIN_TESTS[0], LINUX));

    let pinned = cfg!(all(
        target_os = "linux",
        target_env = "gnu",
        target_arch = "x86_64"
    ));
    let (all, ignored) = (listed(&[]), listed(&["--ignored"]));
    for name in PIN_TESTS {
        assert!(all.contains(name), "{name} is not in the run list: {all}");
        assert_eq!(ignored.contains(name), !pinned, "{name}: {ignored}");
    }
}

/// The two pairs are distinct and nonzero at both offsets. Fails on a shared pair
/// or a zeroed entry.
#[test]
fn the_pins_are_distinct_and_nonzero() {
    let mut all: Vec<u64> = DIAMOND_PINS.into_iter().chain(ZIRCON_PINS).collect();
    assert!(all.iter().all(|&hash| hash != 0));
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), 4, "no two entries share a hash");
}

/// The digest the pins compare moves on a one-bit change of any
/// component. Fails when the digest skips a component or rounds it.
#[test]
fn the_pin_digest_sees_one_bit() {
    let buffer = vec![Vec3::new(0.25, 0.5, 0.75); 4];
    let reference = fnv1a_hash_xyz(&buffer);
    assert_eq!(reference, fnv1a_hash_xyz(&[Vec3::new(0.25, 0.5, 0.75); 4]));
    for component in 0..3 {
        let mut changed = buffer.clone();
        changed[3][component] = f32::from_bits(changed[3][component].to_bits() ^ 1);
        assert_ne!(fnv1a_hash_xyz(&changed), reference, "component {component}");
    }
}

/// Bit-pattern digest of every pixel's X/Y/Z, for exact (not IEEE-`==`) equality
/// between two independently computed buffers.
fn xyz_bits(buf: &[Vec3]) -> Vec<(u32, u32, u32)> {
    buf.iter()
        .map(|v| (v.x.to_bits(), v.y.to_bits(), v.z.to_bits()))
        .collect()
}

/// Traces the whole frame as `stride` interleaved pixel sets (one [`trace_pixels_interleaved`]
/// call per `first_pixel` in `0..stride`), scattering each set's sums back with
/// [`scatter_interleaved`]. This is the work split of `hybrid::cpu_trace_range`'s thread pool,
/// run single-threaded here because only the result is under test.
fn trace_whole_frame_via_stride(
    scene: &GpuFrameScene<'_>,
    stride: u32,
    sample_offset: u32,
    spp: u32,
) -> Vec<Vec3> {
    let num_pixels = scene.width as usize * scene.height as usize;
    let mut out = vec![Vec3::ZERO; num_pixels];
    let plane_soa = build_plane_soa(scene.planes);
    for first_pixel in 0..stride {
        let sums =
            trace_pixels_interleaved(scene, &plane_soa, first_pixel, stride, sample_offset, spp)
                .expect("a valid frame");
        scatter_interleaved(&mut out, first_pixel, stride, &sums);
    }
    out
}

/// [`trace_pixels_interleaved`] with [`scatter_interleaved`] must reproduce [`cpu_accumulate`]
/// bit for bit for every partition of the frame; see "Determinism and partitioning" in
/// `cpu_frame`. Stride 1 is one partition; strides 3 and 7 give several interleaved partitions
/// of the 24x16 frame, and 7 does not divide its 384 pixels evenly.
#[test]
fn trace_pixels_interleaved_recombines_to_cpu_accumulate_for_several_strides() {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Diamond").expect("Diamond is a built-in material");
    let scene = diamond_scene(&camera, &planes, &material);

    let num_pixels = (WIDTH * HEIGHT) as usize;
    let mut reference = vec![Vec3::ZERO; num_pixels];
    cpu_accumulate(&scene, 0, 3, &mut reference);
    let reference_bits = xyz_bits(&reference);

    for stride in [1, 3, 7] {
        let recombined = trace_whole_frame_via_stride(&scene, stride, 0, 3);
        assert_eq!(
            xyz_bits(&recombined),
            reference_bits,
            "stride {stride} did not recombine to cpu_accumulate's output bit-for-bit"
        );
    }
}
