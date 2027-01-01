//! A save under a taken name asks first, replaces one plan and only what was asked about.

use pleochroma_cut_core::rough_plan::saved::{
    format::checked_payload_with_name, naming::format_unix_date,
};
use pleochroma_web::harness::{
    Browser, Page,
    database::{Hold, Key, Value, seed},
};
use serde_json::json;
use slint::Model;

use super::{card_names, payload, record_json, show_stones};
use crate::planner_setup::{
    block, design, finish, import, open_planner, open_saved, planner, press_control, press_plan,
    save_as,
};

/// Plans two designs, one stone to a layout, on a rough with a known Crystal Axis.
fn planned_two_layouts(page: &Page) {
    import(page, "a.psdd", &design(1, 41.0, false));
    import(page, "b.psdd", &design(2, 43.0, false));
    open_planner(page);
    planner(page).set_max_stones(1);
    block(page, "20");
    planner(page).invoke_axis_make_set();
    finish(page);
    press_plan(page);
    finish(page);
}

/// Save All, `name` typed over what the name row holds, Return.
fn save_all_as(page: &Page, name: &str) {
    press_control(page, "Save All");
    page.settle();
    press_control(page, "Plan Name");
    page.press("Ctrl+A");
    page.type_text(name);
    page.press("Return");
    finish(page);
}

/// The question, when it is open.
fn question(page: &Page) -> Option<String> {
    let model = planner(page);
    model
        .get_confirm_overwrite_open()
        .then(|| model.get_confirm_overwrite_detail().to_string())
}

/// The stored record of plan `id`.
fn stored(page: &Page, id: i32) -> Value {
    let key = Key::Number(f64::from(id));
    page.storage()
        .records("rough_plans")
        .into_iter()
        .find(|(stored, _)| *stored == key)
        .map(|(_, value)| value)
        .expect("the plan is stored")
}

/// Puts a copy of plan `from`, as record and head, into the store as plan 9, the way another
/// tab would: called `name` and saved ten days later. Returns its creation time.
fn put_as_another_tab(page: &Page, from: i32, name: &str) -> i64 {
    let key = Key::Number(f64::from(from));
    let mut record = record_json(&stored(page, from));
    let mut head = page
        .storage()
        .records("plan_heads")
        .into_iter()
        .find(|(stored, _)| *stored == key)
        .map(|(_, value)| record_json(&value))
        .expect("the head");
    let created_at = record["created_at"].as_i64().expect("a time") + 864_000;
    let text = record["payload"].as_str().expect("a text");
    let text = checked_payload_with_name(text, name).expect("the text takes the name");
    record["payload"] = json!(text);
    for value in [&mut record, &mut head] {
        value["id"] = json!(9);
        value["name"] = json!(name);
        value["created_at"] = json!(created_at);
    }
    for (store, value) in [("rough_plans", record), ("plan_heads", head)] {
        seed(store, &Key::Number(9.0), Value::Text(value.to_string())).expect("seeded");
    }
    created_at
}

#[test]
fn a_save_under_a_taken_name_asks_and_replaces_one_plan() {
    Browser::new().page(|page| {
        planned_two_layouts(page);
        let layouts = planner(page).get_results().row_count();
        assert!(layouts >= 2, "{layouts}");
        let id = save_as(page, "Aqua");
        let first = format!(
            "A saved plan called \"Aqua\" already exists. Saving replaces it with these \
             {layouts} layouts."
        );
        let before = page.storage().records("rough_plans");

        save_all_as(page, "Aqua");
        assert_eq!(question(page), Some(first));
        page.press("Escape");
        page.settle();
        assert_eq!(question(page), None);
        assert!(planner(page).get_save_name_open());
        assert_eq!(page.storage().records("rough_plans"), before);
        // The name is selected, so typing replaces it.
        page.type_text("Other");
        page.press("Return");
        finish(page);
        assert_eq!(card_names(page), ["Other", "Aqua"]);
        assert_eq!(stored(page, id), before[0].1);

        open_saved(page, "Aqua");
        finish(page);
        planner(page).set_results_tab(0);
        show_stones(page);
        press_control(page, "Lock");
        page.settle();
        let other = page.storage().records("rough_plans")[1].clone();
        save_all_as(page, "Aqua");
        assert!(question(page).is_some());
        page.click("Replace");
        finish(page);
        let after = page.storage().records("rough_plans");
        assert_eq!(after.len(), 2);
        assert_eq!(after[1], other);
        assert!(payload(page, "Aqua").overrides.stones[&(0, 0)].locked);
        assert_eq!(card_names(page).len(), 2);

        planner(page).set_results_tab(0);
        page.settle();
        press_control(page, "Star Layout 1");
        planner(page).invoke_begin_save(true);
        page.settle();
        press_control(page, "Plan Name");
        page.press("Ctrl+A");
        page.type_text("Aqua");
        page.press("Return");
        finish(page);
        let left_out = planner(page).get_results().row_count() - 1;
        let sentence = if left_out == 1 {
            " The layout without a star is removed from it.".to_owned()
        } else {
            format!(" The {left_out} layouts without a star are removed from it.")
        };
        let asked = question(page).expect("the question");
        assert!(asked.ends_with(&sentence), "{asked}");
        page.click("Replace");
        finish(page);
        assert_eq!(payload(page, "Aqua").layouts.len(), 1);
    });
}

#[test]
fn a_plan_that_appears_before_the_answer_brings_the_question_anew() {
    Browser::new().page(|page| {
        planned_two_layouts(page);
        let id = save_as(page, "Aqua");
        save_all_as(page, "Aqua");
        assert!(question(page).is_some());
        let created_at = put_as_another_tab(page, id, "Aqua");
        let before = page.storage().records("rough_plans");

        page.click("Replace");
        finish(page);
        assert_eq!(page.storage().records("rough_plans"), before);
        let asked = question(page).expect("the question comes anew");
        assert!(
            asked.starts_with("2 saved plans are called \"Aqua\"."),
            "{asked}"
        );
        assert!(asked.contains(&format_unix_date(created_at)), "{asked}");

        page.click("Replace");
        finish(page);
        assert_eq!(stored(page, id), before[0].1);
        assert_ne!(stored(page, 9), before[1].1);
        assert_eq!(page.storage().records("rough_plans").len(), 2);
    });

    Browser::new().page(|page| {
        planned_two_layouts(page);
        let id = save_as(page, "Other");
        press_control(page, "Save All");
        page.settle();
        press_control(page, "Plan Name");
        page.press("Ctrl+A");
        page.type_text("Aqua");
        page.storage().hold(Hold::Everything);
        page.press("Return");
        page.settle();
        let _ = put_as_another_tab(page, id, "Aqua");
        page.storage().release_all();
        finish(page);
        let asked = question(page).expect("the name is taken by now");
        assert!(asked.starts_with("A saved plan called \"Aqua\""), "{asked}");
        assert_eq!(page.storage().records("rough_plans").len(), 2);
    });
}
