//! The layout of the Design Paths gallery: everything in it can be scrolled to, and nothing lies
//! under its scroll bar.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, PathsBaseTile, PathsCard, PathsGalleryUnit, PathsGridRow,
    PathsMetrics, PathsModel, PathsPictures, PathsRowKind, PathsTriedRow, PreferencesModel,
    element_holds_keyboard, exists, find, find_id, keys, on_ui_thread, pump, wheel,
};
use slint::{ComponentHandle, ModelRc, VecModel};

/// The text of each of the twelve rows of the what-was-tried fold.
const TRIED_TEXT: &str = "100 designs tried: 31 could not be cut to meet points, 9 too sensitive \
     to cutting error, 4 same as an earlier design, 56 other designs without a path, 0 shown";

/// The rows as Rust builds them: card rows of up to `cols` cards, then the trailing row.
fn rows_of(cards: i32, cols: i32) -> Vec<PathsGridRow> {
    let cols = cols.max(1);
    let step = usize::try_from(cols).expect("a column count");
    let mut rows: Vec<PathsGridRow> = (0..cards)
        .step_by(step)
        .map(|first| PathsGridRow {
            kind: PathsRowKind::Cards,
            first,
            count: cols.min(cards - first),
            ..PathsGridRow::default()
        })
        .collect();
    rows.push(PathsGridRow {
        kind: PathsRowKind::Tail,
        first: cards,
        tried: true,
        ..PathsGridRow::default()
    });
    rows
}

/// Hands the rows over without running time: the gallery asks for them from inside its own
/// handlers.
fn set_rows(ui: &PathsGalleryUnit, rows: Vec<PathsGridRow>) {
    ui.global::<PathsModel>()
        .set_grid_rows(ModelRc::new(VecModel::from(rows)));
}

/// A result of `cards` cards with every part of the trailing row, and rows that follow the
/// gallery's column count.
fn fill(ui: &PathsGalleryUnit, cards: i32) {
    let model = ui.global::<PathsModel>();
    model.set_window_advanced(true);
    model.set_cards(ModelRc::new(VecModel::from(
        (1..=cards)
            .map(|id| PathsCard {
                id,
                title: format!("Path {id}").into(),
                ..PathsCard::default()
            })
            .collect::<Vec<_>>(),
    )));
    let pictures: Vec<PathsPictures> = (0..cards).map(|_| PathsPictures::default()).collect();
    model.set_card_pictures(ModelRc::new(VecModel::from(pictures)));
    model.set_has_result(true);
    model.set_footer_text(pleochroma_editor::explore_view::text::PICTURES_FOOTER_TEXT.into());
    model.set_tried_line("12 kinds of change tried".into());
    model.set_held_back("Some move types were held back.".into());
    model.set_held_back_link("Explore Again Without Meet Points".into());
    model.set_tried_rows(ModelRc::new(VecModel::from(
        (1..=12)
            .map(|n| PathsTriedRow {
                family: format!("Move {n}").into(),
                tried: true,
                text: TRIED_TEXT.into(),
            })
            .collect::<Vec<_>>(),
    )));
    model.set_tried_open(true);
    let weak = ui.as_weak();
    model.on_grid_shape_changed(move |cols| {
        if let Some(ui) = weak.upgrade() {
            set_rows(&ui, rows_of(cards, cols));
        }
    });
    pump(0);
    set_rows(ui, rows_of(cards, model.get_grid_cols()));
    pump(0);
}

/// Lets the change handlers run and the list lay its rows out.
fn settle(ui: &PathsGalleryUnit) {
    for _ in 0..4 {
        pump(16);
        let _ = exists(ui, "What Was Tried");
    }
}

fn resize(ui: &PathsGalleryUnit, width: f32, height: f32) {
    pleochroma_cut_ui_units::resize!(ui, width, height);
    settle(ui);
}

/// Turns the wheel over the list `times` times.
fn turn(ui: &PathsGalleryUnit, delta: f32, times: usize) {
    let list = find_id(ui, "PathsGallery::grid_scroll");
    for _ in 0..times {
        wheel(&list, delta);
        pump(500);
    }
    settle(ui);
}

fn card(ui: &PathsGalleryUnit, id: i32) -> ElementHandle {
    find(ui, AccessibleRole::ListItem, &format!("Path Path {id}"))
}

#[test]
fn the_grid_keyboard_selects_offscreen_paths_without_previewing() {
    on_ui_thread(|| {
        for window_mode in [false, true] {
            check_virtual_grid_selection(window_mode);
        }
    });
}

