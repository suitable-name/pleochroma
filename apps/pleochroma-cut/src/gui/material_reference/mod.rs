//! The Material Reference window: a separate, non-modal window with the table of every
//! material (sortable, filterable, searchable) and, behind a row, the details page of one
//! material (index curves, spectra, colors, variants and gem data).
//!
//! # Where the pieces are
//!
//! - [`session`]: the window's state as plain data and its rules (sort, filter, selection, page,
//!   Copy Table text). No Slint.
//! - [`prefs`]: the sort, filter, search text and dispersion scale remembered in the settings.
//! - [`push`]: copies a session and a `MaterialDetail` into `MaterialReferenceModel`.
//! - [`designs`]: the details page's list "Designs that work here", from the vault's stored
//!   RI ranges.
//! - [`actions`]: Preview As, Edit Material, Duplicate as Custom and Use for Design, through the
//!   app's existing paths.
//! - [`refresh`]: what brings the window up to date after each kind of change.
//! - This file: creating, showing and focusing the window, and the callbacks between the
//!   window's global and the session. The rows and the details come from
//!   `pleochroma_editor::material_reference`, the one view model the web, Android and CLI
//!   front ends share.
//!
//! The window is created on first use and then only hidden and shown, like the Compare window.
//! Opening it again focuses it and selects the requested material. Everything here runs on the
//! UI thread.

mod actions;
mod designs;
mod prefs;
mod push;
mod refresh;
mod session;
#[cfg(test)]
mod tests;

use crate::{
    EditorModel, LibraryModel, MainWindow, MaterialReferenceModel, MaterialReferenceWindow,
    RemoteWorkerModel, RiBatchModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::Question,
        library::clipboard::copy_to_clipboard_with_toast,
        messages::{self, MessageKind},
        show_toast, window_front,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::MaterialCatalogue;
use pleochroma_editor::{
    material_lookup::EditorMaterialLookup,
    material_reference::{
        CustomGemData, DispersionScale, MaterialDetail, ReferenceRow, detail::VariantDetail,
        reference_rows, text::copied_text,
    },
};
use prefs::{ViewPrefs, column_from_index, filter_from_index};
use refresh::Then;
use session::{Selection, Session};
use slint::{ComponentHandle, Weak};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Mutex},
};
use tracing::warn;

/// What the window needs from the main window: a handle to it and the render context that
/// holds the custom materials.
struct Deps {
    /// The main window.
    ui: Weak<MainWindow>,
    /// The render context (custom materials and their specific gravities).
    render_ctx: Arc<Mutex<RenderContext>>,
}

/// The window and what it shows.
struct Host {
    /// The window, created on first use.
    window: MaterialReferenceWindow,
    /// The rows, the view and the selection.
    session: RefCell<Session>,
    /// The details page's data, for the material and variant it was built for.
    detail: RefCell<Option<ShownDetail>>,
    /// The newest question for a details page.
    page_question: Question,
    /// The design measurement used by a pending request to open the details page.
    opening_page: Cell<Option<refresh::DesignMeasure>>,
    /// The newest question about a saved color.
    variant_question: Question,
    /// Whether an update for a moved design is waiting.
    follow_pending: Cell<bool>,
    /// How often each kind of work was done.
    #[cfg(any(test, feature = "ui-harness"))]
    work: Cell<refresh::Work>,
    /// The worker of "Designs that work here" and its newest question.
    designs: designs::Designs,
}

impl Host {
    /// The state of a window that shows `session`.
    fn new(window: MaterialReferenceWindow, session: Session) -> Self {
        let designs = designs::Designs::new(window.as_weak());
        Self {
            window,
            session: RefCell::new(session),
            detail: RefCell::new(None),
            page_question: Question::default(),
            opening_page: Cell::new(None),
            variant_question: Question::default(),
            follow_pending: Cell::new(false),
            #[cfg(any(test, feature = "ui-harness"))]
            work: Cell::default(),
            designs,
        }
    }

