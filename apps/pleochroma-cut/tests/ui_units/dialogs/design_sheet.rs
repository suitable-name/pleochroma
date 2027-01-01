//! The Design sheet: it opens with the keyboard, stays in its window, follows its row, and
//! keeps the confirm strip of a symmetry change.

mod leaving;

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, DesignSettingsModel, DesignSheetModel, DesignSheetUnit, EditorModel,
    ElementHandle, PreferencesModel, TypedDrafts, click, exists, find, find_id, holds_focus, keys,
    on_ui_thread, pump, type_text, wheel,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::drafts::answer_drafts;

const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";

/// Presses "Edit..." in the Design row, apart enough from an earlier click to be a single one.
fn open(ui: &DesignSheetUnit) {
    pump(600);
    click(&find(ui, AccessibleRole::Button, "Edit Design Settings"));
    pump(100);
}

fn is_open(ui: &DesignSheetUnit) -> bool {
    ui.global::<DesignSheetModel>().get_open()
}

/// A Slint string list.
fn strings(items: &[&str]) -> ModelRc<SharedString> {
    let rows: Vec<SharedString> = items.iter().map(|&item| item.into()).collect();
    ModelRc::new(VecModel::from(rows))
}

/// The segments the app sets for the gear, with the 96-tooth gear picked.
fn gear_segments(ui: &DesignSheetUnit) {
    let editor = ui.global::<EditorModel>();
    editor.set_gear_segments(strings(&["64", "72", "77", "80", "96", "120", "Other"]));
    editor.set_gear_segment(4);
}

/// Opens the sheet without its row.
fn show(ui: &DesignSheetUnit) {
    ui.global::<DesignSheetModel>().set_open(true);
    pump(0);
}

fn card(ui: &DesignSheetUnit) -> ElementHandle {
    find_id(ui, "DesignSheet::card")
}

/// Turns the open sheet's body to its end, where the printed chips are.
fn scroll_to_the_end(ui: &DesignSheetUnit) {
    wheel(&card(ui), -4000.0);
    pump(500);
}

#[test]
fn escape_and_a_click_beside_the_card_close_the_design_sheet_right_after_it_opened() {
    on_ui_thread(|| {
        let ui = DesignSheetUnit::new().expect("the unit is built");
        gear_segments(&ui);
        let _drafts = answer_drafts(&ui);
        let behind = Calls::<()>::default();
        let sink = behind.sink();
        ui.on_behind_pressed(move || sink(()));

        open(&ui);
        assert!(holds_focus(&ui, "DesignSheetUnit::sheet"));
        assert!(exists(&ui, "Close Design Settings"));
        let _group = find(&ui, AccessibleRole::Groupbox, "Design Sheet");

        keys(&ui, "Escape");
        pump(0);
        assert!(!is_open(&ui));
        assert!(!exists(&ui, "Close Design Settings"));

        open(&ui);
        click(&find_id(&ui, "DesignSheetUnit::behind"));
        pump(0);
        assert!(!is_open(&ui));
        assert!(behind.take().is_empty(), "the sheet swallows the press");
    });
}

#[test]
fn the_sheet_card_stays_inside_its_window() {
    on_ui_thread(|| {
        let ui = DesignSheetUnit::new().expect("the unit is built");
        gear_segments(&ui);
        let _drafts = answer_drafts(&ui);
        let model = ui.global::<DesignSheetModel>();
        // Window, row x, row width and row bottom; then the card's x, y and height.
        let rows: [([f32; 5], [f32; 3]); 5] = [
            ([900.0, 800.0, 20.0, 560.0, 120.0], [20.0, 124.0, 640.0]),
            ([900.0, 560.0, 20.0, 400.0, 148.0], [8.0, 152.0, 392.0]),
            ([640.0, 300.0, 300.0, 330.0, 280.0], [130.0, 124.0, 160.0]),
            ([480.0, 800.0, 100.0, 300.0, 120.0], [8.0, 124.0, 640.0]),
            ([900.0, 800.0, 600.0, 560.0, 120.0], [392.0, 124.0, 640.0]),
        ];
        for ([width, height, row_x, row_width, row_bottom], [x, y, tall]) in rows {
            pleochroma_cut_ui_units::resize!(ui, width, height);
            model.set_row_x(row_x);
            model.set_row_width(row_width);
            model.set_row_bottom(row_bottom);
            show(&ui);
            let card = card(&ui);
            let (at, size) = (card.absolute_position(), card.size());
            let got = [at.x, at.y, size.height, size.width];
            for (got, want) in got.into_iter().zip([x, y, tall, 500.0]) {
                assert!(
                    (got - want).abs() < 0.5,
                    "{width}x{height}: {got} for {want}"
                );
            }
            model.set_open(false);
            pump(0);
        }
    });
}

