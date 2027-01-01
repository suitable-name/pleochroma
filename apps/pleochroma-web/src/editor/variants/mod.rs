//! The History tab's "Variants" view in the browser: named copies of the open design that
//! live in the browser's library (`IndexedDB`, `storage::library`), keyed by the design's
//! id (`[meta].id`); the variants themselves are never in the design file.
//!
//! The shared rules -- the list rows, the save/rename/note/delete forms, the text comparison,
//! the branch memory and the sentences -- are `pleochroma_editor::variants` (the desktop uses
//! the same items). This module keeps the page's window state for them, one [`Page`] in a
//! `thread_local!`, and wires `VariantsModel` (`ui/models/variants_model.slint`) to:
//!
//! - [`actions`]: what the buttons do (save, rename, note, delete, open, and [`save_design`]
//!   for the Trials view and the Paths cards);
//! - [`compare`]: Compare Pictures in the compare dialog, and Compare Text on its own page.
//!
//! # Threads
//!
//! `wasm32-unknown-unknown` has one thread: every callback and every `.await` runs on it.
//! The store calls are `storage::library`'s async functions, driven by `spawn_local`; their
//! answers carry a ticket (the page's operation number), so an answer for a design that was
//! replaced meanwhile is dropped. A save, rename, note, delete or comparison that answers
//! after the design was edited or replaced is judged by `pleochroma_editor::variants::origin`,
//! as on the desktop. While a save, rename, delete, open or comparison is being worked out,
//! `VariantsModel.busy` switches the buttons off, so two never overlap.
//!
//! # Which variants are listed
//!
//! Only the open design's, found by its id. [`WebApp::replace_design`] gives a design without
//! a valid id a fresh one, so every open design has an id before its first save. The list is
//! read when the view opens (`VariantsSection`'s `init`) and whenever the app pushes a
//! different open design ([`design_changed`], called from `push_design`).

mod actions;
mod compare;

pub use actions::save_design;

use crate::{
    AppWindow, VariantRowData, VariantsModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
        state::WebApp,
    },
};
use pleochroma_editor::variants::{
    branch::Branch,
    form::Form,
    origin::{OpenDesign, Origin, Standing, edit_stamp},
    rows::{self, Choice, VariantEntry},
    texts,
};
use pleochroma_vault::model::design_variant::VariantSummary;
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use std::{cell::RefCell, collections::HashMap, time::Duration};

thread_local! {
    /// What the view remembers between callbacks. Page thread only.
    static PAGE: RefCell<Page> = RefCell::new(Page::default());
}

/// The view's state.
#[derive(Default)]
pub(super) struct Page {
    /// The design id (`[meta].id`) the rest of this is about; empty while no design is open.
    pub(super) uuid: String,
    /// The design epoch at the last listing, for the branch.
    pub(super) epoch: u64,
    /// The design's variants as last listed.
    pub(super) list: Vec<VariantEntry>,
    /// The decoded pictures of `list`, by variant id.
    pub(super) pictures: HashMap<i64, Image>,
    /// What the compare boxes' entries stand for, in the boxes' order.
    pub(super) choices: Vec<Choice>,
    /// The variant the open design was last opened from or saved as.
    pub(super) branch: Branch,
    /// What the form above the list is for.
    pub(super) form: Form,
    /// A save, rename, delete, open or comparison is being worked out.
    pub(super) busy: bool,
    /// Counts listings; an answer for an older one is dropped.
    pub(super) request: u64,
    /// Counts text comparisons and closings; an answer for an older one is dropped.
    pub(super) compare_token: u64,
    /// Counts the starts over of the page (another design, the same file opened again). A job
    /// carries the number it started under; its answer for an older one is dropped whole.
    pub(super) operation: u64,
}

impl Page {
    /// The number a job started now carries.
    const fn ticket(&self) -> u64 {
        self.operation
    }

