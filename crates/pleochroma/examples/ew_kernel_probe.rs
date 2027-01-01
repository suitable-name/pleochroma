//! Which event-wavefront kernels this machine's GPU driver builds (`ew_kernel_probe`).
//!
//! Builds every kernel of the three pass classes the phone and the browser trace with, then
//! variants of single kernels with a part edited (`VARIANTS`), then synthetic shaders that grow
//! one resource at a time (a private array, straight-line code), and prints one line per build:
//! its time and whether the driver built it. The pass classes are the kind with the oriented and
//! zoned oriented estimators compiled out, and the extraordinary curve compiled out except for
//! uniaxial (`pleochroma_web_core::gpu_admission::browser_pipeline_class`).
//!
//! A pipeline the driver rejects makes wgpu lose the whole device, so the probe takes a fresh
//! device after every rejection; the variants start on a fresh device too. Nothing is
//! dispatched: the variants only locate what a driver rejects and are never traced. The run exits
//! with status 1 when the driver rejects a shipped kernel; a variant whose cut no longer matches
//! the kernel text is listed as skipped, apart from the rejections.
//!
//! On an Android phone, from a desktop shell (the app is not involved):
//!
//! ```text
//! cargo ndk -t arm64-v8a build --profile probe -p pleochroma --features gpu --example ew_kernel_probe
//! adb push target/aarch64-linux-android/probe/examples/ew_kernel_probe /data/local/tmp/
//! adb shell chmod 755 /data/local/tmp/ew_kernel_probe
//! adb shell /data/local/tmp/ew_kernel_probe
//! ```
//!
//! On a desktop: `cargo run --profile probe -p pleochroma --features gpu --example ew_kernel_probe`.

use std::{fmt::Write as _, io::Write as _, time::Instant};

use pleochroma::renderer::gpu::{
    GpuContext,
    event_wavefront::{EwKernel, kernels::arms_for},
    frame::material_class,
};

use pleochroma_example_support::ew_kernel_report as report;

/// The uniaxial pass class.
const UNIAXIAL: u32 =
    material_class::UNIAXIAL | material_class::NO_ORIENTED | material_class::NO_ZONED_ORIENTED;

/// The isotropic pass class.
const ISOTROPIC: u32 = material_class::ISOTROPIC
    | material_class::NO_ORIENTED
    | material_class::NO_ZONED_ORIENTED
    | material_class::NO_EXTRAORDINARY_DISPERSION;

/// The biaxial pass class.
const BIAXIAL: u32 = material_class::BIAXIAL
    | material_class::NO_ORIENTED
    | material_class::NO_ZONED_ORIENTED
    | material_class::NO_EXTRAORDINARY_DISPERSION;

/// The pass class of each kind, as the phone and the browser compile it.
const PASS_CLASSES: [(&str, u32); 3] = [
    ("uniaxial", UNIAXIAL),
    ("isotropic", ISOTROPIC),
    ("biaxial", BIAXIAL),
];

/// An edit of a kernel's source: the text to find, exactly once, and what replaces it. The
/// source is searched with `\n` line ends.
type Cut = (&'static str, &'static str);

/// `ew_split_resolve` with a workgroup-shared copy of the planes, which the exit splits' re-entry
/// probes read: the form the Adreno 740 driver rejects. The control shows whether a driver
/// rejects it.
const SPLIT_SHARED_PLANES: [Cut; 2] = [
    (
        "fn ew_split_resolve(@builtin(global_invocation_id) gid: vec3<u32>) {\n    let i = gid.x;",
        "fn ew_split_resolve(\n    @builtin(global_invocation_id) gid: vec3<u32>,\n    @builtin(local_invocation_index) local_index: u32,\n) {\n    ew_fill_planes_shared(local_index);\n    let i = gid.x;",
    ),
    (
        "intersect_ray_via(leaf_start, dir_k, false)",
        "intersect_ray(leaf_start, dir_k)",
    ),
];

/// One variant: a kernel, the class it is built for and the edits applied to its source.
struct Variant {
    name: &'static str,
    kernel: EwKernel,
    class: u32,
    cuts: &'static [Cut],
}

