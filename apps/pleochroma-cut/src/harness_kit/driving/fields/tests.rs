use super::{
    AccessibleRole, FieldIdentity, WindowView, field_value, open_popup_roots,
    pick_and_put_back, scope_trees, top_menu_scope, touch_scoped_fields, touch_value,
};
use pleochroma_cut_ui_units::{FieldOwnerProbeRow, FieldOwnerProbeUnit, click, on_ui_thread, pump};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{cell::RefCell, rc::Rc};
use uiprobe::view::Control;

fn row(owner: &str, number: i32, has_field: bool) -> FieldOwnerProbeRow {
    FieldOwnerProbeRow { owner: owner.into(), number, has_field }
}

fn mounted_field(view: &WindowView, owner: &str) -> Option<Control> {
    let group = view.by_label(owner).into_iter().next()?;
    group.query_descendants()
        .match_accessible_role(AccessibleRole::Spinbox)
        .match_accessible_label("Repeated Number")
        .find_first().and_then(Control::from_handle)
}

fn identity(ui: &FieldOwnerProbeUnit, owner: &str) -> FieldIdentity {
    let view = WindowView::of("FieldOwnerProbeUnit", ui);
    let control = mounted_field(&view, owner).expect("the named owner has a visible field");
    let trees = scope_trees(ui.window(), &view).expect("the fixture is mounted");
    FieldIdentity::new(&trees, &control).expect("the exact field is identifiable")
}

fn read(ui: &FieldOwnerProbeUnit, field: &FieldIdentity) -> Result<String, String> {
    let view = WindowView::of("FieldOwnerProbeUnit", ui);
    field_value(&field.resolve(ui.window(), &view)?)
}

fn fixture() -> (FieldOwnerProbeUnit, Rc<VecModel<FieldOwnerProbeRow>>) {
    let ui = FieldOwnerProbeUnit::new().expect("the fixture is built");
    let rows = Rc::new(VecModel::from(vec![row("First", 12, true), row("Second", 37, true)]));
    ui.set_rows(ModelRc::from(Rc::clone(&rows)));
    ui.show().expect("the fixture opens");
    pump(0);
    (ui, rows)
}

#[test]
fn the_clipped_field_keeps_its_identity_while_its_value_changes() {
    on_ui_thread(|| {
        let (ui, _) = fixture();
        let first = identity(&ui, "First");
        let second = identity(&ui, "Second");
        ui.set_shown_height(71.0);
        pump(0);
        let view = WindowView::of("FieldOwnerProbeUnit", &ui);
        assert!(mounted_field(&view, "Second").is_none());
        assert_eq!(read(&ui, &second).as_deref(), Ok("37"));

        let live = second.resolve(ui.window(), &view).expect("the clipped field is revealed");
        live.set_accessible_value("52");
        assert_eq!(read(&ui, &second).as_deref(), Ok("52"));
        touch_value(AccessibleRole::Spinbox, &|| second.resolve(ui.window(), &view))
            .expect("the second row's real spin box steps and restores");
        assert_eq!(read(&ui, &second).as_deref(), Ok("52"));
        assert_eq!(read(&ui, &first).as_deref(), Ok("12"));
        ui.hide().expect("the fixture closes");
    });
}

#[test]
fn a_reused_native_field_follows_the_original_named_owner_after_reordering() {
    on_ui_thread(|| {
        let (ui, rows) = fixture();
        let first = identity(&ui, "First");
        let second = identity(&ui, "Second");
        let original_item = first.live.borrow().clone();
        rows.set_row_data(0, row("Second", 57, true));
        rows.set_row_data(1, row("First", 23, true));
        pump(0);
        assert!(original_item.upgrade().is_some(), "the repeater reused its native field");
        assert_eq!(read(&ui, &first).as_deref(), Ok("23"));
        assert_eq!(read(&ui, &second).as_deref(), Ok("57"));
        assert!(*first.live.borrow() != original_item, "the original row moved to a different item");
        ui.hide().expect("the fixture closes");
    });
}

