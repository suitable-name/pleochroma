//! The filter panel: what its range rows and its count read, when it has a tag row, and the
//! tooltips of its standard widgets; and the search box with its clear button.

use crate::pointer::tooltips_over;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, DiagramItem, ElementHandle, FilterPanelUnit, LibraryModel,
    SearchBoxUnit, click, exists, find, holds_focus, keyboard_is_held, keys, on_ui_thread, pump,
    type_text,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

const CLEAR: &str = "Clear the Search";

fn search_box() -> (SearchBoxUnit, Calls<SharedString>) {
    let ui = SearchBoxUnit::new().expect("the unit is built");
    let edits = Calls::<SharedString>::default();
    ui.on_edited(edits.sink());
    (ui, edits)
}

/// The button gives the keyboard to the field before it goes; a press that did not hold it
/// takes nothing.
#[test]
fn clearing_a_search_by_keyboard_leaves_the_caret_in_the_box() {
    on_ui_thread(|| {
        for key in ["Space", "Return"] {
            let (ui, edits) = search_box();
            ui.invoke_put_caret();
            type_text(&ui, "ab");
            assert_eq!(edits.take(), ["a", "ab"]);
            keys(&ui, "Tab");
            assert!(holds_focus(&ui, "SearchBox::clear"));
            keys(&ui, "A");
            assert_eq!(edits.take(), [] as [slint::SharedString; 0]);
            keys(&ui, key);
            pump(0);
            assert_eq!(edits.take(), [""], "{key}");
            assert_eq!(ui.get_text(), "");
            assert!(!exists(&ui, CLEAR));
            assert!(holds_focus(&ui, "SearchBox::input"), "{key}");
            type_text(&ui, "c");
            assert_eq!(ui.get_text(), "c");
        }

        for by_action in [false, true] {
            let (ui, edits) = search_box();
            ui.set_text("ab".into());
            pump(0);
            let button = find(&ui, AccessibleRole::Button, CLEAR);
            assert_eq!(
                button.accessible_description().as_deref(),
                Some("List every term again.")
            );
            if by_action {
                button.invoke_accessible_default_action();
            } else {
                click(&button);
            }
            pump(0);
            assert_eq!(ui.get_text(), "");
            assert_eq!(edits.take(), [""]);
            assert!(!keyboard_is_held(&ui), "by action: {by_action}");
        }

        let (ui, _edits) = search_box();
        ui.invoke_put_caret();
        type_text(&ui, "ab");
        click(&find(&ui, AccessibleRole::Button, CLEAR));
        type_text(&ui, "c");
        assert_eq!(ui.get_text(), "c");
    });
}

#[test]
fn the_box_opens_with_the_words_of_its_host() {
    on_ui_thread(|| {
        let (ui, edits) = search_box();
        assert!(!ui.get_focused());
        ui.invoke_put_caret();
        pump(0);
        assert!(ui.get_focused());
        assert!(!exists(&ui, CLEAR));
        ui.set_text("ruby".into());
        pump(0);
        let field = find(&ui, AccessibleRole::TextInput, "Search the Terms");
        assert_eq!(field.accessible_value().as_deref(), Some("ruby"));
        assert!(exists(&ui, CLEAR));
        assert_eq!(edits.take(), [] as [slint::SharedString; 0]);
    });
}

/// A host that takes a key keeps it from the field; one that does not changes nothing.
#[test]
fn the_search_box_offers_a_key_to_its_host_first() {
    on_ui_thread(|| {
        for (takes, expected) in [(true, "abc"), (false, "acb")] {
            let (ui, _edits) = search_box();
            ui.invoke_put_caret();
            type_text(&ui, "ab");
            let asked = ui.get_asked();
            ui.set_takes_keys(takes);
            keys(&ui, "Left");
            ui.set_takes_keys(false);
            type_text(&ui, "c");
            assert_eq!(ui.get_text(), expected);
            assert_eq!(ui.get_asked(), asked + 2);
        }

        let (ui, _edits) = search_box();
        ui.invoke_put_plain_caret();
        type_text(&ui, "ab");
        keys(&ui, "Left");
        type_text(&ui, "c");
        assert_eq!(ui.get_plain_text(), "acb");
        assert_eq!(ui.get_asked(), 0);
    });
}

