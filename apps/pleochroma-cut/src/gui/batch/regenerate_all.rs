//! The Library menu's whole-catalogue actions: regenerate every design's preview
//! images, every design's tilt curves, or both.
//!
//! Each one opens the same confirm step (`preview_batch_dialog.slint`/
//! `tilt_batch_dialog.slint`) every other trigger of those batches uses, worded for
//! regeneration ([`offer_preview_regeneration`]/[`offer_tilt_regeneration`]), so this
//! adds no second copy of either batch.
//!
//! An offer is made for a scope ([`OfferScope`]): the whole library or an exact set of designs.
//! The question opens at once; the thread that counts the missing designs also lists the
//! scope ([`count_scope`]), so no menu command reads the library.
//!
//! A regeneration step asks which designs: "Missing or outdated only" (the default; the
//! same vault scan the startup offer and the filter panel's "Compute missing tilt
//! curves" run, counted off the UI thread and narrowed to the offered set by
//! [`missing_among`]) or "All designs". [`chosen_ids`] picks the set the batch starts.
//!
//! "Both" runs them one after the other rather than together: the two confirm steps
//! would otherwise sit on top of each other. It offers the previews first and holds only that
//! the tilt half follows (`BatchModel.pending_tilt`); [`preview_dialog_closed`] (called when
//! the preview dialog closes, after a finished batch or a declined offer) then offers the tilt
//! curves for the library as it is then. That also holds after a CANCELLED preview batch: Close
//! on its "(cancelled)" summary still leads to the tilt offer. If a batch is running by then
//! (a tilt batch started from a card menu meanwhile) the offer is skipped with a toast, so it
//! cannot flip the running dialog back to its confirm view. Another Library regeneration that
//! opens its question drops a held tilt offer.

use crate::{
    BatchModel, LibraryBatchModel, LibraryModel, MainWindow, RiBatchModel,
    bridge::library::source::LibrarySource,
    gui::{
        batch::{designs_text, frosting_scan::Unread, preview, tilt},
        long_jobs,
        messages::MessageKind,
        show_toast,
    },
    settings::SettingsPersister,
};
use pleochroma_editor::long_jobs::LongJob;
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex, PoisonError},
};

/// What the count of a regeneration needs. Held by the callbacks that offer one.
#[derive(Clone)]
pub struct OfferEnv {
    /// The library the count reads.
    pub db: Arc<Mutex<Database>>,
    /// The settings whose preview size and samples decide which previews are outdated.
    pub settings: Arc<SettingsPersister>,
}

/// What a question says when the library holds no design.
pub(in crate::gui) const NO_DESIGNS: &str = "The library has no designs yet.";

/// What a regeneration is offered for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OfferScope {
    /// Every design of the library, listed by the counting thread.
    Library,
    /// Exactly these designs.
    Designs(Vec<i64>),
}

impl OfferScope {
    /// The designs known before the count; none for the whole library.
    #[must_use]
    pub const fn known_ids(&self) -> &[i64] {
        match self {
            Self::Library => &[],
            Self::Designs(ids) => ids.as_slice(),
        }
    }

    /// How many designs are known before the count; `None` for the whole library.
    #[must_use]
    pub const fn known_count(&self) -> Option<usize> {
        match self {
            Self::Library => None,
            Self::Designs(ids) => Some(ids.len()),
        }
    }
}

/// What the counting thread found: the designs of the scope, and those of them that are
/// missing or outdated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counted {
    /// Every design of the scope.
    pub all: Vec<i64>,
    /// Those of `all` that are missing or outdated, in the order of `all`.
    pub missing: Vec<i64>,
}

