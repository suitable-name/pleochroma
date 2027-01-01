//! The library list: the tag prompt, the card menu, the tag chips and the keyboard's cursor.

mod attachments;

use crate::holder::answer_holder;
use crate::keyboard_step::answer_steps;
use pleochroma_cut_ui_units::{
    AccessibleRole, AttachmentsUnit, BuildDesignModel, Calls, DesignRow, DesignsCardUnit,
    DesignsState, DiagramItem, DiagramListUnit, ElementHandle, FileItem, KeyboardHolder,
    KeyboardModel, LibraryModel,
    MaterialReferenceModel, PreviewThumbnails, RemoteWorkerModel, click, click_at, exists, find, find_id,
    focus_path, holds_focus, keyboard_is_held, keys, on_ui_thread, pump, type_text, wheel,
};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, ModelRc, SharedString, VecModel};
use std::rc::Rc;

const EDIT: &str = "Switch to the local library to edit a design.";
const DELETE: &str = "Switch to the local library to delete a design.";
const LIST: &str = "DiagramListView::list_keys";
const KEBAB: &str = "DiagramListView::kebab_touch";

fn item(id: i32, title: &str) -> DiagramItem {
    DiagramItem { id, title: title.into(), ..DiagramItem::default() }
}

fn show(ui: &DiagramListUnit, rows: Vec<DiagramItem>) -> Rc<VecModel<DiagramItem>> {
    let rows = Rc::new(VecModel::from(rows));
    let library = ui.global::<LibraryModel>();
    let count = i32::try_from(rows.row_count()).expect("a small list");
    library.set_diagram_list(ModelRc::from(Rc::clone(&rows)));
    library.set_matched_count(count);
    library.set_total_count(count);
    pump(0);
    rows
}

pub(super) fn library(titles: &[&str]) -> (DiagramListUnit, Rc<VecModel<DiagramItem>>) {
    let ui = DiagramListUnit::new().expect("the unit is built");
    answer_holder!(ui);
    answer_steps(&ui);
    ui.global::<LibraryModel>()
        .on_get_preview_thumbnails(|_, _| PreviewThumbnails::default());
    let rows = titles
        .iter()
        .zip(1..)
        .map(|(title, id)| item(id, title))
        .collect();
    let rows = show(&ui, rows);
    (ui, rows)
}

fn thirty() -> Vec<String> {
    (1..=30).map(|row| format!("T{row:02}")).collect()
}

fn tab_to(ui: &DiagramListUnit, id: &str) {
    for _ in 0..60 {
        if holds_focus(ui, id) {
            return;
        }
        keys(ui, "Tab");
    }
    panic!("{id} is never reached: {:?}", focus_path(ui));
}

fn state(element: &ElementHandle) -> (Option<bool>, Option<String>) {
    (
        element.accessible_enabled(),
        element.accessible_description().map(String::from),
    )
}

/// Opens the menu of the card called `title` with its button.
fn open_menu(ui: &DiagramListUnit, id: i32, title: &str) {
    ui.global::<LibraryModel>().set_cursor_id(id);
    pump(0);
    click(&find(ui, AccessibleRole::Button, &format!("More Actions for {title}")));
    assert!(exists(ui, "Generate Previews"), "the menu of {title} is open");
}

fn tag_value(ui: &DiagramListUnit) -> String {
    find(ui, AccessibleRole::TextInput, "New Tag")
        .accessible_value()
        .map_or_default(String::from)
}

fn settle() {
    pump(100);
    pump(100);
    pump(0);
}

#[test]
fn the_card_prints_the_size_it_is_given() {
    on_ui_thread(|| {
        let ui = AttachmentsUnit::new().expect("the unit is built");
        let file = FileItem {
            id: "11".into(),
            name: "a.pdf".into(),
            size_str: "12.3 KB".into(),
            ..FileItem::default()
        };
        ui.global::<LibraryModel>()
            .set_current_files(ModelRc::new(VecModel::from(vec![file])));
        pump(0);
        assert!(exists(&ui, "12.3 KB"));
        assert!(!exists(&ui, "Binary Content"));
    });
}