/// Kernels with a part edited, built after the shipped ones. Add one here to locate what a
/// driver rejects.
const VARIANTS: [Variant; 1] = [Variant {
    name: "split_resolve shared planes",
    kernel: EwKernel::SplitResolve,
    class: ISOTROPIC,
    cuts: &SPLIT_SHARED_PLANES,
}];

/// A compute shader whose one dynamically indexed private array holds `vec4s` `vec4<f32>`s.
fn private_array_shader(vec4s: u32) -> String {
    format!(
        "@group(0) @binding(0) var<storage, read_write> data: array<vec4<f32>>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {{
    var a: array<vec4<f32>, {vec4s}>;
    let n = arrayLength(&data);
    for (var i: u32 = 0u; i < {vec4s}u; i = i + 1u) {{
        a[i] = data[(gid.x + i) % n];
    }}
    var acc = vec4<f32>(0.0);
    for (var i: u32 = 0u; i < {vec4s}u; i = i + 1u) {{
        acc = acc + a[(i * 7u + gid.x) % {vec4s}u];
    }}
    data[gid.x % n] = acc;
}}
"
    )
}

/// A compute shader of `steps` dependent transcendental steps of straight-line code.
fn code_length_shader(steps: u32) -> String {
    let mut body = String::new();
    for step in 0..steps {
        let scale = f64::from(step).mul_add(1e-6, 1.0);
        // Writing to a `String` cannot fail.
        let _ = writeln!(body, "    x = sin(x) * {scale:.6} + cos(x.yzwx);");
    }
    format!(
        "@group(0) @binding(0) var<storage, read_write> data: array<vec4<f32>>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {{
    let n = arrayLength(&data);
    var x = data[gid.x % n];
{body}    data[gid.x % n] = x;
}}
"
    )
}

/// What the probe asks of a driver.
trait Driver {
    /// Builds `entry` of `source` with the pipeline-overridable `constants` and prints the
    /// outcome. Returns whether the driver built it; a rejection leaves a fresh device.
    fn build(&mut self, label: &str, source: &str, entry: &str, constants: &[(&str, f64)]) -> bool;

    /// Takes a fresh device.
    ///
    /// # Errors
    ///
    /// Why no device can be acquired.
    fn renew(&mut self) -> Result<(), String>;
}

/// The device every build runs on, replaced after a rejection.
struct Probe {
    ctx: GpuContext,
}

impl Probe {
    fn acquire() -> Result<Self, String> {
        let ctx = GpuContext::acquire().map_err(|error| error.to_string())?;
        let info = ctx.adapter.get_info();
        println!(
            "adapter: {} ({:?}; driver {}, {})",
            info.name, info.backend, info.driver, info.driver_info
        );
        Ok(Self { ctx })
    }
}

impl Driver for Probe {
    fn renew(&mut self) -> Result<(), String> {
        self.ctx = GpuContext::acquire().map_err(|error| error.to_string())?;
        Ok(())
    }

    fn build(&mut self, label: &str, source: &str, entry: &str, constants: &[(&str, f64)]) -> bool {
        // The label goes out first: if the driver crashes the process, it names the build.
        print!("  {label:<34} ");
        // A failed flush only delays the label; the outcome below still prints.
        let _ = std::io::stdout().flush();
        let started = Instant::now();
        let module = self
            .ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
        let pipeline = self
            .ctx
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants,
                    zero_initialize_workgroup_memory: true,
                },
                cache: None,
            });
        let ms = started.elapsed().as_millis();
        drop(pipeline);
        drop(module);
        let Some(why) = self.ctx.failure() else {
            println!("{ms:>6} ms  built");
            return true;
        };
        let why = why.lines().next().unwrap_or_default();
        println!("{ms:>6} ms  REJECTED: {why}");
        if let Err(error) = self.renew() {
            // Nothing further can be built: the rejection just printed is the last finding.
            eprintln!("no GPU device: {error}");
            std::process::exit(1);
        }
        false
    }
}

/// Whether `kernel` is one of the surface interaction arm kernels, which `arms_for` selects per
/// class.
const fn is_arm(kernel: EwKernel) -> bool {
    matches!(
        kernel,
        EwKernel::ArmFrosted
            | EwKernel::ArmTir
            | EwKernel::ArmUniEntry
            | EwKernel::ArmUniEntryTransmit
            | EwKernel::ArmUniEntryFinish
            | EwKernel::ArmUniInternal
            | EwKernel::ArmUniInternalTransmit
            | EwKernel::ArmGeneric
    )
}

