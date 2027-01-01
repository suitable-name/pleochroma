//! The History tab's "Variants" view: named copies of the open design that live in the local
//! library, keyed by the design's UUID (never in the design file).
//!
//! Named copies of the open design that a cutter keeps and returns to: **Save** the design as
//! it is or from any history step, **Open** a variant (the open design becomes the variant, as
//! one undo step), **Rename**, change the **note**, **Delete**, and **compare** any two of the
//! current design and the variants as pictures (the compare window) or as text (the cutting
//! instructions, line by line).
//!
//! # Where things live
//!
//! The list rows, the forms, the text comparison, the branch, the sentences, the save rule and
//! what an answer does to the page are `pleochroma_editor::variants`, shared with the browser.
//! The modules here:
//!
//! - [`actions`]: what the buttons do.
//! - [`capture`]: the picture of a design.
//! - [`comparing`]: the two comparisons.
//! - [`jobs`]: how an answer finds the window's state.
//! - [`material`]: what an opened or compared variant brings with it.
//! - [`pictures`]: the pictures of the list, known and still to be read.
//! - [`rows_model`]: the list as the view reads it.
//! - [`store`]: the library calls with plain-English errors.
//! - [`trial_save`]: saving a design of another view as a variant.
//!
//! This module holds the shared state, the list and the glue to `ui/models/variants.slint` and
//! `ui/components/editor_inspector/variants_section.slint`.
//!
//! # Threads
//!
//! Nothing here waits on the library or draws a picture on the UI thread. Every action that
//! needs the library runs on `background::run_in_background` or on the vault desk
//! (`vault_desk`) and comes back to the UI thread through [`jobs::landing`]; an answer that
//! arrives after the design changed or a newer request was made is dropped, and so is one for
//! a window that was released meanwhile. While a save, rename, note, delete, open or
//! comparison is being worked out, `VariantsModel.busy` switches the buttons off, so two never
//! overlap.
//!
//! # What belongs to the window
//!
//! The shared state ([`Deps`]: the page, the pictures, the list model) is owned by the
//! callbacks that [`setup_variants`] puts on `VariantsModel`, so it lives and dies with the
//! window. Every job holds it weakly. There is no thread-local or static here: the Trials and
//! Paths views are given a [`VariantsHandle`] (a weak handle on the same state) when they are
//! wired, keep it in their own per-window state and pass it to [`save_design`].
//!
//! # Pictures
//!
//! The list is a `ListView` over one [`rows_model::RowsModel`], which tells the list what
//! changed and builds a row when the list asks for it. A picture is read and decoded when a
//! card asks for its row; [`pictures::Pictures`] keeps the decoded ones (bounded, keyed by
//! variant id and revision).
//!
//! # Which variants are listed
//!
//! Only the open design's, found by its UUID ([`EditorState::design_uuid`]). The list is read
//! when the view is shown and after every change made here, and `design_moved` ends the page
//! of another design. A variant belongs to the design and not to a file name: a copy made with
//! Save As keeps the id and so shows the same variants.
//!
//! # Branches
//!
//! [`Branch`] (`pleochroma_editor::variants`) remembers the variant the open design was last opened from or saved as.
//! A new variant is saved with that one as its parent, which is how "from: Variant 2" appears
//! on a row.

mod actions;
mod capture;
mod comparing;
mod jobs;
mod material;
mod pictures;
mod rows_model;
mod store;
#[cfg(test)]
mod tests;
mod trial_save;

pub(in crate::gui) use capture::picture_png;
pub(in crate::gui::editor) use trial_save::save_design;

use super::state::EditorState;
use crate::{
    EditorModel, MainWindow, VariantsModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::{Lost, Question, run_in_background},
        model_sync::set_options,
        solid_preview::preview_state::{SolidLastSolved, SolidPreviewState},
        vault_desk,
    },
    local_time::WallClock,
};
use capture::Pixels;
use jobs::landing;
use pictures::{CAPACITY, PictureKey, Pictures};
use pleochroma_editor::{
    guide::HistoryView,
    variants::{
        branch::Branch,
        form::Form,
        origin::{OpenDesign, Origin, Standing, edit_stamp},
        rows::{self, Choice, VariantRow},
    },
};
use pleochroma_vault::model::{design_key::normalize_design_uuid, design_variant::VariantSummary};
use rows_model::{ListedRow, RowsModel};
use slint::{ComponentHandle, ModelRc, SharedString};
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::{Rc, Weak},
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};


