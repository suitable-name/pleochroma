//! Shared adapter gate: absence skips locally, `PLEOCHROMA_REQUIRE_GPU=1` makes it a failure.
//!
//! Also the test-side guard against driver stalls. A user-space stall inside the Vulkan driver,
//! hit while several tests create and destroy instances and devices at once, blocks even the
//! libtest main thread (it joins a finished test's thread), so no test-side timeout can fire.
//!
//! - Creation and teardown are serialised in every build by `gpu::lifecycle`.
//!   [`acquire_serialised`], which [`GpuContext::acquire`] runs in a test build, adds the watch.
//!   Nothing is kept alive for the process except the shared context of [`require_gpu`]: a
//!   device that outlives the process can crash the driver's exit handlers.
//! - [`watch`] names a phase that has no timeout of its own (device creation, pipeline
//!   compilation, and the teardown of a device inside the lifecycle turn). A monitor thread
//!   reports a phase that passes its bound, with the test thread it runs on, and aborts the test
//!   process.
//!
//! Switches:
//! - `PLEOCHROMA_GPU_TEST_GATE=0` makes the lifecycle turn a pass-through (unserialised).
//! - `PLEOCHROMA_GPU_TEST_WATCHDOG=0` switches the monitor off (under a debugger); `=report`
//!   makes it report without aborting, and already when a phase has run for 60 s. The retest
//!   script sets `report`: its stall detector dumps every thread's state before it kills the
//!   step, and the report's thread ids match that dump.

use std::{fmt::Display, sync::OnceLock, time::Duration};

use super::{GpuAcquireError, GpuContext};
use crate::renderer::{
    gpu_backend::GpuBackend,
    gpu_driver::{self, GpuDriverIdentity},
};

/// The bound on waiting for the lifecycle turn, creating an instance, an adapter and a device,
/// and tearing a device down inside the turn (`gpu::lifecycle`).
///
/// A creation takes well under a second on a healthy driver. The bound matches
/// `compute::SELF_TEST_WAIT_TIMEOUT`.
pub const ACQUIRE_BOUND: Duration = Duration::from_secs(120);

/// The bound on compiling one compute pipeline.
///
/// The megakernel compiles in seconds on Vulkan and much slower through FXC on DX12, so this
/// bound only ends a stuck compile.
pub const PIPELINE_COMPILE_BOUND: Duration = Duration::from_mins(30);

/// `0` makes the lifecycle turn a pass-through.
const GATE_ENV: &str = "PLEOCHROMA_GPU_TEST_GATE";

/// Whether the environment variable `name` is set to `0`.
fn switched_off(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| value == "0")
}

/// Whether `PLEOCHROMA_GPU_TEST_GATE=0` asks for unserialised creation and teardown.
pub(in crate::renderer::gpu) fn gate_switched_off() -> bool {
    switched_off(GATE_ENV)
}

/// Whether the environment demands a real adapter: `PLEOCHROMA_REQUIRE_GPU` is `1`.
///
/// The one read of the variable in this crate.
fn gpu_required() -> bool {
    std::env::var("PLEOCHROMA_REQUIRE_GPU").is_ok_and(|value| value == "1")
}

/// The verdict on a skip of the test `test_name` for `reason`: the text of the report when the run
/// does not `required` a GPU, the failure message when it does.
fn skip_verdict(test_name: &str, reason: &str, required: bool) -> Result<String, String> {
    if required {
        Err(format!(
            "{test_name}: PLEOCHROMA_REQUIRE_GPU=1 but {reason}"
        ))
    } else {
        Ok(format!("{test_name}: {reason}"))
    }
}

/// What a device that lacks a capability means for the test `test_name`: nothing when it is
/// `able`, else the skip report or the failure of [`skip_verdict`].
fn capability_verdict(
    test_name: &str,
    able: bool,
    cannot: &str,
    required: bool,
) -> Option<Result<String, String>> {
    (!able).then(|| skip_verdict(test_name, &format!("this device {cannot}"), required))
}

