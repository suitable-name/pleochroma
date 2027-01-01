//! The typed drafts without a window: what is kept, when it is dropped and how it is applied.

use std::{cell::RefCell, collections::BTreeMap};

use slint::SharedString;

/// What was typed over one saved text.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Draft {
    /// The saved text the typing started from.
    base: SharedString,
    text: SharedString,
    /// Why `text` was refused; cleared by the next edit.
    refused: Option<SharedString>,
}

/// The drafts by id, `kind` or `kind:key`.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct DraftStore(BTreeMap<String, Draft>);

/// What applying one draft did.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum DraftCommit {
    /// There is nothing to apply.
    Nothing,
    Applied,
    /// The text was refused with this sentence and stays.
    Refused(SharedString),
    /// Refused before with this very text: not tried again, and already told.
    StillRefused,
    /// What the draft belonged to is gone, and the draft with it.
    Gone,
}

impl DraftStore {
    /// Keeps `text` typed over `saved`; typing the saved text again leaves nothing to apply.
    pub(super) fn stage(&mut self, id: &str, text: SharedString, saved: SharedString) {
        if text == saved {
            self.0.remove(id);
        } else if let Some(draft) = self.0.get_mut(id) {
            draft.text = text;
            draft.refused = None;
        } else {
            let draft = Draft {
                base: saved,
                text,
                refused: None,
            };
            self.0.insert(id.to_owned(), draft);
        }
    }

    /// What the field shows: the draft while the saved text is the one it was typed over.
    #[must_use]
    pub(super) fn text(&self, id: &str, saved: SharedString) -> SharedString {
        match self.0.get(id) {
            Some(draft) if draft.base == saved => draft.text.clone(),
            _ => saved,
        }
    }

    /// Why the draft was refused, "" when it was not.
    #[must_use]
    pub(super) fn problem(&self, id: &str) -> SharedString {
        self.0
            .get(id)
            .and_then(|draft| draft.refused.clone())
            .unwrap_or_default()
    }

    /// Drops the draft when the saved text moved: the later value wins. Says whether it did.
    pub(super) fn follow(&mut self, id: &str, saved: &str) -> bool {
        let moved = self.0.get(id).is_some_and(|draft| draft.base != saved);
        if moved {
            self.0.remove(id);
        }
        moved
    }

    /// Drops one draft; `true` when there was one.
    pub(super) fn discard(&mut self, id: &str) -> bool {
        self.0.remove(id).is_some()
    }

    /// Drops all drafts; `true` when there was one.
    pub(super) fn clear(&mut self) -> bool {
        let had = !self.0.is_empty();
        self.0.clear();
        had
    }

    /// The ids of one kind, ordered by key.
    #[must_use]
    pub(super) fn ids(&self, kind: &str) -> Vec<String> {
        self.0
            .keys()
            .filter(|id| {
                id.strip_prefix(kind)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
            })
            .cloned()
            .collect()
    }
}

/// Applies the draft under `id`. `saved` answers the design's text now (`None`: gone), `commit`
/// applies a text and answers "" or why not. With `again` off a refused text is not tried again.
///
/// No borrow of the store is held while `saved` and `commit` run: both call the window, whose
/// refresh reads the store again.
pub(super) fn commit_one(
    store: &RefCell<DraftStore>,
    id: &str,
    again: bool,
    saved: impl Fn(&str) -> Option<SharedString>,
    commit: impl Fn(&str, SharedString) -> SharedString,
) -> DraftCommit {
    let draft = store.borrow().0.get(id).cloned();
    let Some(draft) = draft else {
        return DraftCommit::Nothing;
    };
    let Some(now) = saved(id) else {
        store.borrow_mut().discard(id);
        return DraftCommit::Gone;
    };
    if draft.base != now {
        store.borrow_mut().discard(id);
        return DraftCommit::Nothing;
    }
    if !again && draft.refused.is_some() {
        return DraftCommit::StillRefused;
    }
    let answer = commit(id, draft.text.clone());
    let mut store = store.borrow_mut();
    // A text typed while the commit ran is not thrown away with the applied one.
    let current = store.0.get_mut(id).filter(|kept| kept.text == draft.text);
    if answer.is_empty() {
        if current.is_some() {
            store.0.remove(id);
        }
        DraftCommit::Applied
    } else {
        if let Some(current) = current {
            current.refused = Some(answer.clone());
        }
        DraftCommit::Refused(answer)
    }
}

/// How one pass over all drafts goes.
pub(super) struct Pass<'a> {
    /// The kinds, in the order they are applied.
    pub kinds: &'a [&'a str],
    /// Try a text again that was refused already.
    pub again: bool,
    /// An action waits: stop at the first refusal.
    pub stop: bool,
    /// The id that is left alone, "" for none.
    pub skip: &'a str,
}