#[test]
fn the_open_sheet_follows_its_row_and_a_closed_one_is_left_alone() {
    on_ui_thread(|| {
        let ui = DesignSheetUnit::new().expect("the unit is built");
        gear_segments(&ui);
        let _drafts = answer_drafts(&ui);
        let model = ui.global::<DesignSheetModel>();
        let near = |got: f32, want: f32| assert!((got - want).abs() < 0.5, "{got} for {want}");

        open(&ui);
        near(model.get_row_x(), 20.0);
        near(model.get_row_width(), 560.0);
        near(model.get_row_bottom(), 120.0);

        ui.set_row_top(200.0);
        ui.set_row_left(40.0);
        pump(0);
        near(model.get_row_x(), 40.0);
        near(model.get_row_bottom(), 248.0);

        keys(&ui, "Escape");
        pump(0);
        ui.set_row_top(300.0);
        pump(0);
        near(model.get_row_bottom(), 248.0);

        ui.set_row_shown(false);
        pump(0);
        model.set_open(true);
        ui.set_row_shown(true);
        pump(0);
        near(model.get_row_bottom(), 348.0);
    });
}

#[test]
fn hidden_printed_figures_are_announced() {
    on_ui_thread(|| {
        let ui = DesignSheetUnit::new().expect("the unit is built");
        gear_segments(&ui);
        let _drafts = answer_drafts(&ui);
        ui.global::<DesignSettingsModel>()
            .on_advanced_in_use(|values| !values.printed.is_empty());
        ui.global::<PreferencesModel>().set_simple_mode(true);
        show(&ui);
        scroll_to_the_end(&ui);
        let editor = ui.global::<EditorModel>();
        for (text, announced) in [("", false), ("1.05", true), ("", false)] {
            editor.set_printed_lw_text(text.into());
            pump(0);
            assert_eq!(exists(&ui, NOTE), announced, "{text:?}");
        }
        editor.set_printed_lw_text("1.05".into());
        ui.global::<PreferencesModel>().set_simple_mode(false);
        pump(0);
        assert!(!exists(&ui, NOTE));
    });
}

const REASON: &str = "Symmetry order must be a positive whole number.";
const EFFECT: &str = "No tiers would become incomplete orbits.";

/// Whether something in the open sheet has a label that starts with `start`.
fn shows_line_starting(ui: &DesignSheetUnit, start: &'static str) -> bool {
    find(ui, AccessibleRole::Groupbox, "Design Sheet")
        .query_descendants()
        .match_predicate(move |element| {
            element
                .accessible_label()
                .is_some_and(|label| label.starts_with(start))
        })
        .find_first()
        .is_some()
}

fn order_field(ui: &DesignSheetUnit) -> ElementHandle {
    find(ui, AccessibleRole::TextInput, "Symmetry Order")
}

fn apply_button(ui: &DesignSheetUnit) -> ElementHandle {
    find(ui, AccessibleRole::Button, "Apply Symmetry")
}

/// Replaces the text of the Symmetry Order field and presses Enter.
fn enter_order(ui: &DesignSheetUnit, text: &str) {
    click(&order_field(ui));
    keys(ui, "Ctrl+A");
    type_text(ui, text);
    keys(ui, "Return");
    pump(0);
}