/// Applies [`skip_verdict`] under the variable of this run: reports the skip, or fails.
fn decline(test_name: &str, reason: &str) {
    report(skip_verdict(test_name, reason, gpu_required()));
}

/// Reports the skip of `verdict`, or fails with its message.
fn report(verdict: Result<String, String>) {
    match verdict {
        Ok(note) => pleochroma_vault::test_designs::report_skip(&note),
        Err(message) => panic!("{message}"),
    }
}

/// A GPU object a test got from an acquisition helper, and the driver behind it.
///
/// [`or_skip`] reads the identity to refuse Mesa's RADV driver without its scheduler workaround.
pub trait TestDevice {
    /// The driver identity of the device, or `None` when the object does not reach its adapter.
    fn driver_identity(&self) -> Option<GpuDriverIdentity>;
}

/// The identity of an adapter.
fn identity_of(info: &wgpu::AdapterInfo) -> GpuDriverIdentity {
    GpuDriverIdentity {
        name: info.name.clone(),
        driver: info.driver.clone(),
        driver_info: info.driver_info.clone(),
    }
}

/// The identity of an adapter known only by its label (the adapter name and backend): the name
/// carries `RADV` on Mesa's driver, the driver strings stay empty.
fn identity_of_label(label: &str) -> GpuDriverIdentity {
    GpuDriverIdentity {
        name: label.to_owned(),
        driver: String::new(),
        driver_info: String::new(),
    }
}

impl TestDevice for wgpu::Adapter {
    fn driver_identity(&self) -> Option<GpuDriverIdentity> {
        Some(identity_of(&self.get_info()))
    }
}

impl TestDevice for GpuContext {
    fn driver_identity(&self) -> Option<GpuDriverIdentity> {
        self.adapter.driver_identity()
    }
}

impl TestDevice for super::GpuFrameRenderer {
    fn driver_identity(&self) -> Option<GpuDriverIdentity> {
        Some(identity_of_label(self.adapter_label()))
    }
}

impl TestDevice for super::whitted::WhittedGpuRenderer {
    fn driver_identity(&self) -> Option<GpuDriverIdentity> {
        Some(identity_of_label(self.adapter_label()))
    }
}

impl TestDevice for GpuBackend {
    fn driver_identity(&self) -> Option<GpuDriverIdentity> {
        self.adapter_label().map(|label| identity_of_label(&label))
    }
}

/// The environment variable that asks for the stock shader compiler (`off`).
const RADV_WORKAROUND_ENV: &str = "PLEOCHROMA_RADV_WORKAROUND";

/// The message a GPU test fails with on Mesa's RADV driver when the scheduler workaround is not in
/// force, or `None` when the test may run.
///
/// `aco_debug` is the value of `ACO_DEBUG`; `stock_driver_asked` is the run's request for the
/// stock compiler (`PLEOCHROMA_RADV_WORKAROUND=off`).
#[must_use]
pub fn radv_refusal(
    driver: Option<&GpuDriverIdentity>,
    aco_debug: Option<&str>,
    stock_driver_asked: bool,
) -> Option<String> {
    let driver = driver.filter(|driver| driver.is_radv())?;
    let in_force =
        aco_debug.is_some_and(|value| gpu_driver::aco_debug_has(value, gpu_driver::RADV_ACO_DEBUG));
    if stock_driver_asked || in_force {
        return None;
    }
    Some(format!(
        "this GPU runs {} without the scheduler workaround (ACO_DEBUG does not name `{}`): the \
         large kernels are mis-compiled and the results are not valid. Run the tests through the \
         scripts, or source scripts/radv_workaround.sh and call `radv_test_workaround on <repo>` \
         first; PLEOCHROMA_RADV_WORKAROUND=off runs on the stock compiler on purpose.",
        driver.describe(),
        gpu_driver::RADV_ACO_DEBUG
    ))
}