    /// Withdraws a pending details request, including the intent to open the page.
    fn withdraw_page(&self) {
        self.page_question.withdraw();
        self.opening_page.set(None);
    }
}

struct ShownDetail {
    view: MaterialDetail,
    saved_variants: Vec<pleochroma::optics::materials::variants::ColorVariant>,
    /// The stone width the page was built for, millimeters.
    width_mm: f64,
}

crate::gui::window_local::window_local! {
    /// The main window's handles, set once at start-up. UI-thread-only.
    static DEPS: Option<Rc<Deps>>, holds: Option::is_some;

    /// The window, once it has been opened. UI-thread-only.
    static HOST: Option<Rc<Host>>, holds: Option::is_some;
}

/// The main window's handles, `None` before [`setup`] and after [`release_window_state`].
fn deps() -> Option<Rc<Deps>> {
    DEPS.with(Clone::clone)
}

/// The window, once it has been created.
fn host() -> Option<Rc<Host>> {
    HOST.with(Clone::clone)
}

/// Wires `EditorModel.open_material_reference` (the Stone tab's "Material Details..." button, the
/// Help menu and the command palette) to [`open`]. Called once, when the main window is built.
pub(in crate::gui) fn setup(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    DEPS.with_mut(|cell| {
        *cell = Some(Rc::new(Deps {
            ui: ui.as_weak(),
            render_ctx: Arc::clone(render_ctx),
        }));
    });
    ui.global::<EditorModel>()
        .on_open_material_reference(|name| open(name.as_str()));
}

/// Hides the window: the main window is closing, and a visible window would keep the event loop
/// alive. Its state goes in `gui::window_release`.
pub(in crate::gui) fn close_window() {
    if let Some(host) = host() {
        host.withdraw_page();
        let _ = host.window.hide();
    }
}

pub(in crate::gui) use actions::{install_variant_apply, push_built_in_simple_optics};
pub(in crate::gui) use refresh::{design_changed, materials_changed};

/// What a click on a design says while the main window shows a remote library.
pub(super) const LOCAL_DESIGNS_ONLY: &str =
    "This design is in your local library. Switch to the local library to open it.";

/// Tells the window whether its designs, which are of the local library, can be opened.
fn link_designs(window: &MaterialReferenceWindow, ui: &MainWindow) {
    window
        .global::<MaterialReferenceModel>()
        .set_designs_linked(!ui.global::<RemoteWorkerModel>().get_library_is_remote());
}

/// The main window switched between the local and a remote library. Does nothing without a
/// window.
pub(in crate::gui) fn library_source_changed(ui: &MainWindow) {
    if let Some(host) = host() {
        link_designs(&host.window, ui);
    }
}

/// Asks again for the details page's list "Designs that work here" after the local library
/// changed. The callers are the refresh after a write of the library
/// (`refresh_after_library_change`), the end of a sync that wrote designs
/// (`on_mirror_done`), the RI range worker when it stored a range, and the Compute RI Ranges
/// batch when it ends. Does nothing while that page is not on screen.
pub(in crate::gui) fn designs_changed() {
    if let Some(host) = host() {
        ask_for_shown(&host);
    }
}

/// Asks for the designs that work in the material of the details page, while it is on screen.
fn ask_for_shown(host: &Host) {
    if host.window.window().is_visible() && host.session.borrow().page() == session::Page::Details {
        let ri = host.session.borrow().selected_ri();
        designs::ask(host, ri);
    }
}

/// The window once created (it may be hidden). UI harness and tests only.
#[cfg(any(test, feature = "ui-harness"))]
pub fn harness_window() -> Option<MaterialReferenceWindow> {
    host().map(|host| host.window.clone_strong())
}

/// How often the window built its rows, asked for a page and built the weight alone. UI
/// harness only.
#[cfg(feature = "ui-harness")]
pub fn harness_work() -> Option<(u32, u32, u32)> {
    host().map(|host| {
        let work = host.work.get();
        (work.rows, work.pages, work.weights)
    })
}

