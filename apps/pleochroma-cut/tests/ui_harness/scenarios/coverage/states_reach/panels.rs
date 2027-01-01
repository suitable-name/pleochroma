//! The panel states: the Parameters tabs and the video settings of the tilt dialog.

use super::super::{
    common,
    overlay_states::{
        Base, DENY_VIDEO, NONE, Scope, State, edit_tab, field, open_with, parameters,
        press_and_scroll, press_until, seen, shows, state, to_mark,
    },
    rows_color::custom_color_on_sapphire,
};
use crate::support::{HarnessApp, app::pump};
use pleochroma_cut::{
    BodyColorEditorModel, SettingsModel, TiltModel, TiltVideoExportModel, ViewportModel,
    harness_routes::control::Control,
};
use slint::ComponentHandle;
use uiprobe::AccessibleRole;

pub(super) fn panel_states() -> Vec<State> {
    Vec::from([
        state(
            "Parameters: Lighting, reset question",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            lighting_reset_question,
        ),
        state(
            "Parameters: Stone, previewing another material",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            previewing_another_material,
        ),
        state(
            "Parameters: Stone, library design on the viewport",
            Base::Library,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                // The Stone tab's library branch ("Show the Library Design As", its color) is
                // shown while the picture shows a library design.
                to_mark(a, Control::named("Show the Library Design As"), |a| {
                    common::library_view(a.ui())?;
                    parameters(a, 0);
                    pump(250);
                    Ok(())
                })
            },
        ),
        state(
            "Performance graph, video settings, middle",
            Base::Design,
            Scope::Component("PerformanceGraphDialog"),
            DENY_VIDEO,
            video_section_with_quarter_turn,
        ),
        state(
            "Performance graph, video settings, end",
            Base::Design,
            Scope::Component("PerformanceGraphDialog"),
            DENY_VIDEO,
            |a| {
                let queue = Control::named("Add to Queue");
                video_section_scrolled(a, queue, custom_video_with_values)
            },
        ),
        #[cfg(feature = "adaptive-sampling")]
        state(
            "Performance graph, video settings, adaptive sampling on",
            Base::Design,
            Scope::Component("PerformanceGraphDialog"),
            DENY_VIDEO,
            |a| {
                let noise = Control::named("Target Noise");
                video_section_scrolled(a, noise, |video| video.set_adaptive_sampling(true))
            },
        ),
        state(
            "Performance graph, video settings, path cache on",
            Base::Design,
            Scope::Component("PerformanceGraphDialog"),
            DENY_VIDEO,
            |a| {
                let keep = Control::named("Keep Path Cache for This Video");
                video_section_scrolled(a, keep, |video| {
                    video.set_path_cache_available(true);
                    video.set_path_cache(true);
                })
            },
        ),
    ])
}

/// The Lighting tab's reset question and the name row of a lighting to save.
fn lighting_reset_question(a: &HarnessApp) -> Result<(), String> {
    let confirm = Control::named("Confirm").inside_component("ParametersPanel");
    to_mark(a, confirm, |a| {
        // In the Advanced interface the Viewer fold card exists: surface glare under 100 % and
        // the head shadow off 16 degrees show the two sliders' "Reset to ..." links (the card
        // opens by itself when a value is off its default). "Reset This Tab" opens Confirm and
        // Cancel. "Save Current..." (the SAVED LIGHTINGS title) opens the name row (SaveNameRow's
        // field) with the "Include the camera pose" switch.
        let settings = a.ui().global::<SettingsModel>();
        settings.set_surface_glare_pct(50.0);
        settings.set_head_shadow_deg(8.0);
        parameters(a, 1);
        open_with(
            a,
            Control::named("Reset This Tab").inside_component("ParametersPanel"),
            "Confirm",
        )?;
        press_until(
            a,
            Control::named("Save Current...").inside_component("ParametersPanel"),
            "the name row opens",
            || shows(a, field("Name for the Saved Lighting")),
        )?;
        seen(a, Control::named("Reset to 100 %"))?;
        seen(a, Control::named("Reset to 16\u{b0}"))
    })
}

/// The Stone tab while the picture previews a material that is not the design's.
fn previewing_another_material(a: &HarnessApp) -> Result<(), String> {
    let back = Control::named("Back to Design").inside_component("ParametersPanel");
    to_mark(a, back, |a| {
        // The amber badge with "Back to Design" and the preview's own color control. Its body
        // color "Choose Color..." is shown for a design on a Custom Color, so one is applied
        // first. Rust clears `c_axis_override_available` for an isotropic material, so it is
        // set here for a birefringent one.
        custom_color_on_sapphire(a.ui())?;
        a.ui()
            .global::<BodyColorEditorModel>()
            .invoke_close_requested(pleochroma_cut::ColorEditorHost::StoneTab);
        parameters(a, 0);
        let settings = a.ui().global::<SettingsModel>();
        settings.set_c_axis_override_available(true);
        settings.set_c_axis_override_enabled(true);
        a.ui()
            .global::<ViewportModel>()
            .set_viewport_material_linked(false);
        pump(250);
        Ok(())
    })
}

/// The custom video size with the values overlay on.
fn custom_video_with_values(video: &TiltVideoExportModel<'_>) {
    video.set_resolution_preset(video.invoke_custom_resolution_index());
    video.set_show_values(true);
}

/// Turns the stone and turns it back before leaving the video section at the resolution fields.
fn video_section_with_quarter_turn(app: &HarnessApp) -> Result<(), String> {
    let turn = Control::named("Turn Stone 90\u{b0}")
        .role(AccessibleRole::Checkbox)
        .inside_component("TiltVideoExportSection");
    video_section_scrolled(app, turn, custom_video_with_values)?;
    let video = app.ui().global::<TiltVideoExportModel>();
    let original = video.get_quarter_turn();
    let checked = |expected| {
        let toggles = turn.find_all(&app.main_view());
        matches!(toggles.as_slice(), [toggle]
            if toggle.accessible_enabled() == Some(true) && toggle.accessible_checked() == Some(expected))
    };
    if video.get_is_exporting() || !checked(original) {
        return Err("Turn Stone is not an editable checkbox for the current video".to_owned());
    }
    press_until(app, turn, "the video turns by a quarter turn", || {
        video.get_quarter_turn() != original && checked(!original)
    })?;
    press_until(app, turn, "the video returns to its original orientation", || {
        video.get_quarter_turn() == original && checked(original)
    })?;
    let resolution = Control::named("Video Resolution").inside_component("TiltVideoExportSection");
    crate::support::driving::scroll_to(app, "PerformanceGraphDialog", resolution)
}

/// The tilt dialog with "Export Tilt Video" expanded after `prepare` wrote the video settings,
/// its body scrolled until `mark` is there. The settings are written after the dialog opens.
fn video_section_scrolled(
    a: &HarnessApp,
    mark: Control<'_>,
    prepare: fn(&TiltVideoExportModel<'_>),
) -> Result<(), String> {
    to_mark(a, mark, |a| {
        edit_tab(a);
        a.ui().global::<TiltModel>().invoke_toggle_dialog();
        pump(300);
        prepare(&a.ui().global::<TiltVideoExportModel>());
        // The dialog is at most 720 px tall: the header of the section starts below its clip.
        let header = Control::named("Export Tilt Video").inside_component("PerformanceGraphDialog");
        crate::support::driving::scroll_to(a, "PerformanceGraphDialog", header)?;
        press_and_scroll(a, header, "PerformanceGraphDialog", mark)
    })
}
