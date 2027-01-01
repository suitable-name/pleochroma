//! Saved plans have different names: an import takes a free one and a rename to a taken one is
//! refused at its field.

use pleochroma_web::{ConfirmModel, harness::Browser};
use slint::ComponentHandle;

use super::{IMPORT, card_names, payload, plan_menu, planned, record_json, stored_names};
use crate::planner_setup::{export, finish, planner, press_control, save_as};

/// The same file imported twice gives two names, on the card and in the stored text.
#[test]
fn the_same_file_imported_twice_gives_two_names() {
    Browser::new().page(|page| {
        planned(page, &[("a.psdd", 1, 41.0)]);
        let _ = save_as(page, "Aqua");
        let text = export(page, "Aqua");
        for _ in 0..2 {
            page.pick_file("aqua.psrd", text.clone().into_bytes());
            page.click_control("Saved Plans");
            press_control(page, IMPORT);
            page.settle();
            if page.ui().global::<ConfirmModel>().get_open() {
                page.click("Replace");
            }
            finish(page);
        }
        assert_eq!(card_names(page), ["Aqua (3)", "Aqua (2)", "Aqua"]);
        assert!(planner(page).get_loaded_banner().contains("Aqua (3)"));
        assert_eq!(stored_names(page), ["Aqua", "Aqua (2)", "Aqua (3)"]);
        let heads: Vec<serde_json::Value> = page
            .storage()
            .records("plan_heads")
            .iter()
            .map(|(_, value)| record_json(value)["name"].clone())
            .collect();
        assert_eq!(heads, ["Aqua", "Aqua (2)", "Aqua (3)"]);
        assert_eq!(payload(page, "Aqua (3)").name, "Aqua (3)");
    });
}

/// A rename to a taken name writes nothing and stays at the field.
#[test]
fn a_rename_to_a_taken_name_leaves_both_plans_and_the_field() {
    Browser::new().page(|page| {
        planned(page, &[("a.psdd", 1, 41.0)]);
        let _ = save_as(page, "A");
        let _ = save_as(page, "B");
        let before = page.storage().records("rough_plans");
        page.click_control("Saved Plans");
        let rename = |from: &str, to: &str| {
            plan_menu(page, from);
            page.click("Rename");
            page.settle();
            page.press("Ctrl+A");
            page.type_text(to);
            page.press("Return");
            finish(page);
        };
        rename("B", "A");
        assert_eq!(page.storage().records("rough_plans"), before);
        assert!(page.has(
            "Another saved plan is called \"A\". Type another name, for example \"A (2)\"."
        ));
        assert_eq!(page.value_of("New Name of B"), "A");

        page.press("Ctrl+A");
        page.type_text("C");
        page.press("Return");
        finish(page);
        assert_eq!(stored_names(page), ["A", "C"]);

        let errors = planner(page).get_error_text();
        rename("C", "C");
        assert!(!page.has("New Name of C"));
        assert_eq!(planner(page).get_error_text(), errors);
    });
}