/// What a change of the custom materials does to the window. UI harness only.
#[cfg(feature = "ui-harness")]
pub fn harness_materials_changed() {
    materials_changed();
}

/// The entry of the page with the key `key`.
fn known_variant<'a>(detail: &'a MaterialDetail, key: &str) -> Option<&'a VariantDetail> {
    detail.variants.iter().find(|variant| variant.key == key)
}

/// The custom materials with their specific gravities and the gem data the user entered for
/// them.
struct CustomMaterials {
    /// The custom materials.
    materials: Arc<Vec<GemMaterial>>,
    /// Each custom material's specific gravity, by name.
    specific_gravity: Arc<Vec<(String, f64)>>,
    /// The gem data entered for each custom material, by name.
    gem_data: Arc<Vec<(String, CustomGemData)>>,
}

/// The custom materials, their specific gravities and the gem data the user entered for them, as
/// the render context holds them now.
fn custom_materials(deps: &Deps) -> CustomMaterials {
    let ctx = deps
        .render_ctx
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    CustomMaterials {
        materials: Arc::clone(&ctx.custom_materials),
        specific_gravity: Arc::clone(&ctx.custom_material_specific_gravity),
        gem_data: Arc::clone(&ctx.custom_material_gem_data),
    }
}

/// The stored spelling of the user's own material `name`, `None` for any other material.
fn custom_name_of(deps: &Deps, name: &str) -> Option<String> {
    let name = name.trim();
    RenderContext::lock(&deps.render_ctx)
        .custom_materials
        .iter()
        .find(|material| material.name.eq_ignore_ascii_case(name))
        .map(|material| material.name.clone())
}

/// The table rows of every built-in and custom material.
fn build_rows(deps: &Deps) -> Vec<ReferenceRow> {
    let CustomMaterials {
        materials: custom,
        specific_gravity: custom_sg,
        gem_data: custom_gem,
    } = custom_materials(deps);
    let catalogue = MaterialCatalogue::build_with_sg(&custom, &custom_sg);
    let lookup = EditorMaterialLookup::new(&custom);
    reference_rows(&catalogue, &lookup, &custom_gem)
}

/// Opens the window (creating it on first use), or focuses it when it is open, on the table with
/// `requested` selected and in view. An empty name selects the current material: the open
/// design's, else the one the viewport shows.
pub(in crate::gui) fn open(requested: &str) {
    let Some(deps) = deps() else {
        return;
    };
    let Some(ui) = deps.ui.upgrade() else {
        return;
    };
    let Some(host) = ensure_host(&ui) else {
        return;
    };
    let name = if requested.trim().is_empty() {
        actions::current_material(&ui)
    } else {
        requested.trim().to_owned()
    };
    // A page asked for before must not open over the table later.
    host.withdraw_page();
    host.session.borrow_mut().back();
    refresh::rows(&host, &deps);
    let selection = host.session.borrow_mut().select(&name);
    if matches!(selection, Selection::Selected { view_changed: true }) {
        host.session.borrow().prefs().save();
    }
    *host.detail.borrow_mut() = None;
    let model = host.window.global::<MaterialReferenceModel>();
    push::push_table(&model, &host.session.borrow());
    model.set_reveal_request(model.get_reveal_request().wrapping_add(1));
    if let Err(error) = window_front::show_in_front(&host.window) {
        warn!("Could not show the Material Reference window: {error}");
        show_toast(
            &ui,
            "Could not open the Material Reference window.",
            MessageKind::Error,
        );
    }
}

