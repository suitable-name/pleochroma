//! The Design Paths gallery, detail page and map pair as units: their controls only ask, and
//! the components write no property that both windows show.

mod asks;
mod gallery;
mod help;
mod spoken_names;

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, PathDetailUnit, PathsAlone, PathsBaseTile, PathsCard,
    PathsFigureGroup, PathsGalleryUnit, PathsGridRow, PathsModel, PathsPictures, PathsRowKind,
    PathsSection, PathsSheetRow, PathsStepRow, click, element_holds_keyboard, exists, find,
    focus_path, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle, ModelRc, VecModel};

/// The stacked card and the row form each have one height, whatever a card says.
#[test]
fn every_card_of_a_form_has_the_same_height() {
    on_ui_thread(|| {
        let ui = PathsGalleryUnit::new().expect("the unit is built");
        let model = ui.global::<PathsModel>();
        model.set_has_result(true);
        model.set_has_base(true);
        model.set_base_tile(PathsBaseTile {
            title: "Your design now".into(),
            ..PathsBaseTile::default()
        });
        let cards: Vec<PathsCard> = [
            ("Short", ""),
            ("Middle", "Adds facets to the pavilion."),
            (
                "Long",
                "Adds facets to the pavilion and to the crown, moves the meet points and keeps \
                 the outline and the table of the stone as they are now.",
            ),
        ]
        .into_iter()
        .zip(1..)
        .map(|((title, sentence), id)| PathsCard {
            id,
            title: title.into(),
            sentence: sentence.into(),
            ..PathsCard::default()
        })
        .collect();
        model.set_cards(ModelRc::new(VecModel::from(cards)));
        model.set_card_pictures(ModelRc::new(VecModel::from(vec![
            PathsPictures::default(),
            PathsPictures::default(),
            PathsPictures::default(),
        ])));
        model.set_gallery_open(true);

        for (width, columns, height) in [(900.0, 2, 540.0), (620.0, 1, 350.0)] {
            pleochroma_cut_ui_units::resize!(ui, width, 2600.0);
            pump(0);
            let rows: Vec<PathsGridRow> = (0..4 / columns)
                .map(|row| PathsGridRow {
                    kind: PathsRowKind::Cards,
                    first: row * columns,
                    count: columns,
                    ..PathsGridRow::default()
                })
                .collect();
            model.set_grid_rows(ModelRc::new(VecModel::from(rows)));
            pump(0);

            for label in ["Your design now", "Path Short", "Path Middle", "Path Long"] {
                let card = find(&ui, AccessibleRole::ListItem, label);
                let got = card.size().height;
                assert!((got - height).abs() < 0.5, "{width}: {label}: {got}");
            }
        }
    });
}

/// Every element of the page whose component is `kind`.
fn of_type(ui: &PathDetailUnit, kind: &str) -> Vec<ElementHandle> {
    ElementHandle::find_by_element_type_name(ui, kind).collect()
}

/// Gives the unit this size and lets the page follow.
fn sized(ui: &PathDetailUnit, width: f32, height: f32) {
    pleochroma_cut_ui_units::resize!(ui, width, height);
    pump(0);
}

#[test]
fn the_page_shows_the_parts_in_both_heads() {
    on_ui_thread(|| {
        let ui = PathDetailUnit::new().expect("the unit is built");
        let model = ui.global::<PathsModel>();
        model.set_cards(ModelRc::new(VecModel::from(vec![PathsCard {
            title: "Culet facets".into(),
            sentence: "Adds facets.".into(),
            status_line: "Cuts to meet points.".into(),
            angles_only: true,
            rocked_tilt_deg: 10,
            ..PathsCard::default()
        }])));
        model.set_card_pictures(ModelRc::new(VecModel::from(vec![PathsPictures::default()])));
        model.set_selected(0);

        for (width, height, compact) in [
            (700.0, 700.0, false),
            (591.0, 700.0, true),
            (700.0, 599.0, true),
            (592.0, 600.0, false),
        ] {
            sized(&ui, width, height);
            let case = (width, height);
            assert_eq!(ui.get_compact(), compact, "{case:?}");
            for text in [
                "Adds facets.",
                "Cuts to meet points.",
                "Angles only",
                "Face up",
                "Rocked 10\u{b0}",
            ] {
                assert!(exists(&ui, text), "{case:?} {text}");
            }
            let pictures = of_type(&ui, "CardPicture");
            assert_eq!(pictures.len(), 2, "{case:?}");
            for picture in pictures {
                assert!((picture.size().width - 150.0).abs() < 0.5, "{case:?}");
            }
            assert!(!exists(&ui, "More about Culet facets"), "{case:?}");
        }

        model.set_selected(-1);
        pump(0);
        assert!(of_type(&ui, "PathActions").is_empty());
    });
}

