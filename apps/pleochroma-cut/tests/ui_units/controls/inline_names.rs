//! Every way out of the inline name field, and what it starts with.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, InlineEditUnit, KeyboardModel, click_at, context_menu_is_open, find,
    holds_focus, keys, on_ui_thread, pump, right_click, type_text,
};
use slint::ComponentHandle;

struct Field {
    ui: InlineEditUnit,
    log: Calls<String>,
    enter_taken: Calls<bool>,
}

/// A new unit whose field is shown last, so that it is built with the given values.
fn field(draft: &str, empty_ok: bool, refuse: bool) -> Field {
    let ui = InlineEditUnit::new().expect("the unit is built");
    let log = Calls::<String>::default();
    let enter_taken = Calls::<bool>::default();
    let (sink, taken, weak) = (log.sink(), enter_taken.sink(), ui.as_weak());
    ui.on_committed(move |text, held| {
        taken(weak.upgrade().is_some_and(|ui| ui.global::<KeyboardModel>().get_enter_taken()));
        sink(format!("committed {text:?} {held}"));
    });
    let sink = log.sink();
    ui.on_cancelled(move |held| sink(format!("cancelled {held}")));
    let sink = log.sink();
    ui.on_edited(move |text, held| sink(format!("edited {text:?} {held}")));
    let sink = log.sink();
    ui.on_window_key(move |key| sink(format!("window {key:?}")));
    ui.set_draft(draft.into());
    ui.set_empty_ok(empty_ok);
    ui.set_refuse(refuse);
    ui.set_shown(true);
    pump(0);
    let _ = find(&ui, AccessibleRole::TextInput, "New Name");
    pump(0);
    Field { ui, log, enter_taken }
}

impl Field {
    fn key(&self, key: &str) {
        keys(&self.ui, key);
        pump(0);
    }

    /// The log without the letter by letter edits.
    fn ends(&self) -> Vec<String> {
        self.log.take().into_iter().filter(|entry| !entry.starts_with("edited")).collect()
    }
}

#[test]
fn an_inline_name_commits_once() {
    on_ui_thread(|| {
        let row = field("Oval", false, false);
        type_text(&row.ui, "Round");
        row.key("Return");
        let mut expected: Vec<String> = ["R", "Ro", "Rou", "Roun", "Round"]
            .iter()
            .map(|text| format!("edited {text:?} true"))
            .collect();
        expected.push("committed \"Round\" true".to_owned());
        assert_eq!(row.log.take(), expected);
        assert_eq!(row.enter_taken.take(), [true]);

        let row = field("Oval", false, false);
        type_text(&row.ui, "Round");
        row.key("Shift+Tab");
        assert_eq!(row.ends(), ["committed \"Round\" false"]);
        assert!(row.ui.get_opener_held());

        let row = field("Oval", false, false);
        type_text(&row.ui, "Round");
        click_at(&row.ui, 300.0, 150.0);
        pump(0);
        assert_eq!(row.ends(), ["committed \"Round\" false"]);

        let row = field("Oval", false, false);
        type_text(&row.ui, "Round");
        row.key("Escape");
        assert_eq!(row.ends(), ["cancelled true"]);

        let row = field("Oval", false, false);
        row.key("Return");
        assert_eq!(row.ends(), ["cancelled true"]);

        let row = field("Oval", false, false);
        row.key("Shift+Tab");
        assert_eq!(row.ends(), ["cancelled false"]);

        for (empty_ok, end) in [(false, "cancelled true"), (true, "committed \"\" true")] {
            let row = field("Oval", empty_ok, false);
            row.key("Backspace");
            row.key("Return");
            assert_eq!(row.ends(), [end]);
        }

        let row = field("Oval", false, false);
        type_text(&row.ui, "  Round ");
        row.key("Return");
        assert_eq!(row.ends(), ["committed \"  Round \" true"]);
    });
}

/// The field's own menu (Cut, Copy, Paste) takes the keyboard for a moment: the prompt goes on.
#[test]
fn the_paste_menu_does_not_end_an_inline_name() {
    on_ui_thread(|| {
        let row = field("Oval", false, false);
        let weak = row.ui.as_weak();
        row.ui
            .global::<KeyboardModel>()
            .on_context_menu(move || weak.upgrade().is_some_and(|ui| context_menu_is_open(&ui)));
        type_text(&row.ui, "Round");
        right_click(&find(&row.ui, AccessibleRole::TextInput, "New Name"));
        assert!(context_menu_is_open(&row.ui));
        assert_eq!(row.ends(), Vec::<String>::new());
        row.key("Escape");
        assert!(!context_menu_is_open(&row.ui));
        assert!(holds_focus(&row.ui, "InlineEditUnit::edit"));
        type_text(&row.ui, "x");
        row.key("Shift+Tab");
        assert_eq!(row.ends(), ["committed \"Roundx\" false"]);
    });
}

#[test]
fn a_refused_name_stays_until_it_is_reopened() {
    on_ui_thread(|| {
        let row = field("Oval", false, true);
        type_text(&row.ui, "Round");
        row.key("Return");
        row.key("Shift+Tab");
        assert_eq!(row.ends(), ["committed \"Round\" true"]);
        row.ui.invoke_again();
        pump(0);
        assert!(holds_focus(&row.ui, "InlineEditUnit::edit"));
        type_text(&row.ui, "x");
        row.key("Return");
        assert_eq!(row.ends(), ["committed \"Roundx\" true"]);
    });
}

#[test]
fn a_name_field_starts_with_the_text_typed_before() {
    on_ui_thread(|| {
        for (draft, typed, key, end) in [
            ("Oval", "A", "Return", "committed \"A\" true"),
            ("Ova", "X", "Return", "committed \"OvaX\" true"),
            ("Ova", "", "Return", "committed \"Ova\" true"),
            ("Ova", "", "Escape", "cancelled true"),
        ] {
            let row = field(draft, false, false);
            type_text(&row.ui, typed);
            row.key(key);
            assert_eq!(row.ends(), [end], "{draft} {typed} {key}");
        }
    });
}
