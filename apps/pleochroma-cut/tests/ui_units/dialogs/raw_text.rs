//! The "Edit as Text" dialog alone.

use std::cell::Cell;
use std::rc::Rc;

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, KeyboardModel, RawTextDialogUnit, RawTextModel, click,
    find, keyboard_is_held, keys, on_ui_thread, pump, type_text,
};
use slint::ComponentHandle;

#[test]
fn the_comparison_is_left_by_asking_the_program() {
    on_ui_thread(|| {
        let ui = RawTextDialogUnit::new().expect("the unit is built");
        let model = ui.global::<RawTextModel>();
        let left = Calls::<()>::default();
        let sink = left.sink();
        model.on_leave_compare(move || sink(()));
        let closed = Calls::<()>::default();
        let sink = closed.sink();
        model.on_close(move || sink(()));
        model.set_compare_open(true);
        pump(0);

        click(&find(&ui, AccessibleRole::Button, "Back to the Text"));
        assert_eq!(left.take().len(), 1);
        assert!(model.get_compare_open(), "the dialog writes nothing itself");

        keys(&ui, "Escape");
        assert_eq!(left.take().len(), 1);
        assert!(model.get_compare_open(), "the dialog writes nothing itself");
        assert_eq!(closed.take(), [] as [(); 0]);

        model.set_compare_open(false);
        model.set_text_differs(false);
        pump(0);
        keys(&ui, "Escape");
        assert_eq!(closed.take().len(), 1);
        assert_eq!(left.take(), [] as [(); 0]);
    });
}

/// The open dialog with the calls of `leave_compare` and `close`. Leaving a comparison closes
/// it, as the program does.
fn open_dialog() -> (RawTextDialogUnit, Calls<()>, Calls<()>) {
    let ui = RawTextDialogUnit::new().expect("the unit is built");
    let model = ui.global::<RawTextModel>();
    model.set_is_open(true);
    let left = Calls::<()>::default();
    let sink = left.sink();
    let weak = ui.as_weak();
    model.on_leave_compare(move || {
        sink(());
        if let Some(ui) = weak.upgrade() {
            ui.global::<RawTextModel>().set_compare_open(false);
        }
    });
    let closed = Calls::<()>::default();
    let sink = closed.sink();
    model.on_close(move || sink(()));
    (ui, left, closed)
}

/// (discard question, comparison, revert question, choice).
fn shown(ui: &RawTextDialogUnit) -> (bool, bool, bool, bool) {
    let model = ui.global::<RawTextModel>();
    (
        model.get_confirm_discard(),
        model.get_compare_open(),
        model.get_confirm_revert(),
        model.get_choosing_source(),
    )
}

fn escape(ui: &RawTextDialogUnit) {
    keys(ui, "Escape");
    pump(0);
}

/// The control that held the keyboard is gone and the unit has no watcher.
fn call_home(ui: &RawTextDialogUnit) {
    ui.global::<KeyboardModel>().invoke_call_home();
    pump(0);
}

/// What the dialog shows and how often `leave_compare` and `close` were called.
type State = ((bool, bool, bool, bool), usize, usize);