    /// Whether this page is about the design `identity` names.
    fn is_about(&self, identity: &Identity) -> bool {
        self.uuid == identity.uuid.as_deref().unwrap_or("") && self.epoch == identity.epoch
    }

    /// Starts over for the design `uuid` at `epoch`: everything shown for the previous one is
    /// gone (the busy flag, the form, the list), the branch memory and the counters stay, and
    /// every job still out for the old page is made stale.
    fn start_over(&mut self, uuid: String, epoch: u64) {
        let branch = std::mem::take(&mut self.branch);
        let request = self.request;
        let compare_token = self.compare_token.wrapping_add(1);
        let operation = self.operation.wrapping_add(1);
        *self = Self {
            uuid,
            epoch,
            branch,
            request,
            compare_token,
            operation,
            ..Self::default()
        };
    }
}

/// Runs `action` on the page state.
pub(super) fn with_page<R>(action: impl FnOnce(&mut Page) -> R) -> R {
    PAGE.with(|page| action(&mut page.borrow_mut()))
}

/// Which design is open, as far as variants care.
#[derive(Clone)]
pub(super) struct Identity {
    /// A real design is open (not the empty start-up placeholder).
    pub(super) has_design: bool,
    /// Its design id in the library's form; `None` when there is no real design.
    pub(super) uuid: Option<String>,
    /// Its design epoch: another one means the design was opened again.
    pub(super) epoch: u64,
}

impl Identity {
    /// The open design of `app`.
    pub(super) fn of(app: &WebApp) -> Self {
        let uuid = app
            .design
            .as_ref()
            .map(|design| design.metadata.id.clone())
            .filter(|id| !id.is_empty());
        Self {
            has_design: app.design.is_some(),
            uuid,
            epoch: app.design_epoch,
        }
    }
}

/// The time in Unix seconds, from the browser's millisecond clock.
pub(super) fn unix_now() -> i64 {
    let millis = crate::platform::epoch_ms().max(0.0);
    let seconds = Duration::from_secs_f64(millis / 1000.0).as_secs();
    i64::try_from(seconds).unwrap_or(i64::MAX)
}

/// One stored variant as the shared rows take it.
fn entry_of(summary: VariantSummary) -> VariantEntry {
    VariantEntry {
        variant_id: summary.variant_id,
        name: summary.name,
        parent_variant_id: summary.parent_variant_id,
        created_at: summary.created_at,
        note: summary.note,
    }
}

/// Whether a save, rename, delete, open or comparison is still being worked out; says so if it
/// is.
pub(super) fn is_busy(ctx: &Ctx) -> bool {
    let busy = with_page(|page| page.busy);
    if busy {
        show_message(ctx, MessageKind::Info, texts::WAIT_TEXT);
    }
    busy
}

/// Turns `busy` on or off in the page and in `VariantsModel`.
pub(super) fn set_busy(ctx: &Ctx, busy: bool) {
    with_page(|page| page.busy = busy);
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<VariantsModel>().set_busy(busy);
    }
}

/// The open design and its history step; `None` while the app state is in use.
pub(super) fn open_design(ctx: &Ctx) -> Option<OpenDesign> {
    let app = ctx.state.try_borrow().ok()?;
    let identity = Identity::of(&app);
    let stamp = app
        .design
        .as_ref()
        .map_or((0, None), |state| edit_stamp(&state.session));
    Some(OpenDesign {
        uuid: identity.uuid,
        epoch: identity.epoch,
        stamp,
    })
}

/// Marks the page busy for a job about to start and returns where it starts from, which the
/// job's answer must bring back ([`standing`]); says so and returns `None` while the app
/// state is in use.
pub(super) fn start_operation(ctx: &Ctx) -> Option<Origin> {
    let Some(design) = open_design(ctx) else {
        show_message(ctx, MessageKind::Info, texts::EDITOR_BUSY_TEXT);
        return None;
    };
    set_busy(ctx, true);
    Some(Origin {
        ticket: with_page(|page| page.ticket()),
        design,
    })
}