#[test]
fn the_open_button_names_its_file() {
    on_ui_thread(|| {
        let ui = AttachmentsUnit::new().expect("the unit is built");
        let library = ui.global::<LibraryModel>();
        let files = [
            ("11", "a.asc", "https://example.com/file.asc"),
            ("12", "b.pdf", ""),
        ]
        .map(|(id, name, url)| FileItem {
            id: id.into(),
            name: name.into(),
            url: url.into(),
            ..FileItem::default()
        });
        library.set_current_files(ModelRc::new(VecModel::from(files.to_vec())));
        let opened = Calls::<SharedString>::default();
        library.on_open_file_link(opened.sink());
        let pages = Calls::<SharedString>::default();
        library.on_open_diagram_url(pages.sink());
        pump(0);

        let buttons: Vec<ElementHandle> = ElementHandle::find_by_accessible_label(&ui, "Open")
            .filter(|e| e.accessible_role() == Some(AccessibleRole::Button))
            .collect();
        assert_eq!(buttons.len(), 2);
        click(&buttons[0]);
        pump(600);
        click(&buttons[1]);
        assert_eq!(opened.take(), [SharedString::from("11")]);
        assert_eq!(pages.take(), [] as [SharedString; 0]);
        assert_eq!(
            state(&buttons[1]),
            (Some(false), Some("This file has no link to open.".to_owned()))
        );
    });
}

#[test]
fn a_tag_prompt_belongs_to_its_design_not_to_its_card() {
    on_ui_thread(|| {
        let titles = thirty();
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        let (ui, rows) = library(&titles);
        let library = ui.global::<LibraryModel>();
        let calls = Calls::<(i32, SharedString)>::default();
        let sink = calls.sink();
        library.on_add_tag_to_entry(move |id, text| sink((id, text)));
        let prompt = |id: i32| {
            library.set_tag_entry_id(id);
            pump(0);
        };

        prompt(1);
        assert!(holds_focus(&ui, "InlineEdit::field"));
        type_text(&ui, "opal");
        keys(&ui, "Return");
        pump(0);
        assert_eq!(calls.take(), [(1, SharedString::from("opal"))]);
        assert!(!exists(&ui, "New Tag"));
        assert!(holds_focus(&ui, LIST));

        prompt(2);
        type_text(&ui, "ruby");
        keys(&ui, "Escape");
        pump(0);
        assert_eq!(calls.take(), [] as [(i32, slint::SharedString); 0]);
        assert!(!exists(&ui, "New Tag"));

        prompt(1);
        type_text(&ui, "opal");
        // The cards are built again: the new field shows what was typed.
        show(&ui, rows.iter().collect());
        assert_eq!(tag_value(&ui), "opal");
        assert!(holds_focus(&ui, "InlineEdit::field"));
        assert_eq!(calls.take(), [] as [(i32, slint::SharedString); 0]);
        // Scrolled away, the field goes and its text is stored once.
        wheel(&find_id(&ui, "DiagramListView::rows_view"), -100_000.0);
        pump(500);
        settle();
        assert_eq!(calls.take(), [(1, SharedString::from("opal"))]);
        assert_eq!(library.get_tag_entry_id(), -1);
        wheel(&find_id(&ui, "DiagramListView::rows_view"), 100_000.0);
        pump(500);

        let rows = show(&ui, rows.iter().collect());
        prompt(3);
        type_text(&ui, "x");
        rows.set_row_data(4, item(5, "Renamed"));
        pump(0);
        assert_eq!(tag_value(&ui), "x");

        library.invoke_finish_tag();
        library.invoke_finish_tag();
        assert_eq!(calls.take(), [(3, SharedString::from("x"))]);
    });
}

