//! The material editor dialog's draft state of one main window.
//!
//! The dialog holds, while it is open: the revision of the material it displayed, the save that
//! waits for an answer about overwriting, the physics state its color section edits, the
//! seven-band color the L*C*h editor solved (and the color the dialog opened with, so a pattern
//! color can tell whether the cutter changed it, and the color behind the "Keep" swatch). One [`DraftSession`] is built when the window's
//! callbacks are wired and handed to every caller that reads or writes it (the dialog callbacks,
//! the physics callbacks, the Color Pattern editor and the editor's color callbacks), so two main
//! windows never share a draft. The drafts end when the dialog closes.

use super::{
    custom_materials::{
        save::CustomMaterialForm,
        transaction::{DraftRevision, EditorSource},
    },
    dialog_color::{DialogColor, KeptColor},
    physics_ui::SharedState,
};
use pleochroma_editor::material_editor::{KeptFrom, color_index_for_absorption_rgb};
use std::{
    any::Any,
    cell::RefCell,
    rc::{Rc, Weak as RcWeak},
    sync::{Arc, Mutex, PoisonError, Weak},
};

/// What one dialog holds. Reached through [`DraftSession::with_drafts`].
#[derive(Default)]
pub(super) struct Drafts {
    /// What the dialog was filled from, with the revision of the material it displayed.
    pub(super) source: EditorSource,
    /// The save that waits for the answer to the overwrite question, with the destination it
    /// was asked about.
    pub(super) asked: Option<(Box<CustomMaterialForm>, DraftRevision)>,
    /// Whether the dialog's values are being read.
    pub(super) opening: bool,
}

#[derive(Default)]
struct Inner {
    drafts: Drafts,
    last_typed_name: Option<slint::SharedString>,
    physics: Weak<Mutex<super::physics_state::PhysicsState>>,
    baseline: DialogColor,
    color: DialogColor,
    /// The last whole color without a swatch of its own, which "Keep" puts back.
    kept: Option<KeptColor>,
    /// The window's Color Pattern editor, once it was opened (its type is private to
    /// `gui::color_pattern`, which downcasts it).
    pattern_host: Option<Rc<dyn Any>>,
    /// The handles the Color Pattern editor saves into (the same module's type).
    pattern_handles: Option<Rc<dyn Any>>,
}

/// The draft state of one main window's material editor; cheap to clone into each closure.
///
/// It also carries the window's Color Pattern editor and the handles that editor opens with, so
/// each main window has its own and no thread-local holds them.
#[derive(Clone, Default)]
pub struct DraftSession(Rc<RefCell<Inner>>);

/// A [`DraftSession`] that does not keep the session alive: for closures the Color Pattern editor
/// owns itself (a strong handle there would be a reference cycle through the stored editor).
#[derive(Clone)]
pub struct WeakDraftSession(RcWeak<RefCell<Inner>>);

impl WeakDraftSession {
    /// The session, or `None` once its main window's callbacks are gone.
    #[must_use]
    pub fn upgrade(&self) -> Option<DraftSession> {
        self.0.upgrade().map(DraftSession)
    }
}

impl DraftSession {
    /// A handle that keeps nothing alive.
    #[must_use]
    pub fn downgrade(&self) -> WeakDraftSession {
        WeakDraftSession(Rc::downgrade(&self.0))
    }

    /// The Color Pattern editor of this window, if one was created.
    #[must_use]
    pub fn pattern_host(&self) -> Option<Rc<dyn Any>> {
        self.0.borrow().pattern_host.clone()
    }

    /// Stores (or, with `None`, takes away) the Color Pattern editor; the one it replaces is
    /// returned, so the caller drops it with no borrow held.
    pub fn replace_pattern_host(&self, host: Option<Rc<dyn Any>>) -> Option<Rc<dyn Any>> {
        std::mem::replace(&mut self.0.borrow_mut().pattern_host, host)
    }

    /// The handles the Color Pattern editor opens with, if the dialog's callbacks were set up.
    #[must_use]
    pub fn pattern_handles(&self) -> Option<Rc<dyn Any>> {
        self.0.borrow().pattern_handles.clone()
    }

    /// Stores the handles the Color Pattern editor opens with.
    pub fn set_pattern_handles(&self, handles: Rc<dyn Any>) {
        let old = self.0.borrow_mut().pattern_handles.replace(handles);
        drop(old);
    }

    /// The color the dialog holds now.
    #[must_use]
    pub fn color(&self) -> DialogColor {
        self.0.borrow().color.clone()
    }

    /// Holds the color of an editor "Apply color". It is the kept one too, unless its triple has a
    /// swatch and it has no rows.
    pub fn hold_pick(&self, color: DialogColor) {
        let on_a_swatch = color.bands.is_none()
            && color.rays.is_none()
            && color
                .triple
                .is_some_and(|triple| color_index_for_absorption_rgb(triple).is_some());
        let mut inner = self.0.borrow_mut();
        if !on_a_swatch {
            inner.kept = Some(KeptColor {
                color: color.clone(),
                from: KeptFrom::Picked,
            });
        }
        inner.color = color;
    }