#[test]
fn a_changed_tier_is_a_block_that_grows_with_its_text() {
    const FROM: &str = "41.00\u{b0}\n96-12-24";
    const TO: &str = "42.00\u{b0}\n96-12-24";
    const MEETS: &str = "Meet P1\nand P2";
    const NEW: &str = "43.00\u{b0}\n0";

    on_ui_thread(|| {
        let ui = PathDetailUnit::new().expect("the unit is built");
        let model = ui.global::<PathsModel>();
        model.set_selected(0);
        model.set_detail_figures_open(false);
        model.set_detail_regions_open(false);
        model.set_detail_maps_open(false);
        model.set_detail_sheet_open(true);
        model.set_detail_sheet(ModelRc::new(VecModel::from(vec![
            PathsSheetRow {
                tag: "Changed".into(),
                order: 3,
                code: "P4".into(),
                name: "Pavilion Main".into(),
                from: FROM.into(),
                to: TO.into(),
                meets: MEETS.into(),
            },
            PathsSheetRow {
                tag: "New".into(),
                order: 4,
                code: "P5".into(),
                name: "Culet".into(),
                to: NEW.into(),
                ..PathsSheetRow::default()
            },
        ])));

        for width in [372.0, 1100.0] {
            sized(&ui, width, 2400.0);
            let at = |text: &str| {
                let element = ElementHandle::find_by_accessible_label(&ui, text)
                    .next()
                    .unwrap_or_else(|| panic!("{text:?} at {width}"));
                (element.absolute_position(), element.size())
            };
            let (from, to, meets, new) = (at(FROM), at(TO), at(MEETS), at(NEW));
            assert!(to.0.y - from.0.y >= 22.0, "{width}");
            assert!(meets.0.y - to.0.y >= 22.0, "{width}");
            assert!((from.0.x - to.0.x).abs() < 0.5, "{width}");
            assert!((from.0.x - meets.0.x).abs() < 0.5, "{width}");
            for (place, size) in [from, to, meets, new] {
                assert!(place.x >= 0.0 && place.x + size.width <= width, "{width}");
            }
            let blocks = of_type(&ui, "SheetRow");
            assert_eq!(blocks.len(), 2, "{width}");
            assert!(
                blocks[1].absolute_position().y >= meets.0.y + meets.1.height,
                "{width}"
            );
            // The new tier has its To line only.
            assert_eq!(of_type(&ui, "SheetLine").len(), 4, "{width}");
            let spoken = blocks[0].accessible_label().expect("a label");
            assert!(
                spoken.starts_with("Changed tier P4 Pavilion Main: "),
                "{spoken}"
            );
        }
    });
}

/// Presses Tab until the keyboard is in a section heading; `false` when it never is.
fn tab_to_a_head(ui: &PathDetailUnit) -> bool {
    (0..80).any(|_| {
        keys(ui, "Tab");
        focus_path(ui)
            .iter()
            .any(|name| name.contains("SectionHead"))
    })
}