#[test]
fn a_missing_field_cannot_use_another_or_an_ambiguous_named_owner() {
    on_ui_thread(|| {
        let (ui, rows) = fixture();
        let first = identity(&ui, "First");
        rows.set_row_data(0, row("First", 12, false));
        pump(0);
        assert!(read(&ui, &first).is_err(), "the second row cannot substitute");
        rows.set_row_data(0, row("First", 24, true));
        pump(0);
        assert_eq!(read(&ui, &first).as_deref(), Ok("24"));
        rows.set_row_data(1, row("First", 57, true));
        pump(0);
        let why = read(&ui, &first).expect_err("two owners with the same name must be refused");
        assert!(why.contains("more than one field has this site and owner"), "{why}");
        ui.hide().expect("the fixture closes");
    });
}

#[test]
fn a_clipped_combo_reopens_and_restores_the_choice_after_its_dependent_control_remounts() {
    on_ui_thread(|| {
        let ui = FieldOwnerProbeUnit::new().expect("the fixture is built");
        let choices = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&choices);
        ui.on_choice_changed(move |label, index| seen.borrow_mut().push((label.to_string(), index)));
        ui.set_show_combos(true);
        ui.show().expect("the fixture opens");
        pump(0);

        let view = WindowView::of("FieldOwnerProbeUnit", &ui);
        let controlling = combo(&ui, &view, "Controlling Choice");
        let dependent = combo(&ui, &view, "Dependent Choice");
        let original_dependent = dependent.live.borrow().clone();
        ui.set_shown_height(71.0);
        pump(0);
        let view = WindowView::of("FieldOwnerProbeUnit", &ui);
        assert!(view.by_label("Controlling Choice").is_empty(), "the controlling combo is clipped");
        assert!(!view.by_label("Leading Choice").is_empty(), "another combo remains in view");

        pick_and_put_back(&view, ui.window(), &controlling, &|| controlling.resolve(ui.window(), &view))
            .expect("click, Escape, and both arrow steps work on the clipped combo");
        assert!(original_dependent.upgrade().is_none(), "the dependent combo really unmounted");
        pick_and_put_back(&view, ui.window(), &dependent, &|| dependent.resolve(ui.window(), &view))
            .expect("the recreated dependent combo can open, close, change, and restore");
        assert!(
            *dependent.live.borrow() != original_dependent,
            "the dependent field rebound to its recreated item"
        );

        assert_eq!(
            choices.borrow().as_slice(),
            [
                (String::from("controlling"), 1), (String::from("controlling"), 0),
                (String::from("dependent"), 1), (String::from("dependent"), 0),
            ],
        );
        assert_eq!(read(&ui, &controlling).as_deref(), Ok("Also show detail"));
        assert_eq!(read(&ui, &dependent).as_deref(), Ok("Detail One"));
        assert_eq!(ui.get_leading_choice(), 0);
        assert!(open_popup_roots(ui.window()).is_empty());
        ui.hide().expect("the fixture closes");
    });
}

#[test]
fn a_form_replacing_combo_runs_after_the_fields_it_can_unmount() {
    on_ui_thread(|| {
        let ui = FieldOwnerProbeUnit::new().expect("the fixture is built");
        let choices = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&choices);
        ui.on_choice_changed(move |label, index| seen.borrow_mut().push((label.to_string(), index)));
        ui.set_show_combos(true);
        ui.set_keep_detail_hidden_after_pick(true);
        ui.show().expect("the fixture opens");
        pump(0);

        let view = WindowView::of("FieldOwnerProbeUnit", &ui);
        let controller = combo(&ui, &view, "Controlling Choice");
        assert_eq!(
            view.controls().into_iter()
                .filter(|control| control.label == "Controlling Choice" || control.label == "Dependent Choice")
                .map(|control| control.label)
                .collect::<Vec<_>>(),
            ["Controlling Choice", "Dependent Choice"],
            "the initial walk reaches the form-replacing combo before its dependent",
        );
        let (touched, problems) = touch_scoped_fields(
            &view,
            ui.window(),
            &|| Some(WindowView::of("FieldOwnerProbeUnit", &ui)),
            &|control| control.label == "Controlling Choice" || control.label == "Dependent Choice",
            Some(&controller.key),
        );
        assert_eq!(touched, 2, "{problems:?}");
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(
            choices.borrow().as_slice(),
            [
                (String::from("dependent"), 1), (String::from("dependent"), 0),
                (String::from("controlling"), 1), (String::from("controlling"), 0),
            ],
        );
        assert_eq!(ui.get_controlling_choice(), 0, "the selector came back");
        assert!(view.by_label("Dependent Choice").is_empty(), "the original field stayed unmounted");
        ui.hide().expect("the fixture closes");
    });
}

