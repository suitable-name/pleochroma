//! What brings the window up to date, one function for each cause: the materials changed
//! ([`rows`], [`materials_changed`]), another page or variant is asked for ([`page`]), or the
//! open design moved ([`design_changed`]).
//!
//! A page is built from a [`PageAsked`] alone, on the vault desk, because it needs the saved
//! color variants of the library. [`land_page`] shows the answer on the window thread. A move
//! of the open design changes the weight line only, unless the stone width changed.

use super::{
    CustomMaterials, Host, ShownDetail, actions, build_rows, custom_materials, deps, designs, host,
    push, session::Page, with_host,
};
use crate::gui::{
    background::Lost,
    messages::{self, MessageKind},
    optics::color_variant_store::user_color_variants,
    vault_desk,
};
use crate::{MainWindow, MaterialReferenceModel, MaterialReferenceWindow};
use pleochroma::optics::materials::variants::ColorVariant;
use pleochroma_editor::{
    material_lookup::EditorMaterialLookup,
    material_reference::{
        DetailContext, DetailProblem, MaterialDetail, material_detail_for_variant, weight_of,
    },
};
use slint::ComponentHandle as _;
use std::time::Duration;
use tracing::warn;

/// Whether an arriving answer may bring the details page on screen.
#[derive(Debug, Clone, Copy)]
pub(super) enum Then {
    /// The cutter asked for the page: show it.
    Open,
    /// Refresh the page's content and keep the page on screen.
    Stay,
}

/// Which page an answer is for.
#[derive(Debug, Clone)]
pub(super) struct PageKey {
    /// The material's name.
    pub(super) name: String,
    /// The key of the color variant shown; empty for the Material Default.
    pub(super) variant_key: String,
}

/// Everything a page is built from.
struct PageAsked {
    /// The material's name.
    name: String,
    /// The key of the color variant to show.
    variant_key: String,
    /// The custom materials and what was entered for them.
    own: CustomMaterials,
    /// The stone width, millimeters; 0 without one.
    width_mm: f64,
    /// The finished volume of the open design, cubic millimeters.
    volume_mm3: Option<f64>,
}

/// What a move of the open design asks of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Follow {
    /// The window is hidden or shows the table.
    Nothing,
    /// The weight line and the button may differ.
    Weight,
    /// The stone width changed, and the colors with it.
    Page,
}

/// One kind of work the window did.
#[derive(Debug, Clone, Copy)]
enum Done {
    Rows,
    Page,
    Weight,
}

/// How often the window did each kind of work.
#[cfg(any(test, feature = "ui-harness"))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Work {
    /// The rows of the table were built.
    pub(super) rows: u32,
    /// A page was asked for.
    pub(super) pages: u32,
    /// The weight line alone was built.
    pub(super) weights: u32,
}

/// Counts `done`, in test and harness builds.
#[cfg(any(test, feature = "ui-harness"))]
fn count(host: &Host, done: Done) {
    let mut work = host.work.get();
    match done {
        Done::Rows => work.rows += 1,
        Done::Page => work.pages += 1,
        Done::Weight => work.weights += 1,
    }
    host.work.set(work);
}

/// The shipped app counts nothing.
#[cfg(not(any(test, feature = "ui-harness")))]
const fn count(_host: &Host, _done: Done) {}

/// Builds the rows of every material and pushes the table.
pub(super) fn rows(host: &Host, deps: &super::Deps) {
    count(host, Done::Rows);
    let rows = build_rows(deps);
    host.session.borrow_mut().set_rows(rows);
    if host.session.borrow().selected().is_none() {
        *host.detail.borrow_mut() = None;
    }
    push::push_table(
        &host.window.global::<MaterialReferenceModel>(),
        &host.session.borrow(),
    );
}

/// The custom materials, their patterns or zones changed. Every writer of
/// `RenderContext::custom_materials` ends in it.
pub(in crate::gui) fn materials_changed() {
    with_host(|host, ui| {
        if !host.window.window().is_visible() {
            return;
        }
        let Some(deps) = deps() else {
            return;
        };
        let opening = host.opening_page.get().is_some();
        let wanted = {
            let session = host.session.borrow();
            if opening || session.page() == Page::Details {
                session.selected().map(str::to_owned)
            } else {
                None
            }
        };
        rows(host, &deps);
        if let Some(name) = wanted
            && host.session.borrow().selected().is_none()
        {
            host.withdraw_page();
            tell_detail_problem(host, &name, DetailProblem::NotInCatalogue);
            return;
        }
        if opening {
            page(host, ui, Then::Open);
            return;
        }
        if host.session.borrow().page() != Page::Details {
            return;
        }
        page(host, ui, Then::Stay);
        // The list of designs depends on the index alone: ask only when that moved.
        let ri = host.session.borrow().selected_ri();
        let shown_for = host.designs.shown_for.get();
        let moved = ri.map_or_else(
            || shown_for.is_some(),
            |ri| designs::shows_waiting(shown_for, ri),
        );
        if moved {
            designs::ask(host, ri);
        }
    });
}