#[test]
fn a_remote_card_keeps_its_tags() {
    on_ui_thread(|| {
        let (ui, rows) = library(&["A"]);
        let tags = ModelRc::new(VecModel::from(vec![SharedString::from("opal")]));
        rows.set_row_data(0, DiagramItem { tags, ..item(1, "A") });
        let calls = Calls::<(i32, SharedString)>::default();
        let sink = calls.sink();
        ui.global::<LibraryModel>()
            .on_remove_tag_from_entry(move |id, tag| sink((id, tag)));
        let remote = ui.global::<RemoteWorkerModel>();
        let chip = || find(&ui, AccessibleRole::Button, "Remove Tag opal");

        remote.set_library_is_remote(true);
        pump(0);
        assert_eq!(state(&chip()), (Some(false), Some(EDIT.to_owned())));
        click(&chip());
        assert_eq!(calls.take(), [] as [(i32, slint::SharedString); 0]);

        remote.set_library_is_remote(false);
        pump(0);
        assert_eq!(
            state(&chip()),
            (Some(true), Some("Remove the tag opal from this design.".to_owned()))
        );
        click(&chip());
        tab_to(&ui, "DiagramListView::remove_tag_press");
        keys(&ui, "Space");
        chip().invoke_accessible_default_action();
        pump(0);
        let call = (1, SharedString::from("opal"));
        assert_eq!(calls.take(), [call.clone(), call.clone(), call]);
    });
}

#[test]
fn the_card_menu_gives_the_same_reasons() {
    on_ui_thread(|| {
        let (ui, _) = library(&["A", "B"]);
        let library = ui.global::<LibraryModel>();
        let calls = Calls::<i32>::default();
        library.on_toggle_ignored(calls.sink());
        library.on_toggle_planner_excluded(calls.sink());
        let sink = calls.sink();
        library.on_delete_entry(move |id, _| sink(id));
        ui.global::<RemoteWorkerModel>().set_library_is_remote(true);

        open_menu(&ui, 1, "A");
        for (label, reason) in [
            ("Ignore", EDIT),
            ("Exclude from Planner", EDIT),
            ("Add Tag", EDIT),
            ("Delete", DELETE),
        ] {
            let entry = find(&ui, AccessibleRole::Button, label);
            assert_eq!(state(&entry), (Some(false), Some(reason.to_owned())), "{label}");
            click(&entry);
        }
        let build = find(&ui, AccessibleRole::Button, "Build This Design");
        assert_eq!(build.accessible_enabled(), Some(true));
        assert_eq!(calls.take(), [] as [i32; 0]);
        assert_eq!(library.get_tag_entry_id(), -1);
    });
}

#[test]
fn the_card_menu_closes_like_every_menu() {
    on_ui_thread(|| {
        let (ui, _) = library(&["A", "B", "C"]);
        let library = ui.global::<LibraryModel>();
        let picture = Calls::<()>::default();
        let sink = picture.sink();
        ui.on_picture_clicked(move || sink(()));
        let previews = Calls::<i32>::default();
        library.on_generate_previews_for_entry(previews.sink());
        let open = || exists(&ui, "Generate Previews");
        let button = |title: &str| {
            find(&ui, AccessibleRole::Button, &format!("More Actions for {title}"))
        };
        the_button_shows_for_its_card(&ui);

        library.set_cursor_id(2);
        pump(0);
        tab_to(&ui, KEBAB);
        keys(&ui, "Space");
        pump(0);
        assert!(open());
        assert_eq!(library.get_menu_entry().id, 2);
        assert_eq!(button("B").accessible_expanded(), Some(true));
        assert!(holds_focus(&ui, "DiagramListView::previews_entry"));
        keys(&ui, "Down");
        assert!(holds_focus(&ui, "DiagramListView::tilt_entry"));
        keys(&ui, "Escape");
        pump(0);
        assert!(!open());
        assert!(holds_focus(&ui, KEBAB));
        assert_eq!(button("B").accessible_expanded(), Some(false));

        keys(&ui, "Space");
        pump(0);
        click(&find_id(&ui, "DiagramListUnit::picture"));
        assert!(!open());
        assert_eq!(picture.take(), [] as [(); 0]);
        click(&find_id(&ui, "DiagramListUnit::picture"));
        assert_eq!(picture.take().len(), 1);

        let card = find(&ui, AccessibleRole::ListItem, "B");
        let pointer = middle(&card);
        let right_click_card = || {
            card.mock_single_click(PointerEventButton::Right);
            pump(0);
            assert!(open());
            assert_eq!(library.get_menu_entry().id, 2);
        };
        // An element of a popup reports its place inside the popup, so the menu's corner is
        // probed with presses: its left edge is at the pointer and its top 4 px below it, and a
        // press outside closes it.
        for (dx, dy) in [(-1.0, 5.0), (1.0, 3.0)] {
            right_click_card();
            click_at(&ui, pointer.x + dx, pointer.y + dy);
            assert!(!open(), "{dx} {dy} is outside");
        }
        right_click_card();
        click_at(&ui, pointer.x + 1.0, pointer.y + 5.0);
        assert!(open(), "the corner is inside");
        keys(&ui, "Return");
        pump(0);
        assert_eq!(previews.take(), [2]);
        assert!(!open());
    });
}