/// How the page and the open design stand to `origin` now.
pub(super) fn standing(ctx: &Ctx, origin: &Origin) -> Standing {
    let now = open_design(ctx);
    origin.standing(with_page(|page| page.ticket()), now.as_ref())
}

/// Empties everything shown for the previous design.
fn forget_design(ui: &AppWindow) {
    let model = ui.global::<VariantsModel>();
    model.set_rows(ModelRc::default());
    model.set_choices(ModelRc::default());
    model.set_compare_first(0);
    model.set_compare_second(1);
    model.set_loaded(false);
    model.set_busy(false);
    model.set_list_error(SharedString::new());
    model.set_form_mode(0);
    model.set_form_error(SharedString::new());
    model.set_diff_open(false);
    model.set_diff_busy(false);
}

/// Called from `push_design` with the app as pushed: when the open design (its id, or the
/// epoch it was opened in) differs from the page's, starts a fresh page and reads its list.
pub fn design_changed(ui: &AppWindow, app: &WebApp) {
    let identity = Identity::of(app);
    let same = with_page(|page| page.is_about(&identity));
    if !same {
        refresh_with(&ui.as_weak(), &identity);
    }
}

/// Reads the open design's variants again.
pub(super) fn refresh(ctx: &Ctx) {
    let Ok(app) = ctx.state.try_borrow() else {
        return;
    };
    let identity = Identity::of(&app);
    drop(app);
    refresh_with(&ctx.ui, &identity);
}

/// Reads the variants of the design `identity` names and shows them.
fn refresh_with(ui: &slint::Weak<AppWindow>, identity: &Identity) {
    let Some(ui) = ui.upgrade() else {
        return;
    };
    ui.global::<VariantsModel>()
        .set_design_open(identity.has_design);
    let same = with_page(|page| page.is_about(identity));
    if !same {
        forget_design(&ui);
        with_page(|page| {
            page.start_over(identity.uuid.clone().unwrap_or_default(), identity.epoch);
        });
    }
    let Some(uuid) = identity.uuid.clone() else {
        return;
    };
    let request = with_page(|page| {
        page.epoch = identity.epoch;
        page.request = page.request.wrapping_add(1);
        page.request
    });
    let weak = ui.as_weak();
    crate::platform::spawn_local(async move {
        let list = crate::storage::library::list_variants(&uuid).await;
        let answer = match list {
            Ok(summaries) => {
                let mut listed = Vec::with_capacity(summaries.len());
                for summary in summaries {
                    let picture =
                        match crate::storage::library::variant_thumbnail(&uuid, summary.variant_id)
                            .await
                        {
                            Ok(Some(bytes)) => crate::library::thumbs::decode_png(&bytes),
                            Ok(None) | Err(_) => None,
                        };
                    listed.push((summary, picture));
                }
                Ok(listed)
            }
            Err(error) => Err(error.user_text()),
        };
        if let Some(ui) = weak.upgrade() {
            finish_listing(&ui, request, &uuid, answer);
        }
    });
}

/// [`refresh_with`]'s continuation.
fn finish_listing(
    ui: &AppWindow,
    request: u64,
    uuid: &str,
    answer: Result<Vec<(VariantSummary, Option<Image>)>, String>,
) {
    let current = with_page(|page| page.request == request && page.uuid.as_str() == uuid);
    if !current {
        return;
    }
    match answer {
        Ok(listed) => {
            with_page(|page| {
                page.pictures = listed
                    .iter()
                    .filter_map(|(summary, picture)| {
                        picture
                            .as_ref()
                            .map(|image| (summary.variant_id, image.clone()))
                    })
                    .collect();
                page.list = listed
                    .into_iter()
                    .map(|(summary, _)| entry_of(summary))
                    .collect();
            });
            publish_ui(ui);
            correct_offered_name(ui);
        }
        Err(reason) => {
            let model = ui.global::<VariantsModel>();
            model.set_list_error(reason.into());
            model.set_loaded(true);
        }
    }
}