/// The stone width and finished volume used to build a details page.
#[derive(Clone, Copy)]
pub(super) struct DesignMeasure {
    width_mm: f64,
    volume_mm3: Option<f64>,
}

impl DesignMeasure {
    /// Whether either input has moved since a page was requested.
    fn differs(self, previous: Self) -> bool {
        self.width_mm.to_bits() != previous.width_mm.to_bits()
            || self.volume_mm3.map(f64::to_bits) != previous.volume_mm3.map(f64::to_bits)
    }
}

/// The stone width and the finished volume of the open design, as the page takes them.
fn design_measure(ui: &MainWindow) -> DesignMeasure {
    let measurement = actions::design_is_open(ui)
        .then(crate::gui::editor::reference_volume_mm3)
        .flatten();
    let (width_mm, volume_mm3) = match measurement {
        Some((width, volume)) => (width, Some(volume)),
        None => (actions::design_width_mm(ui), None),
    };
    DesignMeasure { width_mm, volume_mm3 }
}

/// What the page of `name` is built for besides the material.
fn context_for(
    own: &CustomMaterials,
    name: &str,
    width_mm: f64,
    volume_mm3: Option<f64>,
    user_variants: Vec<ColorVariant>,
) -> DetailContext {
    DetailContext {
        stone_width_mm: width_mm,
        custom_gem: own
            .gem_data
            .iter()
            .find(|(gem_name, _)| gem_name.eq_ignore_ascii_case(name))
            .map(|(_, data)| data.clone()),
        custom_sg: own
            .specific_gravity
            .iter()
            .find(|(sg_name, _)| sg_name.eq_ignore_ascii_case(name))
            .map(|(_, sg)| *sg),
        user_variants,
        design_volume: volume_mm3,
    }
}

/// The page `asked` for, with the saved variants `saved`. It reads no window and takes no lock.
fn build_page(asked: &PageAsked, saved: Vec<ColorVariant>) -> Result<ShownDetail, DetailProblem> {
    let lookup = EditorMaterialLookup::new(&asked.own.materials);
    let context = context_for(
        &asked.own,
        &asked.name,
        asked.width_mm,
        asked.volume_mm3,
        saved,
    );
    let mut view =
        material_detail_for_variant(&asked.name, &lookup, &context, &asked.variant_key)?;
    disambiguate_variant_labels(&mut view);
    Ok(ShownDetail {
        view,
        saved_variants: context.user_variants,
        width_mm: asked.width_mm,
    })
}

/// A saved variant whose label another variant has too says its key.
pub(super) fn disambiguate_variant_labels(detail: &mut MaterialDetail) {
    let variants = &mut detail.variants;
    let labels: Vec<_> = variants
        .iter()
        .map(|variant| variant.label.to_ascii_lowercase())
        .collect();
    for (index, variant) in variants.iter_mut().enumerate() {
        if variant.user
            && labels
                .iter()
                .filter(|label| *label == &labels[index])
                .count()
                > 1
        {
            variant.label = format!("{} · saved ({})", variant.label, variant.key);
        }
    }
}

/// Asks for the page of the selected material and variant. A newer question replaces this one.
pub(super) fn page(host: &Host, ui: &MainWindow, then: Then) {
    let Some(deps) = deps() else {
        return;
    };
    let (name, variant_key) = {
        let session = host.session.borrow();
        (
            session.selected().map(str::to_owned),
            session.variant_key().to_owned(),
        )
    };
    let Some(name) = name else {
        host.withdraw_page();
        *host.detail.borrow_mut() = None;
        host.session.borrow_mut().back();
        push::push_table(
            &host.window.global::<MaterialReferenceModel>(),
            &host.session.borrow(),
        );
        return;
    };
    count(host, Done::Page);
    let measure = design_measure(ui);
    host.opening_page.set(matches!(then, Then::Open).then_some(measure));
    let DesignMeasure { width_mm, volume_mm3 } = measure;
    let key = PageKey {
        name: name.clone(),
        variant_key: variant_key.clone(),
    };
    let asked = PageAsked {
        name,
        variant_key,
        own: custom_materials(&deps),
        width_mm,
        volume_mm3,
    };
    vault_desk::read(
        &host.window,
        host.page_question.ask(),
        move |vault| {
            let saved = vault
                .read(|db| user_color_variants(db, &asked.name))
                .unwrap_or_else(|error| {
                    warn!("Saved colors of '{}' could not be read: {error:#}", asked.name);
                    Vec::new()
                });
            build_page(&asked, saved)
        },
        move |_: &MaterialReferenceWindow, answer| {
            with_host(|host, ui| land_page(host, ui, &key, then, answer));
        },
    );
}