fn toggle_mirror(ui: &DesignSheetUnit) {
    find(ui, AccessibleRole::Checkbox, "Mirror").invoke_accessible_default_action();
    pump(0);
}

#[test]
fn the_strip_keeps_a_refused_order_and_greys_apply() {
    on_ui_thread(|| {
        let ui = DesignSheetUnit::new().expect("the unit is built");
        gear_segments(&ui);
        let _drafts = answer_drafts(&ui);
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let editor = ui.global::<EditorModel>();
        editor.set_symmetry_order_text("8".into());
        editor.set_mirror(false);

        let asked = Calls::<(String, bool)>::default();
        let sink = asked.sink();
        let weak = ui.as_weak();
        editor.on_request_symmetry_preview(move |order: SharedString, mirror| {
            sink((order.to_string(), mirror));
            let Some(ui) = weak.upgrade() else {
                return false;
            };
            let refused = order.as_str() == "abc";
            let editor = ui.global::<EditorModel>();
            editor.set_symmetry_preview_text(if refused { REASON } else { EFFECT }.into());
            editor.set_symmetry_preview_refused(refused);
            !(order == editor.get_symmetry_order_text() && mirror == editor.get_mirror())
        });
        let applied = Calls::<String>::default();
        let sink = applied.sink();
        let weak = ui.as_weak();
        editor.on_apply_symmetry(move |order, _mirror| {
            sink(order.to_string());
            let usable = order.as_str() == "4";
            if usable && let Some(ui) = weak.upgrade() {
                ui.global::<EditorModel>().set_symmetry_order_text(order);
            }
            usable
        });

        show(&ui);
        // The first "Other" is the index gear's, the second the symmetry order's.
        ElementHandle::find_by_accessible_label(&ui, "Other")
            .filter(|element| element.accessible_role() == Some(AccessibleRole::RadioButton))
            .nth(1)
            .expect("the symmetry order has an Other")
            .invoke_accessible_default_action();
        pump(0);

        enter_order(&ui, "abc");
        assert!(exists(&ui, REASON));
        assert!(!shows_line_starting(&ui, "abc-fold"));
        let apply = apply_button(&ui);
        assert_eq!(apply.accessible_enabled(), Some(false));
        assert_eq!(apply.accessible_description().as_deref(), Some(REASON));

        // A refusal that only Apply finds out.
        editor.set_symmetry_preview_refused(false);
        pump(0);
        asked.clear();
        click(&apply_button(&ui));
        assert_eq!(applied.take(), ["abc"]);
        assert!(asked.take().contains(&("abc".to_owned(), false)));
        assert_eq!(order_field(&ui).accessible_value().as_deref(), Some("abc"));
        assert_eq!(apply_button(&ui).accessible_enabled(), Some(false));

        enter_order(&ui, "4");
        assert!(exists(
            &ui,
            "4-fold: No tiers would become incomplete orbits."
        ));
        click(&apply_button(&ui));
        assert_eq!(applied.take(), ["4"]);
        assert!(!exists(&ui, "Apply Symmetry"));

        toggle_mirror(&ui);
        assert!(exists(
            &ui,
            "4-fold with a mirror: No tiers would become incomplete orbits."
        ));
        toggle_mirror(&ui);
        assert!(!exists(&ui, "Apply Symmetry"), "the design's own pair again");
    });
}

/// The Design sheet in the Advanced interface over a design of `order` with a mirror, with the
/// preview, Apply and the drop notice answered.
struct Proposals {
    ui: DesignSheetUnit,
    drafts: crate::drafts::Drafts,
    gear: Calls<String>,
    opens: std::rc::Rc<std::cell::Cell<bool>>,
    dropped: Calls<(String, String)>,
}