struct Row {
    set: fn(&RawTextModel<'_>),
    first: State,
    second: Option<State>,
}

const NOTHING: (bool, bool, bool, bool) = (false, false, false, false);

#[test]
fn escape_leaves_the_innermost_question_first() {
    on_ui_thread(|| {
        let rows = [
            Row {
                set: |model| {
                    model.set_confirm_discard(true);
                    model.set_compare_open(true);
                },
                first: ((false, true, false, false), 0, 0),
                second: Some((NOTHING, 1, 0)),
            },
            Row { set: |model| model.set_confirm_revert(true), first: (NOTHING, 0, 0), second: None },
            Row { set: |model| model.set_choosing_source(true), first: (NOTHING, 0, 0), second: None },
            Row {
                set: |model| {
                    model.set_choosing_source(true);
                    model.set_text_differs(true);
                },
                first: (NOTHING, 0, 0),
                second: Some(((true, false, false, false), 0, 0)),
            },
            Row { set: |_| {}, first: (NOTHING, 0, 1), second: None },
        ];
        for (number, row) in rows.iter().enumerate() {
            let (ui, left, closed) = open_dialog();
            (row.set)(&ui.global::<RawTextModel>());
            pump(0);
            escape(&ui);
            let mut leaves = left.take().len();
            let mut dismissals = closed.take().len();
            assert_eq!((shown(&ui), leaves, dismissals), row.first, "row {number}");
            if let Some(second) = row.second {
                call_home(&ui);
                escape(&ui);
                leaves += left.take().len();
                dismissals += closed.take().len();
                assert_eq!((shown(&ui), leaves, dismissals), second, "row {number}, second Escape");
            }
        }
    });
}

#[test]
fn the_question_holds_the_keyboard() {
    on_ui_thread(|| {
        let (ui, _, _) = open_dialog();
        let compared = Calls::<i32>::default();
        ui.global::<RawTextModel>().on_compare(compared.sink());
        click(&find(&ui, AccessibleRole::Button, "Compare With..."));
        pump(0);
        keys(&ui, "Space");
        assert_eq!(compared.take(), [0]);
        assert!(!ui.global::<RawTextModel>().get_choosing_source());

        let (ui, _, _) = open_dialog();
        click(&find(&ui, AccessibleRole::Button, "Compare With..."));
        pump(600);
        click(&find(&ui, AccessibleRole::Button, "Cancel"));
        pump(0);
        call_home(&ui);
        type_text(&ui, "x");
        assert!(ui.global::<RawTextModel>().get_text().contains('x'));

        let (ui, _, closed) = open_dialog();
        ui.global::<RawTextModel>().set_confirm_discard(true);
        pump(0);
        keys(&ui, "Space");
        assert!(!ui.global::<RawTextModel>().get_confirm_discard());
        assert_eq!(closed.take(), [] as [(); 0]);

        let (ui, _, _) = open_dialog();
        let reverted = Calls::<()>::default();
        let sink = reverted.sink();
        ui.global::<RawTextModel>().on_revert(move || sink(()));
        ui.global::<RawTextModel>().set_confirm_revert(true);
        pump(0);
        keys(&ui, "Space");
        assert!(!ui.global::<RawTextModel>().get_confirm_revert());
        assert_eq!(reverted.take(), [] as [(); 0]);
    });
}

#[test]
fn the_baseline_button_says_why_it_is_off() {
    on_ui_thread(|| {
        let (ui, _, _) = open_dialog();
        let compared = Calls::<i32>::default();
        ui.global::<RawTextModel>().on_compare(compared.sink());
        ui.global::<RawTextModel>().set_choosing_source(true);
        ui.global::<EditorModel>().set_has_snapshot(false);
        pump(0);
        let baseline = find(&ui, AccessibleRole::Button, "Baseline");
        assert_eq!(baseline.accessible_enabled(), Some(false));
        assert_eq!(
            baseline.accessible_description().as_deref(),
            Some("There is no Baseline yet. Set one with Set as Baseline in the command bar.")
        );

        ui.global::<EditorModel>().set_has_snapshot(true);
        pump(0);
        let baseline = find(&ui, AccessibleRole::Button, "Baseline");
        assert_eq!(baseline.accessible_enabled(), Some(true));
        assert_eq!(
            baseline.accessible_description().as_deref(),
            Some("Show the text in the box against the Baseline, line by line.")
        );
        click(&baseline);
        assert_eq!(compared.take(), [1]);
    });
}

/// `open_dialog` with a `compare` that shows the comparison, counting what it was asked.
fn comparing_dialog() -> (RawTextDialogUnit, Calls<()>, Rc<Cell<u32>>) {
    let (ui, left, _) = open_dialog();
    let asked = Rc::new(Cell::new(0));
    let count = Rc::clone(&asked);
    let weak = ui.as_weak();
    ui.global::<RawTextModel>().on_compare(move |_| {
        count.set(count.get() + 1);
        if let Some(ui) = weak.upgrade() {
            ui.global::<RawTextModel>().set_compare_open(true);
        }
    });
    (ui, left, asked)
}

#[test]
fn escape_leaves_the_comparison_and_returns_to_the_text() {
    on_ui_thread(|| {
        let (ui, left, asked) = comparing_dialog();
        click(&find(&ui, AccessibleRole::Button, "Compare With..."));
        pump(600);
        click(&find(&ui, AccessibleRole::Button, "Saved File on Disk"));
        pump(0);
        assert_eq!(asked.get(), 1);
        assert!(keyboard_is_held(&ui));
        keys(&ui, "Escape");
        pump(0);
        assert_eq!(left.take().len(), 1);
        assert!(!ui.global::<RawTextModel>().get_compare_open());
        type_text(&ui, "Z");
        assert!(ui.global::<RawTextModel>().get_text().contains('Z'));

        let (ui, left, asked) = comparing_dialog();
        click(&find(&ui, AccessibleRole::Button, "Compare With..."));
        pump(0);
        keys(&ui, "Space");
        pump(0);
        assert_eq!(asked.get(), 1);
        keys(&ui, "Space");
        pump(0);
        assert_eq!(left.take().len(), 1);
        type_text(&ui, "Z");
        let text = ui.global::<RawTextModel>().get_text();
        assert!(text.contains('Z') && !text.contains(' '), "{text:?}");
    });
}

#[test]
fn the_way_back_takes_the_keyboard_after_the_question_too() {
    on_ui_thread(|| {
        let (ui, left, _) = open_dialog();
        ui.global::<RawTextModel>().set_compare_open(true);
        ui.global::<RawTextModel>().set_confirm_discard(true);
        pump(0);
        keys(&ui, "Space");
        pump(0);
        assert!(!ui.global::<RawTextModel>().get_confirm_discard());
        assert_eq!(left.take(), [] as [(); 0]);
        keys(&ui, "Space");
        assert_eq!(left.take().len(), 1);
    });
}
