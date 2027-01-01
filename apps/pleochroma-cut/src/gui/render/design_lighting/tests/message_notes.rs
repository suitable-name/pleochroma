use super::super::{deferred, toast_after_open};
use crate::{
    MainWindow, MessageModel,
    gui::messages::{self, MessageKind},
};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use slint::{ComponentHandle, Model};

#[test]
fn a_note_after_an_open_belongs_to_the_design_it_was_made_for() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        messages::install(&ui);
        toast_after_open(&ui, "n1".into(), MessageKind::Info);
        pump(1199);
        assert!(ui.get_toast_message().is_empty());
        pump(1);
        assert_eq!(ui.get_toast_message(), "n1");

        toast_after_open(&ui, "n2".into(), MessageKind::Info);
        deferred::note_opening();
        pump(1200);
        assert_eq!(ui.get_toast_message(), "n1");

        messages::tell(&ui, "bad", MessageKind::Error);
        toast_after_open(&ui, "n3".into(), MessageKind::Info);
        pump(1200);
        assert_eq!(ui.get_toast_message(), "n3");
        let rows = ui.global::<MessageModel>().get_rows();
        assert!(rows.iter().any(|row| row.text == "bad" && row.kind == "error"));

        toast_after_open(&ui, "closed".into(), MessageKind::Info);
        let gone = ui.as_weak();
        drop(ui);
        pump(1200);
        assert!(gone.upgrade().is_none());
    });
}