impl Proposals {
    fn new(order: &str) -> Self {
        let ui = DesignSheetUnit::new().expect("the unit is built");
        gear_segments(&ui);
        let drafts = answer_drafts(&ui);
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let editor = ui.global::<EditorModel>();
        editor.set_symmetry_order_text(order.into());
        editor.set_mirror(true);

        let gear = Calls::<String>::default();
        let sink = gear.sink();
        let opens = std::rc::Rc::new(std::cell::Cell::new(true));
        let answer = std::rc::Rc::clone(&opens);
        editor.on_gear_apply(move |text| {
            sink(text.to_string());
            answer.get()
        });
        let weak = ui.as_weak();
        editor.on_request_symmetry_preview(move |order: SharedString, mirror| {
            let Some(ui) = weak.upgrade() else {
                return false;
            };
            let editor = ui.global::<EditorModel>();
            editor.set_symmetry_preview_text(EFFECT.into());
            editor.set_symmetry_preview_refused(false);
            !(order == editor.get_symmetry_order_text() && mirror == editor.get_mirror())
        });
        let weak = ui.as_weak();
        editor.on_apply_symmetry(move |order, mirror| {
            if let Some(ui) = weak.upgrade() {
                let editor = ui.global::<EditorModel>();
                editor.set_symmetry_order_text(order);
                editor.set_mirror(mirror);
            }
            true
        });
        let dropped = Calls::<(String, String)>::default();
        let sink = dropped.sink();
        ui.global::<DesignSheetModel>()
            .on_proposals_dropped(move |teeth, order| sink((teeth.to_string(), order.to_string())));
        Self {
            ui,
            drafts,
            gear,
            opens,
            dropped,
        }
    }

    fn card_shown(&self) -> bool {
        exists(&self.ui, "Apply Symmetry")
    }

    /// Invokes the control `label` of the sheet: the `nth` radio button, or the button.
    fn press(&self, role: AccessibleRole, label: &str, nth: usize) {
        ElementHandle::find_by_accessible_label(&self.ui, label)
            .filter(|element| element.accessible_role() == Some(role))
            .nth(nth)
            .unwrap_or_else(|| panic!("no {label}"))
            .invoke_accessible_default_action();
        pump(0);
    }

    fn segment(&self, label: &str) {
        self.press(AccessibleRole::RadioButton, label, 0);
    }

    /// The symmetry's "Other": the index gear has the first one.
    fn other_order(&self) {
        self.press(AccessibleRole::RadioButton, "Other", 1);
    }

    fn value(&self, label: &str) -> String {
        find(&self.ui, AccessibleRole::TextInput, label)
            .accessible_value()
            .unwrap_or_default()
            .to_string()
    }

    fn retype(&self, label: &str, text: &str) {
        pump(600);
        click(&find(&self.ui, AccessibleRole::TextInput, label));
        keys(&self.ui, "Ctrl+A");
        type_text(&self.ui, text);
        pump(0);
    }

    fn close(&self) {
        self.press(AccessibleRole::Button, "Close Design Settings", 0);
        assert!(!is_open(&self.ui));
    }
}