/// Counts the calls of `filters_changed`.
fn count_filter_changes(ui: &FilterPanelUnit) -> Calls<()> {
    let calls = Calls::<()>::default();
    let sink = calls.sink();
    ui.global::<LibraryModel>()
        .on_filters_changed(move || sink(()));
    calls
}

/// The top of the first element labelled `label`.
fn top(ui: &FilterPanelUnit, label: &str) -> f32 {
    ElementHandle::find_by_accessible_label(ui, label)
        .next()
        .expect("the labelled element")
        .absolute_position()
        .y
}

/// The room between the "My Designs Only" switch and the tilt filters, where the tag row lives.
fn gap(ui: &FilterPanelUnit) -> f32 {
    top(ui, "Tilt Performance Filters") - top(ui, "My Designs Only")
}

#[test]
fn every_range_row_shows_every_step_of_its_slider() {
    on_ui_thread(|| {
        let ui = FilterPanelUnit::new().expect("the unit");
        let library = ui.global::<LibraryModel>();
        library.set_volume_bounds_min(0.1);
        library.set_volume_bounds_max(0.4);
        library.set_volume_filter_min(0.215);
        library.set_volume_filter_max(0.4);
        library.set_ri_bounds_min(1.4);
        library.set_ri_bounds_max(2.6);
        library.set_ri_filter_min(1.54);
        library.set_ri_filter_max(1.7);
        library.set_lw_bounds_min(1.0);
        library.set_lw_bounds_max(3.0);
        library.set_lw_filter_min(1.0);
        library.set_lw_filter_max(1.5);
        library.set_facets_bounds_min(20.0);
        library.set_facets_bounds_max(200.0);
        library.set_facets_filter_min(57.0);
        library.set_facets_filter_max(98.0);
        let calls = count_filter_changes(&ui);
        ui.invoke_open();
        pump(0);

        for text in [
            "Volume (Vol/W³) from 0.215 to 0.400",
            "0.215 – 0.400",
            "Refractive Index from 1.54 to 1.70",
            "1.54 – 1.70",
            "L/W Ratio from 1.00 to 1.50",
            "1.00 – 1.50",
            "Facet Count from 57 to 98",
            "57 – 98",
        ] {
            assert!(exists(&ui, text), "{text}");
        }

        find(
            &ui,
            AccessibleRole::Slider,
            "Volume (Vol/W³), lowest value to keep",
        )
        .invoke_accessible_increment_action();
        pump(0);

        assert!(exists(&ui, "Volume (Vol/W³) from 0.216 to 0.400"));
        assert_eq!(calls.take().len(), 1);
    });
}

#[test]
fn without_tags_the_panel_has_no_tag_row() {
    on_ui_thread(|| {
        let ui = FilterPanelUnit::new().expect("the unit");
        let calls = count_filter_changes(&ui);
        ui.invoke_open();
        pump(0);
        let without = gap(&ui);
        assert!(!exists(&ui, "Tags"));

        let tags = vec![SharedString::from("keep"), SharedString::from("sold")];
        ui.global::<LibraryModel>()
            .set_all_tags(ModelRc::new(VecModel::from(tags)));
        pump(0);
        assert!(exists(&ui, "Tags"));
        let with = gap(&ui);
        assert!(with - without >= 60.0, "{without} then {with}");

        click(&find(&ui, AccessibleRole::Button, "keep"));
        pump(600);
        assert_eq!(
            ui.global::<LibraryModel>().get_active_tag_filter_name(),
            "keep"
        );
        click(&find(&ui, AccessibleRole::Button, "keep"));
        pump(0);
        assert_eq!(
            ui.global::<LibraryModel>().get_active_tag_filter_name(),
            ""
        );
        assert_eq!(calls.take().len(), 2);
    });
}