    /// A preset swatch was chosen (see [`DialogColor::preset_chosen`]).
    pub fn preset_chosen(&self, triple: [f32; 3]) {
        self.0.borrow_mut().color.preset_chosen(triple);
    }

    /// Holds `color` as both the dialog's color and the color it opened with. With `from` it is
    /// the kept color too, else there is none.
    pub(super) fn open_with_color(&self, color: DialogColor, from: Option<KeptFrom>) {
        let mut inner = self.0.borrow_mut();
        inner.kept = from.map(|from| KeptColor {
            color: color.clone(),
            from,
        });
        inner.baseline = color.clone();
        inner.color = color;
    }

    /// The color of the material's physics recipe, kept when nothing else is.
    pub(super) fn offer_recipe(&self, rgb: [f32; 3]) {
        let mut inner = self.0.borrow_mut();
        if inner.kept.is_none() {
            inner.kept = Some(recipe_color(rgb));
        }
    }

    /// The recipe's color became the material's: it is held and kept, without rows.
    pub(super) fn hold_recipe(&self, rgb: [f32; 3]) {
        let kept = recipe_color(rgb);
        let mut inner = self.0.borrow_mut();
        inner.color = kept.color.clone();
        inner.kept = Some(kept);
    }

    /// Puts the kept color back and returns it; `None` when there is none.
    pub(super) fn choose_keep(&self) -> Option<DialogColor> {
        let mut inner = self.0.borrow_mut();
        let color = inner.kept.as_ref()?.color.clone();
        inner.color = color.clone();
        Some(color)
    }

    /// Where the kept color comes from.
    pub(super) fn kept_from(&self) -> Option<KeptFrom> {
        self.0.borrow().kept.as_ref().map(|kept| kept.from)
    }

    /// Remembers the physics state the dialog edits (weakly: the callbacks own it).
    pub(super) fn remember_physics(&self, state: &SharedState) {
        self.0.borrow_mut().physics = Arc::downgrade(state);
    }

    /// Remembers the name independently of the drafts a worker takes.
    pub(super) fn note_typed_name(&self, name: slint::SharedString) {
        self.0.borrow_mut().last_typed_name = Some(name);
    }

    /// The last name passed by the open dialog, including its initial name.
    pub(super) fn last_typed_name(&self) -> Option<slint::SharedString> {
        self.0.borrow().last_typed_name.clone()
    }

    /// Ends the drafts with the dialog: its connections to the library close. The physics
    /// state and the Color Pattern editor stay.
    pub(super) fn clear(&self) {
        let drafts = {
            let mut inner = self.0.borrow_mut();
            inner.baseline = DialogColor::default();
            inner.color = DialogColor::default();
            inner.kept = None;
            inner.last_typed_name = None;
            std::mem::take(&mut inner.drafts)
        };
        drop(drafts);
    }

    /// Runs `edit` on the drafts. Do not call back into the session from `edit`.
    pub(super) fn with_drafts<R>(&self, edit: impl FnOnce(&mut Drafts) -> R) -> R {
        edit(&mut self.0.borrow_mut().drafts)
    }

    /// A pattern color was accepted. The dialog's color and the physics recipe are judged
    /// together: when the cutter changed neither, the pattern's color replaces both, else both are
    /// kept. The physics state to refresh is returned (`None` inside when that state is gone).
    /// Either way the new color is the one the dialog opens with from now on.
    pub(super) fn merge_pattern_color(&self, color: DialogColor) -> PatternColorMerge {
        // No borrow of the session is held while the state is locked.
        let physics = self.0.borrow().physics.upgrade();
        let recipe_changed = physics.as_ref().is_some_and(|state| {
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_dirty()
        });
        let unchanged = {
            let mut inner = self.0.borrow_mut();
            let unchanged = inner.color == inner.baseline && !recipe_changed;
            inner.baseline = color.clone();
            if unchanged {
                inner.kept = Some(KeptColor {
                    color: color.clone(),
                    from: KeptFrom::Saved,
                });
                inner.color = color;
            }
            unchanged
        };
        if let Some(state) = &physics {
            let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
            if unchanged {
                state.take_pattern_color();
            } else {
                state.rebase_on_pattern_color();
            }
        }
        if unchanged {
            PatternColorMerge::Replaced(physics)
        } else {
            PatternColorMerge::Kept(physics)
        }
    }
}

/// The kept color of a physics recipe: the triple alone.
fn recipe_color(rgb: [f32; 3]) -> KeptColor {
    KeptColor {
        color: DialogColor {
            triple: Some(rgb),
            ..DialogColor::default()
        },
        from: KeptFrom::Recipe,
    }
}

/// What accepting a pattern color did to the open dialog.
pub(super) enum PatternColorMerge {
    /// The cutter had changed the color or the recipe: both are kept; carries the physics state
    /// to refresh, when it is still alive.
    Kept(Option<SharedState>),
    /// The pattern's color replaced the opened one; carries the physics state to refresh, when it
    /// is still alive.
    Replaced(Option<SharedState>),
}

#[cfg(test)]
mod tests;
