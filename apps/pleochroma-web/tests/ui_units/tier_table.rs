//! The inline angle cell of the tier table: when its editor closes, when it stays, and what
//! Rust can read of it.

use std::{cell::Cell, rc::Rc};

use pleochroma_web_ui_units::{
    Calls, ElementHandle, TierCellEdit, TierTableModel, WebAngleCellUnit, click, find_id, keys,
    on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle, SharedString};

/// The cells of a fresh window, with the commit log and what the commit answers.
struct Bench {
    ui: WebAngleCellUnit,
    log: Calls<String>,
    answer: Rc<Cell<bool>>,
}

impl Bench {
    fn new() -> Self {
        let ui = WebAngleCellUnit::new().expect("the unit is built");
        let log = Calls::<String>::default();
        let answer = Rc::new(Cell::new(true));
        let model = ui.global::<TierTableModel>();
        let sink = log.sink();
        let said = Rc::clone(&answer);
        model.on_commit_angle(move |row, text| {
            sink(format!("{row} {text}"));
            said.get()
        });
        model.on_row_of_identity(|identity| match identity.as_str() {
            "1:flat:1" => 0,
            "1:flat:2" => 1,
            _ => -1,
        });
        pump(0);
        Self { ui, log, answer }
    }

    /// Two clicks in the middle of cell `id`, close enough to be a double click.
    fn double_click(&self, id: &str) {
        let cell: ElementHandle = find_id(&self.ui, id);
        click(&cell);
        click(&cell);
        pump(600);
    }

    fn open(&self) {
        self.double_click("WebAngleCellUnit::first");
    }

    fn identity(&self) -> SharedString {
        self.ui.global::<TierCellEdit>().get_identity()
    }

    fn text(&self) -> SharedString {
        self.ui.global::<TierCellEdit>().get_text()
    }

    fn opened(&self) -> SharedString {
        self.ui.global::<TierCellEdit>().get_opened()
    }
}

#[test]
fn the_angle_cell_keeps_a_text_that_was_refused() {
    on_ui_thread(|| {
        // 1: opening keeps what the field held; typing changes only the text.
        let bench = Bench::new();
        bench.open();
        assert_eq!(bench.identity(), "1:flat:1");
        assert_eq!((bench.text(), bench.opened()), ("41.00".into(), "41.00".into()));
        type_text(&bench.ui, "43");
        assert_eq!((bench.text(), bench.opened()), ("43".into(), "41.00".into()));

        // 2: a taken text closes the editor.
        keys(&bench.ui, "Return");
        assert_eq!(bench.log.take().last().map(String::as_str), Some("0 43"));
        assert_eq!(bench.identity(), "");

        // 3: a refused text keeps it open.
        let bench = Bench::new();
        bench.open();
        bench.answer.set(false);
        type_text(&bench.ui, "abc");
        keys(&bench.ui, "Return");
        assert_eq!(bench.identity(), "1:flat:1");
        assert_eq!(bench.text(), "abc");
        bench.answer.set(true);
        keys(&bench.ui, "Return");
        assert_eq!(bench.identity(), "");

        // 4: Escape commits nothing.
        let bench = Bench::new();
        bench.open();
        type_text(&bench.ui, "43");
        keys(&bench.ui, "Escape");
        assert_eq!(bench.log.take(), [] as [String; 0]);
        assert_eq!(bench.identity(), "");

        // 5: another cell does not open over a refused text.
        let bench = Bench::new();
        bench.open();
        bench.answer.set(false);
        type_text(&bench.ui, "abc");
        bench.double_click("WebAngleCellUnit::second");
        let log = bench.log.take();
        assert!(!log.is_empty(), "the text was offered");
        assert!(log.iter().all(|entry| entry == "0 abc"), "{log:?}");
        assert_eq!(bench.identity(), "1:flat:1");
        assert_eq!(bench.text(), "abc");

        // 6: another cell commits the text first.
        let bench = Bench::new();
        bench.open();
        type_text(&bench.ui, "43");
        bench.double_click("WebAngleCellUnit::second");
        assert_eq!(bench.log.take().first().map(String::as_str), Some("0 43"));
        assert_eq!(bench.identity(), "1:flat:2");
        assert_eq!((bench.text(), bench.opened()), ("42.00".into(), "42.00".into()));

        // 7: a text another action applied is not committed again on the way out.
        let bench = Bench::new();
        bench.open();
        type_text(&bench.ui, "43");
        let cell = bench.ui.global::<TierCellEdit>();
        cell.set_opened("43".into());
        cell.set_settled(true);
        keys(&bench.ui, "Return");
        assert_eq!(bench.log.take(), [] as [String; 0]);
        assert_eq!(bench.identity(), "");
    });
}
