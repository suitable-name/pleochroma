//! The Material Reference's table page, which reports the row and shows what it is told, and
//! the manual's page with its search results.

use pleochroma_cut_ui_units::{
    AccessibleRole, BandRow, Calls, ElementHandle, HelpBlock, HelpModel, HelpReaderUnit,
    HelpSearchHit, ManualState, MaterialReferenceModel, RefRow, ReferencePageUnit, SpectrumCardUnit,
    SpectrumRay, VariantRow, VariantsCardUnit, click, exists, find, find_id, focus_path, keys,
    on_ui_thread, pump, wheel,
};
use slint::{
    ComponentHandle as _, Model as _, ModelRc, SharedString, StyledText, VecModel,
};
use std::rc::Rc;

fn title(number: usize) -> String {
    // The test font breaks a text only at a line break, so the lines are written out.
    format!("Heading {number:02} with so many words\nthat a narrow page\nneeds three lines")
}

/// Sets every heading of the page on one line, as a wide page does, or back on three.
fn wrap_headings(ui: &HelpReaderUnit, narrow: bool) {
    let page = ui.global::<HelpModel>().get_blocks();
    for number in 0..page.row_count() {
        let mut heading = page.row_data(number).expect("a heading");
        let lines = title(number);
        heading.plain = if narrow {
            lines.into()
        } else {
            lines.replace('\n', " ").into()
        };
        page.set_row_data(number, heading);
    }
    pump(0);
}

/// A page of 40 headings, each the start of its own section.
fn headings() -> ModelRc<HelpBlock> {
    let blocks: Vec<HelpBlock> = (0..40)
        .map(|number| HelpBlock {
            kind: 1,
            level: 3,
            plain: title(number).into(),
            section: i32::try_from(number).expect("a small number"),
            ..HelpBlock::default()
        })
        .collect();
    ModelRc::new(VecModel::from(blocks))
}