/// Fails the test `test_name` when [`radv_refusal`] refuses the driver under this run's
/// environment.
fn radv_guard(test_name: &str, driver: Option<&GpuDriverIdentity>) {
    let aco_debug = std::env::var(gpu_driver::ACO_DEBUG_ENV).ok();
    let stock = std::env::var(RADV_WORKAROUND_ENV)
        .is_ok_and(|value| value.trim().eq_ignore_ascii_case("off"));
    if let Some(message) = radv_refusal(driver, aco_debug.as_deref(), stock) {
        panic!("{test_name}: {message}");
    }
}

/// The device of an acquisition, or `None` (the test skips, with a reported skip) when it failed.
///
/// This is the one skip rule of the adapter-dependent tests: with `PLEOCHROMA_REQUIRE_GPU=1` a
/// failed acquisition fails the test instead. A device on Mesa's RADV driver without its
/// scheduler workaround fails the test too, with or without the variable ([`radv_refusal`]).
///
/// # Panics
///
/// Panics when `acquired` is an error and `PLEOCHROMA_REQUIRE_GPU=1` is set, or when the device
/// runs on RADV without the workaround.
#[must_use]
pub fn or_skip<T: TestDevice, E: Display>(test_name: &str, acquired: Result<T, E>) -> Option<T> {
    match acquired {
        Ok(device) => {
            radv_guard(test_name, device.driver_identity().as_ref());
            Some(device)
        }
        Err(error) => {
            decline(test_name, &format!("no usable GPU adapter: {error}"));
            None
        }
    }
}

/// Whether the device can run what the test needs; `false` means the test skips, with a reported
/// skip, and `cannot` names what the device cannot do ("cannot run the wavefront pipeline").
///
/// With `PLEOCHROMA_REQUIRE_GPU=1` a device that cannot fails the test instead.
///
/// # Panics
///
/// Panics when `able` is `false` and `PLEOCHROMA_REQUIRE_GPU=1` is set.
#[must_use]
pub fn able_or_skip(test_name: &str, able: bool, cannot: &str) -> bool {
    if let Some(verdict) = capability_verdict(test_name, able, cannot, gpu_required()) {
        report(verdict);
    }
    able
}

/// What an adapter without indirect dispatch cannot do, the `cannot` of [`able_or_skip`] for the
/// indirect parts of a test.
pub const NO_INDIRECT: &str = "cannot dispatch indirectly";

/// Reports that the test skips a part for `reason`, and never fails.
///
/// Only for a test whose subject does not exist although the device is fully able (the device
/// reports no buffer limit; the monotonic clock is younger than a cool-down). A capability the
/// device lacks is [`able_or_skip`].
pub fn skip_note(test_name: &str, reason: &str) {
    pleochroma_vault::test_designs::report_skip(&format!("{test_name}: {reason}"));
}

/// A fresh [`GpuContext::acquire`] for a test that needs real hardware, or `None` (the test skips,
/// with a reported skip) when no adapter is available.
///
/// # Panics
///
/// As [`or_skip`].
#[must_use]
pub fn context_or_skip(test_name: &str) -> Option<GpuContext> {
    or_skip(test_name, GpuContext::acquire())
}

/// Records that this conditional sign-off test reached and passed its required assertions.
pub fn report_signoff_reached() {
    use std::{fs::OpenOptions, io::Write as _};
    let Some(path) = std::env::var_os("PLEOCHROMA_SIGNOFF_REACHED_RECORD") else {
        return;
    };
    let thread = std::thread::current();
    let test = thread.name().expect("libtest names the test thread");
    let row = format!("{test}\n");
    OpenOptions::new()
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(row.as_bytes()))
        .expect("record the reached sign-off assertion");
}

