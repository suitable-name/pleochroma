//! "Load View": a stored job's camera, lighting, engine, bounces, material and HDR map on the
//! open design's picture, with the banner's way back (`render::job_view`).

use std::rc::Rc;

use pleochroma::render_setup::find_material;
use pleochroma_render_jobs::job_view::subtitle_text;
use pleochroma_web_core::{
    scene::MaterialSpec,
    settings::{RenderSettings, material_options, render_material},
    still_queue::record::{StillMap, StillScene},
};
use slint::ComponentHandle;

use super::{
    Jobs,
    actions::{Target, gone, read_scene, refuse, take_target},
    edit::material_changed,
    push, view,
};
use crate::{
    AppModel, GuideModel, StillJobsModel,
    app::{
        Ctx,
        persist::schedule_save,
        push::{MessageKind, show_message},
        state::WebApp,
    },
    render::job_view::{self, JobView, Shown},
    storage::{LocalFuture, still_jobs},
};

/// What Load View says while a lesson's step keeps file work locked.
const LOCKED: &str = "Load Job View is not available right now. Locked by the guide.";
/// The banner's note for an exposure the control cannot show.
const EXPOSURE_NOTE: &str = "The exposure of this job is outside the range of the Exposure \
                             slider, so the view shows the nearest value.";
/// The banner's note for another value the controls cannot show.
const CLAMPED_NOTE: &str = "A value of this job is outside the range of its control, so the view \
                            shows the nearest value.";

/// Writes the job's values into the settings; `linked` keeps the material with the design,
/// `mapped` says that the job has an HDR map.
fn write_settings(settings: &mut RenderSettings, scene: &StillScene, linked: bool, mapped: bool) {
    let camera = scene.spec.camera;
    settings.camera_yaw = camera.yaw;
    settings.camera_pitch = camera.pitch;
    settings.camera_distance = camera.distance;
    let lighting = scene.spec.lighting;
    lighting.preset().label().clone_into(&mut settings.lighting);
    settings.exposure = lighting.exposure;
    settings.light_yaw_deg = lighting.light_yaw.to_degrees();
    settings.light_pitch_deg = lighting.light_pitch.to_degrees();
    settings.backdrop_index = lighting.backdrop_index;
    settings.head_shadow_deg = lighting.head_shadow_deg;
    settings.surface_glare = lighting.surface_glare;
    settings.hdr_yaw_deg = lighting.hdr_yaw_deg;
    settings.light.hdr_follows_camera = lighting.hdr_follows_camera;
    settings.max_bounces = scene.spec.max_bounces;
    settings.engine = i32::from(scene.engine.engine.index());
    settings.ray_taps = i32::from(scene.engine.ray.aa_taps);
    settings.light.ray_fire = scene.engine.ray.fire;
    settings.link_material = linked;
    if !linked {
        settings.material.clone_from(&scene.spec.material.name);
    }
    settings.light.use_hdr = mapped;
}

/// What a control cannot show is shown as the nearest value, and said.
fn clamp_to_controls(settings: &mut RenderSettings, notes: &mut Vec<String>) {
    let shows = settings.clone().sanitized();
    if shows.exposure.to_bits() != settings.exposure.to_bits() {
        settings.exposure = shows.exposure;
        notes.push(EXPOSURE_NOTE.to_owned());
    }
    if shows.head_shadow_deg.to_bits() != settings.head_shadow_deg.to_bits()
        || shows.max_bounces != settings.max_bounces
    {
        settings.head_shadow_deg = shows.head_shadow_deg;
        settings.max_bounces = shows.max_bounces;
        notes.push(CLAMPED_NOTE.to_owned());
    }
}

/// A linked material without a host in the frozen scene can only be restored as a typed index.
pub(super) fn linked_material_without_catalog_host(material: &MaterialSpec) -> bool {
    material.linked_design.is_some()
        && find_material(&material.custom_materials, &material.name).is_none()
}

fn material_link(app: &WebApp, material: &MaterialSpec) -> Result<bool, String> {
    let Some(frozen) = &material.linked_design else {
        return Ok(false);
    };
    let design = app.design.as_ref().map(|design| &design.session.design);
    // Resolve the design even when the cutter's own view is currently unlinked.
    let settings = RenderSettings {
        link_material: true,
        ..RenderSettings::default()
    };
    let current = render_material(&settings, design, &app.custom_materials).ok();

    if linked_material_without_catalog_host(material) {
        let matches_typed_design = frozen.refractive_index_override.is_some_and(|index| {
            current.as_ref().is_some_and(|resolved| {
                resolved.typed_index.map(f64::to_bits) == Some(index.to_bits())
                    && resolved.name == material.name
                    && resolved.linked_design.as_ref() == Some(frozen)
            })
        });
        if matches_typed_design {
            return Ok(true);
        }
        return Err(format!(
            "the typed material '{}' of this job differs from the open design or cannot be restored",
            material.name,
        ));
    }
    // Older captures could freeze a catalogue alias under a typed material's display name.
    // With a catalogue host on the job and a typed source on the design, that alias cannot
    // restore the design's typed optics.
    if frozen.refractive_index_override.is_some()
        && current.is_some_and(|resolved| {
            resolved.typed_index.is_some() && resolved.name.eq_ignore_ascii_case(&material.name)
        })
    {
        return Err(format!(
            "the material '{}' of this job is ambiguous for the open typed design",
            material.name,
        ));
    }
    Ok(design.and_then(|design| design.material.name.as_ref()) == Some(&material.name))
}

