//! Scenarios: Optical Diagnostics in the real window, with its worker and its trace.

use super::{
    Scenario,
    editor::{show_edit_tab, solved_template},
    tune_identity::small_trace_seed,
};
use crate::support::{Ctx, driving};
use pleochroma::optics::raytracer::LightingPreset;
use pleochroma_cut::{
    MainWindow, OpticalModel, SolidPreviewModel, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use slint::ComponentHandle;
use std::time::Duration;
use uiprobe::AccessibleRole;

const WAIT: Duration = Duration::from_secs(60);
const SOLID_STATUS: &str = "Suspended - Solid Hatching Shows Critical-Angle Risk";
const ASET_REFUSAL: &str = "ASET already uses diagnostic colors; select another lighting preset";
const MAP_REFUSAL: &str =
    "The diagnostic map could not be traced: the worker thread could not be created (refused by the UI harness).";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "optical_look_under_aset",
            seed: small_trace_seed,
            run: look_under_aset,
        },
        Scenario {
            name: "optical_beat_rests",
            seed: small_trace_seed,
            run: beat_rests,
        },
        Scenario {
            name: "optical_refused_map_thread",
            seed: small_trace_seed,
            run: refused_map_thread,
        },
        Scenario {
            name: "optical_opacity_keeps_the_map",
            seed: small_trace_seed,
            run: opacity_keeps_the_map,
        },
    ]
}

/// Waits for the real local frame of the current editor scene.
pub(super) fn wait_for_picture(ctx: &mut Ctx<'_>, ui: &MainWindow, previous: usize) -> bool {
    let views = ui.global::<SolidPreviewModel>();
    let viewport = ui.global::<ViewportModel>();
    let ready = ctx.wait_for("the current editor beauty frame has eight samples", WAIT, || {
        views.get_view_mode() == 1
            && viewport.get_view_owner() == 1
            && viewport.get_has_render()
            && viewport.get_render_samples_target() == 8
            && viewport.get_render_samples_done() == 8
            && harness_support::render_generation() > previous
            && harness_support::traced_picture_current()
    });
    if !ready {
        ctx.expect(
            false,
            "optical-beauty-frame",
            format!(
                "mode {}, owner {}, samples {}/{}, stage {:?}, refusal {:?}, scene/frame {:?}, display {} after {previous}",
                views.get_view_mode(),
                viewport.get_view_owner(),
                viewport.get_render_samples_done(),
                viewport.get_render_samples_target(),
                viewport.get_render_progress_stage(),
                viewport.get_trace_refusal(),
                harness_support::picture_scenes(),
                harness_support::render_generation(),
            ),
        );
    }
    ready
}

/// The template design in the selected light and the Path-Traced view.
fn path_traced_template(ctx: &mut Ctx<'_>, light: LightingPreset) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    let ui = solved_template(ctx)?;
    let previous = harness_support::render_generation();
    ui.global::<ViewportModel>().invoke_lighting_changed(light.index());
    // Slint's changed handler sends view_mode_changed to the renderer.
    ui.global::<SolidPreviewModel>().set_view_mode(1);
    wait_for_picture(ctx, &ui, previous).then_some(ui)
}

fn map_ready(optical: &OpticalModel<'_>) -> bool {
    optical.get_ready()
        && optical.get_status().starts_with("Ready")
        && optical.get_image().size().width > 0
}

pub(super) fn wait_for_overlay(
    ctx: &mut Ctx<'_>,
    optical: &OpticalModel<'_>,
    description: &str,
    ready: impl FnMut() -> bool,
) -> bool {
    let reached = ctx.wait_for(description, WAIT, ready);
    if !reached {
        ctx.expect(
            false,
            "optical-overlay-state",
            format!(
                "enabled {}, panel {}, status {:?}, limitations {:?}, sensed {}, looking {}, viewer reflection {}, layer ready {}, layer note {:?}",
                optical.get_enabled(),
                optical.get_panel_open(),
                optical.get_status(),
                optical.get_limitations(),
                optical.get_pattern_sensed(),
                optical.get_pattern_looking(),
                optical.get_viewer_reflection(),
                optical.get_pattern_ready(),
                optical.get_pattern_note(),
            ),
        );
    }
    reached
}

fn press(
    ctx: &mut Ctx<'_>,
    optical: &OpticalModel<'_>,
    name: &str,
    role: AccessibleRole,
    description: &str,
    done: impl FnMut() -> bool,
) -> bool {
    let control = Control::named(name).role(role).inside_component("OpticalPanel");
    match driving::press(ctx.app, control) {
        Ok(credit) => {
            let reached = wait_for_overlay(ctx, optical, description, done);
            credit.judge(reached);
            reached
        }
        Err(why) => {
            ctx.expect(false, "control-missing", why);
            false
        }
    }
}