#[test]
fn the_sections_of_a_path_open_from_the_keyboard() {
    on_ui_thread(|| {
        let ui = PathDetailUnit::new().expect("the unit is built");
        sized(&ui, 700.0, 700.0);
        let model = ui.global::<PathsModel>();
        model.set_selected(0);
        model.set_detail_steps(ModelRc::new(VecModel::from(vec![
            PathsStepRow::default(),
            PathsStepRow::default(),
        ])));
        model.set_detail_figures_open(true);
        let pressed = Calls::default();
        let sink = pressed.sink();
        let weak = ui.as_weak();
        model.on_toggle_section(move |section| {
            if let Some(ui) = weak.upgrade()
                && section == PathsSection::Figures
            {
                let model = ui.global::<PathsModel>();
                model.set_detail_figures_open(!model.get_detail_figures_open());
            }
            sink(section);
        });
        pump(0);

        let mut stops = Vec::new();
        for _ in 0..5 {
            assert!(tab_to_a_head(&ui), "{stops:?}");
            keys(&ui, "Space");
            stops.extend(pressed.take());
        }
        assert_eq!(
            stops,
            [
                PathsSection::Steps,
                PathsSection::Figures,
                PathsSection::Regions,
                PathsSection::Maps,
                PathsSection::Sheet,
            ]
        );

        // Space on the way round folded the figures; open them and stay on that heading.
        model.set_detail_figures_open(true);
        pump(0);
        let on_figures = (0..12).any(|_| {
            if !tab_to_a_head(&ui) {
                return false;
            }
            keys(&ui, "Return");
            let section = pressed.take();
            section == [PathsSection::Figures]
        });
        assert!(on_figures);
        model.set_detail_figures_open(true);
        pump(0);
        let head = || find(&ui, AccessibleRole::Button, "FIGURES");
        let mut open = Vec::new();
        for press in ["Space", "Return", "A"] {
            keys(&ui, press);
            open.push(model.get_detail_figures_open());
            let said = if model.get_detail_figures_open() {
                "Fold this section."
            } else {
                "Open this section."
            };
            assert_eq!(head().accessible_description().as_deref(), Some(said));
            assert_eq!(
                head().accessible_expanded(),
                Some(model.get_detail_figures_open())
            );
        }
        pump(600);
        click(&head());
        open.push(model.get_detail_figures_open());
        head().invoke_accessible_default_action();
        pump(0);
        open.push(model.get_detail_figures_open());
        assert_eq!(open, [false, true, true, false, true]);

        model.set_detail_steps(ModelRc::new(VecModel::from(vec![PathsStepRow::default()])));
        pump(0);
        assert!(!exists(&ui, "STEPS"));
    });
}

/// The badge of the gallery's summary line follows `stale`.
fn the_gallery_badge() {
    let ui = PathsGalleryUnit::new().expect("the unit is built");
    let model = ui.global::<PathsModel>();
    model.set_has_result(true);
    model.set_cards(ModelRc::new(VecModel::from(vec![PathsCard {
        id: 1,
        title: "Culet facets".into(),
        ..PathsCard::default()
    }])));
    model.set_gallery_open(true);
    for stale in [false, true] {
        model.set_stale(stale);
        pump(0);
        assert_eq!(exists(&ui, "Stale: Design Changed"), stale);
    }
}

/// The page's column head and legend are the model's words for the base.
fn the_page_words() {
    let ui = PathDetailUnit::new().expect("the unit is built");
    pleochroma_cut_ui_units::resize!(ui, 900.0, 2400.0);
    let model = ui.global::<PathsModel>();
    model.set_detail_open(true);
    model.set_selected(0);
    model.set_detail_groups(ModelRc::new(VecModel::from(vec![
        PathsFigureGroup::default(),
    ])));
    pump(0);
    assert!(exists(&ui, "YOUR DESIGN"));
    assert!(exists(&ui, "upper bar: your design"));

    model.set_base_column("PATH BEFORE".into());
    model.set_base_name("the path before".into());
    pump(0);
    assert!(exists(&ui, "PATH BEFORE"));
    assert!(exists(&ui, "upper bar: the path before"));
    assert!(!exists(&ui, "YOUR DESIGN"));
    assert!(!exists(&ui, "upper bar: your design"));
}