/// What the view remembers between callbacks. UI thread only.
#[derive(Default)]
struct Page {
    /// The design (UUID) the rest of this is about; `None` while no design is open.
    uuid: Option<String>,
    /// The design epoch at the last listing, for the branch.
    epoch: u64,
    /// The design's variants as last listed, oldest first.
    list: Vec<VariantSummary>,
    /// What the compare boxes' entries stand for, in the boxes' order.
    choices: Vec<Choice>,
    /// The variant the open design was last opened from or saved as.
    branch: Branch,
    /// What the form above the list is for.
    form: Form,
    /// A save, rename, note, delete, open or comparison is being worked out.
    busy: bool,
    /// Counts text comparisons and closings; an answer for an older one is dropped.
    compare_token: u64,
    /// Counts the starts over of the page (another design, the same file opened again). A job
    /// carries the number it started under; its answer for an older one is dropped whole, so
    /// it cannot unlock, close or fill a form, move the branch or open a comparison that
    /// belongs to a later page.
    operation: u64,
}

impl Page {
    /// The number a job started now carries.
    const fn ticket(&self) -> u64 {
        self.operation
    }

    /// Whether a job that started under `ticket` still belongs to this page.
    const fn is_current(&self, ticket: u64) -> bool {
        self.operation == ticket
    }

    /// The listed variants as rows, newest first, with the one the open design (at design
    /// epoch `epoch`) came from marked. `now` is in Unix seconds.
    fn rows(&self, epoch: u64, now: i64) -> Vec<VariantRow> {
        let branch = self
            .uuid
            .as_deref()
            .and_then(|uuid| self.branch.get(uuid, epoch));
        rows::build_rows(&store::entries(&self.list), branch, now, &|seconds| {
            WallClock::at(seconds).seconds()
        })
    }

    /// The rows of [`Self::rows`], each with the key of its picture.
    fn listed_rows(&self, epoch: u64, now: i64) -> Vec<ListedRow> {
        let keys: HashMap<i64, PictureKey> = self
            .list
            .iter()
            .map(|summary| (summary.variant_id, store::picture_key(summary)))
            .collect();
        self.rows(epoch, now)
            .into_iter()
            .filter_map(|row| {
                keys.get(&row.id)
                    .map(|&picture| ListedRow { row, picture })
            })
            .collect()
    }

    /// Whether the page is about a different design than `identity`, or about the same file
    /// before it was opened again (its history, and so any step chosen in the form, is gone).
    fn is_about_another(&self, identity: &Identity) -> bool {
        self.uuid != identity.uuid || self.epoch != identity.epoch
    }

    /// Starts over for the design `uuid` at `epoch`: everything shown for the previous one is
    /// gone (the busy flag, the form, the list), the branch memory stays, and every job still
    /// out for the old page is made stale.
    fn start_over(&mut self, uuid: Option<String>, epoch: u64) {
        *self = Self {
            uuid,
            epoch,
            branch: std::mem::take(&mut self.branch),
            compare_token: self.compare_token.wrapping_add(1),
            operation: self.operation.wrapping_add(1),
            ..Self::default()
        };
    }
}

/// Everything the callbacks share. Owned by the callbacks of the window it was wired for (see
/// the module docs), so it goes with the window.
struct Deps {
    state: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: SolidLastSolved,
    page: RefCell<Page>,
    /// The pictures of the list: cached, asked for and being read.
    pictures: Rc<Pictures>,
    /// The model behind `VariantsModel.rows`, one for the window.
    rows: Rc<RowsModel>,
    /// Which listing is still wanted.
    asked: Question,
}

impl Deps {
    /// Runs `read` on the editor state; `None` when it is in use (a callback is in the middle
    /// of changing it).
    fn with_state<R>(&self, read: impl FnOnce(&EditorState) -> R) -> Option<R> {
        self.state.try_borrow().ok().map(|state| read(&state))
    }
}

/// A weak handle on one window's variants state, given to the views that save a design as a
/// variant (Trials, Paths) when they are wired for that window. It owns
/// nothing: the callbacks of the window own the state, and the handle goes dead with them, so a
/// handle kept by a view of a released window saves nothing and a handle of another window never
/// reaches this one's state.
#[derive(Clone, Default)]
pub(in crate::gui::editor) struct VariantsHandle {
    deps: Weak<Deps>,
}

impl VariantsHandle {
    /// The window's shared state, while that window's callbacks are alive.
    fn upgrade(&self) -> Option<Rc<Deps>> {
        self.deps.upgrade()
    }
}

/// The time in Unix seconds.
fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

