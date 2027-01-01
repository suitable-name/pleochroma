//! Ray-Traced helpers: the engine choice, the refusal of a scene it cannot draw and the
//! progress line. The scene payload is the spectral one.

use pleochroma::{geometry::tool::ToolPrimitive, renderer::engine::EngineSpec};
use pleochroma_web_core::{
    host::RenderPool,
    render_lease::SceneWriter,
    scene::{EffectsSpec, SceneSpec, SceneTarget, deliver_scene, ray_refusal_of_spec},
};

use crate::app::{
    Ctx,
    push::{MessageKind, show_message},
};

pub(super) fn engine(ctx: &Ctx) -> EngineSpec {
    ctx.state.borrow().settings.engine_spec()
}

/// The live view's scene and tools, or why its engine cannot draw them.
pub(super) fn drawable<T>(
    ctx: &Ctx,
    scene: Result<(SceneSpec, T), String>,
) -> Result<(SceneSpec, T), String> {
    let (spec, tools) = scene?;
    refuse(engine(ctx), &spec)?;
    Ok((spec, tools))
}

/// Why `engine` cannot draw `spec` (`ray_refusal_of_spec`).
pub(super) fn refuse(engine: EngineSpec, spec: &SceneSpec) -> Result<(), String> {
    ray_refusal_of_spec(engine, spec).map_or(Ok(()), |reason| Err(reason.to_string()))
}

/// The render pool and the view's place for its notice, as the target of one delivery.
struct Page<'a, N> {
    render: &'a RenderPool,
    note: N,
}

impl<N: Fn(Option<&str>)> SceneTarget for Page<'_, N> {
    fn set_scene(
        &self,
        spec: SceneSpec,
        tools: Vec<ToolPrimitive>,
        engine: EngineSpec,
        effects: EffectsSpec,
    ) {
        self.render
            .set_scene_with_effects(spec, tools, engine, effects);
    }

    fn show_notice(&self, sentence: Option<&str>) {
        (self.note)(sentence);
    }
}

/// Sets the scene on `render` and hands what the Ray-Traced engine leaves out of it to `note`
/// (`pleochroma_web_core::scene::deliver_scene`, whose host test covers the delivery).
///
/// The page's only way to set a scene; `note` gets `None` when nothing is left out, and drops
/// the sentence it showed before. `false` (and nothing touched) when `writer` does not own the
/// pool now.
pub fn deliver_noting(
    render: &RenderPool,
    note: impl Fn(Option<&str>),
    spec: SceneSpec,
    tools: Vec<ToolPrimitive>,
    engine: EngineSpec,
    effects: EffectsSpec,
    writer: SceneWriter,
) -> bool {
    if !super::lease::may_set_scene(writer) {
        return false;
    }
    deliver_scene(&Page { render, note }, spec, tools, engine, effects);
    true
}

/// [`deliver_noting`] with the page's message area as the place of the notice.
pub(super) fn deliver(
    ctx: &Ctx,
    render: &RenderPool,
    spec: SceneSpec,
    tools: Vec<ToolPrimitive>,
    engine: EngineSpec,
    effects: EffectsSpec,
    writer: SceneWriter,
) -> bool {
    let note = |sentence: Option<&str>| {
        if let Some(sentence) = sentence {
            show_message(ctx, MessageKind::Info, sentence);
        }
    };
    deliver_noting(render, note, spec, tools, engine, effects, writer)
}

pub(super) fn progress(samples: u32, target: u32) -> String {
    if samples >= target {
        "Ray-Traced · done".to_owned()
    } else {
        format!("Ray-Traced · tap {samples} of {target}")
    }
}
