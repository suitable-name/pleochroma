//! The controls of the Design sheet: the design text row, the printed-proportion chip and the
//! proposal field.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, CrownSectionUnit, ElementHandle, KeyboardHolder, KeyboardModel,
    PrintedChipUnit, ProposalFieldUnit, RetargetModel, SheetTextRowUnit, click, click_at, exists,
    find, focus_path, holds_focus, keyboard_is_held, keys, on_ui_thread, pump, type_text,
};
use slint::ComponentHandle;

use crate::drafts::{Drafts, answer_drafts};

const LENGTH_FIELD: &str = "Printed Length over Width";
const CHIP: &str = "Printed L/W";

fn value(element: &ElementHandle) -> String {
    element.accessible_value().unwrap_or_default().to_string()
}

/// The chip unit over a store whose accepted text becomes the saved one.
fn chip_unit(saved: &str, enabled: bool) -> (PrintedChipUnit, Drafts) {
    let ui = PrintedChipUnit::new().expect("the unit is built");
    let drafts = answer_drafts(&ui);
    let weak = ui.as_weak();
    drafts.on_saved("printed-lw", move |text| {
        if let Some(ui) = weak.upgrade() {
            ui.set_saved(text.into());
        }
    });
    ui.set_saved(saved.into());
    ui.set_chip_enabled(enabled);
    pump(0);
    (ui, drafts)
}

fn chip(ui: &PrintedChipUnit) -> ElementHandle {
    find(ui, AccessibleRole::Checkbox, CHIP)
}

fn length_field(ui: &PrintedChipUnit) -> ElementHandle {
    find(ui, AccessibleRole::TextInput, LENGTH_FIELD)
}

/// The field is there, holds the keyboard and the chip is on.
fn assert_open(ui: &PrintedChipUnit) {
    assert!(exists(ui, LENGTH_FIELD));
    assert!(
        focus_path(ui).iter().any(|name| name.contains("TypedField") || name.contains("edit")),
        "{:?}",
        focus_path(ui)
    );
    assert_eq!(chip(ui).accessible_checked(), Some(true));
}

fn assert_closed(ui: &PrintedChipUnit) {
    assert!(!exists(ui, LENGTH_FIELD));
    assert_eq!(chip(ui).accessible_checked(), Some(false));
    assert!(keyboard_is_held(ui));
}

#[test]
fn a_printed_chip_opens_with_the_keyboard_and_closes_again() {
    on_ui_thread(|| {
        let (ui, drafts) = chip_unit("", true);
        click(&chip(&ui));
        pump(0);
        assert_open(&ui);
        pump(600);
        click(&chip(&ui));
        pump(0);
        assert_closed(&ui);
        assert!(holds_focus(&ui, "PrintedChipUnit::chip"));

        chip(&ui).invoke_accessible_default_action();
        pump(0);
        assert_open(&ui);
        chip(&ui).invoke_accessible_default_action();
        pump(0);
        assert_closed(&ui);
        assert!(holds_focus(&ui, "PrintedChipUnit::chip"));
        assert!(drafts.staged.take().is_empty(), "nothing was typed");
    });
    on_ui_thread(|| {
        let (ui, _drafts) = chip_unit("", true);
        keys(&ui, "Tab");
        keys(&ui, "Space");
        pump(0);
        assert_open(&ui);
        keys(&ui, "Shift+Tab");
        pump(0);
        assert_closed(&ui);
    });
}

#[test]
fn a_chip_with_a_value_stays_on_and_its_press_leads_to_the_field() {
    on_ui_thread(|| {
        let (ui, _drafts) = chip_unit("1.05", true);
        keys(&ui, "Tab");
        keys(&ui, "Tab");
        keys(&ui, "Tab");
        pump(0);
        assert_eq!(value(&length_field(&ui)), "1.05");
        assert!(!holds_focus(&ui, "PrintedChipUnit::chip"));
        for _ in 0..2 {
            pump(600);
            click(&chip(&ui));
            pump(0);
            assert_open(&ui);
            assert_eq!(value(&length_field(&ui)), "1.05");
        }
    });
}

#[test]
fn a_blanked_field_stays_until_it_is_left() {
    on_ui_thread(|| {
        let (ui, drafts) = chip_unit("1.05", true);
        click(&length_field(&ui));
        keys(&ui, "Ctrl+A");
        keys(&ui, "Delete");
        pump(0);
        assert!(exists(&ui, LENGTH_FIELD));
        type_text(&ui, "0.7");
        assert!(exists(&ui, LENGTH_FIELD));
        keys(&ui, "Ctrl+A");
        keys(&ui, "Delete");
        pump(0);
        assert!(exists(&ui, LENGTH_FIELD));
        drafts.take_commits();
        keys(&ui, "Tab");
        pump(0);
        assert!(
            drafts
                .take_commits()
                .contains(&("printed-lw".to_owned(), false))
        );
        assert_eq!(ui.get_saved(), "");
        assert!(!exists(&ui, LENGTH_FIELD));
        assert_eq!(chip(&ui).accessible_checked(), Some(false));
    });
}