/// Lists `scope` and runs `scan`, both in one read snapshot.
///
/// # Errors
///
/// What could not be read: the snapshot, the list of designs or the scan.
pub fn count_scope(
    db: &Database,
    scope: &OfferScope,
    scan: impl FnOnce(&Database) -> Result<Vec<i64>, Unread>,
) -> Result<Counted, Unread> {
    db.in_read_snapshot(|db| {
        let all = match scope {
            OfferScope::Library => db.all_entry_ids().map_err(|error| {
                Unread::of(&format!("the designs could not be listed: {error:#}"))
            })?,
            OfferScope::Designs(ids) => ids.clone(),
        };
        let missing = missing_among(&all, &scan(db)?);
        Ok(Counted { all, missing })
    })
    .unwrap_or_else(|error| {
        Err(Unread::of(&format!(
            "the library could not be read: {error:#}"
        )))
    })
}

/// Which regeneration confirm step a scope scan belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui) enum ScopeKind {
    Preview,
    Tilt,
}

impl ScopeKind {
    /// The long job of this batch.
    const fn job(self) -> LongJob {
        match self {
            Self::Preview => LongJob::PreviewBatch,
            Self::Tilt => LongJob::TiltBatch,
        }
    }
}

/// Row ids as the decimal texts the window's `BatchModel` keeps them as: a Slint `int` cannot
/// hold a row id above `i32::MAX`. They live in the window's own `BatchModel` global, so two
/// windows never share or overwrite each other's offer.
pub(in crate::gui) fn ids_as_texts(ids: &[i64]) -> Vec<SharedString> {
    ids.iter().map(|id| id.to_string().into()).collect()
}

/// The ids [`ids_as_texts`] wrote, in order.
pub(in crate::gui) fn texts_as_ids(texts: &[SharedString]) -> Vec<i64> {
    texts.iter().filter_map(|text| text.parse().ok()).collect()
}

fn text_model(ids: &[i64]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(ids_as_texts(ids)))
}

fn model_texts(model: &ModelRc<SharedString>) -> Vec<SharedString> {
    model.iter().collect()
}

/// A confirm step of `kind` opened for exactly `all`; its missing subset is not known yet.
pub(in crate::gui) fn set_offered_ids(ui: &MainWindow, kind: ScopeKind, all: &[i64]) {
    let model = ui.global::<BatchModel>();
    match kind {
        ScopeKind::Preview => {
            model.set_preview_offer_exact_ids(text_model(all));
            model.set_preview_offer_exact_missing_ids(ModelRc::default());
        }
        ScopeKind::Tilt => {
            model.set_tilt_offer_exact_ids(text_model(all));
            model.set_tilt_offer_exact_missing_ids(ModelRc::default());
        }
    }
}

/// The "missing or outdated" subset of the open confirm step of `kind`.
pub(in crate::gui) fn set_offered_missing(ui: &MainWindow, kind: ScopeKind, missing: &[i64]) {
    let model = ui.global::<BatchModel>();
    match kind {
        ScopeKind::Preview => model.set_preview_offer_exact_missing_ids(text_model(missing)),
        ScopeKind::Tilt => model.set_tilt_offer_exact_missing_ids(text_model(missing)),
    }
}

/// The designs and the missing subset of the open confirm step of `kind`, as they were offered.
pub(in crate::gui) fn offered_ids(ui: &MainWindow, kind: ScopeKind) -> (Vec<i64>, Vec<i64>) {
    let model = ui.global::<BatchModel>();
    let (all, missing) = match kind {
        ScopeKind::Preview => (
            model.get_preview_offer_exact_ids(),
            model.get_preview_offer_exact_missing_ids(),
        ),
        ScopeKind::Tilt => (
            model.get_tilt_offer_exact_ids(),
            model.get_tilt_offer_exact_missing_ids(),
        ),
    };
    (
        texts_as_ids(&model_texts(&all)),
        texts_as_ids(&model_texts(&missing)),
    )
}

/// The ids a confirm step starts, from the exact texts it was offered: the one selection
/// both the preview and the tilt confirm step make.
pub(in crate::gui) fn ids_to_start(
    regenerate: bool,
    missing_only: bool,
    all: &[SharedString],
    missing: &[SharedString],
) -> Vec<i64> {
    chosen_ids(
        regenerate,
        missing_only,
        texts_as_ids(all),
        texts_as_ids(missing),
    )
}