/// Fails when the count line has the wrong plural.
#[test]
fn the_filter_count_reads_right_for_one_and_for_many() {
    on_ui_thread(|| {
        let ui = FilterPanelUnit::new().expect("the unit");
        let library = ui.global::<LibraryModel>();
        ui.invoke_open();
        for (matched, listed, said) in [
            (0, 0, "0 designs match"),
            (1, 1, "1 design matches"),
            (2, 2, "2 designs match"),
            (1000, 1000, "1000 designs match"),
            (1240, 1240, "1240 designs match"),
            (1240, 1000, "1000 of 1240 matching designs shown"),
        ] {
            let page = vec![DiagramItem::default(); listed];
            library.set_diagram_list(ModelRc::new(VecModel::from(page)));
            library.set_matched_count(matched);
            pump(0);
            assert!(exists(&ui, said), "{said}");
            if matched == 1 {
                assert!(!exists(&ui, "1 design match"));
            }
        }
    });
}

/// The switch, "Use Current Material" and the Center slider use the rules of the model.
#[test]
fn the_panel_follows_the_rules_of_the_model() {
    on_ui_thread(|| {
        const SWITCH: &str = "RI Match (Current Material)";
        let ui = FilterPanelUnit::new().expect("the unit");
        let library = ui.global::<LibraryModel>();
        library.set_ri_bounds_min(1.54);
        library.set_ri_bounds_max(1.76);
        library.set_ri_material_default(1.72);
        pleochroma_cut_ui_units::resize!(ui, 600.0, 1600.0);
        ui.invoke_open();
        pump(0);

        click(&find(&ui, AccessibleRole::Checkbox, SWITCH));
        pump(600);
        assert!(exists(&ui, "Center 1.72 \u{b1} 0.02"));

        click(&find(&ui, AccessibleRole::Slider, "RI Match Center"));
        pump(600);
        assert!(library.get_ri_center_chosen());
        let chosen = library.get_ri_tolerance_center();
        assert!(chosen > 1.6 && chosen < 1.7, "{chosen}");

        click(&find(&ui, AccessibleRole::Checkbox, SWITCH));
        pump(600);
        click(&find(&ui, AccessibleRole::Checkbox, SWITCH));
        pump(600);
        assert!(library.get_ri_tolerance_enabled());
        assert!((library.get_ri_tolerance_center() - chosen).abs() < 1e-6);

        // Pressed by its action: in the test font (1 em per byte) the row is wider than the
        // panel, and a popup element reports no window position to press at.
        find(&ui, AccessibleRole::Button, "Use Current Material").invoke_accessible_default_action();
        pump(0);
        assert!(!library.get_ri_center_chosen());
        assert!((library.get_ri_tolerance_center() - 1.72).abs() < 1e-6);
    });
}

/// Fails when a standard widget of the RI Match or tilt filter forms has no tooltip.
#[test]
fn the_widgets_of_the_filter_forms_open_one_tooltip_each() {
    on_ui_thread(|| {
        let ui = FilterPanelUnit::new().expect("the unit");
        let library = ui.global::<LibraryModel>();
        library.set_ri_tolerance_enabled(true);
        library.set_ri_bounds_min(1.4);
        library.set_ri_bounds_max(2.6);
        pleochroma_cut_ui_units::resize!(ui, 600.0, 1600.0);
        ui.invoke_open();
        pump(0);

        for label in [
            "RI Match Center",
            "RI Match Tolerance, Plus or Minus",
            "Threshold in Percent",
            "Tilt Radius in Degrees",
        ] {
            let slider = find(&ui, AccessibleRole::Slider, label);
            assert_eq!(tooltips_over(&ui, &slider), 1, "{label}");
        }
        for label in ["Tilt Figure", "At Most or at Least", "Worst Case or Mean"] {
            let combo = find(&ui, AccessibleRole::Combobox, label);
            assert_eq!(tooltips_over(&ui, &combo), 1, "{label}");
        }

        let figure = find(&ui, AccessibleRole::Combobox, "Tilt Figure");
        let bound = find(&ui, AccessibleRole::Combobox, "At Most or at Least");
        assert!(figure.size().width >= 100.0);
        assert!(bound.size().width >= 100.0);
        assert!(figure.absolute_position().x + figure.size().width <= bound.absolute_position().x);
    });
}