fn check_virtual_grid_selection(window_mode: bool) {
    const COUNT: i32 = 14;
    let ui = PathsGalleryUnit::new().expect("the unit is built");
    ui.set_window_mode(window_mode);
    ui.global::<PreferencesModel>()
        .set_simple_mode(!window_mode);
    let model = ui.global::<PathsModel>();
    model.set_gallery_open(true);
    resize(&ui, 620.0, 820.0);
    let navigation = find(&ui, AccessibleRole::Groupbox, "Path Selection");
    assert_eq!(navigation.accessible_enabled(), Some(false));

    fill(&ui, COUNT);
    model.set_has_base(true);
    model.set_base_tile(PathsBaseTile {
        title: "Your design now".into(),
        ..PathsBaseTile::default()
    });
    model.set_selected(-1);
    let weak = ui.as_weak();
    model.on_grid_shape_changed(move |cols| {
        if let Some(ui) = weak.upgrade() {
            set_rows(&ui, rows_of(COUNT + 1, cols));
        }
    });
    set_rows(&ui, rows_of(COUNT + 1, model.get_grid_cols()));
    let weak = ui.as_weak();
    model.on_select(move |index| {
        assert!((0..COUNT).contains(&index), "invalid path index {index}");
        if let Some(ui) = weak.upgrade() {
            ui.global::<PathsModel>().set_selected(index);
        }
    });
    let previews = Calls::<i32>::default();
    model.on_preview(previews.sink());
    settle(&ui);

    assert_eq!(navigation.accessible_enabled(), Some(true));
    assert!(
        !exists(&ui, "Path Path 14"),
        "the last delegate must start unmounted"
    );
    assert!(
        (0..24).any(|_| {
            keys(&ui, "Tab");
            element_holds_keyboard(&ui, &navigation)
        }),
        "the persistent grid scope is a Tab stop"
    );
    for (chord, index) in [
        ("End", 13),
        ("Right", 13),
        ("Up", 12),
        ("Left", 11),
        ("Home", 0),
    ] {
        keys(&ui, chord);
        settle(&ui);
        assert_eq!(model.get_selected(), index, "{chord}");
        let chosen = card(&ui, index + 1);
        assert_eq!(chosen.accessible_item_selected(), Some(true));
        assert_inside_list(&ui, &chosen, chord);
        assert!(
            element_holds_keyboard(&ui, &navigation),
            "{chord}: the grid must retain focus"
        );
    }
    for chord in ["Left", "Up", "Space", "Return"] {
        keys(&ui, chord);
        assert_eq!(
            model.get_selected(),
            0,
            "{chord} must stay on the first path"
        );
    }

    resize(&ui, 940.0, 820.0);
    assert!(
        element_holds_keyboard(&ui, &navigation),
        "resizing must not remount the keyboard scope"
    );
    assert_eq!(model.get_grid_cols(), 2);
    keys(&ui, "Down");
    settle(&ui);
    assert_eq!(
        model.get_selected(),
        2,
        "Down moves by the new column count"
    );
    assert_eq!(card(&ui, 3).accessible_item_selected(), Some(true));
    assert!(
        previews.take().is_empty(),
        "grid navigation must leave the preview alone"
    );
}

fn top_of(element: &ElementHandle) -> f32 {
    element.absolute_position().y
}

fn right_of(element: &ElementHandle) -> f32 {
    element.absolute_position().x + element.size().width
}

#[track_caller]
fn assert_inside_list(ui: &PathsGalleryUnit, element: &ElementHandle, what: &str) {
    let list = find_id(ui, "PathsGallery::grid_scroll");
    let (top, bottom) = (top_of(&list), top_of(&list) + list.size().height);
    let (from, to) = (top_of(element), top_of(element) + element.size().height);
    assert!(
        from >= top - 0.5 && to <= bottom + 0.5,
        "{what}: {from} to {to} in a list from {top} to {bottom}"
    );
}

#[track_caller]
fn assert_near(got: f32, expected: f32, what: &str) {
    assert!(
        (got - expected).abs() < 0.5,
        "{what}: {got}, not {expected}"
    );
}

/// What the second footer row holds.
struct Footer {
    advanced: bool,
    rated_tilt: &'static str,
    scored_on: &'static str,
    can_refresh: bool,
    shows: &'static [&'static str],
}

