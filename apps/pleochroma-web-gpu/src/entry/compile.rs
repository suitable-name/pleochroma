//! The GPU Worker's `GpuCompile` handling: a test dispatch per kernel under error scopes,
//! so a bad shader or a stalling driver is reported to the page.
//!
//! The shared state and `post` live in the parent module.

use std::{
    cell::{Cell, RefCell},
    ops::ControlFlow,
    rc::Rc,
};

use pleochroma::renderer::gpu::event_wavefront::{
    EventWavefrontRenderer, EwKernel,
    clock::{Raced, race_deadline},
};
use pleochroma_web_core::{
    gpu_admission,
    protocol::{FromWorker, WorkerRole},
};

use super::{
    COMPILE_BLOCKED, DEVICE_GENERATION, GpuWorkerState, LocalFuture, block_compile, now_ms, post,
};

/// The kernel the page (`Tail`) or the shader entry point (`ew_tail`) names.
enum WorkerKernel {
    Event(EwKernel),
    Whitted,
}

fn parse_kernel_name(name: &str) -> Option<WorkerKernel> {
    if name.eq_ignore_ascii_case("whitted") {
        return Some(WorkerKernel::Whitted);
    }
    parse_event_kernel_name(name).map(WorkerKernel::Event)
}

/// The name the page and the Worker's ledger use for `kernel`: its variant name (`Tail`).
///
/// This is the one mapping between [`EwKernel`] and kernel names in the Worker, so a kernel
/// added to the enum needs no list kept here.
pub(super) fn ew_kernel_name(kernel: EwKernel) -> String {
    format!("{kernel:?}")
}

/// The kernel `name` stands for: its variant name (`Tail`) or its shader entry point
/// (`ew_tail`).
fn parse_event_kernel_name(name: &str) -> Option<EwKernel> {
    EwKernel::ALL
        .into_iter()
        .find(|kernel| kernel.entry_point() == name || ew_kernel_name(*kernel) == name)
}

/// A future that resolves once the queue has finished all work submitted so far.
fn wait_submitted_work_done(
    queue: &wgpu::Queue,
) -> impl std::future::Future<Output = bool> + 'static {
    let (tx, rx) = futures_channel::oneshot::channel();
    queue.on_submitted_work_done(move || {
        let _ = tx.send(());
    });
    async move { rx.await.is_ok() }
}

/// Posts `GpuCompileFailed` for `kernel`.
fn report_failure(kernel: &str, class: u32, reason: String, ms: f64) {
    post(&FromWorker::GpuCompileFailed {
        kernel: kernel.to_string(),
        class,
        reason,
        ms,
    });
}

/// Holds the renderer without retaining a `RefCell` borrow while WebGPU resolves the scopes.
struct CompileRenderer<'a> {
    state: &'a RefCell<GpuWorkerState>,
    generation: u32,
    renderer: Option<EventWavefrontRenderer>,
}

impl<'a> CompileRenderer<'a> {
    fn take(state: &'a RefCell<GpuWorkerState>) -> Option<Self> {
        let renderer = state.borrow_mut().renderer.take()?;
        Some(Self {
            state,
            generation: DEVICE_GENERATION.with(Cell::get),
            renderer: Some(renderer),
        })
    }

    fn is_current(&self) -> bool {
        DEVICE_GENERATION.with(Cell::get) == self.generation
    }
}

impl Drop for CompileRenderer<'_> {
    fn drop(&mut self) {
        if self.is_current() && !super::device_lost() {
            let mut state = self.state.borrow_mut();
            if state.role == Some(WorkerRole::Gpu) && state.renderer.is_none() {
                state.renderer = self.renderer.take();
            }
        }
    }
}

/// Compiles the same effective class the browser traces, submits the probe, then bounds
/// settlement of its error scopes separately once the queue finishes.
async fn test_dispatch(
    renderer: &mut EventWavefrontRenderer,
    kernel: EwKernel,
    unit: u32,
) -> Result<(), String> {
    let pipeline_class = gpu_admission::browser_pipeline_class(gpu_admission::unit_class(unit));
    renderer
        .ensure_pipeline_async(kernel, pipeline_class)
        .await
        .map_err(|error| format!("shader compile error: {error}"))?;
    let scopes = renderer.test_dispatch_prepared_kernel(kernel, pipeline_class);
    if !wait_submitted_work_done(&renderer.context().queue).await {
        return Err("GPU queue completion callback was dropped".to_owned());
    }
    match race_deadline(scopes, 1000.0).await {
        Raced::TimedOut => Err("error scope did not resolve".to_owned()),
        Raced::Done(result) => result.map_err(|error| format!("test dispatch failed: {error}")),
    }
}

