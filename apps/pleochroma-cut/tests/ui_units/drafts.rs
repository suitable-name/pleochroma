//! The one stand-in for the draft store of `TypedDrafts`, for any unit.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

use pleochroma_cut_ui_units::{Calls, TypedDrafts};
use slint::{ComponentHandle, SharedString};

/// What the store holds for one id.
#[derive(Clone, Default)]
struct Draft {
    text: String,
    /// The saved text it was typed over.
    saved: String,
    reason: String,
}

/// The drafts by id, shared with the handlers.
type Held = Rc<RefCell<BTreeMap<String, Draft>>>;

/// What an accepted text of one id writes.
type Writer = Rc<dyn Fn(&str)>;

/// The stand-in store and the calls made to it.
pub struct Drafts {
    held: Held,
    /// What `commit` answers for an id that has a draft and no refusal of its own.
    pub answer: Rc<Cell<bool>>,
    /// The sentence a commit of an id is refused with.
    refusals: Rc<RefCell<BTreeMap<String, String>>>,
    writers: Rc<RefCell<BTreeMap<String, Writer>>>,
    pub staged: Calls<String>,
    pub committed: Calls<(String, bool)>,
    pub discarded: Calls<String>,
    pub followed: Calls<(String, String)>,
}

impl Drafts {
    /// Wires `drafts` to a new store. `changed` counts the unit's `revision` up; `applied` takes
    /// the text of an accepted commit.
    pub fn on(
        drafts: &TypedDrafts<'_>,
        changed: impl Fn() + 'static + Clone,
        applied: impl Fn(&str) + 'static,
    ) -> Self {
        let store = Self {
            held: Held::default(),
            answer: Rc::new(Cell::new(true)),
            refusals: Rc::default(),
            writers: Rc::default(),
            staged: Calls::default(),
            committed: Calls::default(),
            discarded: Calls::default(),
            followed: Calls::default(),
        };
        answer_reads(drafts, &store.held);
        store.answer_stage(drafts, changed.clone());
        store.answer_commit(drafts, changed.clone(), applied);
        let (held, up) = (Rc::clone(&store.held), changed.clone());
        let sink = store.discarded.sink();
        drafts.on_discard(move |id| {
            sink(id.to_string());
            held.borrow_mut().remove(id.as_str());
            up();
        });
        let held = Rc::clone(&store.held);
        let sink = store.followed.sink();
        drafts.on_follow(move |id, saved| {
            sink((id.to_string(), saved.to_string()));
            let stale = held
                .borrow()
                .get(id.as_str())
                .is_some_and(|draft| draft.saved != saved.as_str());
            if stale {
                held.borrow_mut().remove(id.as_str());
                changed();
            }
        });
        store
    }

    fn answer_stage(&self, drafts: &TypedDrafts<'_>, up: impl Fn() + 'static) {
        let held = Rc::clone(&self.held);
        let sink = self.staged.sink();
        drafts.on_stage(move |id, text, saved| {
            sink(text.to_string());
            if text == saved {
                held.borrow_mut().remove(id.as_str());
            } else {
                let draft = Draft {
                    text: text.to_string(),
                    saved: saved.to_string(),
                    reason: String::new(),
                };
                held.borrow_mut().insert(id.to_string(), draft);
            }
            up();
        });
    }

    fn answer_commit(
        &self,
        drafts: &TypedDrafts<'_>,
        up: impl Fn() + 'static,
        applied: impl Fn(&str) + 'static,
    ) {
        let held = Rc::clone(&self.held);
        let sink = self.committed.sink();
        let answers = Rc::clone(&self.answer);
        let refusals = Rc::clone(&self.refusals);
        let writers = Rc::clone(&self.writers);
        drafts.on_commit(move |id, again| {
            sink((id.to_string(), again));
            let found = held.borrow().get(id.as_str()).cloned();
            let Some(draft) = found else {
                return true;
            };
            let refusal = refusals.borrow().get(id.as_str()).cloned();
            let answer = refusal.is_none() && answers.get();
            if answer {
                held.borrow_mut().remove(id.as_str());
                applied(&draft.text);
                let writer = writers.borrow().get(id.as_str()).cloned();
                if let Some(write) = writer {
                    write(&draft.text);
                }
            } else if let Some(kept) = held.borrow_mut().get_mut(id.as_str()) {
                kept.reason = refusal.unwrap_or_else(|| "No.".to_owned());
            }
            up();
            answer
        });
    }

    /// From now on the typed text of `id` is refused with `sentence`.
    pub fn refuse(&self, id: &str, sentence: &str) {
        self.refusals
            .borrow_mut()
            .insert(id.to_owned(), sentence.to_owned());
    }

    /// The commits made since the last call, as `(id, again)`, in order.
    pub fn take_commits(&self) -> Vec<(String, bool)> {
        self.committed.take()
    }

    /// What an accepted text of `id` writes.
    pub fn on_saved(&self, id: &str, write: impl Fn(&str) + 'static) {
        self.writers
            .borrow_mut()
            .insert(id.to_owned(), Rc::new(write));
    }

    /// The text and the refusal of the draft of `id`, when there is one.
    pub fn holds(&self, id: &str) -> Option<(String, String)> {
        self.held
            .borrow()
            .get(id)
            .map(|draft| (draft.text.clone(), draft.reason.clone()))
    }
}

/// Answers the field's two questions from the store: the text to show and the refusal.
fn answer_reads(drafts: &TypedDrafts<'_>, held: &Held) {
    let texts = Rc::clone(held);
    drafts.on_text(move |id, saved, _| {
        texts
            .borrow()
            .get(id.as_str())
            .map_or(saved, |draft| draft.text.as_str().into())
    });
    let reasons = Rc::clone(held);
    drafts.on_problem(move |id, _| {
        reasons
            .borrow()
            .get(id.as_str())
            .map_or_else(SharedString::new, |draft| draft.reason.as_str().into())
    });
}

/// A draft store for a unit: it answers `text`, `problem`, `stage`, `discard`, `follow` and
/// `commit` of `TypedDrafts` and counts `revision` up with every change.
pub fn answer_drafts<C>(ui: &C) -> Drafts
where
    C: ComponentHandle + 'static,
    for<'a> TypedDrafts<'a>: slint::Global<'a, C>,
{
    let weak = ui.as_weak();
    Drafts::on(
        &ui.global::<TypedDrafts>(),
        move || {
            if let Some(ui) = weak.upgrade() {
                let drafts = ui.global::<TypedDrafts>();
                drafts.set_revision(drafts.get_revision() + 1);
            }
        },
        |_| {},
    )
}
