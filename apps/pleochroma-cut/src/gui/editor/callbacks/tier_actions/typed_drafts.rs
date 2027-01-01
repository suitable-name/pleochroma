//! Text typed into a field and not entered yet: the handlers of the Slint global `TypedDrafts`.
//!
//! A draft has an id (`kind` or `kind:key`), and each kind has one owner that reads the saved
//! text and applies a typed one (`owners`). The store (`store`) is held by the window's handlers
//! only.

mod owners;
mod store;
#[cfg(test)]
mod tests;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use slint::{ComponentHandle, SharedString};

use self::{
    owners::{OWNERS, owner_of},
    store::{DraftCommit, DraftStore, Pass, Told, commit_one, settle_pass},
};
use super::settle::Settled;
use crate::{
    EditorModel, MainWindow, TierCommit, TypedDrafts,
    gui::{messages::MessageKind, show_toast},
};

/// Told when the Tier form's change cannot be saved and nothing else said why.
const FORM_CONFLICT_TEXT: &str = "The Tier form holds a change that no longer fits the design. \
                                  Open the Tier tab and choose Reload From Design or Keep Draft.";

#[derive(Default)]
struct Drafts {
    store: RefCell<DraftStore>,
    /// A settle step is running: it never starts inside itself.
    settling: Cell<bool>,
}

/// Holds [`Drafts::settling`] until it is dropped.
struct Settling<'a>(&'a Cell<bool>);

impl<'a> Settling<'a> {
    /// `None` when a settle step is running already.
    const fn enter(flag: &'a Cell<bool>) -> Option<Self> {
        if flag.replace(true) {
            None
        } else {
            Some(Self(flag))
        }
    }
}

impl Drop for Settling<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

/// Runs `change` on the store and counts `revision` up when the store is different after it.
fn changing<T>(
    ui: &MainWindow,
    drafts: &Drafts,
    change: impl FnOnce(&RefCell<DraftStore>) -> T,
) -> T {
    let before = drafts.store.borrow().clone();
    let result = change(&drafts.store);
    if *drafts.store.borrow() != before {
        let model = ui.global::<TypedDrafts>();
        model.set_revision(model.get_revision().wrapping_add(1));
    }
    result
}

fn saved_of(ui: &MainWindow, id: &str) -> Option<SharedString> {
    let (owner, key) = owner_of(id)?;
    (owner.saved)(ui, key)
}

fn apply_to(ui: &MainWindow, id: &str, text: SharedString) -> SharedString {
    owner_of(id).map_or_else(SharedString::new, |(owner, key)| {
        (owner.commit)(ui, key, text)
    })
}

fn tell(ui: &MainWindow, told: &Told<'_>) {
    match told {
        Told::Refused(sentence) => show_toast(ui, sentence, MessageKind::Error),
        Told::Gone(id) => {
            if let Some((owner, _)) = owner_of(id) {
                show_toast(ui, owner.gone, MessageKind::Warning);
            }
        }
    }
}

/// `TypedDrafts.commit`: `true` when nothing is left of the draft.
fn commit_draft(ui: &MainWindow, drafts: &Drafts, id: &str, again: bool) -> bool {
    let outcome = changing(ui, drafts, |store| {
        commit_one(
            store,
            id,
            again,
            |id| saved_of(ui, id),
            |id, text| apply_to(ui, id, text),
        )
    });
    match outcome {
        DraftCommit::Refused(sentence) => {
            tell(ui, &Told::Refused(&sentence));
            false
        }
        DraftCommit::StillRefused => false,
        DraftCommit::Gone => {
            tell(ui, &Told::Gone(id));
            true
        }
        DraftCommit::Nothing | DraftCommit::Applied => true,
    }
}

/// `TypedDrafts.settle`: the Tier form, then every draft. The first refusal stops.
fn settle(ui: &MainWindow, drafts: &Drafts) -> Settled {
    let Some(_running) = Settling::enter(&drafts.settling) else {
        return Settled::Done;
    };
    if ui.global::<TierCommit>().invoke_settle() == Settled::Refused.code() {
        // A conflict, not a bad field: nothing was told yet.
        if ui.global::<EditorModel>().get_tier_form_error().is_empty() {
            show_toast(ui, FORM_CONFLICT_TEXT, MessageKind::Error);
        }
        return Settled::Refused;
    }
    if run_pass(ui, drafts, true, true, "") {
        Settled::Done
    } else {
        Settled::Refused
    }
}