/// The ids the open confirm step of `kind` starts: its offer texts and its two pills through
/// [`ids_to_start`].
pub(in crate::gui) fn confirmed_ids(ui: &MainWindow, kind: ScopeKind) -> Vec<i64> {
    let model = ui.global::<BatchModel>();
    match kind {
        ScopeKind::Preview => ids_to_start(
            model.get_preview_offer_regenerate(),
            model.get_preview_offer_missing_only(),
            &model_texts(&model.get_preview_offer_exact_ids()),
            &model_texts(&model.get_preview_offer_exact_missing_ids()),
        ),
        ScopeKind::Tilt => ids_to_start(
            model.get_tilt_offer_regenerate(),
            model.get_tilt_offer_missing_only(),
            &model_texts(&model.get_tilt_offer_exact_ids()),
            &model_texts(&model.get_tilt_offer_exact_missing_ids()),
        ),
    }
}

/// What a failed library scan does to the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui) enum ScanErrorAction {
    /// The confirm step that asked is waiting for the count: it leaves the confirm view and
    /// shows the error as the dialog's summary.
    ShowInDialog,
    /// No dialog waits for the scan, or its confirm step is closed: a toast; the dialog's
    /// summary and done flag stay as they are.
    Toast,
    /// A newer dialog asked after it: the stale scan says nothing.
    Ignore,
}

/// Who waits for a scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui) enum Asked {
    /// No dialog: the start-up scan and the scan a button asked for.
    Nobody,
    /// The dialog that shows now.
    ThisDialog,
    /// A dialog that a newer one has replaced.
    OlderDialog,
}

/// The action for a scan error: `confirming` is whether the batch dialog is on its confirm view,
/// `asked` who waits for the scan ([`asked_by`]).
pub(in crate::gui) const fn scan_error_action(confirming: bool, asked: Asked) -> ScanErrorAction {
    match asked {
        Asked::OlderDialog => ScanErrorAction::Ignore,
        Asked::ThisDialog if confirming => ScanErrorAction::ShowInDialog,
        Asked::Nobody | Asked::ThisDialog => ScanErrorAction::Toast,
    }
}

/// Who waits for a scan that may carry a scope `generation`: with none nobody does, and only
/// the newest ticket belongs to the dialog that shows.
pub(in crate::gui) fn asked_by(ui: &MainWindow, kind: ScopeKind, generation: Option<u64>) -> Asked {
    match generation {
        None => Asked::Nobody,
        Some(generation) if scope_is_current(ui, kind, generation) => Asked::ThisDialog,
        Some(_) => Asked::OlderDialog,
    }
}

/// Whether a dialog of a library batch is open, or a hidden batch runs or waits with its result.
/// An offer that opens now would replace it.
pub(in crate::gui) fn batch_dialog_open(ui: &MainWindow) -> bool {
    let batch = ui.global::<BatchModel>();
    batch.get_preview_visible()
        || batch.get_tilt_visible()
        || ui.global::<RiBatchModel>().get_visible()
        || ui.global::<LibraryBatchModel>().get_chip_visible()
}

/// The counter after `stored`: it wraps, since only equality with the newest ticket matters.
pub(in crate::gui) const fn bump_generation(stored: i32) -> i32 {
    stored.wrapping_add(1)
}

/// The ticket a stored counter value stands for.
fn ticket_of(stored: i32) -> u64 {
    u64::from(stored.cast_unsigned())
}

/// Starts a new scope scan for `kind` in this window and returns its ticket for
/// [`scope_is_current`]. The counters live in the window's own `BatchModel`.
pub(in crate::gui) fn next_scope_generation(ui: &MainWindow, kind: ScopeKind) -> u64 {
    let model = ui.global::<BatchModel>();
    match kind {
        ScopeKind::Preview => {
            let next = bump_generation(model.get_preview_scope_generation());
            model.set_preview_scope_generation(next);
            ticket_of(next)
        }
        ScopeKind::Tilt => {
            let next = bump_generation(model.get_tilt_scope_generation());
            model.set_tilt_scope_generation(next);
            ticket_of(next)
        }
    }
}