/// Which design is open, as far as variants care.
struct Identity {
    /// A real design is open (not the empty start-up placeholder).
    has_design: bool,
    /// Its UUID in the library's form; `None` when there is no real design.
    uuid: Option<String>,
    /// Its design epoch: another one means the design was opened again.
    epoch: u64,
}

impl Deps {
    /// The open design and its history step, while the editor state can be read.
    fn now(&self) -> Option<OpenDesign> {
        self.with_state(|state| {
            let identity = identity_of(state);
            OpenDesign {
                uuid: identity.uuid,
                epoch: identity.epoch,
                stamp: edit_stamp(&state.session),
            }
        })
    }

    /// The origin of an action clicked now; `None` while the editor state is in use.
    fn origin(&self) -> Option<Origin> {
        let design = self.now()?;
        Some(Origin {
            ticket: self.page.borrow().ticket(),
            design,
        })
    }

    /// How the window stands to `origin` now.
    fn standing(&self, origin: &Origin) -> Standing {
        let now = self.now();
        origin.standing(self.page.borrow().ticket(), now.as_ref())
    }
}

fn identity_of(state: &EditorState) -> Identity {
    Identity {
        has_design: state.has_design,
        uuid: normalize_design_uuid(state.design_uuid()).filter(|_| state.has_design),
        epoch: state.design_epoch.load(Ordering::Relaxed),
    }
}

// --- the list ----------------------------------------------------------------------------

/// Shows `page`'s list: the rows, the compare boxes' entries and where the boxes stand.
fn publish(ui: &MainWindow, deps: &Deps) {
    let model = ui.global::<VariantsModel>();
    let (first, second) = (model.get_compare_first(), model.get_compare_second());
    let live_epoch = deps.with_state(|state| state.design_epoch.load(Ordering::Relaxed));
    let (rows, labels, selection) = {
        let mut page = deps.page.borrow_mut();
        let epoch = live_epoch.unwrap_or(page.epoch);
        let rows = page.listed_rows(epoch, unix_now());
        let (choices, labels) = rows::build_choices(&store::entries(&page.list), &|seconds| {
            WallClock::at(seconds).seconds()
        });
        let selection = rows::reselect(&page.choices, first, second, &choices);
        page.choices = choices;
        (rows, labels, selection)
    };
    deps.rows.update(rows);
    let labels: Vec<SharedString> = labels.into_iter().map(SharedString::from).collect();
    set_options(&model.get_choices(), &labels, |new| model.set_choices(new));
    model.set_compare_first(selection.0);
    model.set_compare_second(selection.1);
    model.set_list_error(SharedString::new());
    model.set_loaded(true);
}

