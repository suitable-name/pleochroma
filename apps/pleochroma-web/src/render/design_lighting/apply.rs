//! Putting a lighting on screen.
//!
//! The map the lighting names is fetched and checked first, with the live view untouched; then
//! the settings, the map, the remembered normal lighting and the group change in one step, and
//! only while nothing newer was asked for.

use super::{
    Asked, SESSION, is_current, push_lighting, refresh, show_note, update_panel, uploaded_hdr_sha,
};
use crate::{
    app::{
        Ctx,
        diagnostics::console_warn,
        push::{MessageKind, show_message},
        state::HdrUpload,
    },
    editor::guide,
    render::job_view::{self, JobView},
    storage::{LocalFuture, library},
};
use pleochroma_editor::guide::viewing_events;
use pleochroma_render_jobs::job_view::EndReason;
use pleochroma_vault::model::design_lighting::{
    BROWSER_HDR_PREFIX, LightingValues, Lookup, Note, Plan, decide,
};
use pleochroma_web_core::{
    design_lighting::{apply_to_settings, values_from_settings},
    settings::RenderSettings,
    storage_keys::sha256_hex,
};

/// What the HDR map a lighting names brings.
enum StagedMap {
    /// The lighting names no map, or the loaded one is it: the upload stays.
    Unchanged,
    /// The map, fetched and checked.
    Load(HdrUpload),
    /// The map cannot be shown; the note says why.
    Missing(String),
}

/// A map prepared for the lighting whose map path is `path`.
struct Staged {
    path: Option<String>,
    map: StagedMap,
}

impl Staged {
    /// Whether this still serves `values`: the map may have been replaced while it was
    /// prepared.
    fn fits(&self, ctx: &Ctx, values: &LightingValues) -> bool {
        self.path == values.env_map_path
            && (!matches!(self.map, StagedMap::Unchanged)
                || needed_hash(values).is_none_or(|hash| is_loaded(ctx, &hash)))
    }
}

/// What a lighting that was asked for came to.
struct Landed {
    /// The note for a map that cannot be shown.
    missing: Option<String>,
}

/// The hash of the browser HDR map `values` name.
fn needed_hash(values: &LightingValues) -> Option<String> {
    apply_to_settings(values, &mut RenderSettings::default())
}

/// Whether the uploaded map is the one with `hash`.
fn is_loaded(ctx: &Ctx, hash: &str) -> bool {
    uploaded_hdr_sha(&ctx.state.borrow()).is_some_and(|loaded| loaded == hash)
}

/// The note for a design's saved lighting whose HDR map cannot be shown: the lighting rig is
/// still applied, without the map.
fn missing_hdr_note(reason: &str) -> String {
    format!(
        "This design's saved lighting uses an HDR map that could not be loaded \
         ({reason}). The lighting rig is kept without the map."
    )
}

/// The bytes of the map with `hash`: those kept in the page, else the library's side store.
/// `Err` says why it cannot be shown, also when the stored bytes are another map's.
fn fetch_map(hash: &str) -> LocalFuture<'_, Result<Vec<u8>, String>> {
    Box::pin(async move {
        let kept = SESSION.with_borrow(|session| {
            session
                .kept_map
                .as_ref()
                .filter(|(sha, _)| sha == hash)
                .map(|(_, bytes)| bytes.clone())
        });
        if let Some(bytes) = kept {
            return Ok(bytes);
        }
        match library::lighting_hdr(hash).await {
            Ok(Some(bytes)) if sha256_hex(&bytes) == hash => Ok(bytes),
            Ok(Some(_)) => Err(format!(
                "the map stored as {BROWSER_HDR_PREFIX}{hash} is a different one"
            )),
            Ok(None) => Err(format!(
                "the map {BROWSER_HDR_PREFIX}{hash} is missing from this browser"
            )),
            Err(error) => Err(error.user_text()),
        }
    })
}

/// Prepares the map `values` name without touching the live view.
fn stage<'a>(ctx: &'a Ctx, values: &'a LightingValues) -> LocalFuture<'a, Staged> {
    Box::pin(async move {
        let path = values.env_map_path.clone();
        let map = match needed_hash(values) {
            Some(hash) if !is_loaded(ctx, &hash) => {
                let name = format!("{BROWSER_HDR_PREFIX}{hash}");
                let upload = fetch_map(&hash)
                    .await
                    .and_then(|bytes| crate::io::hdr::accept_hdr(&name, bytes));
                match upload {
                    Ok(upload) => StagedMap::Load(upload),
                    Err(reason) => StagedMap::Missing(reason),
                }
            }
            _ => StagedMap::Unchanged,
        };
        Staged { path, map }
    })
}

/// Writes `values` and their map into the live view. A map the user picked since the opening
/// or the forget began stays. Returns the missing-map note.
fn show(ctx: &Ctx, values: &LightingValues, map: StagedMap) -> Option<String> {
    let picked = SESSION.with_borrow(|session| session.order.keeps_picked_map());
    let mut app = ctx.state.borrow_mut();
    let use_hdr = app.settings.light.use_hdr;
    let _ = apply_to_settings(values, &mut app.settings);
    if picked {
        app.settings.light.use_hdr = use_hdr;
        return None;
    }
    match map {
        StagedMap::Unchanged => None,
        StagedMap::Load(upload) => {
            crate::render::live::quiet_next_map(&upload.bytes);
            JobView::put_map(&mut app, Some(upload));
            None
        }
        StagedMap::Missing(reason) => {
            app.settings.light.use_hdr = false;
            JobView::put_map(&mut app, None);
            Some(missing_hdr_note(&reason))
        }
    }
}