/// The bar over the picture at `width` by `height`, or the cards, for each state.
fn the_bar_at(width: f32, height: f32, covered: bool) {
    let ui = PathsGalleryUnit::new().expect("the unit is built");
    ui.set_window_mode(false);
    pleochroma_cut_ui_units::resize!(ui, width, height);
    let model = ui.global::<PathsModel>();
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
    let back = Calls::<()>::default();
    let sink = back.sink();
    model.on_back_to_paths(move || sink(()));

    for (alone, previewed, text, apply) in [
        (PathsAlone::No, -1, None, false),
        (
            PathsAlone::Layer,
            -1,
            Some("Showing: Viewer's Reflection"),
            false,
        ),
        (
            PathsAlone::Preview,
            0,
            Some("Previewing: Culet facets"),
            true,
        ),
        (PathsAlone::Preview, -1, None, false),
    ] {
        model.set_alone(alone);
        model.set_previewed(previewed);
        model.set_alone_text(text.unwrap_or_default().into());
        pump(0);
        let bar = covered && text.is_some();
        assert_eq!(exists(&ui, "Back to Paths"), bar, "{previewed} at {width}");
        // The card's own button also draws the word "Apply"; the bar's button is named just so.
        let bar_apply = ElementHandle::find_by_accessible_label(&ui, "Apply")
            .any(|element| element.accessible_role() == Some(AccessibleRole::Button));
        assert_eq!(bar_apply, bar && apply, "{previewed} at {width}");
        assert_eq!(
            exists(&ui, "Path Culet facets"),
            !bar,
            "{previewed} at {width}"
        );
        if bar {
            pump(600);
            click(&find(&ui, AccessibleRole::Button, "Back to Paths"));
            assert_eq!(back.take().len(), 1);
            assert_eq!(model.get_alone(), alone);
        }
    }
}

#[test]
fn the_bar_replaces_the_cards_and_brings_them_back() {
    on_ui_thread(|| {
        the_bar_at(900.0, 700.0, true);
        the_bar_at(1900.0, 900.0, false);
    });
}

#[test]
fn the_stale_mark_stands_where_the_result_is_shown() {
    on_ui_thread(|| {
        the_gallery_badge();
        the_page_words();
    });
}

/// The line under the page's actions stands only while something is missing.
#[test]
fn the_page_shows_its_note() {
    on_ui_thread(|| {
        let ui = PathDetailUnit::new().expect("the unit is built");
        pleochroma_cut_ui_units::resize!(ui, 900.0, 2400.0);
        let model = ui.global::<PathsModel>();
        model.set_detail_open(true);
        model.set_selected(0);
        for (note, shown) in [("", false), ("This page could not be measured.", true)] {
            model.set_detail_note(note.into());
            pump(0);
            assert_eq!(
                exists(&ui, "This page could not be measured."),
                shown,
                "{note:?}"
            );
        }
    });
}

/// Presses Tab until the button `label` has the keyboard.
fn tab_to<C: ComponentHandle>(ui: &C, label: &str) {
    let reached = (0..80).any(|_| {
        keys(ui, "Tab");
        element_holds_keyboard(ui, &find(ui, AccessibleRole::Button, label))
    });
    assert!(reached, "Tab never reaches {label}");
}

/// Lets the chain of change handlers that moves the keyboard run.
fn settle() {
    for _ in 0..4 {
        pump(0);
    }
}