/// Empties everything shown for the previous design and starts over for `uuid` (`None` when
/// no design is open).
fn forget_design(ui: &MainWindow, deps: &Deps, uuid: Option<String>, epoch: u64) {
    deps.page.borrow_mut().start_over(uuid, epoch);
    // A list of the design before never lands.
    deps.asked.withdraw();
    let model = ui.global::<VariantsModel>();
    deps.rows.update(Vec::new());
    set_options(&model.get_choices(), &[], |new| model.set_choices(new));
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

/// [`Page::is_about_another`] for the window's page.
fn page_is_about_another_design(deps: &Deps, identity: &Identity) -> bool {
    deps.page.borrow().is_about_another(identity)
}

/// Starts a fresh page when the open design is not the one the page is about.
///
/// A form opened before the view was ever on screen needs this: the view's first listing
/// must find the page already about this design, or it would start over and close the form.
fn adopt_open_design(ui: &MainWindow, deps: &Deps) {
    let Some(identity) = deps.with_state(identity_of) else {
        return;
    };
    if page_is_about_another_design(deps, &identity) {
        forget_design(ui, deps, identity.uuid, identity.epoch);
    }
}

/// Reads the open design's variants again. Does nothing while the editor is busy (the caller
/// that holds it ends in a refresh of the editor, which calls `design_moved`).
fn refresh(ui: &MainWindow, deps: &Rc<Deps>) {
    let Some(identity) = deps.with_state(identity_of) else {
        return;
    };
    ui.global::<VariantsModel>()
        .set_design_open(identity.has_design);
    if page_is_about_another_design(deps, &identity) {
        forget_design(ui, deps, identity.uuid.clone(), identity.epoch);
    }
    let Some(uuid) = identity.uuid else {
        return;
    };
    deps.page.borrow_mut().epoch = identity.epoch;
    #[cfg(feature = "ui-harness")]
    crate::harness_support::variants::note_listing();
    let job_uuid = uuid.clone();
    vault_desk::read(
        ui,
        deps.asked.ask(),
        move |vault| {
            let rows = vault.read(|db| store::list(db, &job_uuid));
            #[cfg(feature = "ui-harness")]
            crate::harness_support::variants::LIST_ANSWERS.wait();
            rows
        },
        landing(
            deps,
            "The variants could not be read",
            move |ui: &MainWindow, deps, answer| finish_listing(ui, deps, &uuid, answer),
        ),
    );
}

/// [`refresh`]'s continuation.
fn finish_listing(
    ui: &MainWindow,
    deps: &Rc<Deps>,
    uuid: &str,
    answer: Result<Vec<VariantSummary>, String>,
) {
    let failed = {
        let mut page = deps.page.borrow_mut();
        if page.uuid.as_deref() != Some(uuid) {
            return;
        }
        match answer {
            Ok(list) => {
                page.list = list;
                None
            }
            Err(reason) => Some(reason),
        }
    };
    if let Some(reason) = failed {
        let model = ui.global::<VariantsModel>();
        model.set_list_error(reason.into());
        model.set_loaded(true);
    } else {
        publish(ui, deps);
        correct_offered_name(ui, deps);
    }
}

/// Lets an open save form offer a name that is free in the list just read, unless a save is
/// being worked out (the name that is being saved is not changed under it) or the cutter has
/// changed the name.
fn correct_offered_name(ui: &MainWindow, deps: &Deps) {
    let model = ui.global::<VariantsModel>();
    let typed = model.get_form_name();
    let corrected = {
        let mut page = deps.page.borrow_mut();
        if page.busy {
            return;
        }
        let entries = store::entries(&page.list);
        page.form.corrected_offer(typed.as_str(), &entries)
    };
    if let Some(name) = corrected {
        model.set_form_name(name.into());
    }
}

// --- the pictures ------------------------------------------------------------------------

/// Reads the pictures the cards asked for, one job at a time.
fn read_wanted(ui: &MainWindow, deps: &Rc<Deps>) {
    let Some(keys) = deps.pictures.take_wanted() else {
        return;
    };
    let done = landing(
        deps,
        "The pictures of the variants could not be read",
        pictures_read,
    );
    let Some(vault) = vault_desk::vault() else {
        return done(ui, Err(Lost::Closed));
    };
    run_in_background(
        "variant-pictures",
        ui,
        // Decoded outside the read, so the connection is not held for the PNG decoding.
        move || {
            vault
                .read(|db| store::read_pictures(db, &keys))
                .map(decode_all)
        },
        done,
    );
}

/// Every stored picture decoded (`None` for a variant with none or a damaged one).
fn decode_all(stored: Vec<(PictureKey, Option<Vec<u8>>)>) -> Vec<(PictureKey, Option<Pixels>)> {
    stored
        .into_iter()
        .map(|(key, png)| (key, png.as_deref().and_then(capture::decode_png)))
        .collect()
}

/// [`read_wanted`]'s continuation. Pictures of a design that is gone by now go into the cache
/// and change nothing.
fn pictures_read(
    ui: &MainWindow,
    deps: &Rc<Deps>,
    answer: Result<Vec<(PictureKey, Option<Pixels>)>, String>,
) {
    let keys = deps.pictures.landed(answer);
    deps.rows.pictures_arrived(&keys);
    read_wanted(ui, deps);
}

/// Stored pictures were drawn again: forgets the decoded ones and reads the open list again,
/// as after a save.
pub(in crate::gui) fn pictures_changed(ui: &MainWindow) {
    ui.global::<VariantsModel>().invoke_pictures_changed();
}

/// [`pictures_changed`] on the window's state. A picture's key (id and time of saving) does not
/// move when it is drawn again, so the cache has to be emptied and every card asked anew.
fn forget_pictures(ui: &MainWindow, deps: &Rc<Deps>) {
    deps.pictures.forget();
    deps.rows.pictures_forgotten();
    let listed = deps.page.borrow().uuid.is_some();
    if listed {
        refresh(ui, deps);
    }
}

// --- another design ----------------------------------------------------------------------

/// Whether the Variants view is on screen: the History tab is selected, not collapsed, and
/// showing its variants.
fn variants_showing(ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    editor.get_inspector_tab() == pleochroma_editor::guide::InspectorTab::History.index()
        && !editor.get_inspector_collapsed()
        && ui.global::<VariantsModel>().get_view() == HistoryView::Variants.index()
}

/// What a changed design asks of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PageStep {
    /// The page is about the open design.
    Nothing,
    /// The page is about another design and is hidden: it starts over and reads nothing (the
    /// view reads when it is mounted).
    StartOver,
    /// The page is about another design and is on screen.
    ListAgain,
}

