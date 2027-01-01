//! The design fields over a stand-in for the draft store.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, KeyboardModel, TypedDrafts, TypedFieldUnit,
    TypedTextUnit, click, context_menu_is_open, find, find_id, holds_focus, keys, on_ui_thread, pump,
    right_click, type_text,
};
use slint::{ComponentHandle, SharedString, platform::Key};

use crate::drafts::Drafts;

const ID: &str = "stone-width";

struct Rig {
    ui: TypedFieldUnit,
    store: Drafts,
    typed: Calls<String>,
    keyed: Calls<String>,
}

fn count_up(weak: &slint::Weak<TypedFieldUnit>) {
    if let Some(ui) = weak.upgrade() {
        let drafts = ui.global::<TypedDrafts>();
        drafts.set_revision(drafts.get_revision() + 1);
    }
}

impl Rig {
    /// `applies` sets the unit's saved text to an accepted one, as the design's push does.
    fn new(applies: bool) -> Self {
        let ui = TypedFieldUnit::new().expect("the unit is built");
        let (weak, design) = (ui.as_weak(), ui.as_weak());
        let store = Drafts::on(
            &ui.global::<TypedDrafts>(),
            move || count_up(&weak),
            move |text| {
                if let Some(ui) = design.upgrade().filter(|_| applies) {
                    ui.set_saved(text.into());
                }
            },
        );
        let typed = Calls::default();
        let sink = typed.sink();
        ui.on_typed(move |text| sink(text.to_string()));
        let keyed = Calls::default();
        let sink = keyed.sink();
        ui.on_key(move |text| sink(text.to_string()));
        // The fields asked for their text before the store was wired.
        count_up(&ui.as_weak());
        pump(0);
        Self { ui, store, typed, keyed }
    }

    fn field(&self) -> ElementHandle {
        find(&self.ui, AccessibleRole::TextInput, "Width")
    }

    fn value(&self) -> String {
        self.field()
            .accessible_value()
            .map_or_default(|value| value.to_string())
    }

    fn said(&self) -> String {
        self.field()
            .accessible_description()
            .map_or_default(|value| value.to_string())
    }

    fn focus(&self) {
        self.field().invoke_accessible_default_action();
        pump(0);
    }

    fn type_at_end(&self, text: &str) {
        keys(&self.ui, "End");
        type_text(&self.ui, text);
    }

    fn press(&self, chord: &str) {
        keys(&self.ui, chord);
        pump(0);
    }

    /// Focused, with "8" typed behind the saved "7".
    fn typed_eight() -> Self {
        let rig = Self::new(true);
        rig.focus();
        rig.type_at_end("8");
        rig
    }
}

fn call(again: bool) -> (String, bool) {
    (ID.to_owned(), again)
}

/// Rows 1 to 4: an untouched field, a typed text and Enter.
#[test]
fn a_typed_field_stages_and_applies() {
    on_ui_thread(|| {
        let rig = Rig::new(true);
        assert_eq!(rig.value(), "7");
        assert_eq!(rig.store.staged.take(), [] as [String; 0]);
        assert_eq!(rig.store.committed.take(), [] as [(String, bool); 0]);
        assert_eq!(rig.store.discarded.take(), [] as [String; 0]);
        assert_eq!(rig.store.followed.take(), [] as [(String, String); 0]);

        rig.focus();
        rig.press("Tab");
        assert_eq!(rig.store.committed.take(), [call(false)]);
        assert_eq!(rig.store.staged.take(), [] as [String; 0]);

        let rig = Rig::typed_eight();
        assert_eq!(rig.store.staged.take(), ["78"]);
        assert_eq!(rig.typed.take(), ["78"]);
        assert!(rig.ui.get_unapplied());
        assert_eq!(rig.value(), "78");

        rig.press("Return");
        assert_eq!(rig.store.committed.take(), [call(true)]);
        assert!(!rig.ui.get_unapplied());
        assert_eq!(rig.value(), "78");
        assert!(rig.ui.global::<KeyboardModel>().get_enter_taken());
        rig.press("Tab");
        assert_eq!(rig.store.committed.take(), [call(false)]);
        assert_eq!(rig.store.holds(ID), None);
    });
}