/// The second footer row names the tilt range in both interfaces and goes when it is empty.
#[test]
fn the_gallery_says_which_tilt_range_its_figures_use() {
    const RANGE: &str = "Rated tilt, to \u{b1}30\u{b0}";
    const SERVER: &str = "Scored on Render Server";
    const REFRESH: &str = "Refresh Pictures";
    let cases = [
        Footer {
            advanced: false,
            rated_tilt: RANGE,
            scored_on: SERVER,
            can_refresh: false,
            shows: &[RANGE],
        },
        Footer {
            advanced: true,
            rated_tilt: RANGE,
            scored_on: SERVER,
            can_refresh: false,
            shows: &[RANGE, SERVER],
        },
        Footer {
            advanced: true,
            rated_tilt: "",
            scored_on: SERVER,
            can_refresh: false,
            shows: &[SERVER],
        },
        Footer {
            advanced: false,
            rated_tilt: "",
            scored_on: "",
            can_refresh: true,
            shows: &[REFRESH],
        },
        Footer {
            advanced: false,
            rated_tilt: "",
            scored_on: SERVER,
            can_refresh: false,
            shows: &[],
        },
    ];
    on_ui_thread(move || {
        let ui = PathsGalleryUnit::new().expect("the unit is built");
        resize(&ui, 640.0, 700.0);
        fill(&ui, 2);
        let model = ui.global::<PathsModel>();
        let footer = model.get_footer_text();
        let footer_top = || top_of(&find(&ui, AccessibleRole::Text, &footer));
        let mut first_top = None;
        for case in &cases {
            model.set_window_advanced(case.advanced);
            model.set_rated_tilt(case.rated_tilt.into());
            model.set_scored_on(case.scored_on.into());
            model.set_can_refresh_pictures(case.can_refresh);
            settle(&ui);
            for text in [RANGE, SERVER, REFRESH] {
                assert_eq!(exists(&ui, text), case.shows.contains(&text), "{text}");
            }
            let top = *first_top.get_or_insert_with(footer_top);
            if case.shows.is_empty() {
                assert_near(footer_top() - top, 30.0, "the row and its gap are gone");
            }
            if case.shows.len() == 2 {
                let x = |text| find(&ui, AccessibleRole::Text, text).absolute_position().x;
                assert!(x(RANGE) < x(SERVER), "the range is on the left");
            }
        }
    });
}

/// The last row is as tall as its text, so its end can be scrolled into view.
#[test]
fn the_last_line_of_what_was_tried_can_be_reached() {
    on_ui_thread(|| {
        let ui = PathsGalleryUnit::new().expect("the unit is built");
        resize(&ui, 640.0, 700.0);
        fill(&ui, 2);
        let last = format!("Move 12: {TRIED_TEXT}");
        for width in [640.0, 378.0] {
            resize(&ui, width, 700.0);
            turn(&ui, -200.0, 40);
            let lines: Vec<ElementHandle> =
                ElementHandle::find_by_accessible_label(&ui, &last).collect();
            assert!(!lines.is_empty(), "{width}: the last row is not in view");
            for line in &lines {
                assert_inside_list(&ui, line, &format!("{width}"));
            }
        }
    });
}

/// The selection finds its row also while the tall last row is in view.
#[test]
fn picking_a_card_scrolls_to_it_from_the_end_of_the_list() {
    on_ui_thread(|| {
        let ui = PathsGalleryUnit::new().expect("the unit is built");
        resize(&ui, 640.0, 700.0);
        fill(&ui, 20);
        let model = ui.global::<PathsModel>();

        turn(&ui, -200.0, 60);
        model.set_selected(2);
        settle(&ui);
        assert_inside_list(&ui, &card(&ui, 3), "from the end");

        turn(&ui, 200.0, 60);
        model.set_selected(17);
        settle(&ui);
        assert_inside_list(&ui, &card(&ui, 18), "from the top");

        turn(&ui, 200.0, 60);
        model.set_selected(-1);
        settle(&ui);
        let list = find_id(&ui, "PathsGallery::grid_scroll");
        assert_near(top_of(&card(&ui, 1)), top_of(&list), "no selection");
        model.set_selected(17);
        settle(&ui);
        assert_inside_list(&ui, &card(&ui, 18), "picked again");
    });
}

/// The card rows keep their pitch, and a trailing row without cards or text adds none.
#[test]
fn the_rows_stay_as_high_as_the_cards() {
    on_ui_thread(|| {
        let ui = PathsGalleryUnit::new().expect("the unit is built");
        for (width, height, pitch) in [(640.0, 1400.0, 362.0), (378.0, 1900.0, 552.0)] {
            resize(&ui, width, height);
            fill(&ui, 3);
            let mut rows = rows_of(3, ui.global::<PathsModel>().get_grid_cols());
            for row in &mut rows {
                row.tried = false;
            }
            set_rows(&ui, rows);
            settle(&ui);
            let tops: [f32; 3] = [1, 2, 3].map(|id| top_of(&card(&ui, id)));
            assert_near(tops[1] - tops[0], pitch, &format!("{width}: first"));
            assert_near(tops[2] - tops[1], pitch, &format!("{width}: second"));
        }
    });
}