/// Whether `generation` is still the newest scope scan of `kind` in this window.
pub(in crate::gui) fn scope_is_current(ui: &MainWindow, kind: ScopeKind, generation: u64) -> bool {
    let model = ui.global::<BatchModel>();
    let stored = match kind {
        ScopeKind::Preview => model.get_preview_scope_generation(),
        ScopeKind::Tilt => model.get_tilt_scope_generation(),
    };
    ticket_of(stored) == generation
}

/// Whether a new offer of `kind` must wait: a library batch is running, and the offer would
/// replace its progress view (and its Cancel button) with a confirm step. Says so in a toast. A scan that lands over a
/// running dialog, the startup offer, the Library menu's commands and every start funnel ask
/// this before they open or start anything.
pub(in crate::gui) fn offer_blocked(ui: &MainWindow, kind: ScopeKind) -> bool {
    let sentence = running_batch_now(kind);
    if let Some(sentence) = &sentence {
        show_toast(ui, sentence, MessageKind::Info);
    }
    sentence.is_some()
}

/// The refusal that a batch of `kind` meets right now, if one of the library batches runs. It
/// says nothing itself: the startup offer, which the user did not ask for, is dropped without
/// a toast.
pub(in crate::gui) fn running_batch_now(kind: ScopeKind) -> Option<String> {
    long_jobs::refusal(kind.job())
}

/// The designs of `ids` that `missing` (a whole-catalogue scan result) also holds, in
/// `ids` order: "missing or outdated" restricted to the set the dialog was opened for
/// (the whole library, or the filter panel's filtered set).
pub(in crate::gui) fn missing_among(ids: &[i64], missing: &[i64]) -> Vec<i64> {
    let missing: HashSet<i64> = missing.iter().copied().collect();
    ids.iter()
        .copied()
        .filter(|id| missing.contains(id))
        .collect()
}

/// The ids a regenerate confirm step starts: only the missing ones when the offer is a
/// regeneration and its "missing or outdated only" pill is chosen, otherwise every id
/// the offer holds (the startup, import and filter-panel offers hold the exact set to
/// run).
pub(in crate::gui) fn chosen_ids(
    regenerate: bool,
    missing_only: bool,
    all: Vec<i64>,
    missing: Vec<i64>,
) -> Vec<i64> {
    if regenerate && missing_only {
        missing
    } else {
        all
    }
}

/// The "missing or outdated only" pill's text: `None` while the scan is still counting.
pub(in crate::gui) fn missing_choice_label(count: Option<usize>) -> String {
    match count {
        None => "Missing or Outdated Only (counting...)".to_string(),
        Some(0) => "All designs are up to date".to_string(),
        Some(n) => format!("Missing or Outdated Only ({})", designs_text(n)),
    }
}

/// The "all" pill's text: `None` while the designs are still being counted.
pub(in crate::gui) fn all_choice_label(count: Option<usize>) -> String {
    count.map_or_else(
        || "All Designs (counting...)".to_string(),
        |n| format!("All Designs ({n})"),
    )
}

/// Opens the preview confirm step as a regeneration: the designs may already have
/// previews, which the batch replaces. The dialog offers "missing or outdated only"
/// (counted off the UI thread, "Counting..." until it lands) or "all". The answer is whether a
/// question opened.
pub fn offer_preview_regeneration(ui: &MainWindow, env: &OfferEnv, scope: OfferScope) -> bool {
    preview::offer_regeneration(ui, env, scope)
}

/// [`offer_preview_regeneration`] for the tilt-curve confirm step.
pub fn offer_tilt_regeneration(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    scope: OfferScope,
) -> bool {
    tilt::offer_regeneration(ui, db, scope)
}