/// The window, created and wired on first use.
fn ensure_host(ui: &MainWindow) -> Option<Rc<Host>> {
    if let Some(host) = host() {
        return Some(host);
    }
    let window = match MaterialReferenceWindow::new() {
        Ok(window) => window,
        Err(error) => {
            warn!("Could not create the Material Reference window: {error}");
            show_toast(
                ui,
                "Could not open the Material Reference window.",
                MessageKind::Error,
            );
            return None;
        }
    };
    crate::gui::keyboard_home::watch(&window);
    let weak = window.as_weak();
    window.window().on_close_requested(move || {
        if let Some(window) = weak.upgrade() {
            if let Some(host) = host() {
                host.withdraw_page();
            }
            crate::gui::keyboard_home::hidden(&window);
        }
        slint::CloseRequestResponse::HideWindow
    });
    crate::gui::messages::install(&window);
    crate::gui::help::wire_help_buttons(&window, &ui.as_weak());
    // Starts in the current theme and follows later changes.
    crate::gui::preferences::bind_window_theme(&window);
    push::push_fixed_texts(&window.global::<MaterialReferenceModel>());
    let session = Session::new(Vec::new(), ViewPrefs::load());
    let host = Rc::new(Host::new(window, session));
    register_callbacks(&host);
    link_designs(&host.window, ui);
    HOST.set(Some(Rc::clone(&host)));
    Some(host)
}

/// Answers in the reference window while it is visible, else in the working window.
fn answer(host: Option<&Host>, ui: &MainWindow, text: &str, kind: MessageKind) {
    if let Some(host) = host.filter(|host| host.window.window().is_visible()) {
        messages::tell_in(&host.window, text, kind);
    } else {
        show_toast(ui, text, kind);
    }
}

/// Runs `f` with the window and the main window, if both still exist.
fn with_host(f: impl FnOnce(&Host, &MainWindow)) {
    let (Some(host), Some(deps)) = (host(), deps()) else {
        return;
    };
    let Some(ui) = deps.ui.upgrade() else {
        return;
    };
    f(&host, &ui);
}

/// Pushes the table and saves the view.
fn table_changed(host: &Host) {
    let session = host.session.borrow();
    session.prefs().save();
    push::push_table(&host.window.global::<MaterialReferenceModel>(), &session);
}

/// Registers the table's callbacks: sort, filter, search, scale, choosing and opening a row.
fn register_table_callbacks(model: &MaterialReferenceModel<'_>) {
    model.on_row_selected(|index| {
        with_host(|host, _| {
            let Ok(index) = usize::try_from(index) else {
                return;
            };
            let leaves_opening = host.opening_page.get().is_some()
                && host.session.borrow().selected_index() != Some(index);
            if host.session.borrow_mut().select_row(index) {
                if leaves_opening {
                    host.withdraw_page();
                }
                push::push_selection(
                    &host.window.global::<MaterialReferenceModel>(),
                    &host.session.borrow(),
                );
            }
        });
    });
    model.on_sort_clicked(|index| {
        with_host(|host, _| {
            if let Some(column) = column_from_index(index) {
                host.session.borrow_mut().click_sort(column);
                table_changed(host);
            }
        });
    });
    model.on_filter_chosen(|index| {
        with_host(|host, _| {
            if let Some(filter) = filter_from_index(index) {
                host.session.borrow_mut().set_filter(filter);
                table_changed(host);
            }
        });
    });
    model.on_query_edited(|query| {
        with_host(|host, _| {
            host.session.borrow_mut().set_query(query.as_str());
            table_changed(host);
        });
    });
    model.on_scale_chosen(|blue_to_green| {
        with_host(|host, _| {
            host.session.borrow_mut().set_scale(if blue_to_green {
                DispersionScale::BG
            } else {
                DispersionScale::FC
            });
            table_changed(host);
        });
    });
    model.on_row_opened(|index| {
        with_host(|host, ui| {
            let Ok(index) = usize::try_from(index) else {
                return;
            };
            let Some(name) = host.session.borrow().name_at(index) else {
                return;
            };
            host.session.borrow_mut().select(&name);
            push::push_selection(
                &host.window.global::<MaterialReferenceModel>(),
                &host.session.borrow(),
            );
            refresh::page(host, ui, Then::Open);
        });
    });
    model.on_back(|| {
        with_host(|host, _| {
            host.withdraw_page();
            host.session.borrow_mut().back();
            push::push_table(
                &host.window.global::<MaterialReferenceModel>(),
                &host.session.borrow(),
            );
        });
    });
}