/// Puts the saved camera, lighting, material, engine and HDR map on the view. Everything the
/// job names is checked first, so a view is loaded whole or not at all.
fn apply_view(
    ctx: &Ctx,
    id: i64,
    scene: &StillScene,
    map: Option<(StillMap, Vec<u8>)>,
) -> Result<(), String> {
    let upload = map
        .map(|(named, bytes)| crate::io::hdr::accept_hdr(&named.name, bytes))
        .transpose()?;
    let material = &scene.spec.material;
    let (linked, changed) = {
        let app = ctx.state.borrow();
        let linked = material_link(&app, material)?;
        if !linked && !material_options(&app.custom_materials).contains(&material.name) {
            return Err(format!(
                "the material '{}' of this job is not in this browser",
                material.name
            ));
        }
        (linked, material_changed(&app, scene))
    };
    let mut notes = Vec::new();
    if changed {
        notes.push(format!(
            "The material '{}' has changed since this job was added.",
            material.name
        ));
    }
    let voided = crate::render::design_lighting::hold_for_job_view();
    {
        let mut app = ctx.state.borrow_mut();
        let shown = Shown {
            id,
            subtitle: subtitle_text(&scene.design_title, &material.name, false),
        };
        JobView::show(&mut app, shown, voided);
        let camera = scene.spec.camera;
        app.view.yaw = camera.yaw;
        app.view.pitch = camera.pitch;
        app.view.distance = camera.distance;
        write_settings(&mut app.settings, scene, linked, upload.is_some());
        clamp_to_controls(&mut app.settings, &mut notes);
        if let Some(upload) = upload {
            JobView::put_map(&mut app, Some(upload));
        }
        if let Some(view) = app.job_view.as_mut() {
            view.notes = notes;
        }
    }
    job_view::push_look(ctx);
    schedule_save(ctx);
    Ok(())
}

/// Shows the Render picture, where the job's view appears, with the list closed.
fn show_picture(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let window = ui.global::<StillJobsModel>();
    window.set_menu_mode(0);
    window.set_open(false);
    let app = ui.global::<AppModel>();
    if app.get_view_tab() != 0 {
        app.set_view_tab(0);
        app.invoke_view_tab_changed(0);
    }
}

fn load(ctx: Ctx, jobs: Jobs, target: Target, epoch: u64) -> LocalFuture<'static, ()> {
    Box::pin(async move {
        if gone(&ctx, &jobs, target.id) {
            return;
        }
        let loaded = async {
            let scene = read_scene(target.id).await?;
            let map = match &scene.map {
                Some(named) => {
                    let bytes = still_jobs::read_map(named.sha256.clone()).await?;
                    scene.validate(bytes.as_deref())?;
                    bytes.map(|bytes| (named.clone(), bytes))
                }
                None => None,
            };
            Ok::<_, String>((scene, map))
        }
        .await;
        // The job may have left the list while it was read.
        if gone(&ctx, &jobs, target.id) {
            return;
        }
        let outcome = loaded.and_then(|(scene, map)| {
            if ctx.state.borrow().design_epoch == epoch {
                apply_view(&ctx, target.id, &scene, map)
            } else {
                Err("the design changed; try again".to_owned())
            }
        });
        match outcome {
            Ok(()) => {
                show_picture(&ctx);
                view::publish(&ctx, &jobs);
            }
            Err(reason) => refuse(&ctx, "load the view", &reason),
        }
    })
}

/// "Load View" of the menu's job.
pub(super) fn open(ctx: &Ctx, jobs: &Jobs) {
    let Some(target) = take_target(ctx, jobs) else {
        return;
    };
    // The browser lays a job's view on the open design's picture: without a design there is
    // nothing to show it on, and opening one would end it unseen. (The desktop draws the
    // job's own stone and needs none.)
    if ctx.state.borrow().design.is_none() {
        refuse(ctx, "load the view", "open or create a design first");
        return;
    }
    let allowed = ctx
        .ui
        .upgrade()
        .is_some_and(|ui| ui.global::<GuideModel>().invoke_allows_file_ops());
    if !allowed {
        show_message(ctx, MessageKind::Info, LOCKED);
        return;
    }
    let epoch = ctx.state.borrow().design_epoch;
    push(jobs, load(ctx.clone(), Rc::clone(jobs), target, epoch));
}