/// Test-compiles one kernel. `Break` means no further kernel is tried (a failure was
/// reported, or the renderer is gone).
fn compile_kernel<'a>(
    state_rc: &'a Rc<RefCell<GpuWorkerState>>,
    kernel_name: &'a str,
    class: u32,
    soft_ms: u32,
    hard_ms: u32,
) -> LocalFuture<'a, ControlFlow<()>> {
    Box::pin(async move {
        let Some(kernel) = parse_kernel_name(kernel_name) else {
            report_failure(
                kernel_name,
                class,
                format!("unknown kernel name: {kernel_name}"),
                0.0,
            );
            return ControlFlow::Break(());
        };
        let WorkerKernel::Event(kernel) = kernel else {
            return if super::ray::compile(state_rc, class, soft_ms, hard_ms).await {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            };
        };

        let start_ms = now_ms();
        let Some(mut checkout) = CompileRenderer::take(state_rc) else {
            report_failure(
                kernel_name,
                class,
                "renderer is not initialized".to_owned(),
                0.0,
            );
            return ControlFlow::Break(());
        };
        let renderer = checkout.renderer.as_mut().expect("checked out a renderer");
        let result =
            race_deadline(test_dispatch(renderer, kernel, class), f64::from(hard_ms)).await;
        if !checkout.is_current() {
            return ControlFlow::Break(());
        }
        drop(checkout);

        let elapsed_ms = now_ms() - start_ms;
        let failure = match result {
            Raced::TimedOut => Some(format!("compile timed out after {hard_ms} ms")),
            Raced::Done(Err(error)) => Some(error),
            Raced::Done(Ok(())) if elapsed_ms > f64::from(hard_ms) => {
                Some(format!("compile timed out after {hard_ms} ms"))
            }
            Raced::Done(Ok(())) if super::device_lost() => {
                Some("GPU device lost during compilation".to_owned())
            }
            Raced::Done(Ok(())) if elapsed_ms > f64::from(soft_ms) => Some(format!(
                "compile duration {elapsed_ms:.1} ms exceeded soft limit of {soft_ms} ms"
            )),
            Raced::Done(Ok(())) => None,
        };
        if let Some(reason) = failure {
            block_compile();
            report_failure(kernel_name, class, reason, elapsed_ms);
            return ControlFlow::Break(());
        }

        state_rc
            .borrow_mut()
            .compiled
            .record(gpu_admission::unit_class(class), &ew_kernel_name(kernel));
        post(&FromWorker::GpuCompiled {
            kernel: kernel_name.to_owned(),
            class,
            ms: elapsed_ms,
        });
        ControlFlow::Continue(())
    })
}

/// Handles `GpuCompile`: test-compiles `kernels` in order, stopping at the first failure.
/// Refused before a successful `Init`, and after an earlier failure blocked compiling.
///
/// `class` is the compile unit (`gpu_admission::feature_unit`): a material class for a base
/// set, or a feature of a class. It is echoed in every answer; each kernel that compiled is
/// recorded in the Worker's ledger for the unit's material kind.
pub(super) fn handle_compile<'a>(
    state_rc: &'a Rc<RefCell<GpuWorkerState>>,
    class: u32,
    kernels: &'a [String],
    soft_ms: u32,
    hard_ms: u32,
) -> LocalFuture<'a, ()> {
    Box::pin(async move {
        if state_rc.borrow().role != Some(WorkerRole::Gpu) {
            post(&FromWorker::Error {
                message: "GpuCompile before a successful Init".to_string(),
            });
            return;
        }
        if COMPILE_BLOCKED.with(Cell::get) {
            report_failure(
                kernels.first().map_or("", String::as_str),
                class,
                "compilation disabled after an earlier failure".to_string(),
                0.0,
            );
            return;
        }

        for kernel_name in kernels {
            if compile_kernel(state_rc, kernel_name, class, soft_ms, hard_ms)
                .await
                .is_break()
            {
                return;
            }
        }
    })
}
