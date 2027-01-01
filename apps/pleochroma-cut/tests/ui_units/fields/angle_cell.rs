//! The angle cell of the tier table types into the draft store.

use std::{cell::Cell, rc::Rc};

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, KeyboardHolder, KeyboardModel, SliderModel,
    TierAngleCellUnit, TierCellEdit, TypedDrafts, click, click_at, context_menu_is_open, exists, find, find_id,
    holds_focus, keys, on_ui_thread, pump, right_click, type_text,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

const FIRST: &str = "tier-angle:0:flat:0";
const SECOND: &str = "tier-angle:0:flat:1";
const FIELD: &str = "Angle in Degrees";

/// A cell unit and what it asked of the store and of its caller.
struct Rig {
    ui: TierAngleCellUnit,
    staged: Calls<(String, String, String)>,
    committed: Calls<(String, bool)>,
    discarded: Calls<String>,
    closed: Calls<()>,
    nudged: Calls<i32>,
    explained: Calls<()>,
    /// What `TypedDrafts.commit` answers.
    answer: Rc<Cell<bool>>,
}

impl Rig {
    fn new() -> Self {
        let ui = TierAngleCellUnit::new().expect("the unit is built");
        let identities = ["0:flat:0", "0:flat:1"].map(SharedString::from);
        ui.global::<EditorModel>()
            .set_tier_form_identities(ModelRc::new(VecModel::from(identities.to_vec())));
        let cell = Self {
            staged: Calls::default(),
            committed: Calls::default(),
            discarded: Calls::default(),
            closed: Calls::default(),
            nudged: Calls::default(),
            explained: Calls::default(),
            answer: Rc::new(Cell::new(true)),
            ui,
        };
        let drafts = cell.ui.global::<TypedDrafts>();
        let stage = cell.staged.sink();
        drafts.on_stage(move |id, text, saved| {
            stage((id.to_string(), text.to_string(), saved.to_string()));
        });
        let (commit, answer) = (cell.committed.sink(), Rc::clone(&cell.answer));
        drafts.on_commit(move |id, again| {
            commit((id.to_string(), again));
            answer.get()
        });
        let discard = cell.discarded.sink();
        drafts.on_discard(move |id| discard(id.to_string()));
        cell.ui
            .global::<SliderModel>()
            .on_stepped_angle_text(|text, _| {
                if text.as_str() == "34.5" {
                    "34.6".into()
                } else {
                    SharedString::new()
                }
            });
        let closed = cell.closed.sink();
        cell.ui.on_closed(move || closed(()));
        let nudged = cell.nudged.sink();
        cell.ui.on_nudged(move |index, _| nudged(index));
        let explained = cell.explained.sink();
        cell.ui.on_explained(move || explained(()));
        cell
    }

    /// A unit whose first cell is open.
    fn open() -> Self {
        let cell = Self::new();
        cell.press_f2();
        assert!(cell.is_open());
        cell
    }

    /// What F2 on the list does for the first tier.
    fn press_f2(&self) {
        self.ui.global::<TierCellEdit>().set_requested("0:flat:0".into());
        pump(0);
    }

    fn requested(&self) -> String {
        self.ui.global::<TierCellEdit>().get_requested().to_string()
    }

    fn is_open(&self) -> bool {
        exists(&self.ui, FIELD)
    }

    fn text(&self) -> String {
        find(&self.ui, AccessibleRole::TextInput, FIELD)
            .accessible_value()
            .map_or_default(|value| value.to_string())
    }

    fn kept(&self) -> String {
        self.ui.global::<TypedDrafts>().get_kept_open().to_string()
    }

    fn hide_first(&self, hidden: bool) {
        self.ui.set_first_shown(!hidden);
        pump(0);
    }

    fn double_click_second(&self) {
        click_at(&self.ui, 130.0, 15.0);
        click_at(&self.ui, 130.0, 15.0);
    }
}

fn last_stage(cell: &Rig) -> (String, String, String) {
    cell.staged.take().pop().expect("a text was staged")
}

fn pair(id: &str, again: bool) -> (String, bool) {
    (id.to_owned(), again)
}

/// The field's own menu (Cut, Copy, Paste) neither commits nor closes the editor.
#[test]
fn the_paste_menu_keeps_the_angle_cell_open() {
    on_ui_thread(|| {
        let cell = Rig::open();
        let weak = cell.ui.as_weak();
        cell.ui
            .global::<KeyboardModel>()
            .on_context_menu(move || weak.upgrade().is_some_and(|ui| context_menu_is_open(&ui)));
        type_text(&cell.ui, "3");
        right_click(&find(&cell.ui, AccessibleRole::TextInput, FIELD));
        assert!(context_menu_is_open(&cell.ui));
        assert_eq!(cell.committed.take(), [] as [(String, bool); 0]);
        assert_eq!(cell.kept(), FIRST);
        keys(&cell.ui, "Escape");
        pump(0);
        assert!(!context_menu_is_open(&cell.ui));
        assert_eq!(cell.text(), "3");
        type_text(&cell.ui, "5");
        keys(&cell.ui, "Return");
        assert_eq!(cell.committed.take(), [pair(FIRST, true)]);
        assert_eq!(last_stage(&cell).1, "35");
    });
}