#[test]
fn the_top_native_menu_owns_its_fields_and_actions_even_with_matching_labels_behind_it() {
    on_ui_thread(|| {
        let ui = FieldOwnerProbeUnit::new().expect("the fixture is built");
        let changes = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&changes);
        ui.on_menu_value_changed(move |owner, value| seen.borrow_mut().push((owner.to_string(), value)));
        let actions = Rc::new(RefCell::new(Vec::new()));
        let acted = Rc::clone(&actions);
        ui.on_menu_action(move |owner| acted.borrow_mut().push(owner.to_string()));
        ui.set_show_menu_probe(true);
        ui.show().expect("the fixture opens");
        pump(0);

        let whole = WindowView::of("FieldOwnerProbeUnit", &ui);
        let menu = || top_menu_scope(&whole, ui.window(), "Field Menu");
        let missing = menu().err().expect("the background's same title cannot satisfy the menu scope");
        assert_eq!(missing, "expected native menu \"Field Menu\", but no popup is mounted");

        let number = |control: &Control| control.label == "Repeated Number";
        changes.borrow_mut().clear();
        let (touched, problems) = touch_scoped_fields(
            &whole, ui.window(), &|| Some(whole.clone()), &number, None,
        );
        assert_eq!((touched, problems), (1, Vec::<String>::new()));
        assert_eq!(changes.borrow().as_slice(), [("background".to_owned(), 13), ("background".to_owned(), 12)]);

        click(&whole.find_role(AccessibleRole::Button, "Open Field Menu").expect("the opener is mounted"));
        assert_eq!(whole.by_label("Repeated Number").len(), 2);
        assert_eq!(whole.by_label("Repeated Action").len(), 2);
        let opened = menu().expect("the top native popup owns Field Menu");
        assert_eq!(opened.by_label("Repeated Number").len(), 1);
        assert_eq!(opened.by_label("Repeated Action").len(), 1);

        changes.borrow_mut().clear();
        let (touched, problems) = touch_scoped_fields(
            &whole, ui.window(), &|| menu().ok(), &number, None,
        );
        assert_eq!((touched, problems), (1, Vec::<String>::new()));
        assert_eq!(changes.borrow().as_slice(), [("popup".to_owned(), 38), ("popup".to_owned(), 37)]);

        opened.find_role(AccessibleRole::Button, "Repeated Action")
            .expect("the owned action is mounted").invoke_accessible_default_action();
        pump(0);
        assert_eq!(actions.borrow().as_slice(), ["popup"]);
        opened.find_role(AccessibleRole::Button, "Open Other Menu")
            .expect("the first popup can open another menu").invoke_accessible_default_action();
        pump(0);
        let wrong = menu().err().expect("the other popup cannot stand in for Field Menu");
        assert_eq!(wrong, "the top mounted popup does not own native menu \"Field Menu\"");
        let other = top_menu_scope(&whole, ui.window(), "Other Menu")
            .expect("the real top menu still resolves");
        assert!(other.has("Other Action") && !other.has("Repeated Action"));
        ui.hide().expect("the fixture closes");
    });
}

fn combo(ui: &FieldOwnerProbeUnit, view: &WindowView, label: &str) -> FieldIdentity {
    let control = view.by_label(label).into_iter()
        .filter_map(Control::from_handle)
        .find(|control| control.role == AccessibleRole::Combobox)
        .expect("the named combo is visible before clipping");
    let trees = scope_trees(ui.window(), view).expect("the fixture is mounted");
    FieldIdentity::new(&trees, &control).expect("the exact combo is identifiable")
}