fn middle(element: &ElementHandle) -> LogicalPosition {
    let (at, size) = (element.absolute_position(), element.size());
    LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0)
}

/// The button of card 3 shows for the cursor, the selection, the pointer and its open menu.
fn the_button_shows_for_its_card(ui: &DiagramListUnit) {
    let library = ui.global::<LibraryModel>();
    let shown = || exists(ui, "More Actions for C");
    assert!(!shown());
    library.set_cursor_id(3);
    pump(0);
    assert!(shown());
    library.set_cursor_id(-1);
    library.set_requested_entry_id(3);
    pump(0);
    assert!(shown());
    library.set_requested_entry_id(-1);
    let position = middle(&find(ui, AccessibleRole::ListItem, "C"));
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    pump(0);
    assert!(shown());
    click(&find(ui, AccessibleRole::Button, "More Actions for C"));
    assert!(exists(ui, "Generate Previews") && shown());
    keys(ui, "Escape");
    ui.window().dispatch_event(WindowEvent::PointerExited);
    pump(0);
}

/// Chooses `entry` in the menu of card 1 after the card was replaced by another design.
fn choose(ui: &DiagramListUnit, entry: &str) {
    show(ui, vec![item(1, "A"), item(2, "B")]);
    open_menu(ui, 1, "A");
    show(ui, vec![item(9, "Z"), item(2, "B")]);
    click(&find(ui, AccessibleRole::Button, entry));
    pump(0);
    assert!(!exists(ui, "Generate Previews"), "{entry} closes the menu");
}

#[test]
fn every_entry_acts_on_the_design_the_menu_was_opened_for() {
    on_ui_thread(|| {
        let (ui, _) = library(&["A", "B"]);
        let library = ui.global::<LibraryModel>();
        let calls = Calls::<(&'static str, i32)>::default();
        let call = |name: &'static str| {
            let sink = calls.sink();
            move |id: i32| sink((name, id))
        };
        library.on_generate_previews_for_entry(call("previews"));
        library.on_compute_tilt_curves_for_entry(call("tilt"));
        library.on_toggle_ignored(call("ignore"));
        library.on_toggle_planner_excluded(call("planner"));
        ui.global::<BuildDesignModel>().on_start(call("build"));
        let deletes = Calls::<(i32, SharedString)>::default();
        let sink = deletes.sink();
        library.on_delete_entry(move |id, title| sink((id, title)));
        let tags = Calls::<(i32, SharedString)>::default();
        let sink = tags.sink();
        library.on_add_tag_to_entry(move |id, text| sink((id, text)));

        for (entry, name) in [
            ("Generate Previews", "previews"),
            ("Compute Tilt Curves", "tilt"),
            ("Ignore", "ignore"),
            ("Exclude from Planner", "planner"),
            ("Build This Design", "build"),
        ] {
            choose(&ui, entry);
            assert_eq!(calls.take(), [(name, 1)], "{entry}");
        }
        choose(&ui, "Delete");
        assert_eq!(deletes.take(), [(1, SharedString::from("A"))]);

        show(&ui, vec![item(1, "A"), item(2, "B"), item(3, "C")]);
        library.set_tag_text("x".into());
        library.set_tag_entry_id(3);
        pump(0);
        open_menu(&ui, 1, "A");
        click(&find(&ui, AccessibleRole::Button, "Add Tag"));
        pump(0);
        assert_eq!(tags.take(), [(3, SharedString::from("x"))]);
        assert_eq!(library.get_tag_entry_id(), 1);
        keys(&ui, "Escape");
        pump(0);

        for (ignored, planner_excluded, first, second) in [
            (false, false, "Ignore", "Exclude from Planner"),
            (true, false, "Un-Ignore", "Exclude from Planner"),
            (false, true, "Ignore", "Include in Planner"),
            (true, true, "Un-Ignore", "Include in Planner"),
        ] {
            show(&ui, vec![DiagramItem { ignored, planner_excluded, ..item(1, "A") }]);
            open_menu(&ui, 1, "A");
            assert!(exists(&ui, first) && exists(&ui, second), "{first} {second}");
            keys(&ui, "Escape");
            pump(0);
        }

        ui.global::<BuildDesignModel>().set_busy(true);
        ui.global::<RemoteWorkerModel>().set_library_is_remote(true);
        show(&ui, vec![item(1, "A")]);
        open_menu(&ui, 1, "A");
        for (label, reason) in [
            ("Build This Design", "Another lesson is being built."),
            ("Generate Previews", "Switch to the local library to generate previews."),
            ("Compute Tilt Curves", "Switch to the local library to compute tilt curves."),
        ] {
            let entry = find(&ui, AccessibleRole::Button, label);
            assert_eq!(state(&entry), (Some(false), Some(reason.to_owned())), "{label}");
            click(&entry);
        }
        assert_eq!(calls.take(), [] as [(&str, i32); 0]);
    });
}

