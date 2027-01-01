//! The controls that show a value they do not own.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, FollowControlsUnit, KeyboardModel, click,
    context_menu_is_open, find, keys, on_ui_thread, pump, right_click, type_text,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use uiprobe::ElementRoot as _;

const SAID: &str = "What it sets.";

fn unit() -> FollowControlsUnit {
    let ui = FollowControlsUnit::new().expect("the unit is built");
    pump(0);
    ui
}

/// Moves the keyboard to the control `stops` focus stops into the window.
fn tab(ui: &FollowControlsUnit, stops: usize) {
    for _ in 0..stops {
        keys(ui, "Tab");
    }
}

fn shown(element: &ElementHandle) -> String {
    element
        .accessible_value()
        .map_or_default(|value| value.to_string())
}

fn combo(ui: &FollowControlsUnit) -> ElementHandle {
    find(ui, AccessibleRole::Combobox, "Kind")
}

fn check(ui: &FollowControlsUnit) -> ElementHandle {
    find(ui, AccessibleRole::Checkbox, "Mirror")
}

fn spin(ui: &FollowControlsUnit) -> ElementHandle {
    find(ui, AccessibleRole::Spinbox, "Turn")
}

fn name(ui: &FollowControlsUnit) -> ElementHandle {
    find(ui, AccessibleRole::TextInput, "Name")
}

fn options(list: &[&str]) -> ModelRc<SharedString> {
    let texts: Vec<SharedString> = list.iter().map(|&text| text.into()).collect();
    ModelRc::new(VecModel::from(texts))
}

fn a_combo_follows() {
    for accepts in [false, true] {
        let ui = unit();
        let picked = Calls::default();
        let (sink, weak) = (picked.sink(), ui.as_weak());
        ui.on_picked(move |pick| {
            sink(pick);
            if let Some(ui) = weak.upgrade().filter(|_| accepts) {
                ui.set_index(pick);
            }
        });
        tab(&ui, 1);
        keys(&ui, "Down");
        pump(0);
        assert_eq!(picked.take(), [1]);
        assert_eq!(shown(&combo(&ui)), if accepts { "Plates" } else { "Needles" });
        ui.set_index(2);
        pump(0);
        assert_eq!(shown(&combo(&ui)), "Random");
    }
}

fn a_check_box_follows() {
    for accepts in [false, true] {
        let ui = unit();
        let toggled = Calls::default();
        let (sink, weak) = (toggled.sink(), ui.as_weak());
        ui.on_toggled(move |state| {
            sink(state);
            if let Some(ui) = weak.upgrade().filter(|_| accepts) {
                ui.set_checked(state);
            }
        });
        tab(&ui, 2);
        keys(&ui, "Space");
        pump(0);
        assert_eq!(toggled.take(), [true]);
        assert_eq!(check(&ui).accessible_checked(), Some(accepts));
        ui.set_checked(true);
        pump(0);
        ui.set_checked(false);
        pump(0);
        assert_eq!(check(&ui).accessible_checked(), Some(false));
    }
}

/// A spin box unit whose `turned` answers are logged and taken when `accepts`.
fn spinning(accepts: bool) -> (FollowControlsUnit, Calls<i32>) {
    let ui = unit();
    let turned = Calls::default();
    let (sink, weak) = (turned.sink(), ui.as_weak());
    ui.on_turned(move |number| {
        sink(number);
        if let Some(ui) = weak.upgrade().filter(|_| accepts) {
            ui.set_value(number);
        }
    });
    tab(&ui, 3);
    (ui, turned)
}

fn a_spin_box_follows() {
    for accepts in [false, true] {
        let (ui, turned) = spinning(accepts);
        keys(&ui, "Up");
        pump(0);
        assert_eq!(turned.take(), [11]);
        assert_eq!(shown(&spin(&ui)), if accepts { "11" } else { "10" });
        ui.set_value(20);
        pump(0);
        assert_eq!(shown(&spin(&ui)), "20");

        let (ui, turned) = spinning(accepts);
        keys(&ui, "End");
        type_text(&ui, "0");
        pump(0);
        assert_eq!(turned.take(), [100]);
        assert_eq!(shown(&spin(&ui)), if accepts { "100" } else { "10" });
        if !accepts {
            // The text is the model's again: one more "0" asks for 100, not for 1000.
            keys(&ui, "End");
            type_text(&ui, "0");
            pump(0);
            assert_eq!(turned.take(), [100]);
        }
    }
}

fn greyed_controls_say_why() {
    let ui = unit();
    ui.set_reason("Open the design first.".into());
    ui.set_on(false);
    pump(0);
    for element in [combo(&ui), check(&ui), spin(&ui), name(&ui)] {
        assert_eq!(element.accessible_enabled(), Some(false));
        assert_eq!(
            element.accessible_description().as_deref(),
            Some("Open the design first.")
        );
    }
    ui.set_on(true);
    pump(0);
    for element in [combo(&ui), check(&ui), spin(&ui), name(&ui)] {
        assert_eq!(element.accessible_description().as_deref(), Some(SAID));
    }
}

#[test]
fn a_follow_control_shows_the_model_after_a_refusal() {
    on_ui_thread(|| {
        a_combo_follows();
        a_check_box_follows();
        a_spin_box_follows();
        greyed_controls_say_why();
    });
}