/// `source` with `\n` line ends and `cuts` applied, `None` when an anchor does not occur exactly
/// once (the kernel text moved; the cut needs updating).
fn apply_cuts(source: &str, cuts: &[Cut]) -> Option<String> {
    let mut text = source.replace("\r\n", "\n");
    for (anchor, replacement) in cuts {
        if text.matches(anchor).count() != 1 {
            return None;
        }
        text = text.replacen(anchor, replacement, 1);
    }
    Some(text)
}

fn main() {
    std::process::exit(run_main(Probe::acquire, &VARIANTS));
}

/// The program entry: probes the driver `acquire` gives and returns the exit status.
fn run_main<D: Driver>(acquire: impl FnOnce() -> Result<D, String>, variants: &[Variant]) -> i32 {
    match acquire().and_then(|mut driver| probe(&mut driver, variants)) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("no GPU device: {error}");
            1
        }
    }
}

/// Builds the shipped kernels, the `variants` and the synthetic limits on `driver` and prints
/// the summary. Returns the exit status.
///
/// # Errors
///
/// Why no fresh device can be acquired for the variants.
fn probe(driver: &mut dyn Driver, variants: &[Variant]) -> Result<i32, String> {
    let started = Instant::now();
    let mut tried = 0_usize;
    let mut rejected = Vec::new();
    for (kind, class) in PASS_CLASSES {
        println!("{kind} pass class {class}:");
        let arms = arms_for(class, true);
        let constants = material_class::pipeline_constants(class);
        for kernel in EwKernel::ALL {
            if is_arm(kernel) && !arms.contains(&kernel) {
                continue;
            }
            let entry = kernel.entry_point();
            tried += 1;
            if !driver.build(entry, kernel.source(), entry, &constants) {
                rejected.push(format!("{entry} ({kind})"));
            }
        }
    }

    println!("variants, from a fresh device:");
    driver.renew()?;
    let mut built = Vec::new();
    let mut skipped = Vec::new();
    for variant in variants {
        let Some(source) = apply_cuts(variant.kernel.source(), variant.cuts) else {
            println!("  {:<34} skipped: an anchor moved", variant.name);
            skipped.push(variant.name.to_owned());
            continue;
        };
        let entry = variant.kernel.entry_point();
        let constants = material_class::pipeline_constants(variant.class);
        if driver.build(variant.name, &source, entry, &constants) {
            built.push(variant.name.to_owned());
        }
    }

    // The sizes are bracketing probes (a 4 KiB and a 32 KiB private array, 1000 and 4000
    // straight-line steps), not derived from the shipped kernels' resource use; they show which
    // side of a driver limit this device is on.
    println!("synthetic limits:");
    for vec4s in [256, 2048] {
        let label = format!("private array {} KiB", vec4s * 16 / 1024);
        if driver.build(&label, &private_array_shader(vec4s), "main", &[]) {
            built.push(label);
        }
    }
    for steps in [1000, 4000] {
        let label = format!("straight-line code {steps} steps");
        if driver.build(&label, &code_length_shader(steps), "main", &[]) {
            built.push(label);
        }
    }

    // A shipped kernel the driver rejects is the probe's finding: the status signals it to a
    // script.
    let (code, lines) = report::summarize(tried, &rejected, &built, &skipped);
    for line in &lines {
        println!("{line}");
    }
    println!("done in {:.1} s", started.elapsed().as_secs_f64());
    Ok(code)
}

#[cfg(test)]
mod tests {
    use pleochroma_example_support::child_process::{self, ChildRun};

    use super::{Driver, EwKernel, ISOTROPIC, VARIANTS, Variant, run_main};

    /// A variant whose anchor is in no kernel, so it is skipped.
    const MOVED: [Variant; 1] = [Variant {
        name: "moved anchor",
        kernel: EwKernel::SplitResolve,
        class: ISOTROPIC,
        cuts: &[("no kernel holds this text", "")],
    }];