/// Opens the design `id` of "Designs that work here" in the main window's library. The id is one
/// of the local library, so nothing opens while a remote library shows.
fn open_design(window: &MaterialReferenceWindow, ui: &MainWindow, id: i32) {
    if ui.global::<RemoteWorkerModel>().get_library_is_remote() {
        messages::tell_in(window, LOCAL_DESIGNS_ONLY, MessageKind::Info);
        return;
    }
    ui.global::<LibraryModel>().invoke_select_diagram(id);
    window_front::bring_main_forward(ui);
}

/// Opens the Compute RI Ranges dialog in the main window.
fn open_ri_batch(ui: &MainWindow) {
    ui.global::<RiBatchModel>().invoke_open_batch();
    window_front::bring_main_forward(ui);
}

/// Registers the details page's callbacks: close, copy, preview, variants and the spectrum mode.
fn register_detail_callbacks(model: &MaterialReferenceModel<'_>) {
    // Escape: the same as the title bar's close button.
    model.on_close(|| {
        with_host(|host, _| {
            host.withdraw_page();
            crate::gui::keyboard_home::hidden(&host.window);
            let _ = host.window.hide();
        });
    });
    model.on_copy_table(|| {
        with_host(|host, ui| {
            let (text, count) = host.session.borrow().copy_text();
            copy_to_clipboard_with_toast(ui, text, copied_text(count));
        });
    });
    model.on_preview_as(|name| with_host(|_, ui| actions::preview_as(ui, name.as_str())));
    model.on_duplicate_as_custom(|name| {
        let Some(deps) = deps() else {
            return;
        };
        let custom = custom_name_of(&deps, name.as_str());
        with_host(|host, ui| {
            actions::duplicate_as_custom(Some(host), ui, name.as_str(), custom.as_deref());
        });
    });
    model.on_edit_material(|name| {
        let Some(deps) = deps() else {
            return;
        };
        let custom = custom_name_of(&deps, name.as_str());
        with_host(|host, ui| actions::edit_material(Some(host), ui, custom.as_deref()));
    });
    model.on_variant_selected(|key| {
        with_host(|host, ui| {
            let listed = host
                .detail
                .borrow()
                .as_ref()
                .is_some_and(|detail| known_variant(&detail.view, &key).is_some());
            if !listed {
                return;
            }
            host.session.borrow_mut().set_variant_key(&key);
            refresh::page(host, ui, Then::Stay);
        });
    });
    model.on_use_variant(|key| {
        with_host(|host, ui| {
            let Some(deps) = deps() else {
                return;
            };
            let name = host
                .detail
                .borrow()
                .as_ref()
                .map(|detail| detail.view.name.clone());
            let Some(name) = name else {
                return;
            };
            let materials = custom_materials(&deps).materials;
            let lookup = EditorMaterialLookup::new(&materials);
            let Some(material) = pleochroma_cut_core::MaterialLookup::lookup(&lookup, &name) else {
                answer(
                    Some(host),
                    ui,
                    "This material is no longer available.",
                    MessageKind::Warning,
                );
                refresh::page(host, ui, Then::Stay);
                return;
            };
            actions::use_variant(host, ui, material, &key);
        });
    });
    model.on_design_clicked(|id| with_host(|host, ui| open_design(&host.window, ui, id)));
    model.on_compute_ri_ranges(|| with_host(|_, ui| open_ri_batch(ui)));
    model.on_spectrum_mode(|mode| {
        with_host(|host, ui| {
            host.session.borrow_mut().set_transmission(mode == 1);
            if let Some(detail) = host.detail.borrow().as_ref() {
                let model = host.window.global::<MaterialReferenceModel>();
                push::push_detail(&model, &detail.view, mode == 1, actions::design_is_open(ui));
            }
        });
    });
}

/// Registers the window's callbacks, once, when the window is created.
fn register_callbacks(host: &Host) {
    let model = host.window.global::<MaterialReferenceModel>();
    register_table_callbacks(&model);
    register_detail_callbacks(&model);
}