/// What a changed design asks of the page. `stale`: the page is about another design.
const fn page_step(showing: bool, stale: bool) -> PageStep {
    match (stale, showing) {
        (false, _) => PageStep::Nothing,
        (true, true) => PageStep::ListAgain,
        (true, false) => PageStep::StartOver,
    }
}

/// The open design changed. An edit of the same design changes nothing here.
fn design_moved(ui: &MainWindow, deps: &Rc<Deps>) {
    let Some(identity) = deps.with_state(identity_of) else {
        return;
    };
    let stale = page_is_about_another_design(deps, &identity);
    match page_step(variants_showing(ui), stale) {
        PageStep::Nothing => {}
        PageStep::StartOver => adopt_open_design(ui, deps),
        PageStep::ListAgain => refresh(ui, deps),
    }
}

// --- wiring ------------------------------------------------------------------------------

/// A callback without arguments that runs `action`.
fn handler(
    ui: &MainWindow,
    deps: &Rc<Deps>,
    action: fn(&MainWindow, &Rc<Deps>),
) -> impl Fn() + 'static {
    let (weak, deps) = (ui.as_weak(), Rc::clone(deps));
    move || {
        if let Some(ui) = weak.upgrade() {
            action(&ui, &deps);
        }
    }
}

/// A callback with a variant's key that runs `action`.
fn key_handler(
    ui: &MainWindow,
    deps: &Rc<Deps>,
    action: fn(&MainWindow, &Rc<Deps>, &str),
) -> impl Fn(SharedString) + 'static {
    let (weak, deps) = (ui.as_weak(), Rc::clone(deps));
    move |key| {
        if let Some(ui) = weak.upgrade() {
            action(&ui, &deps, key.as_str());
        }
    }
}

/// Wires the Variants view: its callbacks, its one list model and the reading of its pictures.
/// Called once from `setup_editor_callbacks`. The handle it returns goes to the views that save
/// a design as a variant.
pub(in crate::gui::editor) fn setup_variants(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) -> VariantsHandle {
    let pictures = Rc::new(Pictures::new(CAPACITY));
    let deps = Rc::new(Deps {
        state: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        solid_last_solved: Arc::clone(solid_last_solved),
        page: RefCell::new(Page::default()),
        rows: Rc::new(RowsModel::new(Rc::clone(&pictures))),
        pictures,
        asked: Question::default(),
    });
    let handle = VariantsHandle {
        deps: Rc::downgrade(&deps),
    };

    let model = ui.global::<VariantsModel>();
    model.set_rows(ModelRc::from(Rc::clone(&deps.rows)));
    model.on_design_moved(handler(ui, &deps, design_moved));
    model.on_refresh(handler(ui, &deps, refresh));
    model.on_pictures_changed(handler(ui, &deps, forget_pictures));
    model.on_submit_form(handler(ui, &deps, actions::submit_form));
    model.on_cancel_form(handler(ui, &deps, actions::cancel_form));
    model.on_compare_pictures(handler(ui, &deps, comparing::compare_pictures));
    model.on_compare_text(handler(ui, &deps, comparing::compare_text));
    model.on_close_diff(handler(ui, &deps, comparing::close_diff));
    model.on_open_variant(key_handler(ui, &deps, actions::open_variant));
    model.on_begin_rename(key_handler(ui, &deps, actions::begin_rename));
    model.on_begin_note(key_handler(ui, &deps, actions::begin_note));
    model.on_begin_delete(key_handler(ui, &deps, actions::begin_delete));
    let (weak, save_deps) = (ui.as_weak(), Rc::clone(&deps));
    model.on_begin_save(move |position| {
        if let Some(ui) = weak.upgrade() {
            actions::begin_save(&ui, &save_deps, position);
        }
    });

    // Held weakly: the state holds the pictures, which hold this closure. The read starts in a
    // later turn, so all cards of one layout pass share a job and nothing starts inside a
    // binding.
    let (weak, owner) = (ui.as_weak(), Rc::downgrade(&deps));
    deps.pictures.set_ask(move || {
        let (weak, owner) = (weak.clone(), owner.clone());
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let (Some(ui), Some(deps)) = (weak.upgrade(), owner.upgrade()) {
                read_wanted(&ui, &deps);
            }
        });
    });
    handle
}