/// Lets an open save form offer a name that is free in the list just read, unless a save is
/// being worked out (the name that is being saved is not changed under it) or the cutter has
/// changed the name.
fn correct_offered_name(ui: &AppWindow) {
    let model = ui.global::<VariantsModel>();
    let typed = model.get_form_name();
    let corrected = with_page(|page| {
        if page.busy {
            return None;
        }
        page.form.corrected_offer(typed.as_str(), &page.list)
    });
    if let Some(name) = corrected {
        model.set_form_name(name.into());
    }
}

/// Shows the page's list: the rows, the compare boxes' entries and where the boxes stand.
pub(super) fn publish_ui(ui: &AppWindow) {
    let model = ui.global::<VariantsModel>();
    let (first, second) = (model.get_compare_first(), model.get_compare_second());
    let (rows, labels, selection) = with_page(|page| {
        let branch = page.branch.get(&page.uuid, page.epoch);
        let built = rows::build_rows(&page.list, branch, unix_now(), &crate::platform::wall_seconds);
        let (choices, labels) = rows::build_choices(&page.list, &crate::platform::wall_seconds);
        let selection = rows::reselect(&page.choices, first, second, &choices);
        page.choices = choices;
        let rows: Vec<VariantRowData> = built
            .iter()
            .map(|row| {
                let picture = page.pictures.get(&row.id).cloned();
                let has_picture = picture.is_some();
                VariantRowData {
                    key: row.id.to_string().into(),
                    name: row.name.as_str().into(),
                    note: row.note.as_str().into(),
                    age: row.age.as_str().into(),
                    exact: row.exact.as_str().into(),
                    parent: row.parent.as_str().into(),
                    opened_from: row.opened_from,
                    picture: picture.unwrap_or_default(),
                    has_picture,
                }
            })
            .collect();
        (rows, labels, selection)
    });
    model.set_rows(ModelRc::new(VecModel::from(rows)));
    let labels: Vec<SharedString> = labels.into_iter().map(SharedString::from).collect();
    model.set_choices(ModelRc::new(VecModel::from(labels)));
    model.set_compare_first(selection.0);
    model.set_compare_second(selection.1);
    model.set_list_error(SharedString::new());
    model.set_loaded(true);
}

/// Wires `VariantsModel`'s callbacks. Call once from `editor::wire`.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<VariantsModel>();
    let c = ctx.clone();
    model.on_refresh(move || refresh(&c));
    let c = ctx.clone();
    model.on_begin_save(move |position| actions::begin_save(&c, position));
    let c = ctx.clone();
    model.on_begin_rename(move |key| actions::begin_rename(&c, key.as_str()));
    let c = ctx.clone();
    model.on_begin_note(move |key| actions::begin_note(&c, key.as_str()));
    let c = ctx.clone();
    model.on_begin_delete(move |key| actions::begin_delete(&c, key.as_str()));
    let c = ctx.clone();
    model.on_submit_form(move || actions::submit_form(&c));
    let c = ctx.clone();
    model.on_cancel_form(move || actions::cancel_form(&c));
    let c = ctx.clone();
    model.on_open_variant(move |key| {
        if crate::editor::settle_typed(&c) {
            actions::open_variant(&c, key.as_str());
        }
    });
    let c = ctx.clone();
    model.on_compare_pictures(move || {
        if crate::editor::settle_typed(&c) {
            compare::compare_pictures(&c);
        }
    });
    let c = ctx.clone();
    model.on_compare_text(move || {
        if crate::editor::settle_typed(&c) {
            compare::compare_text(&c);
        }
    });
    let c = ctx.clone();
    model.on_close_diff(move || compare::close_diff(&c));
}