/// The smoke engine's press does nothing to a combo box; the click passes pick with the keys.
#[test]
fn a_combo_box_has_no_default_action_and_steps_with_the_arrow_keys() {
    on_ui_thread(|| {
        let ui = unit();
        let picked = Calls::default();
        let (sink, weak) = (picked.sink(), ui.as_weak());
        ui.on_picked(move |pick| {
            sink(pick);
            if let Some(ui) = weak.upgrade() {
                ui.set_index(pick);
            }
        });
        let state = || {
            let shown_box = combo(&ui);
            (shown(&shown_box), shown_box.accessible_expanded())
        };
        let closed = |value: &str| (value.to_owned(), Some(false));

        combo(&ui).invoke_accessible_default_action();
        pump(20);
        assert_eq!(state(), closed("Needles"));
        assert_eq!(picked.take(), [] as [i32; 0]);

        click(&combo(&ui));
        pump(20);
        assert_eq!(combo(&ui).accessible_expanded(), Some(true));
        let entries = ui
            .root_element()
            .query_descendants()
            .match_accessible_role(AccessibleRole::ListItem)
            .find_all();
        assert_eq!(entries.len(), 3);
        keys(&ui, "Escape");
        assert_eq!(state(), closed("Needles"));
        assert_eq!(picked.take(), [] as [i32; 0]);

        keys(&ui, "Down");
        pump(0);
        assert_eq!(state(), closed("Plates"));
        assert_eq!(picked.take(), [1]);

        keys(&ui, "Up");
        pump(0);
        assert_eq!(state(), closed("Needles"));
        assert_eq!(picked.take(), [0]);
    });
}

#[test]
fn a_follow_combo_keeps_nothing_picked_when_its_list_changes() {
    on_ui_thread(|| {
        let ui = unit();
        let picked = Calls::default();
        ui.on_picked(picked.sink());
        let value = || shown(&combo(&ui));

        ui.set_index(-1);
        pump(0);
        assert_eq!(value(), "");
        ui.set_options(options(&["A", "B"]));
        pump(0);
        assert_eq!(value(), "");
        ui.set_index(1);
        pump(0);
        ui.set_options(options(&["A", "B", "C"]));
        pump(0);
        assert_eq!(value(), "B");
        ui.set_options(options(&[]));
        pump(0);
        assert_eq!(value(), "");
        assert_eq!(picked.take(), [] as [i32; 0]);
    });
}

/// A unit with the keyboard in the "Name" field and the calls it made.
struct Named {
    ui: FollowControlsUnit,
    edited: Calls<String>,
    committed: Calls<String>,
}

impl Named {
    /// `echo` writes each typed text into the property the field follows.
    fn new(echo: bool) -> Self {
        let ui = unit();
        let edited = Calls::default();
        let (sink, weak) = (edited.sink(), ui.as_weak());
        ui.on_edited(move |typed| {
            sink(typed.to_string());
            if let Some(ui) = weak.upgrade().filter(|_| echo) {
                ui.set_text(typed);
            }
        });
        let committed = Calls::default();
        let sink = committed.sink();
        ui.on_committed(move |typed| sink(typed.to_string()));
        name(&ui).invoke_accessible_default_action();
        pump(0);
        Self { ui, edited, committed }
    }

    fn type_at_end(&self, text: &str) {
        keys(&self.ui, "End");
        type_text(&self.ui, text);
    }

    fn press(&self, chord: &str) {
        keys(&self.ui, chord);
        pump(0);
    }

    fn reset(&self) {
        self.ui.set_text("10".into());
        pump(0);
    }

    fn value(&self) -> String {
        shown(&name(&self.ui))
    }
}

/// The field's own menu (Cut, Copy, Paste) does not end the entry.
#[test]
fn the_paste_menu_does_not_end_an_entry() {
    on_ui_thread(|| {
        let field = Named::new(true);
        let weak = field.ui.as_weak();
        field
            .ui
            .global::<KeyboardModel>()
            .on_context_menu(move || weak.upgrade().is_some_and(|ui| context_menu_is_open(&ui)));
        field.type_at_end("5");
        right_click(&name(&field.ui));
        assert!(context_menu_is_open(&field.ui));
        assert_eq!(field.committed.take(), [] as [String; 0]);
        field.press("Escape");
        field.press("Tab");
        assert_eq!(field.committed.take(), ["105"]);
    });
}

#[test]
fn a_follow_field_commits_once_and_takes_a_reset() {
    on_ui_thread(|| {
        let field = Named::new(false);
        field.press("Tab");
        assert_eq!(field.committed.take(), [] as [String; 0]);

        let field = Named::new(true);
        field.type_at_end("5");
        assert_eq!(field.value(), "105");
        field.press("Return");
        field.press("Tab");
        assert_eq!(field.edited.take(), ["105"]);
        assert_eq!(field.committed.take(), ["105"]);
        field.reset();
        assert_eq!(field.value(), "10");

        let field = Named::new(true);
        field.type_at_end("x");
        field.press("Tab");
        assert_eq!(field.committed.take(), ["10x"]);

        let field = Named::new(false);
        field.type_at_end("7");
        field.reset();
        assert_eq!(field.value(), "107");

        let field = Named::new(true);
        field.type_at_end("5");
        pump(0);
        field.reset();
        assert_eq!(field.value(), "10");
        field.press("Tab");
        assert_eq!(field.committed.take(), [] as [String; 0]);
    });
}
