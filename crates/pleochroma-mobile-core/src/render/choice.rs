//! Which engine and backend an epoch traces with, and what the tracer log says about it.

use std::time::Duration;

use pleochroma::diag;

use crate::{app_state::AppState, settings::RenderBackend};

/// The engine an engine choice traces with, as the engine mark and "Use the CPU" name it.
pub(super) const fn engine_of(spec: pleochroma::renderer::engine::EngineSpec) -> diag::Engine {
    if spec.is_ray() {
        diag::Engine::RayTraced
    } else {
        diag::Engine::PathTraced
    }
}

/// The engine's name in the tracer log.
pub(super) const fn engine_name(engine: diag::Engine) -> &'static str {
    match engine {
        diag::Engine::PathTraced => "Path-Traced",
        diag::Engine::RayTraced => "Ray-Traced",
    }
}

/// The step's name in the tracer log.
pub(super) const fn prepare_step_name(step: diag::PrepareStep) -> &'static str {
    match step {
        diag::PrepareStep::Idle => "idle",
        diag::PrepareStep::StartingGpu => "starting the graphics card",
        diag::PrepareStep::BuildingShaders => "building shaders",
        diag::PrepareStep::Uploading => "uploading the stone",
        diag::PrepareStep::FirstTrace => "first trace",
    }
}

/// Why Automatic or Device GPU is kept off the graphics card for an engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CpuReason {
    /// "Use the CPU" was chosen in this session.
    Session,
    /// The app closed while preparing this engine's graphics card (the engine mark).
    EngineMark,
}

/// Why `engine` renders on the CPU though the settings ask for `requested`, if it does.
///
/// "Use the CPU" holds for every local backend; the engine mark holds only for Automatic (a
/// manual Device GPU choice clears it). The CPU and Remote choices are never changed.
pub(super) fn cpu_reason(
    state: &AppState,
    engine: diag::Engine,
    requested: RenderBackend,
) -> Option<CpuReason> {
    if matches!(requested, RenderBackend::Remote | RenderBackend::DeviceCpu) {
        return None;
    }
    if state.render.session_cpu_only(engine) {
        return Some(CpuReason::Session);
    }
    (requested == RenderBackend::Automatic && !state.diagnostics.state().gpu_allowed(engine))
        .then_some(CpuReason::EngineMark)
}

/// Writes the tracer line for a backend choice (no address, no name).
pub(super) fn log_backend_chosen(
    engine: diag::Engine,
    effective: RenderBackend,
    reason: Option<CpuReason>,
) {
    let (backend, why) = match (effective, reason) {
        (_, Some(CpuReason::Session)) => ("Device CPU", "Use the CPU was chosen for this session"),
        (_, Some(CpuReason::EngineMark)) => (
            "Device CPU",
            "the app closed while preparing the graphics card earlier",
        ),
        (RenderBackend::Automatic, None) => ("Automatic", "the settings say Automatic"),
        (RenderBackend::DeviceCpu, None) => ("Device CPU", "chosen in the settings"),
        (RenderBackend::DeviceGpu, None) => ("Device GPU", "chosen in the settings"),
        (RenderBackend::Remote, None) => ("Remote", "chosen in the settings"),
    };
    tracing::info!(
        target: diag::TRACER_TARGET,
        engine = engine_name(engine),
        backend,
        reason = why,
        "backend chosen"
    );
}

/// The facts of a scene the tracer log may state: counts and a class, never a design name.
pub(super) struct SceneFacts {
    facets: usize,
    /// The built-in material's name, or "custom".
    material: String,
    bounces: u32,
    width: u32,
    height: u32,
}

impl SceneFacts {
    pub(super) fn of(spec: &pleochroma_web_core::scene::SceneSpec) -> Self {
        let material = &spec.material;
        let built_in = material.linked_design.is_none()
            && !material
                .custom_materials
                .iter()
                .any(|custom| custom.name == material.name);
        Self {
            facets: spec.planes.len(),
            material: if built_in {
                material.name.clone()
            } else {
                "custom".to_owned()
            },
            bounces: spec.max_bounces,
            width: spec.width,
            height: spec.height,
        }
    }

    /// The line for a scene that was built in `took`.
    pub(super) fn log_built(
        &self,
        material: &pleochroma::optics::materials::GemMaterial,
        took: Duration,
    ) {
        let anisotropic = pleochroma::renderer::buffers::is_anisotropic(material);
        let class = if !anisotropic {
            "isotropic"
        } else if material.biaxial_delta_beta_alpha.is_some() {
            "biaxial"
        } else {
            "uniaxial"
        };
        tracing::info!(
            target: diag::TRACER_TARGET,
            facets = self.facets,
            material = %self.material,
            class,
            bounces = self.bounces,
            width = self.width,
            height = self.height,
            ms = u64::try_from(took.as_millis()).unwrap_or(u64::MAX),
            "scene built"
        );
    }
}