/// Rows 5 to 8: a refusal, leaving, Escape and a design that moves.
#[test]
fn a_typed_field_marks_a_refusal_and_reverts() {
    on_ui_thread(|| {
        let rig = Rig::typed_eight();
        rig.store.answer.set(false);
        rig.press("Return");
        assert_eq!(rig.value(), "78");
        assert_eq!(rig.ui.get_problem().as_str(), "No.");
        assert_eq!(rig.said(), "No.");
        rig.type_at_end("9");
        pump(0);
        assert_eq!(rig.ui.get_problem().as_str(), "");
        assert_eq!(rig.said(), "Applies on Enter.");

        let rig = Rig::typed_eight();
        rig.press("Tab");
        assert_eq!(rig.store.committed.take(), [call(false)]);

        let rig = Rig::typed_eight();
        // The host is offered every key before the field takes it.
        let end = SharedString::from(Key::End).to_string();
        assert_eq!(rig.keyed.take(), [end, "8".to_owned()]);
        rig.press("Escape");
        assert_eq!(rig.store.discarded.take(), [ID]);
        assert_eq!(rig.value(), "7");
        assert_eq!(rig.keyed.take(), [] as [String; 0]);
        rig.press("Escape");
        assert_eq!(rig.keyed.take(), [SharedString::from(Key::Escape).to_string()]);

        let rig = Rig::new(true);
        rig.ui.set_saved("9".into());
        pump(0);
        assert_eq!(rig.value(), "9");
        let rig = Rig::typed_eight();
        rig.ui.set_saved("9".into());
        pump(0);
        // Both fields of the unit follow the one draft.
        let followed = rig.store.followed.take();
        let told = (ID.to_owned(), "9".to_owned());
        assert!(
            !followed.is_empty() && followed.iter().all(|call| *call == told),
            "{followed:?}"
        );
        assert_eq!(rig.value(), "9");
    });
}

/// Rows 9 to 12: two fields over one draft, the functions, a greyed field and the focus.
#[test]
fn a_typed_field_shares_its_draft_and_takes_calls() {
    on_ui_thread(|| {
        let rig = Rig::typed_eight();
        pump(0);
        let again = find(&rig.ui, AccessibleRole::TextInput, "Width Again");
        assert_eq!(again.accessible_value().as_deref(), Some("78"));
        assert_eq!(again.accessible_description().as_deref(), Some("Shown by the row."));

        let rig = Rig::new(true);
        rig.ui.invoke_put("5".into());
        pump(0);
        assert_eq!(rig.store.staged.take(), ["5"]);
        assert_eq!(rig.value(), "5");
        assert_eq!(rig.typed.take(), [] as [String; 0]);
        rig.ui.invoke_back();
        pump(0);
        assert_eq!(rig.store.discarded.take(), [ID]);
        assert_eq!(rig.value(), "7");
        rig.ui.invoke_put("5".into());
        rig.store.answer.set(false);
        assert!(!rig.ui.invoke_apply());
        pump(0);
        assert_eq!(rig.value(), "5");
        assert_eq!(rig.ui.get_problem().as_str(), "No.");
        rig.store.answer.set(true);
        assert!(rig.ui.invoke_apply());

        let rig = Rig::new(true);
        rig.ui.set_reason("Open the design first.".into());
        rig.ui.set_on(false);
        pump(0);
        assert_eq!(rig.field().accessible_enabled(), Some(false));
        assert_eq!(rig.said(), "Open the design first.");
        rig.focus();
        type_text(&rig.ui, "8");
        assert_eq!(rig.store.staged.take(), [] as [String; 0]);
        rig.ui.set_on(true);
        pump(0);
        assert_eq!(rig.said(), "Applies on Enter.");

        let rig = Rig::new(true);
        rig.focus();
        assert!(holds_focus(&rig.ui, "TypedFieldUnit::first"));
    });
}

/// The field's own menu (Cut, Copy, Paste) applies nothing; leaving after it does.
#[test]
fn the_paste_menu_applies_no_typed_text() {
    on_ui_thread(|| {
        let rig = Rig::typed_eight();
        let weak = rig.ui.as_weak();
        rig.ui
            .global::<KeyboardModel>()
            .on_context_menu(move || weak.upgrade().is_some_and(|ui| context_menu_is_open(&ui)));
        right_click(&rig.field());
        assert!(context_menu_is_open(&rig.ui));
        assert_eq!(rig.store.committed.take(), [] as [(String, bool); 0]);
        rig.press("Escape");
        assert!(!context_menu_is_open(&rig.ui));
        assert_eq!(rig.value(), "78");
        rig.press("Tab");
        assert_eq!(rig.store.committed.take(), [call(false)]);
    });
}