/// One pass over every draft in the order of `OWNERS`; `true` when no text was refused.
fn run_pass(ui: &MainWindow, drafts: &Drafts, again: bool, stop: bool, skip: &str) -> bool {
    let kinds: Vec<&str> = OWNERS.iter().map(|owner| owner.kind).collect();
    let pass = Pass {
        kinds: &kinds,
        again,
        stop,
        skip,
    };
    changing(ui, drafts, |store| {
        settle_pass(
            store,
            &pass,
            |id| saved_of(ui, id),
            |id, text| apply_to(ui, id, text),
            |told| tell(ui, &told),
        )
    })
}

/// `TypedDrafts.settle_removed`: what was typed into fields that are gone.
///
/// No action waits, so a text refused before is not tried or told again, a refusal does not stop
/// the others, and the draft of the field that only scrolled away (`kept_open`) stays.
fn settle_removed(ui: &MainWindow, drafts: &Drafts) {
    let Some(_running) = Settling::enter(&drafts.settling) else {
        return;
    };
    let model = ui.global::<EditorModel>();
    // With an error still on the form, asking it again would only repeat the message.
    if model.get_tier_form_error().is_empty() {
        let conflict_told = model.get_tier_form_conflict_pending();
        if ui.global::<TierCommit>().invoke_settle() == Settled::Refused.code()
            && !conflict_told
            && model.get_tier_form_error().is_empty()
        {
            show_toast(ui, FORM_CONFLICT_TEXT, MessageKind::Error);
        }
    }
    let kept = ui.global::<TypedDrafts>().get_kept_open();
    run_pass(ui, drafts, false, false, &kept);
}

/// Wires the global `TypedDrafts` of `ui` to a store of its own.
pub(in crate::gui::editor) fn setup_typed_drafts(ui: &MainWindow) {
    let drafts = Rc::new(Drafts::default());
    let model = ui.global::<TypedDrafts>();

    let (held, weak) = (Rc::clone(&drafts), ui.as_weak());
    model.on_stage(move |id, text, saved| {
        // Nothing could apply a kind without an owner, so it is not kept.
        let Some(ui) = weak.upgrade().filter(|_| owner_of(&id).is_some()) else {
            return;
        };
        changing(&ui, &held, |store| {
            store.borrow_mut().stage(&id, text, saved);
        });
    });
    let (held, weak) = (Rc::clone(&drafts), ui.as_weak());
    model.on_commit(move |id, again| {
        weak.upgrade()
            .is_none_or(|ui| commit_draft(&ui, &held, &id, again))
    });
    let (held, weak) = (Rc::clone(&drafts), ui.as_weak());
    model.on_discard(move |id| {
        if let Some(ui) = weak.upgrade() {
            changing(&ui, &held, |store| store.borrow_mut().discard(&id));
        }
    });
    let (held, weak) = (Rc::clone(&drafts), ui.as_weak());
    model.on_follow(move |id, saved| {
        if let Some(ui) = weak.upgrade() {
            changing(&ui, &held, |store| store.borrow_mut().follow(&id, &saved));
        }
    });
    let (held, weak) = (Rc::clone(&drafts), ui.as_weak());
    model.on_discard_all(move || {
        if let Some(ui) = weak.upgrade() {
            changing(&ui, &held, |store| store.borrow_mut().clear());
            // A saved tier's pending change is typed text too.
            ui.global::<TierCommit>().invoke_discard();
        }
    });
    let (held, weak) = (Rc::clone(&drafts), ui.as_weak());
    model.on_settle_removed(move || {
        if let Some(ui) = weak.upgrade() {
            settle_removed(&ui, &held);
        }
    });
    let (held, weak) = (Rc::clone(&drafts), ui.as_weak());
    model.on_settle(move || {
        weak.upgrade()
            .map_or(Settled::Done, |ui| settle(&ui, &held))
            .code()
    });
    // The last argument is `revision`: it only makes a binding run again.
    let held = Rc::clone(&drafts);
    model.on_text(move |id, saved, _| held.store.borrow().text(&id, saved));
    model.on_problem(move |id, _| drafts.store.borrow().problem(&id));
}