#[test]
fn the_sheet_steps_aside_only_when_the_dialog_opened() {
    on_ui_thread(|| {
        const TEETH: &str = "Custom Gear Teeth";
        let sheet = Proposals::new("8");
        let ui = &sheet.ui;
        let editor = ui.global::<EditorModel>();
        editor.set_gear_segment(6);
        editor.set_gear_custom_text("100".into());

        show(ui);
        sheet.retype(TEETH, "90");
        keys(ui, "Return");
        pump(0);
        assert_eq!(sheet.gear.take(), ["90".to_owned()]);
        assert!(!is_open(ui));

        sheet.opens.set(false);
        show(ui);
        sheet.press(AccessibleRole::Button, "Change Gear...", 0);
        assert_eq!(sheet.gear.take(), ["100".to_owned()]);
        assert!(is_open(ui));

        sheet.drafts.refuse("design-title", "No.");
        ui.global::<TypedDrafts>()
            .invoke_stage("design-title".into(), "x".into(), "".into());
        click(&find(ui, AccessibleRole::TextInput, TEETH));
        keys(ui, "Return");
        pump(0);
        assert_eq!(sheet.gear.take(), [] as [String; 0]);
        assert!(is_open(ui));

        sheet.retype(TEETH, "90");
        pump(600);
        click(&find(ui, AccessibleRole::TextInput, "Design Title"));
        pump(0);
        assert_eq!(sheet.gear.take(), [] as [String; 0]);
        assert!(is_open(ui));
    });
    on_ui_thread(|| {
        let sheet = Proposals::new("8");
        let ui = &sheet.ui;
        let editor = ui.global::<EditorModel>();
        editor.set_gear_segment(4);
        show(ui);
        sheet.press(AccessibleRole::RadioButton, "Other", 0);
        assert_eq!(sheet.gear.take(), [] as [String; 0]);
        assert!(exists(ui, "Custom Gear Teeth"));
        sheet.segment("80");
        assert_eq!(sheet.gear.take(), ["80".to_owned()]);
        assert!(!is_open(ui));
    });
}

#[test]
fn closing_names_the_typed_gear_only_when_it_was_typed_and_not_used() {
    on_ui_thread(|| {
        const TEETH: &str = "Custom Gear Teeth";
        let sheet = Proposals::new("8");
        let ui = &sheet.ui;
        let editor = ui.global::<EditorModel>();
        editor.set_gear_custom_text("100".into());
        // The gear's segment, the typed teeth, the dialog open, what is named.
        for (index, typed, remap, named) in [
            (6, Some("90"), false, "90"),
            (6, None, false, ""),
            (6, Some("90"), true, ""),
            (0, Some("90"), false, "90"),
            (0, None, false, ""),
        ] {
            editor.set_gear_segment(index);
            editor.set_gear_remap_open(remap);
            show(ui);
            if let Some(text) = typed {
                if index != 6 {
                    sheet.press(AccessibleRole::RadioButton, "Other", 0);
                }
                sheet.retype(TEETH, text);
            }
            sheet.close();
            assert_eq!(
                sheet.dropped.take(),
                [(named.to_owned(), String::new())],
                "{index} {typed:?} {remap}"
            );
        }

        editor.set_gear_segment(6);
        editor.set_gear_remap_open(false);
        show(ui);
        sheet.retype(TEETH, "90");
        editor.set_design_opened_pulse(editor.get_design_opened_pulse() + 1);
        pump(0);
        assert_eq!(sheet.dropped.take(), [] as [(String, String); 0]);
        assert_eq!(sheet.value(TEETH), "100");
    });
}

#[test]
fn the_sheet_picks_a_gear_by_its_label() {
    on_ui_thread(|| {
        const TEETH: &str = "Custom Gear Teeth";
        let sheet = Proposals::new("8");
        sheet.opens.set(false);
        let ui = &sheet.ui;
        let editor = ui.global::<EditorModel>();
        editor.set_gear_segments(strings(&["64", "96", "128", "Other"]));
        editor.set_gear_segment(1);
        editor.set_gear_teeth(96);
        editor.set_gear_custom_text("96".into());
        let checked = |label: &str| {
            ElementHandle::find_by_accessible_label(ui, label)
                .find(|element| element.accessible_role() == Some(AccessibleRole::RadioButton))
                .and_then(|element| element.accessible_checked())
        };
        show(ui);
        assert_eq!(checked("96"), Some(true));

        sheet.segment("128");
        assert_eq!(sheet.gear.take(), ["128".to_owned()]);
        sheet.press(AccessibleRole::RadioButton, "Other", 0);
        assert_eq!(sheet.gear.take(), [] as [String; 0]);
        assert_eq!(sheet.value(TEETH), "96");
        sheet.retype(TEETH, "100");
        keys(ui, "Return");
        pump(0);
        assert_eq!(sheet.gear.take(), ["100".to_owned()]);

        editor.set_gear_segment(3);
        editor.set_gear_teeth(100);
        pump(0);
        assert_eq!(checked("Other"), Some(true));
        assert!(exists(ui, TEETH));
    });
}