    /// Builds everything but the build of `rejected`: the first one, a label or nothing.
    struct Scripted {
        rejected: &'static str,
        builds: usize,
    }

    impl Driver for Scripted {
        fn build(
            &mut self,
            label: &str,
            _source: &str,
            _entry: &str,
            _constants: &[(&str, f64)],
        ) -> bool {
            self.builds += 1;
            let refused = label == self.rejected || (self.rejected == "first" && self.builds == 1);
            println!(
                "scripted {} {label}",
                if refused { "REJECTED" } else { "built" }
            );
            !refused
        }

        fn renew(&mut self) -> Result<(), String> {
            println!("scripted fresh device");
            Ok(())
        }
    }

    /// The program entry of the child process, with a scripted driver; does nothing in a normal
    /// test run.
    #[test]
    fn child_process_entry() {
        let Some(scenario) = child_process::scenario() else {
            return;
        };
        let (rejected, variants): (&'static str, &[Variant]) = match scenario.as_str() {
            "rejected" => ("first", &VARIANTS),
            "variant-rejected" => ("split_resolve shared planes", &VARIANTS),
            "skipped" => ("", &MOVED),
            "mixed" => ("first", &MOVED),
            _ => ("", &VARIANTS),
        };
        let no_device = scenario == "no-device";
        std::process::exit(run_main(
            || {
                if no_device {
                    Err("no adapter".to_owned())
                } else {
                    Ok(Scripted {
                        rejected,
                        builds: 0,
                    })
                }
            },
            variants,
        ));
    }

    fn child(scenario: &str) -> ChildRun {
        child_process::run("tests::child_process_entry", scenario, None).expect("the child starts")
    }

    /// The `(built, tried)` numbers of the shipped-kernel line.
    fn shipped(run: &ChildRun) -> (usize, usize) {
        let line = run
            .stdout
            .lines()
            .find_map(|line| line.strip_prefix("shipped kernels built: "))
            .expect("the shipped-kernel line");
        let (built, tried) = line.split_once(" of ").expect("two numbers");
        (
            built.parse().expect("a count"),
            tried.parse().expect("a count"),
        )
    }

    /// The builds before the fresh device of the variants: the shipped kernels.
    fn shipped_builds(run: &ChildRun) -> usize {
        run.stdout
            .lines()
            .take_while(|line| *line != "scripted fresh device")
            // The first one shares its line with the test harness's opening text.
            .filter(|line| line.contains("scripted built ") || line.contains("scripted REJECTED "))
            .count()
    }

    /// The process status of a clean run, of a run with only a skipped
    /// variant and of a rejected variant is 0; a rejected shipped kernel gives 1, also beside a
    /// skipped variant. Every shipped kernel is tried. Fails when the entry exits 0 whatever
    /// the summary says.
    #[test]
    fn only_a_rejected_shipped_kernel_reaches_the_process_status() {
        for (scenario, status, rejected, skipped) in [
            ("success", 0, 0, "none"),
            ("skipped", 0, 0, "moved anchor"),
            ("variant-rejected", 0, 0, "none"),
            ("rejected", 1, 1, "none"),
            ("mixed", 1, 1, "moved anchor"),
        ] {
            let run = child(scenario);
            assert_eq!(run.status, Some(status), "{scenario}: {}", run.stdout);
            let (built, tried) = shipped(&run);
            assert!(tried > 0, "{scenario}");
            assert_eq!(tried, shipped_builds(&run), "{scenario}");
            assert_eq!(built, tried - rejected, "{scenario}");
            assert_eq!(
                run.stdout.contains("kernels rejected: none"),
                rejected == 0,
                "{scenario}: {}",
                run.stdout
            );
            assert!(
                run.stdout
                    .lines()
                    .any(|line| line.starts_with("variants skipped") && line.ends_with(skipped)),
                "{scenario}: {}",
                run.stdout
            );
        }
    }

    /// Without a device the process exits 1 and says why.
    #[test]
    fn a_missing_device_exits_one_with_the_reason() {
        let run = child("no-device");
        assert_eq!(run.status, Some(1), "{}", run.stdout);
        assert!(
            run.stderr.contains("no GPU device: no adapter"),
            "{}",
            run.stderr
        );
    }
}
