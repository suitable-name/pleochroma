//! The render settings panel (`ui/components/render_settings_panel.slint`): its
//! values are pushed from `RenderSettings` ([`push_panel`]) and read back whenever the
//! user changes one (`RenderModel.settings-edited`), then persisted -- which also
//! re-renders (`app::persist::schedule_save` asks the renderer to sync).
//!
//! The lighting preset is not here: the panel's combo shares `AppModel.lighting-index`
//! with the header and reports through the header's own `lighting-changed`.

use super::live;
use crate::{
    AppWindow, RenderModel,
    app::{
        Ctx,
        diagnostics::console_warn,
        persist::schedule_save,
        push::{MessageKind, show_message},
        state::WebApp,
    },
    editor::guide::check_progress,
    io::{IncomingFile, open_files},
    platform::{FileRequest, files},
};
use pleochroma_web_core::{
    advanced_in_use,
    settings::{
        AxisSwitches, LightSwitches, RenderSettings, render_material_biaxial_text,
        render_material_is_biaxial,
    },
};
use slint::ComponentHandle;

/// Copies the panel's values from the app's settings, and whether the traced material is
/// biaxial (the Second Axis field is shown only then).
pub(super) fn push_panel(ui: &AppWindow, app: &WebApp) {
    let settings = &app.settings;
    let model = ui.global::<RenderModel>();
    model.set_c_axis_second_available(render_material_is_biaxial(
        settings,
        app.design.as_ref().map(|design| &design.session.design),
        &app.custom_materials,
    ));
    model.set_c_axis_biaxial_text(
        render_material_biaxial_text(
            settings,
            app.design.as_ref().map(|design| &design.session.design),
            &app.custom_materials,
        )
        .into(),
    );
    model.set_exposure(settings.exposure);
    model.set_light_yaw_deg(settings.light_yaw_deg);
    model.set_light_pitch_deg(settings.light_pitch_deg);
    model.set_light_direction_used(settings.uses_light_direction());
    model.set_head_shadow_deg(settings.head_shadow_deg);
    model.set_head_shadow_used(settings.uses_head_shadow());
    model.set_backdrop_index(settings.backdrop_index);
    model.set_bounces(settings.max_bounces.cast_signed());
    model.set_engine(settings.engine);
    model.set_ray_taps(settings.ray_taps);
    model.set_ray_fire(settings.light.ray_fire);
    model.set_target_spp(settings.target_spp.cast_signed());
    model.set_denoise(settings.denoise);
    model.set_link_material(settings.link_material);
    model.set_c_axis_override(settings.axis.c_axis_override);
    model.set_c_axis_tilt_deg(settings.c_axis_tilt_deg);
    model.set_c_axis_azimuth_deg(settings.c_axis_azimuth_deg);
    model.set_c_axis_second_on(settings.axis.c_axis_second_on);
    model.set_c_axis_second_deg(settings.c_axis_second_deg);
    model.set_stone_width_mm(settings.stone_width_mm);
    model.set_use_hdr(settings.light.use_hdr);
    model.set_hdr_yaw_deg(settings.hdr_yaw_deg);
    model.set_hdr_follows_camera(settings.light.hdr_follows_camera);
    model.set_gpu_enabled(settings.gpu_enabled);
    model.set_advanced_in_use(advanced_in_use::render(settings));
}

