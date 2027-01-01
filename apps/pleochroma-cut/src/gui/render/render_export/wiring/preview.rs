//! Still export filename preview and template diagnostics.

use super::design_naming;
use crate::{
    ExportModel, MainWindow,
    bridge::{export_thread, render_thread::RenderContext},
};
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

pub(super) fn setup(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    // The filename template preview names this export's file: the dialog's size, samples,
    // bounces, color space and material, and the design names and camera from the live view
    // (`live_template_context`). Unknown placeholders are checked against the example below.
    let ui_weak_preview = ui.as_weak();
    let render_ctx_preview = Arc::clone(render_ctx);
    ui.global::<ExportModel>().on_preview_filename_template(
        move |template: slint::SharedString,
              width: i32,
              height: i32,
              spp: i32,
              bounces: i32,
              color_space: i32,
              material: slint::SharedString| {
            let context = ui_weak_preview
                .upgrade()
                .map_or_else(example_template_context, |ui| {
                    live_template_context(
                        &ui,
                        &render_ctx_preview,
                        &LivePreviewValues {
                            width,
                            height,
                            spp,
                            bounces,
                            color_space,
                            material: &material,
                        },
                    )
                });
            preview_name(&template, &context).into()
        },
    );
    ui.global::<ExportModel>()
        .on_filename_template_unknown_placeholders(move |template: slint::SharedString| {
            unknown_placeholders(&template).into()
        });
}

/// The export dialog's own values for the filename preview.
struct LivePreviewValues<'a> {
    width: i32,
    height: i32,
    spp: i32,
    bounces: i32,
    color_space: i32,
    material: &'a str,
}

/// The `TemplateContext` the current-view export would name its file with: the dialog's
/// values, the design names `design_naming` gives the export, and the live view's lighting,
/// camera and exposure. The preset is empty, as for the current-view render.
fn live_template_context(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    values: &LivePreviewValues<'_>,
) -> export_thread::TemplateContext {
    // `design_naming` takes the render context's lock itself; it is released before ours.
    let names = design_naming(ui, render_ctx);
    let ctx = RenderContext::lock(render_ctx);
    let count = |value: i32| u32::try_from(value).unwrap_or(0);
    export_thread::TemplateContext {
        design: names.title,
        designer: names.designer,
        shape: names.shape,
        material: values.material.to_string(),
        ri: names.ri,
        width: count(values.width),
        height: count(values.height),
        spp: count(values.spp),
        bounces: count(values.bounces),
        colorspace: crate::gui::color_space_from_index(values.color_space)
            .label()
            .to_string(),
        preset: String::new(),
        lighting: pleochroma_render_jobs::names::lighting_name(
            ctx.lighting_preset.label(),
            crate::bridge::remote::hdr_asset::file_path(ctx.env_map.as_ref()).as_deref(),
        ),
        yaw_deg: ctx.yaw.to_degrees(),
        pitch_deg: ctx.pitch.to_degrees(),
        distance: ctx.distance,
        // The exposure the picture renders with, as the export names it (`SceneSnapshot`).
        exposure: ctx.effective_exposure(),
    }
}

/// A representative, clearly-fictional set of template values: what unrecognised
/// placeholders are checked against, and the preview's fallback once the window is gone.
fn example_template_context() -> export_thread::TemplateContext {
    export_thread::TemplateContext {
        design: "Example Design".to_string(),
        designer: "Jane Doe".to_string(),
        shape: "Round Brilliant".to_string(),
        material: "Diamond".to_string(),
        ri: "2.417".to_string(),
        width: 1920,
        height: 1080,
        spp: 512,
        bounces: 12,
        colorspace: "sRGB".to_string(),
        preset: "Studio".to_string(),
        lighting: "D65 Daylight".to_string(),
        yaw_deg: 48.0,
        pitch_deg: 54.0,
        distance: 3.5,
        exposure: 1.0,
    }
}

/// Which `{name}` placeholders in `template` `filename_template::render` does not recognise, as
/// a comma-separated list (empty if none). The export dialog shows it as a warning.
///
/// No list of known names is kept here. `render` writes unrecognised `{name}` tokens back
/// literally, so scanning its output finds exactly the unknown ones, and the list cannot drift
/// from `filename_template::substitute`.
fn unknown_placeholders(template: &str) -> String {
    let rendered = export_thread::filename_template::render(
        template,
        &example_template_context(),
        export_thread::filename_template::NameClock::now(),
    );
    let mut found = Vec::new();
    let mut rest = rendered.as_str();
    while let Some(open) = rest.find('{') {
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('}') else {
            break;
        };
        let name = &after_open[..close];
        if !found.iter().any(|f: &String| f == name) {
            found.push(name.to_string());
        }
        rest = &after_open[close + 1..];
    }
    found.join(", ")
}

fn preview_name(template: &str, context: &export_thread::TemplateContext) -> String {
    export_thread::filename_template::resolve_export_name(template, context)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn still_preview_uses_the_rendered_png_name_for_unicode_designs() {
        let mut context = example_template_context();
        for (design, expected) in [
            ("é", "é.png"),
            ("éabc", "éabc.png"),
            ("🪨abc", "🪨abc.png"),
            ("é.PnG", "é.PnG"),
        ] {
            context.design = design.into();
            assert_eq!(
                preview_name(&["{", "design", "}"].concat(), &context),
                expected
            );
        }
    }
}
