//! What the gallery, the page and the map pair do on a press: they ask, and write no property
//! that both windows show.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, PathDetailUnit, PathsCard, PathsGalleryUnit, PathsGridRow, PathsModel,
    PathsPictures, PathsRowKind, PathsSection, PathsStepRow, PatternMapPairUnit, click, exists,
    find, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle, ModelRc, VecModel};

/// Presses "More" on the gallery's card.
fn press_more() {
    let ui = PathsGalleryUnit::new().expect("the unit is built");
    let model = ui.global::<PathsModel>();
    model.set_window_advanced(true);
    model.set_has_result(true);
    model.set_cards(ModelRc::new(VecModel::from(vec![PathsCard {
        id: 1,
        title: "Culet facets".into(),
        ..PathsCard::default()
    }])));
    model.set_card_pictures(ModelRc::new(VecModel::from(vec![PathsPictures::default()])));
    model.set_grid_rows(ModelRc::new(VecModel::from(vec![PathsGridRow {
        kind: PathsRowKind::Cards,
        first: 0,
        count: 1,
        ..PathsGridRow::default()
    }])));
    model.set_gallery_open(true);
    let opened = Calls::default();
    model.on_open_detail(opened.sink());
    model.set_selected(-1);
    pump(0);

    click(&find(
        &ui,
        AccessibleRole::Button,
        "More about Culet facets",
    ));
    assert_eq!(opened.take(), vec![0]);
    assert!(!model.get_detail_open());
    assert_eq!(model.get_selected(), -1);
}

/// Presses "All Paths" on the page.
fn press_all_paths() {
    let ui = PathDetailUnit::new().expect("the unit is built");
    let model = ui.global::<PathsModel>();
    model.set_detail_open(true);
    model.set_selected(0);
    let closed = Calls::<()>::default();
    let sink = closed.sink();
    model.on_close_detail(move || sink(()));
    pump(0);

    click(&find(&ui, AccessibleRole::Button, "All Paths"));
    assert_eq!(closed.take().len(), 1);
    assert!(model.get_detail_open());
    assert_eq!(model.get_selected(), 0);
}

/// Presses the five section heads and the second map segment on the page.
fn press_the_page() {
    let ui = PathDetailUnit::new().expect("the unit is built");
    pleochroma_cut_ui_units::resize!(ui, 900.0, 2400.0);
    let model = ui.global::<PathsModel>();
    model.set_detail_open(true);
    model.set_selected(0);
    model.set_detail_steps(ModelRc::new(VecModel::from(vec![
        PathsStepRow::default(),
        PathsStepRow::default(),
    ])));
    let sections = Calls::default();
    model.on_toggle_section(sections.sink());
    let layers = Calls::default();
    model.on_pick_map_layer(layers.sink());
    pump(0);

    for (head, section) in [
        ("STEPS", PathsSection::Steps),
        ("FIGURES", PathsSection::Figures),
        ("BY REGION", PathsSection::Regions),
        ("ROCK MAPS", PathsSection::Maps),
        ("WHAT CHANGES ON THE SHEET", PathsSection::Sheet),
    ] {
        pump(600);
        click(&find(&ui, AccessibleRole::Button, head));
        assert_eq!(sections.take(), vec![section], "{head}");
    }
    click(&find(
        &ui,
        AccessibleRole::RadioButton,
        "Viewer's Reflection",
    ));
    assert_eq!(layers.take(), vec![1]);

    assert!(model.get_detail_steps_open() && model.get_detail_figures_open());
    assert!(model.get_detail_regions_open() && model.get_detail_maps_open());
    assert!(model.get_detail_sheet_open());
    assert_eq!(model.get_map_layer(), 0);
    assert_eq!(model.get_selected(), 0);

    model.set_detail_maps_open(false);
    pump(0);
    assert!(!exists(&ui, "Viewer's Reflection"));
    let head = find(&ui, AccessibleRole::Button, "ROCK MAPS");
    assert_eq!(head.accessible_expanded(), Some(false));
}

/// Presses a card and the move types link of the gallery.
fn press_the_gallery() {
    let ui = PathsGalleryUnit::new().expect("the unit is built");
    // Tall enough for the move types link under the card to be in view.
    pleochroma_cut_ui_units::resize!(ui, 1000.0, 900.0);
    let model = ui.global::<PathsModel>();
    model.set_window_advanced(true);
    model.set_has_result(true);
    model.set_cards(ModelRc::new(VecModel::from(vec![PathsCard {
        id: 1,
        title: "Culet facets".into(),
        ..PathsCard::default()
    }])));
    model.set_card_pictures(ModelRc::new(VecModel::from(vec![PathsPictures::default()])));
    model.set_tried_line("11 move types, 214 designs tried.".into());
    model.set_grid_rows(ModelRc::new(VecModel::from(vec![
        PathsGridRow {
            kind: PathsRowKind::Cards,
            first: 0,
            count: 1,
            ..PathsGridRow::default()
        },
        PathsGridRow {
            kind: PathsRowKind::Tail,
            first: 1,
            tried: true,
            ..PathsGridRow::default()
        },
    ])));
    model.set_gallery_open(true);
    model.set_selected(-1);
    let picked = Calls::default();
    model.on_select(picked.sink());
    let previewed = Calls::default();
    model.on_preview(previewed.sink());
    let sections = Calls::default();
    model.on_toggle_section(sections.sink());
    pump(0);

    let card = find(&ui, AccessibleRole::ListItem, "Path Culet facets");
    assert_eq!(card.accessible_item_selectable(), Some(true));
    card.invoke_accessible_default_action();
    assert_eq!(picked.take(), [0]);

    for picture in ["Face up", "Rocked 0°"] {
        click(&find(&ui, AccessibleRole::Image, picture));
        assert_eq!(picked.take(), [0], "{picture}");
    }
    for chord in ["Space", "Return"] {
        keys(&ui, chord);
        assert_eq!(picked.take(), [0], "{chord}");
    }
    assert!(
        previewed.take().is_empty(),
        "selection alone must not preview"
    );
    assert_eq!(model.get_selected(), -1);
    pump(600);
    click(&find(&ui, AccessibleRole::Button, "Show the Move Types"));
    assert_eq!(sections.take(), vec![PathsSection::Tried]);
    assert!(!model.get_tried_open());
}

/// Presses both segments of the map pair.
fn press_the_pair() {
    let ui = PatternMapPairUnit::new().expect("the unit is built");
    let picked = Calls::default();
    ui.on_layer_picked(picked.sink());
    pump(0);

    click(&find(
        &ui,
        AccessibleRole::RadioButton,
        "Viewer's Reflection",
    ));
    pump(600);
    click(&find(
        &ui,
        AccessibleRole::RadioButton,
        "Static When Rocked",
    ));
    assert_eq!(picked.take(), vec![1, 0]);
    assert_eq!(ui.get_layer(), 0);
}

#[test]
fn the_page_and_the_gallery_only_ask() {
    on_ui_thread(|| {
        press_the_page();
        press_the_gallery();
        press_the_pair();
    });
}

#[test]
fn more_and_all_paths_only_ask() {
    on_ui_thread(|| {
        press_more();
        press_all_paths();
    });
}
