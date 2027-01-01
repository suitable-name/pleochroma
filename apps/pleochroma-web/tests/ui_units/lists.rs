//! The design library's list and the template gallery: one Tab stop each, moved with the
//! arrow keys.

use pleochroma_web_ui_units::{
    AccessibleRole, Calls, ElementHandle, GalleryModel, LibraryModel, LibraryRow, TemplateCard,
    WebLibraryUnit, WebTemplatesUnit, click, element_holds_keyboard, find, keys, on_ui_thread,
    pump,
};
use slint::{ComponentHandle, ModelRc, VecModel};

/// Puts twenty designs into the list with `selected` chosen, as the app does.
fn show(ui: &WebLibraryUnit, selected: &str) {
    let rows: Vec<LibraryRow> = (0..20)
        .map(|n| LibraryRow {
            id: format!("id{n}").into(),
            title: format!("Design {n}").into(),
            selected: format!("id{n}") == selected,
            ..LibraryRow::default()
        })
        .collect();
    let at = rows.iter().position(|row| row.selected);
    let model = ui.global::<LibraryModel>();
    model.set_selected_row(at.and_then(|at| i32::try_from(at).ok()).unwrap_or(-1));
    model.set_has_selection(!selected.is_empty());
    model.set_rows(ModelRc::new(VecModel::from(rows)));
}

/// Whether `inner` lies between the top and the bottom of `outer`.
fn within(outer: &ElementHandle, inner: &ElementHandle) -> bool {
    let top = outer.absolute_position().y;
    let at = inner.absolute_position().y;
    at >= top - 0.5 && at + inner.size().height <= top + outer.size().height + 0.5
}

#[test]
fn the_library_list_is_moved_with_the_arrow_keys() {
    on_ui_thread(|| {
        let ui = WebLibraryUnit::new().expect("the unit is built");
        let chosen = Calls::default();
        let opened = Calls::default();
        let model = ui.global::<LibraryModel>();
        let (record, weak) = (chosen.sink(), ui.as_weak());
        model.on_select(move |id| {
            record(id.to_string());
            show(&weak.upgrade().expect("the window is there"), &id);
        });
        let open = opened.sink();
        model.on_open_selected(move || open(()));
        show(&ui, "");
        pump(0);
        let list = || find(&ui, AccessibleRole::List, "Designs");
        let row = |title: &str| find(&ui, AccessibleRole::ListItem, title);

        // One Tab stop, after the filter chips.
        click(&find(&ui, AccessibleRole::Button, "Show Ignored"));
        keys(&ui, "Tab");
        assert!(element_holds_keyboard(&ui, &list()));
        keys(&ui, "Tab");
        assert!(!element_holds_keyboard(&ui, &list()));

        click(&row("Design 0"));
        assert!(element_holds_keyboard(&ui, &list()));
        keys(&ui, "Down");
        keys(&ui, "Down");
        keys(&ui, "End");
        assert!(within(&list(), &row("Design 19")));
        keys(&ui, "Down");
        keys(&ui, "Home");
        assert!(within(&list(), &row("Design 0")));
        keys(&ui, "Up");
        assert_eq!(chosen.take(), ["id0", "id1", "id2", "id19", "id0"]);
        keys(&ui, "Return");
        assert_eq!(opened.take().len(), 1);
        assert_eq!(ui.get_passed(), 0);
        keys(&ui, "x");
        assert_eq!(ui.get_passed(), 1, "another key is left to the window");

        show(&ui, "");
        pump(0);
        keys(&ui, "Return");
        assert_eq!(opened.take().len(), 0);
        keys(&ui, "Up");
        assert_eq!(chosen.take(), ["id0"]);

        // On a narrow window the detail takes the list's place and Escape still returns.
        show(&ui, "");
        ui.set_screen_width(600.0);
        pump(0);
        keys(&ui, "Down");
        pump(0);
        keys(&ui, "Escape");
        assert_eq!(chosen.take(), ["id0", ""]);
    });
}

#[test]
fn a_template_is_chosen_with_the_arrow_keys() {
    on_ui_thread(|| {
        let ui = WebTemplatesUnit::new().expect("the unit is built");
        let indices = [3, 1, 4, 0, 2];
        let cards: Vec<TemplateCard> = indices
            .iter()
            .map(|n| TemplateCard {
                name: format!("Card {n}").into(),
                ..TemplateCard::default()
            })
            .collect();
        ui.global::<GalleryModel>()
            .set_templates(ModelRc::new(VecModel::from(cards)));
        ui.set_indices(ModelRc::new(VecModel::from(indices.to_vec())));
        ui.set_groups(ModelRc::new(VecModel::from(vec![1, 1, 2, 2, 0])));
        ui.set_designed_for(ModelRc::new(VecModel::from(vec![
            slint::SharedString::new();
            5
        ])));
        pump(0);
        let gallery = || find(&ui, AccessibleRole::List, "Start From");
        let shown = || {
            let name = format!("Card {}", ui.get_selected_index());
            within(&gallery(), &find(&ui, AccessibleRole::ListItem, &name))
        };

        keys(&ui, "Tab");
        assert!(element_holds_keyboard(&ui, &gallery()));
        for (key, index) in [
            ("Down", 4),
            ("Down", 0),
            ("Down", 2),
            ("Down", 2),
            ("Up", 0),
            ("Home", 3),
            ("Up", 3),
        ] {
            keys(&ui, key);
            pump(0);
            assert_eq!(ui.get_selected_index(), index, "{key}");
            assert!(shown(), "{key}");
        }
        assert_eq!(ui.get_selects(), 5);
        keys(&ui, "Return");
        assert_eq!(ui.get_creates(), 1);

        ui.set_selected_index(2);
        pump(0);
        assert!(shown());
        keys(&ui, "Up");
        pump(0);
        assert_eq!(ui.get_selected_index(), 0, "the keys go on from the new card");
        assert!(shown());
    });
}