#[test]
fn the_angle_cell_types_into_the_store() {
    on_ui_thread(|| {
        // 1: typing stages, and the draft is kept while the editor is open.
        let cell = Rig::open();
        type_text(&cell.ui, "35");
        assert_eq!(
            last_stage(&cell),
            (FIRST.to_owned(), "35".to_owned(), "34.5".to_owned())
        );
        assert_eq!(cell.kept(), FIRST);

        // 2: an accepted Enter closes.
        let cell = Rig::open();
        type_text(&cell.ui, "35");
        keys(&cell.ui, "Return");
        assert_eq!(cell.committed.take(), [pair(FIRST, true)]);
        assert!(!cell.is_open());
        assert!(exists(&cell.ui, "Angle 34.50 degrees"));
        assert_eq!(cell.closed.take().len(), 1);
        assert_eq!(cell.kept(), "");

        // 3: a refused Enter keeps the editor and its text.
        let cell = Rig::open();
        cell.answer.set(false);
        type_text(&cell.ui, "95");
        keys(&cell.ui, "Return");
        assert_eq!(cell.committed.take(), [pair(FIRST, true)]);
        assert_eq!(cell.text(), "95");
        assert_eq!(cell.closed.take(), [] as [(); 0]);

        // 4 and 5: leaving the field commits; a refused text is dropped.
        for (text, answer, dropped) in [("95", false, vec![FIRST.to_owned()]), ("35", true, vec![])]
        {
            let cell = Rig::open();
            cell.answer.set(answer);
            type_text(&cell.ui, text);
            keys(&cell.ui, "Tab");
            assert_eq!(cell.committed.take(), [pair(FIRST, false)], "{text}");
            assert_eq!(cell.discarded.take(), dropped, "{text}");
            assert!(!cell.is_open(), "{text}");
            assert!(cell.closed.take().is_empty(), "{text}");
        }

        // 6: Escape drops.
        let cell = Rig::open();
        type_text(&cell.ui, "35");
        keys(&cell.ui, "Escape");
        assert_eq!(cell.discarded.take(), [FIRST.to_owned()]);
        assert_eq!(cell.committed.take(), [] as [(String, bool); 0]);
        assert_eq!(cell.closed.take().len(), 1);

        // 11: an answered request is gone, and a new one opens the editor again.
        assert_eq!(cell.requested(), "");
        pump(0);
        assert!(!cell.is_open());
        cell.press_f2();
        assert!(cell.is_open());
    });
}

/// A cell whose row comes back takes the keyboard only while no text field holds it.
#[test]
fn an_angle_cell_takes_the_keyboard_back_unless_a_text_is_typed_elsewhere() {
    const OTHER: &str = "TierAngleCellUnit::other";
    on_ui_thread(|| {
        for (row, held, takes) in [
            ("a control holds it", KeyboardHolder::Control, true),
            ("nobody holds it", KeyboardHolder::Nothing, true),
            ("a line box holds it", KeyboardHolder::Line, false),
            ("a text box holds it", KeyboardHolder::Text, false),
        ] {
            let cell = Rig::open();
            type_text(&cell.ui, "35");
            cell.hide_first(true);
            // Before the watcher's tick nobody holds the keyboard: `other` is not clicked then.
            if held != KeyboardHolder::Nothing {
                click(&find_id(&cell.ui, OTHER));
                assert!(holds_focus(&cell.ui, OTHER), "{row}");
            }
            cell.ui
                .global::<KeyboardModel>()
                .on_holder(move || held);
            cell.hide_first(false);
            type_text(&cell.ui, "0");
            assert_eq!(holds_focus(&cell.ui, OTHER), !takes, "{row}");
            assert_eq!(cell.text(), if takes { "350" } else { "35" }, "{row}");
        }
    });
}

#[test]
fn the_angle_cell_steps_and_outlives_its_row() {
    on_ui_thread(|| {
        // 7: Up changes the text, not the design.
        let cell = Rig::open();
        keys(&cell.ui, "Up");
        assert_eq!(cell.text(), "34.6");
        assert_eq!(
            last_stage(&cell),
            (FIRST.to_owned(), "34.6".to_owned(), "34.5".to_owned())
        );
        assert_eq!(cell.nudged.take(), [] as [i32; 0]);
        let cell = Rig::open();
        type_text(&cell.ui, "=P1");
        keys(&cell.ui, "Up");
        assert_eq!(cell.text(), "=P1");

        // 8: a row that scrolls away commits and drops nothing.
        let cell = Rig::open();
        type_text(&cell.ui, "35");
        cell.hide_first(true);
        assert_eq!(cell.committed.take(), [] as [(String, bool); 0]);
        assert_eq!(cell.discarded.take(), [] as [String; 0]);
        assert_eq!(cell.kept(), FIRST);
        cell.hide_first(false);
        assert_eq!(cell.text(), "35");

        // 9 and 9b: opening another tier ends the editor that is out of view.
        for (answer, dropped) in [(true, vec![]), (false, vec![FIRST.to_owned()])] {
            let cell = Rig::open();
            cell.answer.set(answer);
            type_text(&cell.ui, "35");
            cell.hide_first(true);
            cell.double_click_second();
            assert_eq!(cell.committed.take(), [pair(FIRST, false)], "{answer}");
            assert_eq!(cell.discarded.take(), dropped, "{answer}");
            assert_eq!(cell.text(), "41", "{answer}");
            assert_eq!(cell.kept(), SECOND, "{answer}");
        }

        // 10: a locked cell and a driven angle open no editor.
        let cell = Rig::new();
        cell.ui.set_editable(false);
        cell.press_f2();
        assert!(!cell.is_open());
        assert_eq!(cell.requested(), "");
        cell.ui.set_editable(true);
        pump(0);
        assert!(!cell.is_open());
        cell.ui.set_relation("C1 - 4".into());
        cell.press_f2();
        assert!(!cell.is_open());
        assert_eq!(cell.explained.take().len(), 1);
    });
}