/// ASET refuses the diagnostic map but allows the design to be looked at.
fn look_under_aset(ctx: &mut Ctx<'_>) {
    let _trace = harness_support::allow_small_cpu_viewport_trace();
    let Some(ui) = path_traced_template(ctx, LightingPreset::Aset) else {
        return;
    };
    let optical = ui.global::<OpticalModel>();
    let viewport = ui.global::<ViewportModel>();
    optical.set_enabled(true);
    optical.set_panel_open(true);
    if !wait_for_overlay(ctx, &optical, "ASET's contrast-specific refusal is shown", || {
        optical.get_status() == "Unavailable"
            && optical.get_limitations() == ASET_REFUSAL
            && !optical.get_ready()
    }) || !press(
        ctx,
        &optical,
        "Look at This Design",
        AccessibleRole::Button,
        "the look at the ASET-lit design completes",
        || optical.get_pattern_sensed() && !optical.get_pattern_looking()
            && optical.get_pattern_note().is_empty(),
    ) {
        return;
    }
    let previous = harness_support::render_generation();
    viewport.invoke_lighting_changed(LightingPreset::IsoHemisphere.index());
    if !wait_for_picture(ctx, &ui, previous)
        || !wait_for_overlay(ctx, &optical, "Iso Hemisphere has a diagnostic map", || {
            map_ready(&optical)
        })
    {
        return;
    }
    press(
        ctx,
        &optical,
        "Viewer's reflection layer",
        AccessibleRole::Checkbox,
        "the layer is drawn over the map",
        || optical.get_viewer_reflection()
            && optical.get_pattern_ready()
            && optical.get_pattern_image().size().width > 0
            && map_ready(&optical),
    );
    ctx.check_health("the look under the contrast view");
}

/// A refused map thread is on screen with its reason, and Refresh tries again.
fn refused_map_thread(ctx: &mut Ctx<'_>) {
    let _trace = harness_support::allow_small_cpu_viewport_trace();
    let Some(ui) = path_traced_template(ctx, LightingPreset::IsoHemisphere) else {
        return;
    };
    let optical = ui.global::<OpticalModel>();
    let fault = harness_support::refuse_next_thread("optical-map");
    optical.set_panel_open(true);
    optical.set_enabled(true);
    let refused = wait_for_overlay(ctx, &optical, "the map thread refusal is on screen", || {
        fault.reached()
            && optical.get_status() == "Unavailable"
            && optical.get_limitations() == MAP_REFUSAL
            && !optical.get_ready()
    });
    drop(fault);
    if !refused {
        return;
    }
    press(
        ctx,
        &optical,
        "Refresh Diagnostic Map",
        AccessibleRole::Button,
        "the map is traced again",
        || map_ready(&optical) && harness_support::traced_picture_current(),
    );
    ctx.check_health("a refused map thread");
}

/// The painted image changes while the same optical map and beauty frame stay visible.
fn opacity_keeps_the_map(ctx: &mut Ctx<'_>) {
    let _trace = harness_support::allow_small_cpu_viewport_trace();
    let Some(ui) = path_traced_template(ctx, LightingPreset::IsoHemisphere) else {
        return;
    };
    let optical = ui.global::<OpticalModel>();
    optical.set_enabled(true);
    if !wait_for_overlay(ctx, &optical, "the map is ready", || map_ready(&optical)) {
        return;
    }
    let Some(before) = optical.get_image().to_rgba8() else {
        ctx.expect(false, "optical-opacity", "the ready map has no painted RGBA image");
        return;
    };
    let picture = harness_support::picture_scenes();
    let mut blanked = false;
    optical.set_opacity(0.9);
    let painted = wait_for_overlay(ctx, &optical, "the map is painted again at the new opacity", || {
        blanked |= !map_ready(&optical);
        optical.get_image().to_rgba8().is_some_and(|after| {
            after.as_slice().len() == before.as_slice().len()
                && after.as_bytes() != before.as_bytes()
        })
    });
    ctx.expect(
        painted && !blanked && picture.is_some() && harness_support::picture_scenes() == picture,
        "optical-opacity",
        "the map lost readiness or the beauty frame changed during the opacity step",
    );
    ctx.check_health("an opacity step of the map");
}

/// The beat runs only while the overlay is on and shown.
fn beat_rests(ctx: &mut Ctx<'_>) {
    let _trace = harness_support::allow_small_cpu_viewport_trace();
    let Some(ui) = path_traced_template(ctx, LightingPreset::IsoHemisphere) else {
        return;
    };
    let optical = ui.global::<OpticalModel>();
    let views = ui.global::<SolidPreviewModel>();
    if !wait_for_overlay(ctx, &optical, "the beat of an overlay that is off rests", || {
        !harness_support::optical_beat_runs() && optical.get_status() == "Off"
    }) {
        return;
    }
    optical.set_panel_open(true);
    if !press(
        ctx,
        &optical,
        "Enable Optical Diagnostics",
        AccessibleRole::Checkbox,
        "the enabled overlay runs its beat and shows a map",
        || optical.get_enabled() && harness_support::optical_beat_runs() && map_ready(&optical),
    ) {
        return;
    }
    views.set_view_mode(0);
    if !wait_for_overlay(ctx, &optical, "the beat rests in the Solid view", || {
        !harness_support::optical_beat_runs() && optical.get_status() == SOLID_STATUS
            && !optical.get_ready()
    }) {
        return;
    }

    let previous = harness_support::render_generation();
    views.set_view_mode(1);
    if !wait_for_picture(ctx, &ui, previous)
        || !wait_for_overlay(ctx, &optical, "the beat and the map return in Path-Traced", || {
            harness_support::optical_beat_runs() && map_ready(&optical)
        })
    {
        return;
    }
    press(
        ctx,
        &optical,
        "Enable Optical Diagnostics",
        AccessibleRole::Checkbox,
        "the beat rests with the diagnostics off",
        || !optical.get_enabled()
            && !harness_support::optical_beat_runs()
            && optical.get_status() == "Off"
            && !optical.get_ready(),
    );
    ctx.check_health("the beat of Optical Diagnostics");
}