/// The preview dialog closed (a finished batch's Close, or "Not now" on its offer):
/// offers the tilt curves a "Regenerate Both" is still holding, if any.
///
/// Also runs after a cancelled preview batch (its Close). When a batch is already
/// running, the held half is dropped and a toast says so instead of offering: the
/// offer would replace the running dialog's progress view with a confirm step.
pub fn preview_dialog_closed(ui: &MainWindow, env: &OfferEnv) {
    if !ui.global::<BatchModel>().get_pending_tilt() {
        return;
    }
    set_pending_tilt(ui, false);
    if let Some(reason) = long_jobs::refusal(LongJob::TiltBatch) {
        let sentence = format!("The tilt half of \"Regenerate Both\" was skipped. {reason}");
        show_toast(ui, &sentence, MessageKind::Info);
        return;
    }
    offer_tilt_regeneration(ui, &env.db, OfferScope::Library);
}

/// Holds, or drops, the tilt half "Regenerate Both" offers after the preview dialog.
pub(in crate::gui) fn set_pending_tilt(ui: &MainWindow, held: bool) {
    ui.global::<BatchModel>().set_pending_tilt(held);
}

/// Why `what` ("generate previews") cannot be done now: a remote library is shown, and its ids mean
/// other designs here. `None` for the local library.
pub(in crate::gui) fn remote_library_refusal(
    source: &LibrarySource,
    what: &str,
) -> Option<String> {
    source
        .is_remote()
        .then(|| format!("Switch to the local library to {what}."))
}

/// Shows that reason, if there is one, and answers whether there was.
pub(in crate::gui) fn refused_for_remote_library(
    ui: &MainWindow,
    source: &Mutex<LibrarySource>,
    what: &str,
) -> bool {
    // The lock is released before the message is shown.
    let refusal = remote_library_refusal(
        &source.lock().unwrap_or_else(PoisonError::into_inner),
        what,
    );
    if let Some(sentence) = &refusal {
        show_toast(ui, sentence, MessageKind::Warning);
    }
    refusal.is_some()
}

/// Wires the Library menu's three `LibraryModel.regenerate_all_*` callbacks.
///
/// Called once, from `gui::build_main_window`.
pub(in crate::gui) fn setup_regenerate_all_callbacks(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    settings: &Arc<SettingsPersister>,
) {
    let env = OfferEnv {
        db: Arc::clone(db),
        settings: Arc::clone(settings),
    };
    let (env_p, source_p, weak_p) = (env.clone(), Arc::clone(source), ui.as_weak());
    ui.global::<LibraryModel>()
        .on_regenerate_all_previews(move || {
            let Some(ui) = weak_p.upgrade() else {
                return;
            };
            if refused_for_remote_library(&ui, &source_p, "regenerate its designs") {
                return;
            }
            if offer_preview_regeneration(&ui, &env_p, OfferScope::Library) {
                set_pending_tilt(&ui, false);
            }
        });

    let (env_t, source_t, weak_t) = (env.clone(), Arc::clone(source), ui.as_weak());
    ui.global::<LibraryModel>()
        .on_regenerate_all_tilt_curves(move || {
            let Some(ui) = weak_t.upgrade() else {
                return;
            };
            if refused_for_remote_library(&ui, &source_t, "regenerate its designs") {
                return;
            }
            if offer_tilt_regeneration(&ui, &env_t.db, OfferScope::Library) {
                set_pending_tilt(&ui, false);
            }
        });

    let (env_b, source_b, weak_b) = (env, Arc::clone(source), ui.as_weak());
    ui.global::<LibraryModel>()
        .on_regenerate_all_previews_and_tilt_curves(move || {
            let Some(ui) = weak_b.upgrade() else {
                return;
            };
            if refused_for_remote_library(&ui, &source_b, "regenerate its designs") {
                return;
            }
            if offer_preview_regeneration(&ui, &env_b, OfferScope::Library) {
                set_pending_tilt(&ui, true);
            }
        });
}

#[cfg(test)]
mod tests;