/// `settings` with the panel's values (sanitised).
fn read_panel(ui: &AppWindow, settings: &RenderSettings) -> RenderSettings {
    let model = ui.global::<RenderModel>();
    let unsigned = |value: i32| u32::try_from(value).unwrap_or(0);
    RenderSettings {
        exposure: model.get_exposure(),
        light_yaw_deg: model.get_light_yaw_deg(),
        light_pitch_deg: model.get_light_pitch_deg(),
        head_shadow_deg: model.get_head_shadow_deg(),
        backdrop_index: model.get_backdrop_index(),
        max_bounces: unsigned(model.get_bounces()),
        engine: model.get_engine(),
        ray_taps: model.get_ray_taps(),
        light: LightSwitches {
            ray_fire: model.get_ray_fire(),
            use_hdr: model.get_use_hdr(),
            // Set below, by `with_hdr_follow`.
            hdr_follows_camera: settings.light.hdr_follows_camera,
        },
        target_spp: unsigned(model.get_target_spp()),
        denoise: model.get_denoise(),
        link_material: model.get_link_material(),
        axis: AxisSwitches {
            c_axis_override: model.get_c_axis_override(),
            c_axis_second_on: model.get_c_axis_second_on(),
            show_crystal_axis: settings.axis.show_crystal_axis,
        },
        c_axis_tilt_deg: model.get_c_axis_tilt_deg(),
        c_axis_azimuth_deg: model.get_c_axis_azimuth_deg(),
        c_axis_second_deg: model.get_c_axis_second_deg(),
        stone_width_mm: model.get_stone_width_mm(),
        hdr_yaw_deg: model.get_hdr_yaw_deg(),
        gpu_enabled: model.get_gpu_enabled(),
        ..settings.clone()
    }
    // The switch last: turning it on or off keeps the picture (it re-bases the map's yaw).
    .with_hdr_follow(model.get_hdr_follows_camera())
    .sanitized()
}

/// A panel control changed.
fn on_edited(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let (denoise_changed, gpu_enabled_changed, gpu_enabled, link_changed, map_switched) = {
        let mut app = ctx.state.borrow_mut();
        let next = read_panel(&ui, &app.settings);
        let map_switched = next.light.use_hdr != app.settings.light.use_hdr;
        let denoise_changed = next.denoise != app.settings.denoise;
        let gpu_enabled_changed = next.gpu_enabled != app.settings.gpu_enabled;
        let link_changed = next.link_material != app.settings.link_material;
        let gpu_enabled = next.gpu_enabled;
        app.settings = next;
        (
            denoise_changed,
            gpu_enabled_changed,
            gpu_enabled,
            link_changed,
            map_switched,
        )
    };
    // Switching the map on or off is a choice of map: a lighting still on its way keeps it.
    if map_switched {
        super::design_lighting::picked_map(super::design_lighting::opening_mark());
    }
    // A stored change may be the renderer the Render view shows, which a goal reads.
    check_progress(ctx);
    push_panel(&ui, &ctx.state.borrow());
    schedule_save(ctx);
    if link_changed {
        // The Stone tab's Crystal Axis card says whether the picture follows the design.
        crate::editor::inspector::refresh(ctx);
    }
    // The Crystal Axis overlay and the HUD's Axis figure follow the Render Settings' material,
    // its Crystal Axis override and the link switch.
    crate::views::axis_overlay::refresh(ctx);
    if denoise_changed {
        live::denoise_setting_changed(ctx);
    }
    if gpu_enabled_changed {
        super::gpu_gate::on_gpu_enabled_changed(ctx, gpu_enabled);
    }
}

/// "Load HDR Map...": the picker, filtered to `.hdr`, into the app's own
/// file loading (`io::open_files`, which checks the browser caps and keeps the map).
fn load_hdr(ctx: &Ctx) {
    let ctx = ctx.clone();
    let asked = super::design_lighting::opening_mark();
    crate::platform::spawn_local(async move {
        let request = FileRequest {
            label: "Radiance HDR Map (.hdr)".to_owned(),
            extensions: vec!["hdr".to_owned()],
            multiple: false,
        };
        let picked = match files::pick(request).await {
            Ok(picked) => picked,
            Err(error) => {
                console_warn(&format!("the file picker failed: {error}"));
                return;
            }
        };
        let Some(picked) = picked.into_iter().next() else {
            return;
        };
        let name = picked.name.clone();
        match picked.read().await {
            Ok(bytes) => open_files(&ctx, vec![IncomingFile { name, bytes }], asked),
            Err(_) => show_message(
                &ctx,
                MessageKind::Error,
                &format!("Could not read the file \"{name}\"."),
            ),
        }
    });
}

pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<RenderModel>();
    let c = ctx.clone();
    model.on_settings_edited(move || on_edited(&c));
    let c = ctx.clone();
    model.on_load_hdr(move || load_hdr(&c));
    let c = ctx.clone();
    model.on_gpu_test_clicked(move || {
        super::gpu_gate::on_gpu_test_clicked(&c);
    });
    let c = ctx.clone();
    model.on_gpu_forget_clicked(move || {
        super::gpu_gate::on_gpu_forget_clicked(&c);
    });
}