/// A context on a second device of `ctx`'s adapter whose storage binding limit is `max_binding`
/// bytes, with its own failure state and its own HDR environment cache.
///
/// The device keeps every other limit and feature of `ctx`'s device, so a test reaches the
/// decline of a buffer above the binding limit on any adapter with a small buffer.
///
/// # Panics
///
/// Panics, naming the adapter, when the adapter refuses the device.
#[must_use]
pub fn low_limit_context(ctx: &GpuContext, max_binding: u64) -> GpuContext {
    let limits = wgpu::Limits {
        max_storage_buffer_binding_size: max_binding,
        ..ctx.device.limits()
    };
    context_with_limits(
        ctx,
        limits,
        &format!("a {max_binding}-byte storage binding limit"),
    )
}

/// A context on a second device of `ctx`'s adapter that grants too few storage buffers per shader
/// stage for the optics table buffer (`tables_supported_by` is false on it), with its own failure
/// state and its own HDR environment cache. Every other limit and feature is `ctx`'s.
///
/// # Panics
///
/// Panics, naming the adapter, when the adapter refuses the device.
#[must_use]
pub fn few_storage_buffers_context(ctx: &GpuContext) -> GpuContext {
    let limit = (super::MEGAKERNEL_STORAGE_BUFFERS + 1)
        .min(ctx.device.limits().max_storage_buffers_per_shader_stage);
    // wgpu raises the per-stage count to the vertex and fragment stage counts it is given, so
    // those are lowered with it.
    let limits = wgpu::Limits {
        max_storage_buffers_per_shader_stage: limit,
        max_storage_buffers_in_vertex_stage: limit,
        max_storage_buffers_in_fragment_stage: limit,
        ..ctx.device.limits()
    };
    context_with_limits(
        ctx,
        limits,
        &format!("{limit} storage buffers per shader stage"),
    )
}

/// The shared request of [`low_limit_context`] and [`few_storage_buffers_context`]: a second
/// device of `ctx`'s adapter with `limits`; `what` names them in the panic.
fn context_with_limits(ctx: &GpuContext, limits: wgpu::Limits, what: &str) -> GpuContext {
    let descriptor = wgpu::DeviceDescriptor {
        label: Some("pleochroma low-limit test device"),
        required_features: ctx.device.features(),
        required_limits: limits,
        ..Default::default()
    };
    let granted = {
        let _turn = super::lifecycle::enter();
        let _watch = watch("creating a low-limit test device", ACQUIRE_BOUND);
        pollster::block_on(super::context::request_device_logged(
            &ctx.adapter,
            crate::diag::Engine::PathTraced,
            &descriptor,
        ))
    };
    let (device, queue) = granted.unwrap_or_else(|error| {
        panic!(
            "the adapter `{}` refused a device with {what}: {error}",
            ctx.adapter.get_info().name
        )
    });
    let failures = super::context::install_failure_handlers(&device);
    let (teardown_begin, teardown_end) = super::lifecycle::teardown_pair();
    // The tables buffer belongs to the new device: a buffer of `ctx`'s device cannot be bound here.
    let cie_tables = super::cie_tables::upload_cie_tables(&device);
    GpuContext {
        _teardown_begin: teardown_begin,
        cie_tables,
        device,
        queue,
        failures,
        hdr_env_cache: std::sync::Arc::default(),
        _teardown_end: teardown_end,
        ..ctx.clone()
    }
}

/// The shared GPU context, or `None` (the test skips) when no adapter is available.
///
/// The device is the Ray-Traced one of [`super::whitted::context`]: `max_storage_buffers_per_shader_stage`
/// is 4 and the limits are the downlevel ones, so it runs the small Whitted kernel and nothing
/// larger. A test of the megakernel or the wavefront kernels needs
/// [`GpuContext::acquire`] instead; against this device their pipelines record a validation
/// error and leave zeros, which [`GpuContext::failure`] reports. Its failure handlers are the
/// shared ones of `GpuContext::acquire`.
///
/// # Panics
///
/// Panics when `PLEOCHROMA_REQUIRE_GPU=1` is set and no adapter can be acquired, or when the
/// device runs on RADV without the scheduler workaround ([`radv_refusal`]).
#[must_use]
pub fn require_gpu() -> Option<GpuContext> {
    static CONTEXT: OnceLock<Result<GpuContext, String>> = OnceLock::new();
    let test_name = std::thread::current()
        .name()
        .unwrap_or("a GPU test")
        .to_owned();
    or_skip(
        &test_name,
        CONTEXT
            .get_or_init(|| {
                let _watch = watch(
                    "waiting for the turn and creating the shared GPU instance, adapter and device",
                    ACQUIRE_BOUND,
                );
                pollster::block_on(super::whitted::context::acquire())
                    .map_err(|error| error.to_string())
            })
            .clone(),
    )
}

