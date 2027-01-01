//! The arrow keys of the library list act on the design the cursor holds.

use super::library::library;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, DiagramItem, LibraryModel, click, exists, find, keys, on_ui_thread, pump,
};
use slint::platform::WindowEvent;
use slint::{ComponentHandle, Model};

fn design(id: i32, title: &str) -> DiagramItem {
    DiagramItem {
        id,
        title: title.into(),
        ..DiagramItem::default()
    }
}

#[test]
fn the_arrow_keys_move_the_cursor_and_enter_selects_its_design() {
    on_ui_thread(|| {
        let (ui, rows) = library(&["A", "B", "C"]);
        for (row, (id, title)) in [(11, "A"), (12, "B"), (13, "C")].into_iter().enumerate() {
            rows.set_row_data(row, design(id, title));
        }
        pump(0);
        let model = ui.global::<LibraryModel>();
        let steps = Calls::<i32>::default();
        let sink = steps.sink();
        let weak = ui.as_weak();
        model.on_move_cursor(move |step| {
            sink(step);
            let Some(ui) = weak.upgrade() else { return -1 };
            let model = ui.global::<LibraryModel>();
            let ids: Vec<i32> = model.get_diagram_list().iter().map(|item| item.id).collect();
            let held = ids.iter().position(|&id| id == model.get_cursor_id());
            let row = held.map_or(0, |held| {
                if step < 0 {
                    held.saturating_sub(1)
                } else {
                    (held + 1).min(ids.len() - 1)
                }
            });
            model.set_cursor_id(ids[row]);
            i32::try_from(row).unwrap_or(-1)
        });
        let selects = Calls::<i32>::default();
        model.on_select_diagram(selects.sink());

        // A click gives the list the keyboard.
        click(&find(&ui, AccessibleRole::ListItem, "A"));
        model.set_cursor_id(-1);
        selects.clear();
        keys(&ui, "Down");
        keys(&ui, "Down");
        keys(&ui, "Return");
        assert_eq!(steps.take(), [1, 1]);
        assert_eq!(selects.take(), [12]);

        rows.set_row_data(0, design(21, "Z"));
        pump(0);
        keys(&ui, "Space");
        assert_eq!(selects.take(), [12]);
        keys(&ui, "Up");
        assert_eq!(steps.take(), [-1]);
        assert_eq!(model.get_cursor_id(), 21);

        model.set_cursor_id(-1);
        keys(&ui, "Return");
        assert_eq!(selects.take(), [] as [i32; 0]);

        // A design without a usable id takes no cursor.
        ui.window().dispatch_event(WindowEvent::PointerExited);
        rows.set_vec(vec![design(-1, "N")]);
        pump(0);
        assert!(exists(&ui, "N"), "the row is built");
        assert!(!exists(&ui, "More Actions for N"));
    });
}
