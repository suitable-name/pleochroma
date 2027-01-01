//! A render job's view in the live picture: what it replaced, and how it ends.
//!
//! Load View (`render::jobs`) puts a job's camera, lighting, engine, bounces, material and HDR
//! map on the open design's picture. [`JobView`], held in [`WebApp::job_view`], remembers what the
//! person had before the first Load; a second Load replaces the first and keeps that memory.
//!
//! Nothing of the view is stored: `app::persist` writes [`JobView::own_settings`], the live
//! settings with the remembered values in place of the job's.
//!
//! [`end`] puts everything back. It does nothing when no job view shows, so the callers call it
//! unconditionally.

use pleochroma_render_jobs::job_view::EndReason;
use pleochroma_web_core::settings::RenderSettings;
use slint::ComponentHandle;

use crate::{
    JobViewModel,
    app::{
        Ctx,
        persist::schedule_save,
        push::push_settings,
        state::{HdrUpload, WebApp},
    },
};

/// The job view that shows.
pub struct JobView {
    /// The job.
    pub id: i64,
    /// The banner's line about the design and the material.
    pub subtitle: String,
    /// The banner's notes.
    pub notes: Vec<String>,
    /// The design the view was loaded over, and its state then: an edit ends the view.
    design_epoch: u64,
    generation: Option<u64>,
    /// Whether a saved lighting on its way for the design was dropped by the first Load.
    voided_lookup: bool,
    own: Own,
}

/// The person's own look, as the first Load found it.
struct Own {
    yaw: f32,
    pitch: f32,
    distance: f32,
    settings: RenderSettings,
    /// Where the person's HDR map is.
    hdr: OwnMap,
}

/// Where the person's own HDR map is while a job view shows.
enum OwnMap {
    /// Nothing has changed the map: the live one is still the person's.
    InPlace,
    /// The map was changed, and the person had none: none comes back.
    HadNone,
    /// The map was changed, and this one of the person's comes back.
    SetAside(HdrUpload),
}

/// What a Load puts on screen, for [`JobView::show`].
pub struct Shown {
    /// The job.
    pub id: i64,
    /// The banner's line about the design and the material.
    pub subtitle: String,
}

/// Writes every value a job view changes from `own` into `into`.
fn put_back(own: &RenderSettings, into: &mut RenderSettings) {
    into.camera_yaw = own.camera_yaw;
    into.camera_pitch = own.camera_pitch;
    into.camera_distance = own.camera_distance;
    into.lighting.clone_from(&own.lighting);
    into.exposure = own.exposure;
    into.light_yaw_deg = own.light_yaw_deg;
    into.light_pitch_deg = own.light_pitch_deg;
    into.backdrop_index = own.backdrop_index;
    into.head_shadow_deg = own.head_shadow_deg;
    into.surface_glare = own.surface_glare;
    into.hdr_yaw_deg = own.hdr_yaw_deg;
    into.max_bounces = own.max_bounces;
    into.engine = own.engine;
    into.ray_taps = own.ray_taps;
    into.link_material = own.link_material;
    into.material.clone_from(&own.material);
    into.light = own.light;
}

impl JobView {
    /// The view of `shown`, over `app` as it is before the job's values are written: the first
    /// Load remembers it, a later one keeps what the first remembered.
    pub fn show(app: &mut WebApp, shown: Shown, voided_lookup: bool) {
        let earlier = app.job_view.take();
        let voided_lookup =
            voided_lookup || earlier.as_ref().is_some_and(|view| view.voided_lookup);
        let own = earlier.map_or_else(
            || Own {
                yaw: app.view.yaw,
                pitch: app.view.pitch,
                distance: app.view.distance,
                settings: app.settings.clone(),
                hdr: OwnMap::InPlace,
            },
            |view| view.own,
        );
        app.job_view = Some(Self {
            id: shown.id,
            subtitle: shown.subtitle,
            notes: Vec::new(),
            design_epoch: app.design_epoch,
            generation: app.generation(),
            voided_lookup,
            own,
        });
    }

    /// Installs or removes the loaded HDR map. Every writer of `WebApp::hdr` goes through
    /// this: while a job's view shows, the person's own map is kept before the first change,
    /// so a map of the job, or one chosen during the view, goes with the view.
    pub fn put_map(app: &mut WebApp, upload: Option<HdrUpload>) {
        let old = std::mem::replace(&mut app.hdr, upload);
        if let Some(view) = app.job_view.as_mut()
            && matches!(view.own.hdr, OwnMap::InPlace)
        {
            view.own.hdr = old.map_or(OwnMap::HadNone, OwnMap::SetAside);
        }
    }

    /// `live` with the person's own values in place of the job's.
    #[must_use]
    pub fn own_settings(&self, live: &RenderSettings) -> RenderSettings {
        let mut settings = live.clone();
        put_back(&self.own.settings, &mut settings);
        settings
    }

    fn restore(self, app: &mut WebApp) {
        app.view.yaw = self.own.yaw;
        app.view.pitch = self.own.pitch;
        app.view.distance = self.own.distance;
        put_back(&self.own.settings, &mut app.settings);
        match self.own.hdr {
            OwnMap::InPlace => {}
            OwnMap::HadNone => app.hdr = None,
            OwnMap::SetAside(hdr) => app.hdr = Some(hdr),
        }
    }
}

/// Copies the restored or the job's values to the controls and the overlays.
pub fn push_look(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    {
        let app = ctx.state.borrow();
        push_settings(&ui, &app);
        super::panel::push_panel(&ui, &app);
    }
    crate::views::surface_overlay::refresh(&ui, ctx);
    crate::views::axis_overlay::refresh(ctx);
}

/// Ends the job view: the person's own look comes back whole, and the banner goes. Does
/// nothing when no job view shows.
///
/// After Back to My View, an edit of the design and a deleted job the open design's saved
/// lighting shows again (`EndReason::shows_design_lighting_again`). Returns whether a view
/// ended.
pub fn end(ctx: &Ctx, reason: EndReason) -> bool {
    let view = {
        let mut app = ctx.state.borrow_mut();
        let view = app.job_view.take();
        view.map(|view| {
            let voided = view.voided_lookup;
            view.restore(&mut app);
            voided
        })
    };
    let Some(voided) = view else {
        return false;
    };
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<JobViewModel>().set_job_id(-1);
    }
    push_look(ctx);
    schedule_save(ctx);
    if reason.shows_design_lighting_again() {
        super::design_lighting::design_opened(ctx);
    } else if voided && reason == EndReason::LightingChosen {
        super::design_lighting::reread_panel(ctx);
    }
    true
}

/// Ends the job view when the design it was loaded over has been edited since. Called for every
/// change (`app::persist::schedule_save`); a design that was replaced ends it on its own way
/// (`design_lighting::design_opened`).
pub fn follow_design(ctx: &Ctx) {
    let edited = ctx.state.try_borrow().is_ok_and(|app| {
        app.job_view.as_ref().is_some_and(|view| {
            view.design_epoch == app.design_epoch && view.generation != app.generation()
        })
    });
    if edited {
        end(ctx, EndReason::EditorEdit);
    }
}
