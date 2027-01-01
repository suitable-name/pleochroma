//! The kept runs: the key a run is filed under, the lookup before a run starts and when the view
//! opens, and the one way a finished or kept run comes on screen.

use super::{end_preview, start_pictures};
use super::super::{
    deps, note_stone, page,
    state::{DetailCache, Level, Origin, PendingRun, RunCache, StoredRun, with_panel},
    view::read_form,
};
use crate::{
    MainWindow, PathsModel,
    gui::{
        batch::pattern_score::RemoteScorer, messages::MessageKind, show_toast,
        tutorial_events::raise,
    },
    settings::SettingsPersister,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Design,
    explore::{ExploreConfig, ExploreOptions, ScoredOn, run_cache_key_on},
};
use pleochroma_editor::{
    explore_view::{ancestry_key, form_from_values, text::RUN_KEPT_TEXT},
    guide::solving_events::PATHS_FINISHED,
    material_lookup::design_stone_material,
};
use slint::ComponentHandle;
use std::sync::Arc;

/// Shows the stored run of the open design and form, when one is kept and nothing shows. A form
/// that cannot be read has no kept run, and nothing is said about it.
pub(super) fn restore_from_cache(ui: &MainWindow) {
    if with_panel(|panel| !panel.levels.is_empty() || panel.busy()) {
        return;
    }
    let Some(deps) = deps() else {
        return;
    };
    let Ok(form) = form_from_values(&read_form(&ui.global::<PathsModel>())) else {
        return;
    };
    let Some((design, _)) = deps.open_design() else {
        return;
    };
    let Some(origin) = deps.origin() else {
        return;
    };
    let custom = deps.custom_materials();
    // The material as the design names it (not sized): a design whose material cannot be resolved
    // has no stored run.
    let Ok(stone_material) = design_stone_material(&design, &custom) else {
        return;
    };
    let gem = stone_material.rendered(0.0);
    let gravity = deps.gravity_of(&design);
    let places = scoring_places(remote_scorer().as_deref());
    let request = FreshRequest {
        design: &design,
        gem: &gem,
        gravity,
        config: form.config(),
        options: form.options(),
    };
    let Some(run) = with_panel(|panel| kept_fresh_run(&panel.cache, &request, &places)) else {
        return;
    };
    show_run(ui, &run, "", origin, true);
}

/// The places a kept run may have been scored at, in the order they are asked: the render
/// server's key first, then this computer's, because a run that fell back to this computer was
/// stored under the place that really scored it.
fn scoring_places(remote: Option<&RemoteScorer>) -> Vec<ScoredOn> {
    let mut places = Vec::new();
    if let Some(remote) = remote {
        places.push(ScoredOn::Worker(remote.server_name().to_owned()));
    }
    places.push(ScoredOn::ThisComputer);
    places
}

/// The kept result of the request `pending`, looked up for each of `places` in order.
#[must_use]
pub(in super::super) fn kept_run(
    cache: &RunCache,
    pending: &PendingRun,
    places: &[ScoredOn],
) -> Option<Arc<StoredRun>> {
    places
        .iter()
        .find_map(|place| cache.get(filed_key(pending, place)))
}

/// Shows the kept run of the request `pending` in place of computing it again. `false` when none
/// is kept. A kept run is complete and of the open design, so the lesson hears of it.
pub(super) fn show_kept(
    ui: &MainWindow,
    pending: &PendingRun,
    remote: Option<&RemoteScorer>,
) -> bool {
    let places = scoring_places(remote);
    let Some(run) = with_panel(|panel| kept_run(&panel.cache, pending, &places)) else {
        return false;
    };
    // As a run that starts does: the cards come in front, with no page and no old problem.
    page::back_to_paths(ui);
    with_panel(|panel| {
        panel.detail_open = false;
        panel.status = None;
    });
    ui.global::<PathsModel>().set_gallery_open(true);
    show_run(
        ui,
        &run,
        &pending.from_title,
        pending.origin.clone(),
        pending.first_level,
    );
    show_toast(ui, RUN_KEPT_TEXT, MessageKind::Info);
    raise(ui, PATHS_FINISHED);
    true
}

/// Puts a finished or kept run on screen as the level `from` names ("" for the first).
pub(super) fn show_run(
    ui: &MainWindow,
    run: &Arc<StoredRun>,
    from: &str,
    origin: Origin,
    first_level: bool,
) {
    end_preview(ui);
    with_panel(|panel| {
        let level = Level::new(Arc::clone(run), from, origin);
        if first_level {
            panel.levels = vec![level];
        } else {
            panel.levels.push(level);
        }
        panel.detail = DetailCache::default();
    });
    if let Some(deps) = deps() {
        note_stone(&deps);
    }
    start_pictures(ui);
    page::cards_changed(ui, true);
}

/// A run from a design as the form asks for it now, to look up its kept result.
pub(in super::super) struct FreshRequest<'a> {
    /// The open design.
    pub design: &'a Design,
    /// The design's material.
    pub gem: &'a GemMaterial,
    /// The specific gravity it weighs at.
    pub gravity: Option<f64>,
    /// The request.
    pub config: ExploreConfig,
    /// What may change.
    pub options: ExploreOptions,
}

/// The kept result of the fresh run `request`, looked up for each place it may have been scored
/// at, in order. An Explore Further is filed under another key ([`filed_key`]) and is not one.
pub(in super::super) fn kept_fresh_run(
    cache: &RunCache,
    request: &FreshRequest<'_>,
    places: &[ScoredOn],
) -> Option<Arc<StoredRun>> {
    places.iter().find_map(|place| {
        cache.get(run_cache_key_on(
            request.design,
            request.gem,
            request.gravity,
            &request.config,
            &request.options,
            place,
        ))
    })
}

/// The key a finished run scored at `scored_on` is filed under: that of its design, material,
/// request and options, and for an Explore Further also the history of its path.
pub(in super::super) fn filed_key(pending: &PendingRun, scored_on: &ScoredOn) -> u64 {
    let fresh = run_cache_key_on(
        &pending.design,
        &pending.gem,
        pending.specific_gravity,
        &pending.config,
        &pending.options,
        scored_on,
    );
    ancestry_key(fresh, pending.further_from.as_deref())
}

/// The render server as the final scorer, when one is set.
pub(super) fn remote_scorer() -> Option<Arc<RemoteScorer>> {
    let persister = SettingsPersister::installed_for_this_thread()?;
    let settings = persister.snapshot().settings;
    RemoteScorer::from_endpoint(settings.remote.as_ref()).map(Arc::new)
}