/// What a pass has to say.
pub(super) enum Told<'a> {
    /// A text was refused with this sentence.
    Refused(&'a str),
    /// What the draft with this id belonged to is gone.
    Gone(&'a str),
}

/// Applies every draft of the pass; `true` when no text was refused.
pub(super) fn settle_pass(
    store: &RefCell<DraftStore>,
    pass: &Pass<'_>,
    saved: impl Fn(&str) -> Option<SharedString>,
    commit: impl Fn(&str, SharedString) -> SharedString,
    mut tell: impl FnMut(Told<'_>),
) -> bool {
    let ids: Vec<String> = {
        let kept = store.borrow();
        pass.kinds
            .iter()
            .flat_map(|kind| kept.ids(kind))
            .filter(|id| id != pass.skip)
            .collect()
    };
    let mut clean = true;
    for id in &ids {
        match commit_one(store, id, pass.again, &saved, &commit) {
            DraftCommit::Refused(sentence) => {
                tell(Told::Refused(&sentence));
                clean = false;
            }
            DraftCommit::StillRefused => clean = false,
            DraftCommit::Gone => tell(Told::Gone(id)),
            DraftCommit::Nothing | DraftCommit::Applied => {}
        }
        if pass.stop && !clean {
            break;
        }
    }
    clean
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    const A: &str = "tier-angle:0:flat:2";
    const REFUSAL: &str = "Girdle width 'abc' is not a number.";

    fn store_with(rows: &[(&str, &str, &str)]) -> RefCell<DraftStore> {
        let store = RefCell::new(DraftStore::default());
        for &(id, text, saved) in rows {
            store.borrow_mut().stage(id, text.into(), saved.into());
        }
        store
    }

    #[test]
    fn a_draft_ends_when_its_text_or_the_saved_value_makes_it_pointless() {
        let store = store_with(&[(A, "7.5", "7")]);
        assert_eq!(store.borrow().text(A, "7".into()), "7.5");

        let store = store_with(&[(A, "7.5", "7"), (A, "7", "7")]);
        assert_eq!(store.borrow().text(A, "7".into()), "7");
        assert_eq!(store.borrow().ids("tier-angle"), [] as [String; 0]);

        let store = store_with(&[(A, "7.5", "7"), (A, "7.6", "9")]);
        assert_eq!(store.borrow().text(A, "7".into()), "7.6");
        assert_eq!(store.borrow().text(A, "9".into()), "9");

        let store = store_with(&[(A, "7.5", "7")]);
        assert!(!store.borrow_mut().follow(A, "7"));
        assert_eq!(store.borrow().text(A, "7".into()), "7.5");
        assert!(store.borrow_mut().follow(A, "8"));
        assert_eq!(store.borrow().text(A, "8".into()), "8");
        assert!(!store.borrow_mut().follow(A, "8"));

        let calls = Cell::new(0);
        let count = |_: &str, _: SharedString| {
            calls.set(calls.get() + 1);
            SharedString::new()
        };
        let saved_8 = |_: &str| Some(SharedString::from("8"));
        let saved_7 = |_: &str| Some(SharedString::from("7"));
        let store = store_with(&[(A, "7.5", "7")]);
        assert_eq!(
            commit_one(&store, A, true, saved_8, count),
            DraftCommit::Nothing
        );
        assert_eq!(calls.get(), 0);
        assert_eq!(store.borrow().ids("tier-angle"), [] as [String; 0]);

        let empty = store_with(&[]);
        assert_eq!(
            commit_one(&empty, A, true, saved_7, count),
            DraftCommit::Nothing
        );
        assert_eq!(calls.get(), 0);

        let store = store_with(&[(A, "7.5", "7")]);
        assert_eq!(
            commit_one(&store, A, true, saved_7, count),
            DraftCommit::Applied
        );
        assert_eq!(
            commit_one(&store, A, true, saved_7, count),
            DraftCommit::Nothing
        );
        assert_eq!(calls.get(), 1);

        let store = store_with(&[(A, "7.5", "7"), ("stone-width", "6", "5")]);
        assert!(store.borrow_mut().discard(A));
        assert_eq!(store.borrow().ids("stone-width").len(), 1);
        assert!(!store.borrow_mut().discard(A));
        assert!(store.borrow_mut().clear());
        assert!(!store.borrow_mut().clear());
    }

    #[test]
    fn a_refused_draft_is_kept_marked_and_not_repeated_on_blur() {
        const ID: &str = "stone-width";
        let calls = Cell::new(0);
        let refuse = |_: &str, _: SharedString| {
            calls.set(calls.get() + 1);
            SharedString::from(REFUSAL)
        };
        let saved = |_: &str| Some(SharedString::from("7"));
        let refused = DraftCommit::Refused(REFUSAL.into());
        let store = store_with(&[(ID, "abc", "7")]);
        assert_eq!(store.borrow().problem("nobody"), "");

        assert_eq!(commit_one(&store, ID, true, saved, refuse), refused);
        assert_eq!(calls.get(), 1);
        assert_eq!(store.borrow().problem(ID), REFUSAL);
        assert_eq!(store.borrow().text(ID, "7".into()), "abc");
        assert_eq!(
            commit_one(&store, ID, false, saved, refuse),
            DraftCommit::StillRefused
        );
        assert_eq!(calls.get(), 1);
        assert_eq!(commit_one(&store, ID, true, saved, refuse), refused);
        assert_eq!(calls.get(), 2);

        store.borrow_mut().stage(ID, "abcd".into(), "7".into());
        assert_eq!(store.borrow().problem(ID), "");
        assert_eq!(commit_one(&store, ID, false, saved, refuse), refused);
        assert_eq!(calls.get(), 3);
        assert_eq!(
            commit_one(&store, ID, true, |_: &str| None, refuse),
            DraftCommit::Gone
        );
        assert_eq!(calls.get(), 3);
        assert_eq!(store.borrow().ids(ID), [] as [String; 0]);

        // A text staged while the commit runs stays.
        let store = store_with(&[(ID, "7.5", "7")]);
        let typed_on = |_: &str, _: SharedString| {
            store.borrow_mut().stage(ID, "8".into(), "7".into());
            SharedString::new()
        };
        assert_eq!(
            commit_one(&store, ID, true, saved, typed_on),
            DraftCommit::Applied
        );
        assert_eq!(store.borrow().text(ID, "7".into()), "8");
    }

    /// One pass with `stone-width` refused; returns the answer, what was committed and told.
    fn run(
        store: &RefCell<DraftStore>,
        again: bool,
        stop: bool,
        skip: &str,
        gone: &str,
    ) -> (bool, Vec<String>, Vec<String>) {
        let log = RefCell::new(Vec::new());
        let mut told = Vec::new();
        let kinds = ["tier-angle", "stone-width", "trial-note"];
        let pass = Pass {
            kinds: &kinds,
            again,
            stop,
            skip,
        };
        let clean = settle_pass(
            store,
            &pass,
            |id| (id != gone).then(|| SharedString::from("0")),
            |id, _| {
                log.borrow_mut().push(id.to_owned());
                if id == "stone-width" {
                    "No.".into()
                } else {
                    SharedString::new()
                }
            },
            |what| {
                told.push(match what {
                    Told::Refused(sentence) => format!("Refused({sentence})"),
                    Told::Gone(id) => format!("Gone({id})"),
                });
            },
        );
        (clean, log.into_inner(), told)
    }

    fn six_drafts() -> RefCell<DraftStore> {
        store_with(&[
            ("trial-note:2", "b", "0"),
            ("trial-note:1", "a", "0"),
            ("stone-width", "x", "0"),
            ("tier-angle:0:flat:5", "5", "0"),
            ("tier-angle:0:flat:2", "2", "0"),
            ("other:1", "o", "0"),
        ])
    }

    #[test]
    fn drafts_settle_in_the_order_of_the_table_and_stop_at_the_first_refusal() {
        const TWO: &str = "tier-angle:0:flat:2";
        const FIVE: &str = "tier-angle:0:flat:5";

        let empty = store_with(&[]);
        assert_eq!(run(&empty, true, true, "", ""), (true, vec![], vec![]));

        let store = six_drafts();
        let (clean, log, told) = run(&store, true, true, "", "");
        assert!(!clean);
        assert_eq!(log, [TWO, FIVE, "stone-width"]);
        assert_eq!(told, ["Refused(No.)"]);
        assert_eq!(store.borrow().ids("trial-note").len(), 2);
        assert_eq!(store.borrow().ids("other").len(), 1);

        let (clean, log, told) = run(&store, true, true, "", "");
        assert!(!clean);
        assert_eq!(log, ["stone-width"]);
        assert_eq!(told, ["Refused(No.)"]);

        let store = six_drafts();
        let (clean, log, _) = run(&store, false, false, FIVE, "");
        assert!(!clean);
        assert_eq!(log, [TWO, "stone-width", "trial-note:1", "trial-note:2"]);
        assert_eq!(store.borrow().ids("tier-angle"), [FIVE]);
        let (clean, log, told) = run(&store, false, false, FIVE, "");
        assert!(!clean);
        assert!(log.is_empty() && told.is_empty());

        let store = store_with(&[("trial-note:1", "a", "0"), ("trial-note:2", "b", "0")]);
        let (clean, log, told) = run(&store, true, true, "", "trial-note:1");
        assert!(clean);
        assert_eq!(log, ["trial-note:2"]);
        assert_eq!(told, ["Gone(trial-note:1)"]);
    }
}