#[test]
fn the_card_menu_fits_a_low_window() {
    on_ui_thread(|| {
        for ignored in [false, true] {
            let (ui, _) = library(&["A", "B", "C", "D", "E", "F", "G", "H"]);
            let library = ui.global::<LibraryModel>();
            let deletes = Calls::<i32>::default();
            let sink = deletes.sink();
            library.on_delete_entry(move |id, _| sink(id));
            pleochroma_cut_ui_units::resize!(ui, 900.0, 480.0);
            let rows = (1..=8)
                .map(|id| DiagramItem { ignored, ..item(id, &format!("D{id}")) })
                .collect();
            show(&ui, rows);
            open_menu(&ui, 3, "D3");
            let menu = find(&ui, AccessibleRole::List, "Design Actions");
            let (top, height) = (menu.absolute_position().y, menu.size().height);
            assert!(top >= 0.0 && top + height <= 480.0, "{ignored}: {top} {height}");
            keys(&ui, "End");
            let entry = find(&ui, AccessibleRole::Button, "Delete");
            let bottom = entry.absolute_position().y + entry.size().height;
            assert!(entry.absolute_position().y >= 0.0 && bottom <= 480.0, "{ignored}");
            keys(&ui, "Return");
            pump(0);
            assert_eq!(deletes.take(), [3], "{ignored}");
        }
    });
}

#[test]
fn the_library_list_shows_where_the_keyboard_is() {
    on_ui_thread(|| {
        let titles = thirty();
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        let (ui, _) = library(&titles);
        let model = ui.global::<LibraryModel>();
        let weak = ui.as_weak();
        model.on_move_cursor(move |step| {
            let Some(ui) = weak.upgrade() else { return -1 };
            let model = ui.global::<LibraryModel>();
            let held = model.get_cursor_id() - 1;
            let row = if held < 0 {
                if step > 1 { 29 } else { 0 }
            } else {
                held.saturating_add(step).clamp(0, 29)
            };
            model.set_cursor_id(row + 1);
            row
        });
        let selects = Calls::<i32>::default();
        model.on_select_diagram(selects.sink());
        let press = |key: &str| {
            keys(&ui, key);
            pump(500);
        };

        tab_to(&ui, LIST);
        keys(&ui, "Return");
        let list = find(&ui, AccessibleRole::List, "Library Designs");
        let said = list.accessible_description().unwrap_or_default();
        assert!(said.contains("Home and End"), "{said}");
        assert_eq!(model.get_cursor_id(), -1);
        assert_eq!(selects.take(), [] as [i32; 0]);

        press("End");
        assert_eq!(model.get_cursor_id(), 30);
        assert!(exists(&ui, "T30"));
        press("Home");
        assert_eq!(model.get_cursor_id(), 1);
        for (key, cursor) in [("Down", 2), ("Up", 1), ("Up", 1)] {
            press(key);
            assert_eq!(model.get_cursor_id(), cursor, "{key}");
        }

        click(&find(&ui, AccessibleRole::ListItem, "T03"));
        assert_eq!(model.get_cursor_id(), 3);
        press("Down");
        assert_eq!(model.get_cursor_id(), 4);
        selects.clear();
        keys(&ui, "Return");
        keys(&ui, "Space");
        assert_eq!(selects.take(), [4, 4]);
        keys(&ui, "A");
        assert_eq!(selects.take(), [] as [i32; 0]);

        ui.window().dispatch_event(WindowEvent::PointerExited);
        pump(0);
        keys(&ui, "Tab");
        assert!(holds_focus(&ui, KEBAB));
        assert!(keyboard_is_held(&ui));

        show(&ui, Vec::new());
        // The thirty designs are still there; only none of them is listed.
        model.set_total_count(30);
        pump(0);
        assert!(!exists(&ui, "Library Designs"));
        assert!(exists(&ui, "No designs found"));
    });
}

