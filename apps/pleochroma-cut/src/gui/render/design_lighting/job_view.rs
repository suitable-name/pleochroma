//! The view of a render job, held on the design-lighting session (see the parent's docs).

use super::{
    Arc, EnvironmentMap, LightingValues, LookupUse, MainWindow, MapLine, RenderContext, SESSION,
    capture_normal, cut_off_lookup, design_opened, handles, look_up, open_design, override_active,
    push_values_to_context, push_values_to_controls, restore_normal, rig, show_map_line,
    write_lighting_into,
};
use crate::settings::{SettingsFile, model::AppSettings, persist::DiskOverride};

/// The settings a job view changes, as they were before the first Load.
///
/// They are the camera, the Stone Pose, the material and its overrides, the whole live quality
/// (preset, samples, size, bounces), the engine and its options and the view color. The job view pins them over every
/// write to the settings file and puts them back in memory when it ends, so the controls the
/// cutter moves during the view never leave a job's values in the file. It clones one whole
/// [`AppSettings`] and copies the listed fields out of it.
#[derive(Clone)]
pub(in crate::gui) struct ViewPins {
    held: Arc<AppSettings>,
}

impl ViewPins {
    /// The pins of the settings `app` holds now.
    pub(in crate::gui) fn of(app: &AppSettings) -> Self {
        Self {
            held: Arc::new(app.clone()),
        }
    }

    /// Writes every pinned field into `app`.
    pub(in crate::gui) fn write_into(&self, app: &mut AppSettings) {
        let held = &*self.held;
        app.ray_trace = held.ray_trace;
        app.max_bounces = held.max_bounces;
        app.quality_preset = held.quality_preset;
        app.custom_quality = held.custom_quality;
        app.target_samples = held.target_samples;
        app.render_width = held.render_width;
        app.render_height = held.render_height;
        app.camera_yaw = held.camera_yaw;
        app.camera_pitch = held.camera_pitch;
        app.camera_roll = held.camera_roll;
        app.camera_pan = held.camera_pan;
        app.stone_pose = held.stone_pose;
        app.camera_distance = held.camera_distance;
        app.selected_material.clone_from(&held.selected_material);
        app.inclusion_sigma_s = held.inclusion_sigma_s;
        app.stone_flags.c_axis_override_enabled = held.stone_flags.c_axis_override_enabled;
        app.c_axis_tilt_deg = held.c_axis_tilt_deg;
        app.c_axis_azimuth_deg = held.c_axis_azimuth_deg;
        app.stone_flags.girdle_frosted = held.stone_flags.girdle_frosted;
        app.edge_rounding_radius = held.edge_rounding_radius;
        app.stone_width_mm = held.stone_width_mm;
        // A job view sets the picture's view mode to the job's engine.
        app.solid_view_mode = held.solid_view_mode;
        app.render_body_color_override = held.render_body_color_override;
        app.render_body_color_bands
            .clone_from(&held.render_body_color_bands);
        app.render_body_color_variant
            .clone_from(&held.render_body_color_variant);
    }
}

/// The one rewrite that keeps the normal look in the settings file while a job's view shows.
///
/// It writes the normal lighting and the pinned settings over whatever the controls wrote, see
/// [`crate::settings::SettingsPersister::set_disk_override`]. It owns clones: it runs on the writer's threads.
pub(in crate::gui) fn job_view_pin(normal: &LightingValues, pins: &ViewPins) -> DiskOverride {
    let normal = normal.clone();
    let pins = pins.clone();
    Arc::new(move |file: &mut SettingsFile| {
        write_lighting_into(&normal, &mut file.settings);
        pins.write_into(&mut file.settings);
    })
}

/// Whether a render job's view holds this session.
pub(in crate::gui) fn job_view_held() -> bool {
    SESSION.with(|session| session.job_pins.is_some())
}