/// A gallery that is mounted again returns to the place it had.
#[test]
fn the_scroll_place_is_kept() {
    on_ui_thread(|| {
        let ui = PathsGalleryUnit::new().expect("the unit is built");
        resize(&ui, 640.0, 700.0);
        fill(&ui, 5);
        turn(&ui, -500.0, 1);
        let model = ui.global::<PathsModel>();
        let place = model.get_grid_scroll();
        assert!(place < 0.0, "{place}");
        let second = top_of(&card(&ui, 2));

        ui.set_mounted(false);
        pump(0);
        ui.set_mounted(true);
        settle(&ui);
        assert_near(model.get_grid_scroll(), place, "the kept place");
        assert_near(top_of(&card(&ui, 2)), second, "the second card");
    });
}

/// The selected card stays in view when the columns change; other new rows move nothing.
#[test]
fn the_selected_card_stays_in_view_when_the_columns_change() {
    on_ui_thread(|| {
        let ui = PathsGalleryUnit::new().expect("the unit is built");
        resize(&ui, 640.0, 700.0);
        fill(&ui, 20);
        ui.global::<PathsModel>().set_selected(17);
        settle(&ui);

        for width in [1100.0, 640.0] {
            resize(&ui, width, 700.0);
            assert_inside_list(&ui, &card(&ui, 18), &format!("{width}"));
        }

        turn(&ui, 200.0, 60);
        let mut rows = rows_of(20, ui.global::<PathsModel>().get_grid_cols());
        rows.push(PathsGridRow {
            kind: PathsRowKind::Cards,
            first: 0,
            count: 1,
            ..PathsGridRow::default()
        });
        set_rows(&ui, rows);
        settle(&ui);
        let list = find_id(&ui, "PathsGallery::grid_scroll");
        assert_near(top_of(&card(&ui, 1)), top_of(&list), "new rows");
    });
}

/// Cards and the trailing row end at the same line, before the scroll bar.
#[test]
fn the_gallery_cards_end_beside_the_scroll_bar() {
    on_ui_thread(|| {
        for (width, cards, last_of_row, card_width) in [
            (1100.0, 9, 3, 346.0),
            (640.0, 3, 1, 602.0),
            (378.0, 3, 1, 340.0),
        ] {
            let ui = PathsGalleryUnit::new().expect("the unit is built");
            resize(&ui, width, 700.0);
            fill(&ui, cards);
            settle(&ui);
            let end = right_of(&find_id(&ui, "PathsGallery::grid_scroll")) - 14.0;
            let last = card(&ui, last_of_row);
            assert_near(
                last.size().width,
                card_width,
                &format!("{width}: card width"),
            );
            assert_near(right_of(&last), end, &format!("{width}: card"));

            turn(&ui, -200.0, 40);
            let tried = find(&ui, AccessibleRole::Groupbox, "What Was Tried");
            assert_near(right_of(&tried), end, &format!("{width}: what was tried"));
        }
    });
}

/// The threshold of split mode is the sum of the viewport, the gaps and two columns.
#[test]
fn split_mode_starts_where_two_columns_fit() {
    on_ui_thread(|| {
        for (width, mode, cols) in [(1121.0, 2, 3), (1122.0, 3, 2), (1123.0, 3, 2)] {
            let ui = PathsGalleryUnit::new().expect("the unit is built");
            ui.set_window_mode(false);
            ui.global::<PathsModel>().set_gallery_open(true);
            resize(&ui, width, 700.0);
            fill(&ui, 2);
            settle(&ui);
            assert_eq!(ui.get_mode(), mode, "{width}");
            assert_eq!(ui.get_cols(), cols, "{width}");
            if (width - 1122.0_f32).abs() < 0.5 {
                let first = card(&ui, 1);
                assert_near(first.size().width, 340.0, "card width");
                // The view of 380 px, the gap of 12 px and the frame's padding of 12 px.
                assert_near(first.absolute_position().x, 404.0, "card place");
            }
        }
    });
}

/// One card fits at the smallest width of the Paths window.
#[test]
fn the_paths_window_is_no_narrower_than_one_card() {
    on_ui_thread(|| {
        let ui = PathsGalleryUnit::new().expect("the unit is built");
        resize(&ui, 378.0, 700.0);
        fill(&ui, 1);
        settle(&ui);
        assert_eq!(ui.get_cols(), 1);
        let narrowest = ui.global::<PathsMetrics>().get_card_min();
        assert_near(narrowest, 340.0, "card_min");
        assert_near(card(&ui, 1).size().width, narrowest, "card width");
    });
}