fn hits(count: usize) -> ModelRc<HelpSearchHit> {
    let rows: Vec<HelpSearchHit> = (0..count)
        .map(|number| HelpSearchHit {
            chapter: format!("Hit {number:02}").into(),
            ..HelpSearchHit::default()
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn reader() -> HelpReaderUnit {
    let ui = HelpReaderUnit::new().expect("the unit is built");
    ui.global::<HelpModel>().set_blocks(headings());
    pump(0);
    ui
}

fn heading_top(ui: &HelpReaderUnit, number: usize) -> f32 {
    find(ui, AccessibleRole::Text, &title(number))
        .absolute_position()
        .y
}

fn turn(ui: &HelpReaderUnit, id: &str, delta: f32) {
    wheel(&find_id(ui, id), delta);
    pump(500);
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.5
}

/// A screen reader finds each paragraph, list item, quote and table cell by its words.
#[test]
fn the_page_reads_its_paragraphs_lists_quotes_and_tables() {
    on_ui_thread(|| {
        let ui = HelpReaderUnit::new().expect("the unit is built");
        let styled = |text: &str| StyledText::from_markdown(text).expect("valid markdown");
        let spoken = |kind: i32, marker: &str, words: &str| HelpBlock {
            kind,
            marker: marker.into(),
            text: styled(words),
            plain: words.into(),
            ..HelpBlock::default()
        };
        let row = |words: &[&str]| HelpBlock {
            kind: 5,
            cells: ModelRc::new(VecModel::from(vec![
                styled("Key"),
                styled("**Action** of `Esc`"),
            ])),
            weights: ModelRc::new(VecModel::from(vec![1.0_f32, 1.0])),
            cell_words: ModelRc::new(VecModel::from(
                words
                    .iter()
                    .map(|&word| slint::SharedString::from(word))
                    .collect::<Vec<_>>(),
            )),
            ..HelpBlock::default()
        };
        let blocks = vec![
            HelpBlock {
                text: styled("a **bold** word"),
                ..spoken(0, "", "a bold word")
            },
            spoken(2, "1.", "first step"),
            spoken(3, "", "a quoted line"),
            row(&["Key", "Action of Esc"]),
            row(&[]),
        ];
        ui.global::<HelpModel>()
            .set_blocks(ModelRc::new(VecModel::from(blocks)));
        pump(0);

        for words in [
            "a bold word",
            "first step",
            "a quoted line",
            "Key",
            "Action of Esc",
        ] {
            let _ = find(&ui, AccessibleRole::Text, words);
            assert_eq!(
                ElementHandle::find_by_accessible_label(&ui, words).count(),
                1,
                "{words}"
            );
        }
        let _ = find(&ui, AccessibleRole::Text, "1.");
    });
}

/// The line above the results says what the manual's state is, not that nothing matches.
#[test]
fn the_help_window_does_not_blame_the_words_while_it_loads() {
    const LOADING: &str = "Searching once the manual is loaded...";
    const FAILED: &str = "The manual could not be loaded. Press Contents to try again.";
    const NONE: &str = "No section of the manual matches \"facet\".";
    const ONE: &str = "1 section matches \"facet\"";
    const TWO: &str = "2 sections match \"facet\"";
    on_ui_thread(|| {
        let ui = reader();
        let model = ui.global::<HelpModel>();
        model.set_search_text("facet".into());
        model.set_searching(true);
        for (state, count, said) in [
            (ManualState::Loading, 0, LOADING),
            (ManualState::Failed, 0, FAILED),
            (ManualState::Ready, 0, NONE),
            (ManualState::Ready, 1, ONE),
            (ManualState::Ready, 2, TWO),
        ] {
            model.set_manual_state(state);
            model.set_hits(hits(count));
            pump(0);
            for sentence in [LOADING, FAILED, NONE, ONE, TWO] {
                assert_eq!(exists(&ui, sentence), sentence == said, "{sentence}");
            }
        }
    });
}

/// The page is covered by the results, not removed, also when its text wraps anew meanwhile.
#[test]
fn a_search_and_a_resize_keep_the_reading_place() {
    on_ui_thread(|| {
        let ui = reader();
        let model = ui.global::<HelpModel>();
        turn(&ui, "HelpReader::page", -300.0);
        let (place, tall) = (ui.get_page_y(), ui.get_page_height());
        assert!(place < -200.0, "{place}");
        let seen = (0..40)
            .find(|&number| exists(&ui, &title(number)) && heading_top(&ui, number) > 0.0)
            .expect("a heading is on screen");
        let top = heading_top(&ui, seen);

        model.set_hits(hits(5));
        model.set_searching(true);
        pump(0);
        assert!(near(ui.get_page_y(), place));
        assert!((0..40).all(|number| !exists(&ui, &title(number))));
        pleochroma_cut_ui_units::resize!(ui, 900.0, 380.0);
        wrap_headings(&ui, false);
        assert!(near(ui.get_page_y(), place));
        assert!(ui.get_page_height() < tall);
        model.set_searching(false);
        pump(0);
        assert!(near(ui.get_page_y(), place));
        pleochroma_cut_ui_units::resize!(ui, 460.0, 380.0);
        wrap_headings(&ui, true);
        pump(500);
        assert!(near(ui.get_page_y(), place));
        assert!(near(ui.get_page_height(), tall));
        assert!(near(heading_top(&ui, seen), top));
    });
}

/// After a jump nothing moves the page again.
#[test]
fn a_click_on_a_result_of_the_open_chapter_wins() {
    on_ui_thread(|| {
        let ui = reader();
        let model = ui.global::<HelpModel>();
        let jump = |section| {
            model.set_scroll_section(section);
            model.set_scroll_pending(true);
            pump(0);
        };
        jump(20);
        pump(100);
        let place = ui.get_page_y();
        assert!(place < 0.0);
        assert!((heading_top(&ui, 20) - 8.0 - 14.0).abs() <= 1.0);
        turn(&ui, "HelpReader::page", 100_000.0);

        model.set_searching(true);
        pump(0);
        model.set_searching(false);
        jump(20);
        pump(20);
        assert!(near(ui.get_page_y(), 0.0));
        pump(100);
        assert!(near(ui.get_page_y(), place));
        for _ in 0..10 {
            pump(100);
        }
        assert!(near(ui.get_page_y(), place));
        assert!(!model.get_scroll_pending());

        jump(0);
        pump(100);
        assert!(near(ui.get_page_y(), 0.0));
        jump(39);
        pump(100);
        let end = ui.get_page_y();
        turn(&ui, "HelpReader::page", -100_000.0);
        assert!(near(ui.get_page_y(), end));
    });
}

#[test]
fn new_words_start_the_results_at_their_top() {
    on_ui_thread(|| {
        let ui = reader();
        let model = ui.global::<HelpModel>();
        turn(&ui, "HelpReader::page", -200.0);
        model.set_hits(hits(60));
        model.set_searching(true);
        pump(0);
        turn(&ui, "HelpReader::hits-view", -400.0);
        assert!(ui.get_hits_y() < -300.0);
        let page = ui.get_page_y();
        ui.invoke_results_to_top();
        pump(0);
        assert!(near(ui.get_hits_y(), 0.0));
        assert!(near(ui.get_page_y(), page));

        model.set_hits(hits(2));
        pump(0);
        ui.invoke_results_to_top();
        assert!(near(ui.get_hits_y(), 0.0));
    });
}

/// The scrolling keys move what is on top, and stop at both ends.
#[test]
fn the_keys_move_the_results_while_they_are_on_top() {
    on_ui_thread(|| {
        let ui = reader();
        let model = ui.global::<HelpModel>();
        model.set_hits(hits(60));
        pump(0);
        let end = 380.0 - ui.get_page_height();
        for (key, place) in [
            ("Down", -40.0),
            ("End", end),
            ("Down", end),
            ("Home", 0.0),
            ("Up", 0.0),
            ("Ctrl+Down", 0.0),
            ("Down", -40.0),
        ] {
            keys(&ui, key);
            assert!(near(ui.get_page_y(), place), "{key}: {}", ui.get_page_y());
        }

        model.set_searching(true);
        pump(0);
        keys(&ui, "Down");
        assert!(near(ui.get_hits_y(), -40.0));
        keys(&ui, "PageDown");
        assert!(near(ui.get_hits_y(), -382.0), "{}", ui.get_hits_y());
        keys(&ui, "End");
        let bottom = ui.get_hits_y();
        assert!(bottom < -382.0);
        for key in ["End", "Ctrl+Down"] {
            keys(&ui, key);
            assert!(near(ui.get_hits_y(), bottom), "{key}");
        }
        assert!(near(ui.get_page_y(), -40.0));

        model.set_blocks(ModelRc::new(VecModel::from(Vec::<HelpBlock>::new())));
        model.set_searching(false);
        pump(0);
        keys(&ui, "Down");
        assert!(near(ui.get_page_y(), 0.0));
    });
}

/// Rows named "Stone 00" onwards, each with its name as the screen reader's sentence.
fn stones(count: usize) -> ModelRc<RefRow> {
    let rows: Vec<RefRow> = (0..count)
        .map(|index| {
            let name = format!("Stone {index:02}");
            RefRow {
                name: name.as_str().into(),
                summary: name.as_str().into(),
                ..RefRow::default()
            }
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

/// A model of `texts`.
fn words(texts: &[&str]) -> ModelRc<SharedString> {
    let rows: Vec<SharedString> = texts.iter().map(|&text| text.into()).collect();
    ModelRc::new(VecModel::from(rows))
}

/// Each chip draws the name, count and sentence of its place, in both layouts.
#[test]
fn the_filter_chips_have_their_own_sentences() {
    on_ui_thread(|| {
        let ui = ReferencePageUnit::new().expect("the unit is built");
        let model = ui.global::<MaterialReferenceModel>();
        let chosen = Calls::<i32>::default();
        model.on_filter_chosen(chosen.sink());
        model.set_filter_labels(words(&["All", "My Materials"]));
        model.set_filter_hints(words(&[
            "Show every material.",
            "Show only your own materials.",
        ]));
        model.set_filter_counts(ModelRc::new(VecModel::from(vec![12])));
        model.set_filter(1);

        for width in [1100.0, 700.0] {
            pleochroma_cut_ui_units::resize!(ui, width, 480.0);
            pump(600);
            let all = find(&ui, AccessibleRole::Button, "All  12");
            let mine = find(&ui, AccessibleRole::Button, "My Materials  0");
            assert_eq!(
                all.accessible_description().as_deref(),
                Some("Show every material.")
            );
            assert_eq!(
                mine.accessible_description().as_deref(),
                Some("Show only your own materials.")
            );
            assert_eq!(all.accessible_checked(), Some(false), "{width}");
            assert_eq!(mine.accessible_checked(), Some(true), "{width}");
            click(&mine);
            assert_eq!(chosen.take(), [1], "{width}");
        }
    });
}

/// The search field and the Dispersion switch show the texts the model holds.
#[test]
fn the_search_field_shows_the_shared_texts() {
    on_ui_thread(|| {
        let ui = ReferencePageUnit::new().expect("the unit is built");
        let model = ui.global::<MaterialReferenceModel>();
        model.set_search_placeholder("P".into());
        model.set_search_matches("M.".into());
        model.set_dispersion_hint("D".into());
        pump(0);

        let field = find(&ui, AccessibleRole::TextInput, "Search materials");
        assert_eq!(field.accessible_placeholder_text().as_deref(), Some("P"));
        assert_eq!(
            field.accessible_description().as_deref(),
            Some("M. Ctrl+F focuses this field; Enter returns to the table.")
        );
        for label in ["B\u{2013}G", "F\u{2013}C"] {
            let segment = find(&ui, AccessibleRole::RadioButton, label);
            assert_eq!(
                segment.accessible_description().as_deref(),
                Some("D"),
                "{label}"
            );
        }
    });
}

/// Builds the table page anew, as a return from the details does.
fn show_again(ui: &ReferencePageUnit) {
    let model = ui.global::<MaterialReferenceModel>();
    model.set_page(1);
    pump(0);
    model.set_page(0);
    pump(1);
    pump(1);
}

/// A table of 60 stones that is built with row `selected` chosen already.
fn table_with(selected: i32) -> ReferencePageUnit {
    let ui = ReferencePageUnit::new().expect("the unit is built");
    let model = ui.global::<MaterialReferenceModel>();
    model.set_page(1);
    pump(0);
    model.set_rows(stones(60));
    model.set_selected(selected);
    model.set_page(0);
    pump(1);
    pump(1);
    ui
}

fn list_height(ui: &ReferencePageUnit) -> f32 {
    find_id(ui, "ReferencePage::list").size().height
}

/// A new table shows its chosen row, although `selected` did not change for it.
#[test]
fn the_chosen_row_is_in_view_when_the_table_appears() {
    on_ui_thread(|| {
        let ui = table_with(55);
        let h = list_height(&ui);
        let y = -ui.global::<MaterialReferenceModel>().get_table_offset();
        assert!(55.0 * 30.0 >= y && 56.0 * 30.0 <= y + h, "{y} {h}");
        assert!(exists(&ui, "Stone 55"));

        for selected in [2, -1] {
            let ui = table_with(selected);
            let offset = ui.global::<MaterialReferenceModel>().get_table_offset();
            assert!(near(offset, 0.0), "{selected}: {offset}");
        }

        // The row is placed by `init` or by the change of the height, never by a timer.
        let source = include_str!("../../../ui/components/material_reference/ref_table.slint");
        let timer = source
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .any(|line| line.contains("Timer"));
        assert!(!timer);
    });
}

/// The offset outlives the page, and a place that shows the chosen row is not disturbed.
#[test]
fn the_table_returns_to_the_place_it_was_left_at() {
    on_ui_thread(|| {
        let ui = table_with(20);
        let model = ui.global::<MaterialReferenceModel>();
        model.set_table_offset(-600.0);
        show_again(&ui);
        assert!(near(model.get_table_offset(), -600.0));

        wheel(&find_id(&ui, "ReferencePage::list"), 30.0);
        pump(500);
        show_again(&ui);
        assert!(near(model.get_table_offset(), -570.0), "{}", model.get_table_offset());

        model.set_table_offset(-720.0);
        show_again(&ui);
        assert!(near(model.get_table_offset(), -600.0), "{}", model.get_table_offset());
    });
}

/// A request brings the row that is selected already back into view.
#[test]
fn a_request_brings_the_row_back_into_view() {
    on_ui_thread(|| {
        let ui = table_with(55);
        let model = ui.global::<MaterialReferenceModel>();
        let h = list_height(&ui);
        model.set_table_offset(0.0);
        pump(0);
        assert!(near(model.get_table_offset(), 0.0));
        model.set_reveal_request(1);
        pump(0);
        assert!(
            near(model.get_table_offset(), -56.0f32.mul_add(30.0, -h)),
            "{}",
            model.get_table_offset()
        );
        model.set_selected(0);
        pump(0);
        assert!(near(model.get_table_offset(), 0.0));
        model.set_selected(-1);
        model.set_reveal_request(2);
        pump(0);
        assert!(near(model.get_table_offset(), 0.0));
    });
}

/// Keys and clicks ask; the component never writes `selected`.
#[test]
fn the_table_reports_the_row_and_shows_what_it_is_told() {
    on_ui_thread(|| {
        let ui = ReferencePageUnit::new().expect("the unit is built");
        let model = ui.global::<MaterialReferenceModel>();
        let asked = Calls::<i32>::default();
        model.on_row_selected(asked.sink());
        let opened = Calls::<i32>::default();
        model.on_row_opened(opened.sink());
        model.set_rows(stones(40));
        model.set_selected(1);
        pump(0);

        for key in ["Down", "Up", "Home", "End", "Return"] {
            keys(&ui, key);
        }
        assert_eq!(asked.take(), [2, 0, 0, 39]);
        assert_eq!(opened.take(), [1]);

        click(&find(&ui, AccessibleRole::ListItem, "Stone 03"));
        assert_eq!(asked.take(), [3]);
        pump(600);
        let fifth = find(&ui, AccessibleRole::ListItem, "Stone 04");
        click(&fifth);
        click(&fifth);
        let chosen = asked.take();
        assert_ne!(chosen, [] as [i32; 0]);
        assert!(chosen.iter().all(|&index| index == 4), "{chosen:?}");
        assert_eq!(opened.take(), [4]);
        assert_eq!(model.get_selected(), 1);

        model.set_selected(-1);
        pump(0);
        for key in ["Up", "Down", "Return"] {
            keys(&ui, key);
        }
        assert_eq!(asked.take(), [0, 0]);
        assert_eq!(opened.take(), [] as [i32; 0]);

        model.set_selected(0);
        pump(0);
        keys(&ui, "Up");
        assert_eq!(asked.take(), [0]);

        model.set_selected(39);
        pump(0);
        keys(&ui, "Down");
        assert_eq!(asked.take(), [39]);

        model.set_rows(stones(0));
        model.set_selected(-1);
        pump(0);
        for key in ["Down", "Return"] {
            keys(&ui, key);
        }
        assert_eq!(asked.take(), [] as [i32; 0]);
        assert_eq!(opened.take(), [] as [i32; 0]);
    });
}

/// A table that is built on the way back takes the keyboard by itself.
#[test]
fn the_arrows_of_the_table_work_after_the_way_back() {
    on_ui_thread(|| {
        let ui = ReferencePageUnit::new().expect("the unit is built");
        let model = ui.global::<MaterialReferenceModel>();
        let asked = Calls::<i32>::default();
        model.on_row_selected(asked.sink());
        model.set_rows(stones(3));
        model.set_selected(0);
        model.set_page(1);
        pump(0);
        model.set_page(0);
        pump(100);
        keys(&ui, "Down");
        assert_eq!(asked.take(), [1]);
        let path = focus_path(&ui);
        assert!(path.contains(&"ReferencePage::page-keys".to_owned()), "{path:?}");
    });
}

fn variant(key: &str, label: &str) -> VariantRow {
    VariantRow {
        key: key.into(),
        label: label.into(),
        ..VariantRow::default()
    }
}

/// The card with the variants "One", "Two" and "Three", the first one shown.
fn variants_card() -> (VariantsCardUnit, Rc<VecModel<VariantRow>>) {
    let ui = VariantsCardUnit::new().expect("the unit is built");
    let model = ui.global::<MaterialReferenceModel>();
    let rows = Rc::new(VecModel::from(vec![
        variant("a", "One"),
        variant("b", "Two"),
        variant("c", "Three"),
    ]));
    model.set_variant_rows(rows.clone().into());
    model.set_selected_variant("a".into());
    pump(0);
    (ui, rows)
}

/// The card reports keys, marks the row with that key, and a change in place leaves the
/// keyboard on the row.
#[test]
fn choosing_a_color_keeps_the_keyboard_on_its_row() {
    on_ui_thread(|| {
        let (ui, rows) = variants_card();
        let asked = Calls::<String>::default();
        let sink = asked.sink();
        let weak = ui.as_weak();
        let shown = Rc::clone(&rows);
        ui.global::<MaterialReferenceModel>()
            .on_variant_selected(move |key| {
                sink(key.to_string());
                if let Some(ui) = weak.upgrade() {
                    ui.global::<MaterialReferenceModel>()
                        .set_selected_variant(key);
                }
                if let Some(mut row) = shown.row_data(0) {
                    row.source = "changed".into();
                    shown.set_row_data(0, row);
                }
            });
        let checked = |wanted: &str| {
            pump(0);
            for label in ["One", "Two", "Three"] {
                let row = find(&ui, AccessibleRole::RadioButton, label);
                assert_eq!(
                    row.accessible_checked(),
                    Some(label == wanted),
                    "{label} with {wanted} chosen"
                );
            }
        };

        keys(&ui, "Tab");
        keys(&ui, "Tab");
        keys(&ui, "Return");
        checked("Two");
        rows.insert(0, variant("z", "Zero"));
        pump(0);
        keys(&ui, "Return");
        checked("Two");
        keys(&ui, "Tab");
        keys(&ui, "Space");
        checked("Three");
        click(&find(&ui, AccessibleRole::RadioButton, "One"));
        checked("One");
        assert_eq!(asked.take(), ["b", "b", "c", "a"]);
    });
}

/// "Use for Design" is offered for an open design and another color than the material's own.
#[test]
fn use_for_design_is_offered_only_for_another_color() {
    on_ui_thread(|| {
        let (ui, _rows) = variants_card();
        let model = ui.global::<MaterialReferenceModel>();
        let used = Calls::<String>::default();
        let sink = used.sink();
        model.on_use_variant(move |key| sink(key.to_string()));
        model.set_selected_variant("b".into());

        for (design, own, offered) in [
            (false, false, false),
            (true, true, false),
            (false, true, false),
            (true, false, true),
        ] {
            model.set_can_use_for_design(design);
            model.set_variant_is_own_color(own);
            pump(0);
            assert_eq!(exists(&ui, "Use for Design"), offered, "{design} {own}");
        }
        click(&find(&ui, AccessibleRole::Button, "Use for Design"));
        assert_eq!(used.take(), ["b"]);
    });
}

/// Three rays with 3, 2 and 4 bands.
fn three_rays() -> ModelRc<SpectrumRay> {
    let rays: Vec<SpectrumRay> = [("a", 3), ("b", 2), ("c", 4)]
        .into_iter()
        .map(|(label, count)| SpectrumRay {
            label: label.into(),
            bands: ModelRc::new(VecModel::from(vec![BandRow::default(); count])),
            ..SpectrumRay::default()
        })
        .collect();
    ModelRc::new(VecModel::from(rays))
}

/// One line per band of a ray that is switched on, one below the other.
#[test]
fn the_band_table_builds_only_the_rows_it_shows() {
    on_ui_thread(|| {
        let ui = SpectrumCardUnit::new().expect("the unit is built");
        ui.global::<MaterialReferenceModel>()
            .set_spectrum_series(three_rays());
        pump(0);
        let lines =
            || ElementHandle::find_by_element_type_name(&ui, "BandLine").collect::<Vec<_>>();
        let assert_lines = |count: usize, steps: f32| {
            let shown = lines();
            assert_eq!(shown.len(), count);
            let first = shown[0].absolute_position().y;
            let last = shown[count - 1].absolute_position().y;
            assert!(near(last - first, steps * 23.0), "{first} {last}");
        };
        let toggle = |ray: &str| {
            pump(600);
            click(&find(&ui, AccessibleRole::Checkbox, ray));
            pump(0);
        };

        assert_eq!(lines().len(), 0);
        click(&find(&ui, AccessibleRole::Button, "Bands..."));
        pump(0);
        assert_lines(9, 8.0);
        toggle("b");
        assert_lines(7, 6.0);
        toggle("a");
        toggle("c");
        assert_eq!(lines().len(), 0);
    });
}

/// An empty list selects nothing, so no key asks for or opens a row of it.
#[test]
fn an_empty_table_opens_nothing() {
    on_ui_thread(|| {
        let ui = ReferencePageUnit::new().expect("the unit is built");
        let model = ui.global::<MaterialReferenceModel>();
        let asked = Calls::<i32>::default();
        let sink = asked.sink();
        let weak = ui.as_weak();
        model.on_row_selected(move |index| {
            sink(index);
            if let Some(ui) = weak.upgrade() {
                ui.global::<MaterialReferenceModel>().set_selected(index);
            }
        });
        let opened = Calls::<i32>::default();
        model.on_row_opened(opened.sink());

        model.set_rows(stones(0));
        model.set_selected(-1);
        pump(0);
        for key in ["Down", "End", "Return"] {
            keys(&ui, key);
        }
        assert_eq!(asked.take(), [] as [i32; 0]);
        assert_eq!(opened.take(), [] as [i32; 0]);

        model.set_rows(stones(2));
        pump(0);
        keys(&ui, "Down");
        keys(&ui, "Return");
        assert_eq!(asked.take(), [0]);
        assert_eq!(opened.take(), [0]);
    });
}