/// Starts the hold of a render job's view, or goes on with the one a first Load made.
///
/// Only the first Load remembers anything, so loading a second job's view takes no new snapshot
/// of the normal look. It remembers the normal lighting unless a design's own lighting did
/// already, keeps the pinned settings and installs the one disk pin. Returns `false` when the
/// window is not set up.
pub(in crate::gui) fn hold_for_job_view(ui: &MainWindow) -> bool {
    let Some(handles) = handles() else {
        return false;
    };
    // A look-up on its way may not change the picture any more; it is asked again to describe
    // the row. An HDR decode on its way is void: the job's lighting comes next.
    if let Some((uuid, generation)) = cut_off_lookup() {
        look_up(ui, uuid, generation, LookupUse::Describe);
    }
    if job_view_held() {
        return true;
    }
    if !override_active() {
        let normal = capture_normal(&handles);
        let waits = normal.awaited_map.is_some();
        SESSION.with_mut(|session| session.normal = Some(normal));
        // The map on its way is not for the job's lighting.
        if waits {
            show_map_line(ui, MapLine::Studio);
        }
    }
    let pins = ViewPins::of(&handles.settings_store.snapshot().settings);
    let pin = SESSION.with_mut(|session| {
        session.job_pins = Some(pins.clone());
        session
            .normal
            .as_ref()
            .map(|normal| job_view_pin(&normal.values, &pins))
    });
    handles.settings_store.set_disk_override(pin);
    true
}

/// Shows `values` as the lighting of the job view, in the render context and the controls.
///
/// The settings are never touched. `studio` takes a loaded HDR map away (the job is lit by the
/// studio rig); without it the map in use stays until [`show_job_env_map`] replaces it.
pub(in crate::gui) fn show_job_lighting(ui: &MainWindow, values: &LightingValues, studio: bool) {
    let Some(handles) = handles() else {
        return;
    };
    let rig = rig(values).unwrap_or_default();
    {
        let mut ctx = RenderContext::lock(&handles.render_ctx);
        push_values_to_context(&mut ctx, values, rig);
        if studio {
            ctx.clear_env_map();
        }
        ctx.dirty = true;
    }
    push_values_to_controls(ui, values, rig);
    if studio {
        show_map_line(ui, MapLine::Studio);
    }
}

/// Shows the decoded HDR map of the job view, in the render context and the HDR controls.
pub(in crate::gui) fn show_job_env_map(ui: &MainWindow, map: &Arc<EnvironmentMap>, path: &str) {
    let Some(handles) = handles() else {
        return;
    };
    {
        let mut ctx = RenderContext::lock(&handles.render_ctx);
        ctx.set_env_map(Arc::clone(map), path);
        ctx.dirty = true;
    }
    show_map_line(ui, MapLine::loaded(map, path));
}

/// Ends the hold of a render job's view and puts the normal look back.
///
/// The normal lighting and the pinned settings return in memory, in the render context and in the
/// controls, and the disk pin goes. Does nothing when no job view holds the session. The settings
/// file was never changed, so nothing is written to it that was not there.
pub(in crate::gui) fn release_job_view(ui: &MainWindow) {
    let Some(pins) = SESSION.with_mut(|session| session.job_pins.take()) else {
        return;
    };
    // A look-up on its way may not change the picture any more; it is asked again to describe
    // the row. An HDR decode on its way is void.
    if let Some((uuid, generation)) = cut_off_lookup() {
        look_up(ui, uuid, generation, LookupUse::Describe);
    }
    let normal = SESSION.with_mut(|session| session.normal.take());
    let Some(handles) = handles() else {
        return;
    };
    if let Some(normal) = normal {
        restore_normal(ui, &handles, &normal);
    }
    handles
        .settings_store
        .update(|file| pins.write_into(&mut file.settings));
    // Samples, size, bounces and preset show together.
    crate::gui::startup_settings::push_quality_controls(ui, &pins.held);
    handles.settings_store.set_disk_override(None);
}

/// Shows the open design's saved lighting again, if it has some.
///
/// Called after a job view ends, so a design with its own lighting shows that lighting.
pub(in crate::gui) fn reapply_design_lighting(ui: &MainWindow) {
    if let Some(uuid) = open_design() {
        design_opened(ui, &uuid, true);
    }
}
