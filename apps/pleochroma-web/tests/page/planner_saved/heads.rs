//! The heads of the saved plans: the list reads them and no plan text, plans stored by an older
//! version get one, and every writer keeps both stores in step.

use pleochroma_cut_core::rough_plan::saved::format::{
    PlanFacts, checked_payload_with_name, parse_and_validate_plan, plan_summary,
};
use pleochroma_web::{
    ConfirmModel,
    harness::{
        Browser, Page,
        database::{Fault, Hold, Key, Value, make_old, remove, seed},
    },
};
use serde_json::json;
use slint::{ComponentHandle, Model};

use super::{IMPORT, ask_delete, card_names, plan_menu, planned, record_json};
use crate::planner_setup::{export, finish, open_planner, planner, press_control, save_as};

const ONE_UNREADABLE: &str = "1 saved plan cannot be read. It is kept as it is.";
const TWO_UNREADABLE: &str = "2 saved plans cannot be read. They are kept as they are.";

/// The plan texts "Aqua" and "Pebble", exported by a page of their own.
fn two_plan_texts() -> (String, String) {
    Browser::new().page(|page| {
        planned(page, &[("a.psdd", 1, 41.0)]);
        let _ = save_as(page, "Aqua");
        let _ = save_as(page, "Pebble");
        (export(page, "Aqua"), export(page, "Pebble"))
    })
}

/// The database an older version left: "Aqua", the newer "Pebble" and `junk` records that
/// cannot be read.
fn old_database(aqua: &str, pebble: &str, junk: u32) {
    let record = |id: u32, name: &str, created_at: i64, payload: &str| {
        let text = json!({"id": id, "name": name, "created_at": created_at, "payload": payload});
        (
            "rough_plans",
            Key::Number(f64::from(id)),
            Value::Text(text.to_string()),
        )
    };
    let mut records = vec![
        record(1, "Aqua", 1_000, aqua),
        record(2, "Pebble", 2_000, pebble),
    ];
    for id in 3..3 + junk {
        records.push((
            "rough_plans",
            Key::Number(f64::from(id)),
            Value::Text("junk".to_owned()),
        ));
    }
    make_old(7, &records).expect("a version 7 database");
}

/// Shows the Saved Plans tab anew, so that the list is read again.
fn look_again(page: &Page) {
    planner(page).set_results_tab(0);
    page.settle();
    page.click_control("Saved Plans");
    finish(page);
}

/// The numbers of the stored heads.
fn head_keys(page: &Page) -> Vec<Key> {
    page.storage()
        .records("plan_heads")
        .into_iter()
        .map(|(key, _)| key)
        .collect()
}

#[test]
fn plans_of_an_older_version_get_their_heads_once() {
    let (aqua, pebble) = two_plan_texts();

    let (first, second) = (aqua.clone(), pebble.clone());
    let (older_text, newer_text) = (aqua.clone(), pebble.clone());
    let mut browser = Browser::new();
    browser.before_next_load(move || old_database(&first, &second, 1));
    browser.page(move |page| {
        let before = old_records(page);
        open_planner(page);
        page.click_control("Saved Plans");
        finish(page);
        assert_eq!(card_names(page), ["Pebble", "Aqua"]);
        let summaries: Vec<String> = planner(page)
            .get_saved_plans()
            .iter()
            .map(|row| row.summary.to_string())
            .collect();
        assert_eq!(
            summaries,
            [plan_summary(&newer_text), plan_summary(&older_text)]
        );
        assert_eq!(planner(page).get_error_text(), ONE_UNREADABLE);
        assert_eq!(head_keys(page), [Key::Number(1.0), Key::Number(2.0)]);
        assert_eq!(old_records(page), before);
        look_again(page);
        assert_eq!(card_names(page), ["Pebble", "Aqua"]);
    });

    let (first, second) = (aqua.clone(), pebble.clone());
    let mut browser = Browser::new();
    browser.before_next_load(move || old_database(&first, &second, 2));
    browser.page(|page| {
        page.storage().hold(Hold::Everything);
        open_planner(page);
        while page.storage().records("plan_heads").is_empty() {
            assert!(page.storage().release_one());
        }
        remove("rough_plans", &Key::Number(2.0)).expect("the record is removed");
        page.storage().release_all();
        finish(page);
        assert_eq!(card_names(page), ["Aqua"]);
        assert_eq!(head_keys(page), [Key::Number(1.0)]);
        assert_eq!(planner(page).get_error_text(), TWO_UNREADABLE);
    });

    let mut browser = Browser::new();
    browser.before_next_load(move || old_database(&aqua, &pebble, 1));
    browser.page(|page| {
        page.storage().fail_next(
            Fault::Commit("plan_heads".to_owned()),
            "QuotaExceededError",
        );
        open_planner(page);
        finish(page);
        assert_eq!(card_names(page), ["Pebble", "Aqua"]);
        assert_eq!(planner(page).get_error_text(), ONE_UNREADABLE);
        assert_eq!(head_keys(page), [Key::Number(2.0)]);
        look_again(page);
        assert_eq!(head_keys(page), [Key::Number(1.0), Key::Number(2.0)]);
    });
}

