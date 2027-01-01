//! The parts of the harness that drive the real renderer: the command-line run and its session.

use super::{
    Case, StageRunner, config::Config, measure, new_report, report, run_cases, scene,
    session::Session,
};
use anyhow::{Context, Result};
use pleochroma::optics::materials::GemMaterial;
use serde_json::{Value, json};
use std::time::Instant;

/// Run the headless benchmark using command-line arguments; `--help` lists options.
///
/// # Errors
/// Returns argument, material, exported-file or report-write errors. Individual
/// render errors are saved in the report before returning an unsuccessful result.
pub fn run() -> Result<()> {
    let Some(config) = Config::parse()? else {
        return Ok(());
    };
    let designs = [config.design_a.as_deref(), config.design_b.as_deref()];
    let destination = report::Destination::capture(&config.json, designs)?;
    // The phase observer emits begin/end events *inside* otherwise opaque dispatch.
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            "warn,pleochroma_cut::render_bench=info,pleochroma::renderer::gpu::compute=info",
        )
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .try_init();
    let material = GemMaterial::by_name(&config.material)
        .with_context(|| format!("unknown built-in material {:?}", config.material))?;
    let pipeline_cache_mode = configure_pipeline_cache(&config)?;
    let report = new_report(&config, pipeline_cache_mode);
    run_cases(&config, &material, report, destination, Session::new)
}

impl StageRunner for Session {
    fn run_stage(
        &mut self,
        config: &Config,
        case: &Case,
        material: &GemMaterial,
        second: bool,
        id: usize,
    ) -> Result<Value> {
        let start = Instant::now();
        let path = if second {
            config.design_b.as_deref()
        } else {
            config.design_a.as_deref()
        };
        let (scene, prepare_ms) = measure(id, None, "scene_load_and_geometry_prepare", || {
            scene::Scene::load(path, second)
        });
        let mut result = self.run_case(config, case, &scene?, material, id, start)?;
        result["scene_prepare_ms"] = json!(prepare_ms);
        Ok(result)
    }

    fn drain(&mut self) {
        self.drain_preparation();
    }
}

fn configure_pipeline_cache(config: &Config) -> Result<&'static str> {
    #[cfg(feature = "gpu")]
    if let Some(path) = &config.pipeline_cache_dir {
        anyhow::ensure!(
            pleochroma::renderer::gpu::pipeline_cache::set_pipeline_cache_dir(path.clone()),
            "pipeline cache directory was already configured in this process"
        );
        return Ok("directory_configured_backend_may_not_support_persistence");
    }
    anyhow::ensure!(
        config.pipeline_cache_dir.is_none(),
        "pipeline cache requires gpu feature"
    );
    Ok("application_persistence_disabled_driver_cache_unchanged")
}