/// Remembers the live lighting as the normal one, unless a design's own lighting already
/// shows, and keeps its HDR map once per hash in the library's side store.
fn remember_normal(ctx: &Ctx) {
    if SESSION.with_borrow(|session| session.normal.is_some()) {
        return;
    }
    let (normal, map) = {
        let app = ctx.state.borrow();
        let hdr_sha = uploaded_hdr_sha(&app);
        let normal = values_from_settings(&app.settings, hdr_sha.as_deref());
        let map = if normal.env_map_path.is_some() {
            hdr_sha.zip(app.hdr.as_ref().map(|upload| upload.bytes.clone()))
        } else {
            None
        };
        (normal, map)
    };
    SESSION.with_borrow_mut(|session| session.normal = Some(normal));
    let Some((sha, bytes)) = map else {
        return;
    };
    crate::platform::spawn_local(async move {
        if let Err(error) = library::set_lighting_hdr(&sha, &bytes).await {
            console_warn(&format!(
                "could not keep the normal lighting's HDR map: {}",
                error.user_text()
            ));
            // The page holds it, so that leaving the design's lighting still finds it.
            SESSION.with_borrow_mut(|session| session.kept_map = Some((sha, bytes)));
        }
    });
}

/// Shows `saved`, the design's own lighting, or else puts the normal lighting back. A rig
/// picked from the list since `asked` replaces the saved lighting. `None` when something newer
/// was asked for meanwhile; then nothing has changed.
fn land<'a>(
    ctx: &'a Ctx,
    saved: Option<&'a LightingValues>,
    asked: Asked,
) -> LocalFuture<'a, Option<Landed>> {
    Box::pin(async move {
        let mut staged: Option<Staged> = None;
        loop {
            let (own, normal) = SESSION.with_borrow(|session| {
                let own = saved.filter(|_| session.rig_choices == asked.rig_choices);
                (own.is_some(), own.or(session.normal.as_ref()).cloned())
            });
            let Some(values) = normal else {
                SESSION.with_borrow_mut(|session| session.pending = None);
                return Some(Landed { missing: None });
            };
            if let Some(ready) = staged.take().filter(|ready| ready.fits(ctx, &values)) {
                if own {
                    remember_normal(ctx);
                }
                let missing = show(ctx, &values, ready.map);
                SESSION.with_borrow_mut(|session| {
                    if !own {
                        session.normal = None;
                    }
                    session.pending = None;
                });
                return Some(Landed { missing });
            }
            staged = Some(stage(ctx, &values).await);
            if !is_current(asked) {
                return None;
            }
        }
    })
}

/// The second half of a design opening: does what `lookup` asks for and announces it.
pub(super) fn finish_open<'a>(
    ctx: &'a Ctx,
    design_id: &'a str,
    lookup: &'a Lookup,
    asked: Asked,
) -> LocalFuture<'a, ()> {
    Box::pin(async move {
        if !is_current(asked) {
            return;
        }
        let showing_own = SESSION.with_borrow(|session| session.normal.is_some());
        let decision = decide(lookup, showing_own);
        let saved = match &decision.plan {
            Plan::Apply(values) => Some(values),
            Plan::Keep | Plan::Restore => None,
        };
        let Some(landed) = land(ctx, saved, asked).await else {
            return;
        };
        update_panel(design_id, lookup);
        push_lighting(ctx);
        refresh(ctx);
        let overruled = SESSION.with_borrow(|session| session.rig_choices != asked.rig_choices);
        if let Some(note) = &decision.note
            && !(overruled && *note == Note::UsingSaved)
        {
            show_note(ctx, note, design_id);
        }
        if let Some(text) = landed.missing {
            show_message(ctx, MessageKind::Warning, &text);
        }
        crate::render::request_sync(ctx);
    })
}

/// The second half of "Forget for This Design", once the row is deleted: brings the normal
/// lighting back.
pub(super) fn finish_forget(ctx: &Ctx, asked: Asked) -> LocalFuture<'_, ()> {
    Box::pin(async move {
        if !is_current(asked) {
            return;
        }
        // A chosen lighting ends a job's view; the normal lighting then lands on the
        // person's own look.
        job_view::end(ctx, EndReason::LightingChosen);
        let Some(landed) = land(ctx, None, asked).await else {
            return;
        };
        // The open design has not changed: another opening would have voided `asked`.
        update_panel("", &Lookup::NoRow);
        push_lighting(ctx);
        show_message(
            ctx,
            MessageKind::Info,
            "This design now uses your normal lighting.",
        );
        if let Some(text) = landed.missing {
            show_message(ctx, MessageKind::Warning, &text);
        }
        guide::raise(ctx, viewing_events::DESIGN_LIGHTING_FORGOTTEN);
        refresh(ctx);
        crate::render::request_sync(ctx);
    })
}