/// The stored plan records.
fn old_records(page: &Page) -> Vec<(Key, Value)> {
    page.storage().records("rough_plans")
}

#[test]
fn the_list_reads_no_plan_text() {
    Browser::new().page(|page| {
        planned(page, &[("a.psdd", 1, 41.0)]);
        let _ = save_as(page, "Aqua");
        let _ = save_as(page, "Pebble");
        let summary = plan_summary(&export(page, "Aqua"));
        seed(
            "rough_plans",
            &Key::Number(1.0),
            Value::Text("junk".to_owned()),
        )
        .expect("the record is spoiled");
        let aqua_is_listed = |step: &str| {
            let shown = planner(page)
                .get_saved_plans()
                .iter()
                .find(|row| row.name == "Aqua")
                .map(|row| row.summary.to_string());
            assert_eq!(shown.as_deref(), Some(summary.as_str()), "{step}");
            assert_eq!(planner(page).get_error_text(), "", "{step}");
        };
        look_again(page);
        aqua_is_listed("listed");

        plan_menu(page, "Pebble");
        page.click("Rename");
        page.settle();
        page.press("Ctrl+A");
        page.type_text("Opal");
        page.press("Return");
        finish(page);
        aqua_is_listed("renamed");

        ask_delete(page, "Opal");
        press_control(page, "Yes, Delete");
        finish(page);
        assert_eq!(card_names(page), ["Aqua"]);
        aqua_is_listed("deleted");
    });
}

/// Both stores hold the same numbers, and each head the name of its plan.
fn stores_agree(page: &Page, step: &str) {
    let names = |store: &str| -> Vec<(Key, String)> {
        page.storage()
            .records(store)
            .into_iter()
            .map(|(key, value)| {
                let name = record_json(&value)["name"].as_str().map(str::to_owned);
                (key, name.expect("a name"))
            })
            .collect()
    };
    assert_eq!(names("rough_plans"), names("plan_heads"), "{step}");
}

#[test]
fn a_plan_and_its_head_are_written_together() {
    Browser::new().page(|page| {
        planned(page, &[("a.psdd", 1, 41.0)]);
        let aqua = save_as(page, "Aqua");
        stores_agree(page, "saved");

        let pebble = checked_payload_with_name(&export(page, "Aqua"), "Pebble")
            .expect("the text takes the name");
        page.pick_file("pebble.psrd", pebble.into_bytes());
        page.click_control("Saved Plans");
        press_control(page, IMPORT);
        page.settle();
        if page.ui().global::<ConfirmModel>().get_open() {
            page.click("Replace");
        }
        finish(page);
        assert!(card_names(page).contains(&"Pebble".to_owned()));
        stores_agree(page, "imported");

        let rename = |from: &str, to: &str| {
            page.click_control("Saved Plans");
            plan_menu(page, from);
            page.click("Rename");
            page.settle();
            page.press("Ctrl+A");
            page.type_text(to);
            page.press("Return");
            finish(page);
        };
        rename("Aqua", "Opal");
        stores_agree(page, "renamed");

        ask_delete(page, "Pebble");
        press_control(page, "Yes, Delete");
        finish(page);
        assert_eq!(card_names(page), ["Opal"]);
        stores_agree(page, "deleted");

        let before = page.storage().records("rough_plans");
        planner(page).set_results_tab(0);
        page.settle();
        page.storage().fail_next(
            Fault::Commit("rough_plans".to_owned()),
            "QuotaExceededError",
        );
        press_control(page, "Save All");
        page.settle();
        press_control(page, "Plan Name");
        page.press("Ctrl+A");
        page.type_text("Ruby");
        page.press("Return");
        finish(page);
        assert_eq!(page.storage().records("rough_plans"), before);
        stores_agree(page, "failed save");
        assert_ne!(planner(page).get_error_text(), "");
        page.press("Escape");
        page.settle();

        let key = Key::Number(f64::from(aqua));
        remove("plan_heads", &key).expect("the head is removed");
        rename("Opal", "Onyx");
        stores_agree(page, "head made by the rename");
        let text = export(page, "Onyx");
        let created_at = parse_and_validate_plan(&text)
            .expect("an exported plan opens")
            .created_at;
        let head = page
            .storage()
            .records("plan_heads")
            .into_iter()
            .find(|(stored, _)| *stored == key)
            .map(|(_, value)| record_json(&value))
            .expect("the head");
        assert_eq!(head["name"], "Onyx");
        assert_eq!(head["created_at"], created_at);
        let facts = PlanFacts::of_text(&text).expect("a plan has facts");
        assert_eq!(
            head["facts"],
            serde_json::to_value(facts).expect("the facts serialize")
        );
    });
}