#[test]
fn a_greyed_chip_does_nothing() {
    on_ui_thread(|| {
        let (ui, _drafts) = chip_unit("", false);
        click(&chip(&ui));
        pump(0);
        assert!(!exists(&ui, LENGTH_FIELD));
        keys(&ui, "Tab");
        keys(&ui, "Space");
        pump(0);
        assert!(!holds_focus(&ui, "PrintedChipUnit::chip"));
        assert!(!exists(&ui, LENGTH_FIELD));
        assert_eq!(chip(&ui).accessible_enabled(), Some(false));
        chip(&ui).invoke_accessible_default_action();
        pump(0);
        assert!(!exists(&ui, LENGTH_FIELD));
    });
}

#[test]
fn a_blanked_figure_is_applied_when_the_chip_is_switched_off() {
    on_ui_thread(|| {
        let (ui, drafts) = chip_unit("1.05", true);
        click(&length_field(&ui));
        keys(&ui, "Ctrl+A");
        keys(&ui, "Delete");
        pump(600);
        drafts.take_commits();
        click(&chip(&ui));
        pump(0);
        assert!(
            drafts
                .take_commits()
                .contains(&("printed-lw".to_owned(), false))
        );
        assert_eq!(ui.get_saved(), "");
        assert!(!exists(&ui, LENGTH_FIELD));
        assert_eq!(chip(&ui).accessible_checked(), Some(false));
    });
}

/// The proposal unit, with what was proposed and what was typed.
fn proposal_unit() -> (ProposalFieldUnit, Calls<()>, Calls<()>) {
    let ui = ProposalFieldUnit::new().expect("the unit is built");
    let proposed = Calls::<()>::default();
    let sink = proposed.sink();
    ui.on_proposed(move || sink(()));
    let edited = Calls::<()>::default();
    let sink = edited.sink();
    ui.on_edited(move || sink(()));
    pump(0);
    (ui, proposed, edited)
}

fn teeth_field(ui: &ProposalFieldUnit) -> ElementHandle {
    find(ui, AccessibleRole::TextInput, "Custom Gear Teeth")
}

#[test]
fn a_proposal_starts_with_enter_or_its_button_and_never_by_leaving() {
    on_ui_thread(|| {
        let (ui, proposed, _edited) = proposal_unit();
        let button = || find(&ui, AccessibleRole::Button, "Change Gear...");

        for _ in 0..4 {
            keys(&ui, "Tab");
        }
        assert!(proposed.take().is_empty(), "Tab passes the field");

        keys(&ui, "Shift+Tab");
        click(&teeth_field(&ui));
        keys(&ui, "Ctrl+A");
        type_text(&ui, "90");
        click_at(&ui, 650.0, 100.0);
        keys(&ui, "Tab");
        pump(0);
        assert!(proposed.take().is_empty(), "leaving starts nothing");
        assert_eq!(ui.get_value(), "90");

        pump(600);
        click(&teeth_field(&ui));
        keys(&ui, "Return");
        assert_eq!(proposed.take().len(), 1);

        pump(600);
        click(&button());
        pump(0);
        assert_eq!(proposed.take().len(), 1);

        ui.set_field_enabled(false);
        pump(600);
        click(&button());
        button().invoke_accessible_default_action();
        pump(0);
        assert!(proposed.take().is_empty(), "a greyed button");
    });
}

#[test]
fn a_proposal_tells_each_keystroke_but_no_change_of_the_model() {
    on_ui_thread(|| {
        let (ui, _proposed, edited) = proposal_unit();
        click(&teeth_field(&ui));
        type_text(&ui, "12");
        pump(0);
        assert_eq!(edited.take().len(), 2);
        ui.set_value("8".into());
        pump(0);
        assert_eq!(edited.take(), [] as [(); 0]);
    });
}

/// The crown section with the fraction rule on; the handler of the field reads a plain number.
fn crown_unit() -> (CrownSectionUnit, Calls<()>) {
    let ui = CrownSectionUnit::new().expect("the unit is built");
    let confirmed = Calls::<()>::default();
    let sink = confirmed.sink();
    ui.on_confirmed(move || sink(()));
    ui.global::<KeyboardModel>()
        .on_holder(|| KeyboardHolder::Line);
    let weak = ui.as_weak();
    ui.global::<RetargetModel>().on_crown_percent_edited(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let model = ui.global::<RetargetModel>();
        match model.get_crown_percent_text().parse::<f32>() {
            Ok(percent) => {
                model.set_crown_fraction(percent / 100.0);
                model.set_crown_percent_error("".into());
            }
            Err(_) => model.set_crown_percent_error("no".into()),
        }
    });
    ui.global::<RetargetModel>()
        .set_crown_follows_pavilion(false);
    pump(0);
    (ui, confirmed)
}