/// [`GpuContext::acquire`] of a test build: the same acquisition (it takes the lifecycle turn
/// itself), watched.
///
/// # Errors
///
/// The errors of [`GpuContext::acquire_async`].
pub fn acquire_serialised() -> Result<GpuContext, GpuAcquireError> {
    let _watch = watch(
        "waiting for the turn and creating a GPU instance, adapter and device",
        ACQUIRE_BOUND,
    );
    pollster::block_on(GpuContext::acquire_async())
}

mod watchdog;
pub use watchdog::{Watch, watch};

#[cfg(test)]
mod tests {
    use super::{
        GpuDriverIdentity, NO_INDIRECT, TestDevice, able_or_skip, capability_verdict,
        context_or_skip, gpu_driver, gpu_required, or_skip, radv_refusal, skip_note, skip_verdict,
    };
    use crate::renderer::gpu::compute;

    /// A device-free value: it reaches no adapter.
    struct Present(u32);

    impl TestDevice for Present {
        fn driver_identity(&self) -> Option<GpuDriverIdentity> {
            None
        }
    }

    /// With `PLEOCHROMA_REQUIRE_GPU=1` a skip of an adapter-dependent test is
    /// a failure; without it the test reports a skip. Each helper obeys the variable.
    #[test]
    fn a_skip_is_a_failure_when_a_gpu_is_required() {
        let reason = "no usable GPU adapter: none";
        assert_eq!(
            skip_verdict("t", reason, false),
            Ok("t: no usable GPU adapter: none".to_owned())
        );
        let message = skip_verdict("t", reason, true).expect_err("a required GPU fails the skip");
        assert!(
            message.starts_with("t: PLEOCHROMA_REQUIRE_GPU=1 but "),
            "{message}"
        );
        assert!(message.contains(reason), "{message}");
        assert_eq!(
            or_skip("t", Ok::<_, String>(Present(7))).map(|device| device.0),
            Some(7)
        );
        assert!(able_or_skip("t", true, "cannot run x"));
        if gpu_required() {
            assert!(
                std::panic::catch_unwind(|| or_skip("t", Err::<Present, &str>("none")).is_none())
                    .is_err()
            );
            assert!(std::panic::catch_unwind(|| able_or_skip("t", false, "cannot run x")).is_err());
        } else {
            assert!(or_skip("t", Err::<Present, &str>("none")).is_none());
            assert!(!able_or_skip("t", false, "cannot run x"));
        }
        skip_note("t", "nothing to provoke");
    }

    /// A direct-only adapter is a named skip in an optional run and a failure when a GPU is
    /// required, apart from an absent adapter; a capable one goes on. Fails when a missing
    /// capability passes silently or an able device is declined.
    #[test]
    fn a_missing_capability_skips_or_fails_by_the_policy_of_the_run() {
        for required in [false, true] {
            assert_eq!(capability_verdict("t", true, NO_INDIRECT, required), None);
        }
        assert_eq!(
            capability_verdict("t", false, NO_INDIRECT, false),
            Some(Ok("t: this device cannot dispatch indirectly".to_owned()))
        );
        assert_eq!(
            capability_verdict("t", false, NO_INDIRECT, true),
            Some(Err(
                "t: PLEOCHROMA_REQUIRE_GPU=1 but this device cannot dispatch indirectly"
                    .to_owned()
            ))
        );
        assert_eq!(
            skip_verdict("t", "no usable GPU adapter: none", false),
            Ok("t: no usable GPU adapter: none".to_owned())
        );
    }