#[test]
fn the_symmetry_card_shows_only_for_a_change() {
    on_ui_thread(|| {
        const ORDER: &str = "Symmetry Order";
        const CANCEL: &str = "Cancel Symmetry Change";
        let sheet = Proposals::new("8");
        let ui = &sheet.ui;
        let editor = ui.global::<EditorModel>();
        let button = |label: &str| sheet.press(AccessibleRole::Button, label, 0);
        let card_starts = |start: &'static str| shows_line_starting(ui, start);
        show(ui);

        sheet.segment("8");
        assert!(!sheet.card_shown());
        sheet.segment("6");
        assert!(card_starts("6-fold with a mirror: "));
        button(CANCEL);
        assert!(!sheet.card_shown());
        toggle_mirror(ui);
        assert!(sheet.card_shown());
        toggle_mirror(ui);
        assert!(!sheet.card_shown());

        sheet.other_order();
        button("Review Change");
        assert!(!sheet.card_shown());
        assert!(exists(ui, ORDER));

        sheet.retype(ORDER, "5");
        pump(600);
        click(&find(ui, AccessibleRole::TextInput, "Design Title"));
        pump(0);
        assert!(!sheet.card_shown());

        pump(600);
        click(&order_field(ui));
        keys(ui, "Return");
        pump(0);
        assert!(card_starts("5-fold with a mirror: "));

        editor.set_symmetry_order_text("3".into());
        pump(0);
        assert_eq!(sheet.value(ORDER), "5", "a card keeps its draft");
        editor.set_symmetry_order_text("8".into());
        pump(0);

        sheet.retype(ORDER, "6");
        assert!(card_starts("6-fold with a mirror: "));
        assert!(exists(ui, ORDER));
        type_text(ui, "1");
        pump(0);
        assert!(card_starts("61-fold with a mirror: "));

        button(CANCEL);
        sheet.other_order();
        sheet.retype(ORDER, "5");
        toggle_mirror(ui);
        assert!(card_starts("5-fold: "));

        sheet.retype(ORDER, "8");
        toggle_mirror(ui);
        assert!(!sheet.card_shown());

        sheet.close();
        editor.set_symmetry_order_text("5".into());
        show(ui);
        keys(ui, "Tab");
        click(&order_field(ui));
        keys(ui, "Tab");
        pump(0);
        assert!(!sheet.card_shown());
        editor.set_symmetry_order_text("7".into());
        pump(0);
        assert!(!sheet.card_shown());
        assert_eq!(sheet.value(ORDER), "7");
    });
}

#[test]
fn closing_names_the_order_only_when_it_would_have_been_a_change() {
    on_ui_thread(|| {
        const ORDER: &str = "Symmetry Order";
        let sheet = Proposals::new("8");
        let ui = &sheet.ui;
        let editor = ui.global::<EditorModel>();
        let named = |case: &str, order: &str| {
            sheet.close();
            assert_eq!(
                sheet.dropped.take(),
                [(String::new(), order.to_owned())],
                "{case}"
            );
            editor.set_symmetry_order_text("8".into());
            editor.set_mirror(true);
            show(ui);
        };
        show(ui);
        named("nothing", "");
        sheet.other_order();
        sheet.retype(ORDER, "5");
        named("a typed order", "5");
        sheet.other_order();
        sheet.retype(ORDER, "8");
        named("the design's order typed", "");
        sheet.segment("6");
        named("a picked order", "6");
        toggle_mirror(ui);
        named("the mirror switched", "8");
        sheet.segment("6");
        sheet.press(AccessibleRole::Button, "Apply Symmetry", 0);
        named("an applied card", "");

        editor.set_symmetry_order_text("5".into());
        pump(0);
        editor.set_symmetry_order_text("7".into());
        pump(0);
        named("the design changed under the sheet", "");
    });
}
