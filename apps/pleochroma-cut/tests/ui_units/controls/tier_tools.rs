//! The tier table's Offset box, which sends its text, keeps it until the answer is yes and sends
//! nothing while the table is locked; and the cards of the template gallery, each of which can
//! be picked.

use std::{cell::Cell, rc::Rc};

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, GuideModel, TemplateCardData, TemplateGalleryModel,
    TemplateGalleryUnit, TierTableModel, TierTableToolbarUnit, click, find, keys, on_ui_thread,
    type_text,
};
use slint::{ComponentHandle as _, ModelRc, SharedString, VecModel};

/// A section of one card without a shape line or a picture.
fn one_card(template_index: i32, name: &str) -> ModelRc<TemplateCardData> {
    ModelRc::new(VecModel::from(vec![TemplateCardData {
        name: name.into(),
        template_index,
        ..TemplateCardData::default()
    }]))
}

#[test]
fn every_template_card_can_be_picked() {
    on_ui_thread(|| {
        let ui = TemplateGalleryUnit::new().expect("the unit is built");
        let gallery = ui.global::<TemplateGalleryModel>();
        gallery.set_shapes(one_card(1, "Round Brilliant"));
        gallery.set_variants(one_card(6, "Oval Brilliant"));
        gallery.set_blank(one_card(0, "Empty"));
        let chosen: Calls<i32> = Calls::default();
        gallery.on_template_chosen(chosen.sink());
        ui.global::<EditorModel>().set_new_template_index(-1);

        let cards = || {
            ["Round Brilliant", "Oval Brilliant", "Empty"]
                .map(|name| find(&ui, AccessibleRole::RadioButton, name))
        };
        let checked = || cards().map(|card| card.accessible_checked() == Some(true));
        let picked = || ui.global::<EditorModel>().get_new_template_index();
        for card in cards() {
            assert_eq!(card.accessible_enabled(), Some(true));
        }

        keys(&ui, "Tab");
        keys(&ui, "Tab");
        keys(&ui, "Space");
        keys(&ui, "A");
        keys(&ui, "Return");
        assert_eq!(chosen.take(), [6, 6]);
        assert_eq!(picked(), 6);
        assert_eq!(checked(), [false, true, false]);

        click(&cards()[0]);
        assert_eq!(chosen.take(), [1]);
        assert_eq!(picked(), 1);
        assert_eq!(checked(), [true, false, false]);

        cards()[2].invoke_accessible_default_action();
        assert_eq!(chosen.take(), [0]);
        assert_eq!(picked(), 0);
        assert_eq!(checked(), [false, false, true]);
    });
}

#[test]
fn the_offset_box_asks_with_its_text_alone() {
    on_ui_thread(|| {
        let ui = TierTableToolbarUnit::new().expect("the unit is built");
        ui.global::<EditorModel>().set_multi_selected_count(2);
        let answer = Rc::new(Cell::new(true));
        let calls: Calls<SharedString> = Calls::default();
        let sink = calls.sink();
        let reply = Rc::clone(&answer);
        ui.global::<TierTableModel>()
            .on_offset_selected(move |text| {
                sink(text);
                reply.get()
            });
        let field = || find(&ui, AccessibleRole::TextInput, "Offset in Degrees");

        click(&field());
        type_text(&ui, "0.5");
        keys(&ui, "Return");
        assert_eq!(field().accessible_value().as_deref(), Some(""));

        answer.set(false);
        type_text(&ui, "0.7");
        click(&find(&ui, AccessibleRole::Button, "Offset"));
        assert_eq!(field().accessible_value().as_deref(), Some("0.7"));
        assert_eq!(
            calls.take(),
            [SharedString::from("0.5"), SharedString::from("0.7")]
        );

        click(&field());
        keys(&ui, "Ctrl+A");
        keys(&ui, "Backspace");
        keys(&ui, "Return");
        assert!(calls.take().is_empty(), "an empty box sends nothing");

        // An open guide with no step allows nothing.
        ui.global::<GuideModel>().set_open(true);
        type_text(&ui, "0.9");
        keys(&ui, "Return");
        assert!(calls.take().is_empty(), "a locked table sends nothing");
    });
}