fn crown_field(ui: &CrownSectionUnit) -> ElementHandle {
    find(ui, AccessibleRole::TextInput, "Crown Fraction in Percent")
}

fn crown_slider(ui: &CrownSectionUnit) -> ElementHandle {
    find(
        ui,
        AccessibleRole::Slider,
        "Crown Fraction of the Pavilion Shift",
    )
}

#[test]
fn the_percent_field_follows_the_slider_after_typing() {
    on_ui_thread(|| {
        const RED: &str = "no The fraction stays at 60 % until this is corrected.";
        let (ui, confirmed) = crown_unit();
        let model = ui.global::<RetargetModel>();
        let fraction = |wanted: f32| (model.get_crown_fraction() - wanted).abs() < 1e-4;

        click(&crown_field(&ui));
        keys(&ui, "Ctrl+A");
        type_text(&ui, "40");
        assert!(fraction(0.4), "{}", model.get_crown_fraction());

        for _ in 0..4 {
            crown_slider(&ui).invoke_accessible_increment_action();
        }
        pump(0);
        assert!(fraction(0.6), "{}", model.get_crown_fraction());
        assert_eq!(value(&crown_field(&ui)), "60");

        pump(600);
        click(&crown_field(&ui));
        keys(&ui, "Return");
        pump(50);
        assert!(fraction(0.6), "{}", model.get_crown_fraction());
        assert!(confirmed.take().is_empty(), "Enter only ends the typing");

        keys(&ui, "Ctrl+A");
        type_text(&ui, "ab");
        pump(0);
        assert!(exists(&ui, RED));
        assert!(fraction(0.6), "{}", model.get_crown_fraction());

        crown_slider(&ui).invoke_accessible_increment_action();
        pump(0);
        assert_eq!(value(&crown_field(&ui)), "65");
        assert!(!exists(&ui, RED));
    });
}

#[test]
fn a_disabled_percent_field_takes_nothing() {
    on_ui_thread(|| {
        let (ui, _confirmed) = crown_unit();
        let model = ui.global::<RetargetModel>();
        let enabled = || {
            pump(0);
            [
                crown_field(&ui).accessible_enabled(),
                crown_slider(&ui).accessible_enabled(),
            ]
        };
        assert_eq!(enabled(), [Some(true); 2]);
        model.set_is_busy(true);
        assert_eq!(enabled(), [Some(false); 2], "busy");
        model.set_is_busy(false);
        model.set_scale_crown_by_ratio(true);
        assert_eq!(enabled(), [Some(false); 2], "ratio");
        model.set_scale_crown_by_ratio(false);
        model.set_crown_follows_pavilion(true);
        assert_eq!(enabled(), [Some(false); 2], "follows");
        model.set_crown_follows_pavilion(false);
        assert_eq!(enabled(), [Some(true); 2]);
    });
}

#[test]
fn a_text_row_shows_its_problem_only_while_there_is_one() {
    on_ui_thread(|| {
        const REASON: &str = "One is not one.";
        let ui = SheetTextRowUnit::new().expect("the unit is built");
        let drafts = answer_drafts(&ui);
        let one = || find(&ui, AccessibleRole::TextInput, "One Line");
        let many = || find(&ui, AccessibleRole::TextInput, "Many Lines");
        pump(0);
        assert!(exists(&ui, "where index 0 points"));
        assert!((one().size().width - 90.0).abs() < 0.5);
        assert!(many().size().width > 90.5);

        click(&one());
        type_text(&ui, "a");
        drafts.take_commits();
        keys(&ui, "Return");
        pump(0);
        assert_eq!(drafts.take_commits(), [("one".to_owned(), true)]);

        pump(600);
        click(&many());
        type_text(&ui, "a");
        keys(&ui, "Return");
        pump(0);
        assert_eq!(value(&many()), "a\n");
        drafts.take_commits();
        keys(&ui, "Tab");
        pump(0);
        assert!(
            drafts
                .take_commits()
                .contains(&("many".to_owned(), false))
        );

        drafts.refuse("one", REASON);
        pump(600);
        click(&one());
        type_text(&ui, "b");
        keys(&ui, "Return");
        pump(0);
        assert!(exists(&ui, REASON));
        keys(&ui, "Escape");
        pump(0);
        assert!(!exists(&ui, REASON));

        ui.set_row_enabled(false);
        pump(600);
        drop(drafts.staged.take());
        click(&one());
        type_text(&ui, "c");
        assert!(drafts.staged.take().is_empty(), "a greyed row takes no text");
    });
}