/// A new id and a new saved text in one pass, in both orders.
#[test]
fn the_text_of_one_tier_never_ends_or_follows_another() {
    on_ui_thread(|| {
        let tier = |name: &str| format!("tier-note:{name}");
        let rows = [(true, true), (true, false), (false, true)];
        for (answer, id_first) in rows {
            let rig = Rig::new(false);
            rig.ui.set_id(tier("a").into());
            rig.ui.set_saved("A".into());
            pump(0);
            rig.focus();
            rig.type_at_end("A1");
            rig.store.answer.set(answer);
            drop(rig.store.committed.take());
            drop(rig.store.followed.take());
            if id_first {
                rig.ui.set_id(tier("b").into());
                rig.ui.set_saved("B".into());
            } else {
                rig.ui.set_saved("B".into());
                rig.ui.set_id(tier("b").into());
            }
            pump(0);
            assert_eq!(rig.value(), "B", "{answer} {id_first}");
            assert_eq!(rig.store.committed.take(), [(tier("a"), false)]);
            assert!(!rig.store.followed.take().contains(&(tier("a"), "B".to_owned())));
            if answer {
                assert_eq!(rig.store.holds(&tier("a")), None);
                continue;
            }
            let kept = Some(("AA1".to_owned(), "No.".to_owned()));
            assert_eq!(rig.store.holds(&tier("a")), kept);
            rig.ui.set_id(tier("a").into());
            rig.ui.set_saved("A".into());
            pump(0);
            assert_eq!(rig.store.committed.take(), [(tier("b"), false)]);
            assert_eq!(rig.value(), "AA1");
            assert_eq!(rig.ui.get_problem().as_str(), "No.");
        }
    });
}

/// Enter is a new line, leaving applies and Escape reverts.
#[test]
fn a_typed_text_takes_new_lines_and_applies_on_leaving() {
    on_ui_thread(|| {
        let ui = TypedTextUnit::new().expect("the unit is built");
        let (weak, design) = (ui.as_weak(), ui.as_weak());
        let store = Drafts::on(
            &ui.global::<TypedDrafts>(),
            move || {
                if let Some(ui) = weak.upgrade() {
                    let drafts = ui.global::<TypedDrafts>();
                    drafts.set_revision(drafts.get_revision() + 1);
                }
            },
            move |text| {
                if let Some(ui) = design.upgrade() {
                    ui.set_saved(text.into());
                }
            },
        );
        let keyed = Calls::default();
        let sink = keyed.sink();
        ui.on_key(move |text| sink(text.to_string()));
        pump(0);
        let field = || find(&ui, AccessibleRole::TextInput, "Footnotes");
        let value = || field().accessible_value().map(|value| value.to_string());
        let focus = || {
            field().invoke_accessible_default_action();
            pump(0);
        };
        let leave = || {
            click(&find_id(&ui, "TypedTextUnit::other"));
            pump(0);
        };

        focus();
        type_text(&ui, "one");
        keys(&ui, "Return");
        type_text(&ui, "two");
        assert_eq!(store.staged.take().last().map(String::as_str), Some("one\ntwo"));
        assert_eq!(store.committed.take(), [] as [(String, bool); 0]);
        leave();
        assert_eq!(store.committed.take(), [("design-footnotes".to_owned(), false)]);
        assert_eq!(ui.get_saved().as_str(), "one\ntwo");
        assert_eq!(value().as_deref(), Some("one\ntwo"));

        store.answer.set(false);
        focus();
        type_text(&ui, "x");
        leave();
        let refused = value().unwrap_or_default();
        assert!(refused.contains('x') && refused.len() == "one\ntwo".len() + 1, "{refused:?}");
        assert_eq!(
            store.holds("design-footnotes").map(|(_, reason)| reason).as_deref(),
            Some("No.")
        );
        focus();
        // The host was offered every key before the field took it.
        assert_eq!(keyed.take(), ["o", "n", "e", "\n", "t", "w", "o", "x"]);
        keys(&ui, "Escape");
        pump(0);
        assert_eq!(store.discarded.take(), ["design-footnotes"]);
        assert_eq!(value().as_deref(), Some("one\ntwo"));
        assert_eq!(keyed.take(), [] as [String; 0]);
        keys(&ui, "Escape");
        assert_eq!(keyed.take(), [SharedString::from(Key::Escape).to_string()]);
    });
}