fn tell_detail_problem(host: &Host, name: &str, problem: DetailProblem) {
    messages::tell_in(&host.window, &problem.sentence(name), MessageKind::Warning);
}

/// Puts the answer for the page `asked` on the window: the page, or the table again with the
/// reason why there is none. An answer for a material or variant that is no longer selected
/// changes nothing.
pub(super) fn land_page(
    host: &Host,
    ui: &MainWindow,
    asked: &PageKey,
    then: Then,
    answer: Result<Result<ShownDetail, DetailProblem>, Lost>,
) {
    // The vault desk only delivers the newest answer, including a lost answer.
    let opening = if matches!(then, Then::Open) {
        host.opening_page.take()
    } else {
        None
    };
    {
        let session = host.session.borrow();
        if session.selected() != Some(asked.name.as_str())
            || session.variant_key() != asked.variant_key
        {
            return;
        }
    }
    if let Some(opening) = opening
        && matches!(&answer, Ok(Ok(_)))
        && design_measure(ui).differs(opening)
    {
        page(host, ui, Then::Open);
        return;
    }
    let model = host.window.global::<MaterialReferenceModel>();
    match answer {
        Ok(Ok(shown)) => {
            let transmission = host.session.borrow().transmission();
            push::push_detail(
                &model,
                &shown.view,
                transmission,
                actions::design_is_open(ui),
            );
            *host.detail.borrow_mut() = Some(shown);
            if matches!(then, Then::Open) {
                host.session.borrow_mut().show_details();
                model.set_page(1);
                let ri = host.session.borrow().selected_ri();
                designs::ask(host, ri);
            }
            // A solve may have landed while there was no page to tell.
            design_changed();
        }
        Ok(Err(problem)) => {
            *host.detail.borrow_mut() = None;
            host.session.borrow_mut().back();
            push::push_table(&model, &host.session.borrow());
            tell_detail_problem(host, &asked.name, problem);
        }
        Err(lost) => {
            messages::tell_in(
                &host.window,
                &lost.sentence("The details could not be shown"),
                MessageKind::Error,
            );
        }
    }
}

/// The open design, its solve or the owner of the picture changed. Many calls in one turn of
/// the event loop are one update, which runs when no borrow of the editor is held.
pub(in crate::gui) fn design_changed() {
    let Some(host) = host() else {
        return;
    };
    if !host.follow_pending.replace(true) {
        slint::Timer::single_shot(Duration::ZERO, || with_host(update));
    }
}

/// What a move of the open design asks of a window that shows a page built for `shown_width_mm`.
const fn follow(visible: bool, page: Page, shown_width_mm: f64, width_mm: f64) -> Follow {
    if !visible || matches!(page, Page::Table) {
        Follow::Nothing
    } else if shown_width_mm.to_bits() == width_mm.to_bits() {
        Follow::Weight
    } else {
        Follow::Page
    }
}

/// Does what the last moves of the open design ask for.
fn update(host: &Host, ui: &MainWindow) {
    host.follow_pending.set(false);
    let visible = host.window.window().is_visible();
    if let Some(opening) = host.opening_page.get() {
        if visible && design_measure(ui).differs(opening) {
            page(host, ui, Then::Open);
        }
        return;
    }
    let shown_width = host.detail.borrow().as_ref().map(|shown| shown.width_mm);
    let Some(shown_width) = shown_width else {
        return;
    };
    let on_screen = host.session.borrow().page();
    let DesignMeasure { width_mm, volume_mm3 } = design_measure(ui);
    match follow(visible, on_screen, shown_width, width_mm) {
        Follow::Nothing => {}
        Follow::Weight => weight(host, ui, width_mm, volume_mm3),
        Follow::Page => page(host, ui, Then::Stay),
    }
}

/// Builds and pushes the weight card and the "Use for Design" button alone.
fn weight(host: &Host, ui: &MainWindow, width_mm: f64, volume_mm3: Option<f64>) {
    let Some(deps) = deps() else {
        return;
    };
    let name = host.session.borrow().selected().map(str::to_owned);
    let Some(name) = name else {
        return;
    };
    let own = custom_materials(&deps);
    let lookup = EditorMaterialLookup::new(&own.materials);
    let context = context_for(&own, &name, width_mm, volume_mm3, Vec::new());
    let Some(weight) = weight_of(&name, &lookup, &context) else {
        return;
    };
    count(host, Done::Weight);
    let model = host.window.global::<MaterialReferenceModel>();
    let open = actions::design_is_open(ui);
    push::push_weight(&model, &weight, open);
    model.set_can_use_for_design(open);
    // The spectrum switch pushes the whole stored page again.
    if let Some(shown) = host.detail.borrow_mut().as_mut() {
        shown.view.weight = weight;
    }
}

#[cfg(test)]
mod tests;