#[test]
fn each_answer_of_the_range_list_has_its_own_text() {
    const COMPUTE: &str = "Compute RI Ranges...";
    const NOT_COMPUTED: &str = "No RI ranges computed yet";
    const NONE_WORK: &str =
        "None of the designs with a computed RI range works in this material.";
    const UNAVAILABLE: &str = "The stored RI ranges are unavailable.";
    const LOOKING: &str = "Looking for designs...";
    on_ui_thread(|| {
        let ui = DesignsCardUnit::new().expect("the unit is built");
        let model = ui.global::<MaterialReferenceModel>();
        model.set_design_rows(ModelRc::new(VecModel::from(vec![DesignRow {
            id: 1,
            title: "Oval Seven".into(),
            range: "RI 1.63 and up (estimate)".into(),
        }])));
        pump(0);
        let alone = |text: &str| {
            for other in [NOT_COMPUTED, NONE_WORK, UNAVAILABLE, LOOKING, "Oval Seven"] {
                assert_eq!(exists(&ui, other), other == text, "{text}: {other}");
            }
            assert_eq!(exists(&ui, COMPUTE), text == NOT_COMPUTED, "{text}");
        };
        alone(NOT_COMPUTED);
        for (state, text) in [
            (DesignsState::List, "Oval Seven"),
            (DesignsState::NoneComputed, NOT_COMPUTED),
            (DesignsState::NoneWork, NONE_WORK),
            (DesignsState::ReadFailed, UNAVAILABLE),
            (DesignsState::Looking, LOOKING),
        ] {
            model.set_design_state(state);
            pump(0);
            alone(text);
        }

        model.set_design_state(DesignsState::List);
        for (more, shown) in [(0, false), (3, true)] {
            model.set_design_more(more);
            pump(0);
            assert_eq!(exists(&ui, "and 3 more"), shown, "{more}");
        }
    });
}

/// The drawn rows follow `designs_linked`: live, or greyed with the reason and dead for the
/// pointer, the keys and a screen reader.
#[test]
fn a_row_of_the_other_library_is_dimmed_and_cannot_be_pressed() {
    const NOTE: &str = "These are designs of your local library. Switch to it to open one.";
    const RANGE: &str = "RI 1.63 and up (estimate)";
    const REASON: &str = "Switch to the local library first: these designs are in it.";
    on_ui_thread(|| {
        let ui = DesignsCardUnit::new().expect("the unit is built");
        let model = ui.global::<MaterialReferenceModel>();
        model.set_design_rows(ModelRc::new(VecModel::from(vec![DesignRow {
            id: 7,
            title: "Oval Seven".into(),
            range: RANGE.into(),
        }])));
        model.set_design_state(DesignsState::List);
        let clicked = Calls::<i32>::default();
        model.on_design_clicked(clicked.sink());
        pump(0);
        let row = || find(&ui, AccessibleRole::Button, "Oval Seven");
        let try_it = || {
            click(&row());
            pump(600);
            keys(&ui, "Return");
            row().invoke_accessible_default_action();
        };

        try_it();
        assert_eq!(clicked.take(), [7, 7, 7]);
        assert_eq!(row().accessible_enabled(), Some(true));
        assert_eq!(row().accessible_description().as_deref(), Some(RANGE));
        assert!(!exists(&ui, NOTE));

        model.set_designs_linked(false);
        pump(0);
        try_it();
        keys(&ui, "Space");
        assert_eq!(clicked.take(), [] as [i32; 0]);
        assert_eq!(row().accessible_enabled(), Some(false));
        assert_eq!(row().accessible_description().as_deref(), Some(REASON));
        assert!(exists(&ui, NOTE));
    });
}