    /// Mesa's RADV driver without the scheduler workaround is refused with the
    /// script that applies it named; the option is a whole `ACO_DEBUG` option, the off switch and
    /// another driver pass.
    #[test]
    fn radv_without_the_scheduler_workaround_is_refused_with_the_script_named() {
        let identity = |name: &str, driver: &str, info: &str| GpuDriverIdentity {
            name: name.to_owned(),
            driver: driver.to_owned(),
            driver_info: info.to_owned(),
        };
        let radv = identity(
            "AMD Radeon 780M Graphics (RADV PHOENIX)",
            "radv",
            "Mesa 26.2.5",
        );
        let by_name = identity("AMD Radeon 780M Graphics (RADV PHOENIX)", "", "Mesa 26.2.5");
        let nvidia = identity("NVIDIA GeForce RTX 4070", "NVIDIA", "560.35");
        let message = radv_refusal(Some(&radv), None, false).expect("RADV without the workaround");
        for needle in [
            "scripts/radv_workaround.sh",
            gpu_driver::RADV_ACO_DEBUG,
            "Mesa 26.2.5 (RADV)",
            "PLEOCHROMA_RADV_WORKAROUND=off",
        ] {
            assert!(message.contains(needle), "{needle}: {message}");
        }
        for value in ["", "noopt", "noschedx"] {
            assert!(
                radv_refusal(Some(&radv), Some(value), false).is_some(),
                "{value}"
            );
        }
        for value in ["nosched", "noopt,nosched", "nosched noopt"] {
            assert!(
                radv_refusal(Some(&radv), Some(value), false).is_none(),
                "{value}"
            );
        }
        assert!(radv_refusal(Some(&radv), None, true).is_none());
        assert!(radv_refusal(Some(&by_name), None, false).is_some());
        assert!(radv_refusal(Some(&nvidia), None, false).is_none());
        assert!(radv_refusal(None, None, false).is_none());
        if let Some(ctx) = context_or_skip("radv identity") {
            let id = ctx.driver_identity().expect("a context has an adapter");
            assert_eq!(id.name, ctx.adapter.get_info().name);
        }
    }

    /// The device of `require_gpu` is the small Whitted one (the four storage buffers its
    /// doc names), and its failure handlers are the shared ones: the first recorded failure
    /// stays, a later and different error does not replace it.
    #[test]
    fn the_small_test_device_keeps_the_first_failure_like_every_other_context() {
        let Some(ctx) = super::or_skip(
            "the_small_test_device_keeps_the_first_failure_like_every_other_context",
            pollster::block_on(crate::renderer::gpu::whitted::context::acquire()),
        ) else {
            return;
        };
        assert_eq!(
            ctx.device.limits().max_storage_buffers_per_shader_stage,
            crate::renderer::gpu::whitted::STORAGE_BUFFERS,
            "require_gpu documents the four-storage-buffer limit"
        );
        assert_eq!(ctx.failure(), None);
        let probe = |label: &'static str, size: u64, usage: wgpu::BufferUsages| {
            let _ = ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            });
            compute::submit_detached(&ctx.queue, std::iter::empty())
                .expect("an empty submission is accepted");
            // Do not rely on the handler running synchronously.
            compute::wait_for_all_submissions(&ctx.device, compute::GPU_WAIT_TIMEOUT)
                .expect("the device finishes its work");
        };
        // The first error: a buffer larger than any limit.
        probe(
            "first failure probe",
            u64::MAX / 2,
            wgpu::BufferUsages::COPY_DST,
        );
        let first = ctx.failure().expect("the first error is recorded");
        // A second, different error: empty usage flags.
        probe("second failure probe", 16, wgpu::BufferUsages::empty());
        assert_eq!(
            ctx.failure().as_deref(),
            Some(first.as_str()),
            "a later error must not overwrite the first recorded failure"
        );
    }
}