#[test]
fn the_step_buttons_say_what_they_do() {
    on_ui_thread(|| {
        let ui = PathDetailUnit::new().expect("the unit is built");
        let model = ui.global::<PathsModel>();
        model.set_detail_open(true);
        model.set_selected(0);
        let previous = Calls::<()>::default();
        let sink = previous.sink();
        model.on_previous_path(move || sink(()));
        let next = Calls::<()>::default();
        let sink = next.sink();
        model.on_next_path(move || sink(()));

        let button = |label: &str| find(&ui, AccessibleRole::Button, label);
        for (has_previous, usable, hint, greyed, reason) in [
            (
                true,
                "Previous Path",
                "Show the path before this one.",
                "Next Path",
                "This is the last path.",
            ),
            (
                false,
                "Next Path",
                "Show the next path.",
                "Previous Path",
                "This is the first path.",
            ),
        ] {
            model.set_detail_has_previous(has_previous);
            model.set_detail_has_next(!has_previous);
            pump(0);
            assert_eq!(
                button(usable).accessible_description().as_deref(),
                Some(hint)
            );
            assert_eq!(
                button(greyed).accessible_description().as_deref(),
                Some(reason)
            );
            assert_eq!(button(greyed).accessible_enabled(), Some(false));

            click(&button(greyed));
            click(&button(usable));
            tab_to(&ui, usable);
            keys(&ui, "Space");
            pump(0);
            let (used, unused) = if has_previous {
                (&previous, &next)
            } else {
                (&next, &previous)
            };
            assert_eq!(used.take().len(), 2, "{usable}");
            assert_eq!(unused.take().len(), 0, "{greyed}");
        }
    });
}

#[test]
fn the_path_page_returns_to_its_card() {
    on_ui_thread(|| {
        let ui = PathsGalleryUnit::new().expect("the unit is built");
        ui.set_below(40.0);
        pleochroma_cut_ui_units::resize!(ui, 900.0, 1440.0);
        let model = ui.global::<PathsModel>();
        model.set_window_advanced(true);
        model.set_has_result(true);
        model.set_cards(ModelRc::new(VecModel::from(
            (1..=3)
                .map(|id| PathsCard {
                    id,
                    title: format!("Path {id}").into(),
                    ..PathsCard::default()
                })
                .collect::<Vec<_>>(),
        )));
        model.set_card_pictures(ModelRc::new(VecModel::from(vec![
            PathsPictures::default(),
            PathsPictures::default(),
            PathsPictures::default(),
        ])));
        model.set_grid_rows(ModelRc::new(VecModel::from(vec![
            PathsGridRow {
                kind: PathsRowKind::Cards,
                first: 0,
                count: 2,
                ..PathsGridRow::default()
            },
            PathsGridRow {
                kind: PathsRowKind::Cards,
                first: 2,
                count: 1,
                ..PathsGridRow::default()
            },
        ])));
        model.set_gallery_open(true);
        model.set_selected(-1);
        let weak = ui.as_weak();
        model.on_open_detail(move |index| {
            if let Some(ui) = weak.upgrade() {
                let model = ui.global::<PathsModel>();
                model.set_selected(index);
                model.set_detail_has_next(true);
                model.set_detail_open(true);
            }
        });
        let weak = ui.as_weak();
        model.on_close_detail(move || {
            if let Some(ui) = weak.upgrade() {
                ui.global::<PathsModel>().set_detail_open(false);
            }
        });
        let weak = ui.as_weak();
        model.on_next_path(move || {
            if let Some(ui) = weak.upgrade() {
                ui.global::<PathsModel>().set_selected(2);
            }
        });
        settle();

        let on =
            |label: &str| element_holds_keyboard(&ui, &find(&ui, AccessibleRole::Button, label));

        tab_to(&ui, "More about Path 2");
        keys(&ui, "Space");
        settle();
        assert!(on("All Paths"), "{:?}", focus_path(&ui));
        keys(&ui, "Space");
        settle();
        assert!(on("More about Path 2"), "{:?}", focus_path(&ui));

        keys(&ui, "Space");
        settle();
        click(&find(&ui, AccessibleRole::Button, "Next Path"));
        click(&find(&ui, AccessibleRole::Button, "All Paths"));
        settle();
        assert!(on("More about Path 3"), "{:?}", focus_path(&ui));

        keys(&ui, "Space");
        settle();
        tab_to(&ui, "Beside");
        model.set_detail_open(false);
        settle();
        assert!(on("Beside"), "{:?}", focus_path(&ui));
    });
}