#[test]
fn the_empty_list_says_why_it_is_empty() {
    on_ui_thread(|| {
        const SEARCHING: &str = "Searching...";
        const NO_MATCHES: &str = "No matches";
        const EMPTY: &str = "The library is empty";
        const IMPORT: &str = "Import designs with the Import button above the list.";
        const NOTHING: &str = "No designs found";
        const ADJUST: &str = "Try adjusting your search terms or filters";
        const ALL: [&str; 6] = [SEARCHING, NO_MATCHES, EMPTY, IMPORT, NOTHING, ADJUST];

        let (ui, _) = library(&[]);
        let model = ui.global::<LibraryModel>();
        for (searching, total, rows, shown) in [
            (true, -1, 0, &[SEARCHING][..]),
            (true, 0, 0, &[SEARCHING]),
            (false, 0, 0, &[NO_MATCHES, EMPTY, IMPORT]),
            (false, 5, 0, &[NO_MATCHES, NOTHING, ADJUST]),
            (false, -1, 0, &[NO_MATCHES, NOTHING, ADJUST]),
            (true, 5, 1, &[]),
        ] {
            let listed: Vec<DiagramItem> = (0..rows).map(|id| item(id, "A")).collect();
            model.set_diagram_list(ModelRc::new(VecModel::from(listed)));
            model.set_searching(searching);
            model.set_total_count(total);
            pump(0);
            for text in ALL {
                assert_eq!(
                    exists(&ui, text),
                    shown.contains(&text),
                    "{searching} {total} {rows}: {text}"
                );
            }
            if searching && rows == 0 {
                // The header and the empty list both say it.
                let said = ElementHandle::find_by_accessible_label(&ui, SEARCHING).count();
                assert_eq!(said, 2, "{total}");
            }
        }
    });
}

#[test]
fn the_filter_banner_counts_in_words() {
    on_ui_thread(|| {
        const CLEAR: &str = "Clear the Filter";
        let (ui, _) = library(&["A", "B", "C"]);
        let model = ui.global::<LibraryModel>();
        let changes = Calls::<()>::default();
        let sink = changes.sink();
        model.on_filters_changed(move || sink(()));
        let filter = |ids: &[i32], label: &str| {
            model.set_recent_import_filter(ModelRc::new(VecModel::from(ids.to_vec())));
            model.set_id_filter_label(label.into());
            pump(0);
        };

        filter(&[], "");
        assert!(!exists(&ui, CLEAR));
        for (ids, label, text) in [
            (&[1][..], "", "Showing 1 design you just imported."),
            (&[1, 2, 3], "", "Showing 3 designs you just imported."),
            (&[1, 2], "Designs of the layout A", "Designs of the layout A"),
        ] {
            filter(ids, label);
            assert!(exists(&ui, text), "{text}");
        }

        let clear = find(&ui, AccessibleRole::Button, CLEAR);
        assert_eq!(
            clear.accessible_description().as_deref(),
            Some("Show the whole library again. Your search and filters stay as they are.")
        );
        click(&clear);
        assert_eq!(model.get_recent_import_filter().row_count(), 0);
        assert_eq!(model.get_id_filter_label(), "");
        assert_eq!(changes.take().len(), 1);

        filter(&[1], "");
        ui.global::<RemoteWorkerModel>().set_library_is_remote(true);
        pump(0);
        let clear = find(&ui, AccessibleRole::Button, CLEAR);
        assert_eq!(clear.accessible_enabled(), Some(false));
        click(&clear);
        assert_eq!(model.get_recent_import_filter().row_count(), 1);
        assert_eq!(changes.take(), [] as [(); 0]);
    });
}
