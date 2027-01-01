//! The index chips of a step: in the step panel, as text where no chip stands and in the row's
//! tooltip.

use super::{row, table};
use crate::wrapping::wraps_at_words;
use pleochroma_cut_ui_units::{
    AccessibleRole, CuttingTableModel, CuttingTableUnit, ElementHandle, exists, find, on_ui_thread,
    pump, wheel,
};
use slint::ComponentHandle;

/// How many elements carry `label`.
fn count(ui: &CuttingTableUnit, label: &str) -> usize {
    ElementHandle::find_by_accessible_label(ui, label).count()
}

/// The chips `Index Chip <label>` that stand right of the panel's left edge.
fn panel_chips(ui: &CuttingTableUnit, panel: &ElementHandle, labels: &[String]) -> Vec<ElementHandle> {
    let left = panel.absolute_position().x;
    labels
        .iter()
        .flat_map(|label| {
            ElementHandle::find_by_accessible_label(ui, &format!("Index Chip {label}"))
                .filter(move |chip| chip.absolute_position().x >= left)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The values of `positions`, each counted once (to half a pixel).
fn distinct(positions: impl Iterator<Item = f32>) -> usize {
    let mut seen: Vec<f32> = Vec::new();
    for position in positions {
        if seen.iter().all(|other| (other - position).abs() > 0.5) {
            seen.push(position);
        }
    }
    seen.len()
}

#[test]
fn a_two_index_step_marks_both_indices() {
    on_ui_thread(|| {
        let ui = table(
            vec![row(0, "G1", 0, &["24", "72"], ""), row(1, "T", 0, &[], "")],
            1400,
        );
        let chips_of_the_first = |ui: &CuttingTableUnit| {
            assert_eq!(count(ui, "Index Chip 24"), 2);
            assert_eq!(count(ui, "Index Chip 72"), 2);
            assert_eq!(count(ui, "Index Chip 24-72"), 0);
            assert_eq!(count(ui, "Index Chip -"), 0);
        };

        ui.set_cursor(0);
        pump(0);
        chips_of_the_first(&ui);
        let drawn = find(&ui, AccessibleRole::Image, "Index Wheel");
        assert_eq!(
            drawn.accessible_description().as_deref(),
            Some("96-tooth index wheel, 2 indices marked")
        );
        let size = drawn.size();
        assert!((size.width - 200.0).abs() < 0.5 && (size.height - 200.0).abs() < 0.5);
        assert!(exists(&ui, "Step 1: facet G1, angle 42.00, index 24-72"));

        ui.set_cursor(1);
        pump(0);
        assert!(!exists(&ui, "Index Wheel"));
        assert!(exists(&ui, "Index List: -"));
        assert!(exists(&ui, "Selected Step Index List: -"));

        ui.set_cursor(0);
        pleochroma_cut_ui_units::resize!(ui, 1400.0, 660.0);
        pump(0);
        chips_of_the_first(&ui);
        assert!(exists(&ui, "Index Wheel"));
    });
}

#[test]
fn the_step_panel_shows_every_chip_whole() {
    on_ui_thread(|| {
        let numbers: Vec<String> = (1..=40).map(|n| n.to_string()).collect();
        let many: Vec<&str> = numbers.iter().map(String::as_str).collect();
        let ui = table(
            vec![
                row(0, "G1", 0, &many, ""),
                row(1, "G2", 0, &["1", "2", "3"], ""),
            ],
            1400,
        );
        ui.set_cursor(0);
        pump(0);
        let panel = find(&ui, AccessibleRole::Groupbox, "Selected Step");
        let chips = panel_chips(&ui, &panel, &numbers);
        assert_eq!(chips.len(), 40);
        let centres = chips
            .iter()
            .map(|chip| chip.size().width.mul_add(0.5, chip.absolute_position().x));
        assert_eq!(distinct(centres), 6);
        assert_eq!(distinct(chips.iter().map(|chip| chip.absolute_position().y)), 7);
        let left = panel.absolute_position().x;
        let right = left + panel.size().width;
        for chip in &chips {
            let at = chip.absolute_position().x;
            assert!(at >= left && at + chip.size().width <= right);
        }
        let whole: Vec<&str> = numbers.iter().map(String::as_str).collect();
        assert!(!exists(&ui, &format!("Selected Step Index List: {}", whole.join("-"))));
        assert!(exists(&ui, "Index Wheel"));

        pleochroma_cut_ui_units::resize!(ui, 1400.0, 480.0);
        pump(0);
        assert!(exists(&ui, "Index Wheel"));
        let before = panel_chips(&ui, &panel, &numbers)[0].absolute_position().y;
        for _ in 0..3 {
            wheel(&panel, -120.0);
            pump(500);
        }
        let after = panel_chips(&ui, &panel, &numbers)[0].absolute_position().y;
        assert!(after < before, "{after} {before}");
        let copy = find(&ui, AccessibleRole::Button, "Copy Step");
        let top = panel.absolute_position().y;
        let at = copy.absolute_position().y;
        assert!(at >= top && at + copy.size().height <= top + panel.size().height);

        ui.set_cursor(1);
        pump(0);
        let three = panel_chips(&ui, &panel, &numbers[..3]);
        assert_eq!(three.len(), 3);
        assert_eq!(distinct(three.iter().map(|chip| chip.absolute_position().y)), 1);
    });
}

#[test]
fn a_step_without_a_chip_shows_its_text() {
    on_ui_thread(|| {
        let long = "x".repeat(60);
        let ui = table(
            vec![
                row(0, "G1", 0, &[long.as_str()], ""),
                row(1, "T", 0, &[], ""),
            ],
            1400,
        );
        ui.global::<CuttingTableModel>()
            .on_chip_columns(|_, _, _| 0);

        ui.set_cursor(0);
        pump(0);
        let panel = find(&ui, AccessibleRole::Groupbox, "Selected Step");
        let text = find(
            &ui,
            AccessibleRole::Text,
            &format!("Selected Step Index List: {long}"),
        );
        assert!(text.size().width <= panel.size().width);
        // The test font breaks only at line breaks, so the wrapping is read from the source.
        assert!(wraps_at_words(
            "ui/components/cutting_table_parts.slint",
            "plain_text"
        ));
        assert!(panel_chips(&ui, &panel, std::slice::from_ref(&long)).is_empty());

        ui.set_cursor(1);
        pump(0);
        assert!(exists(&ui, "Selected Step Index List: -"));
    });
}

#[test]
fn a_long_row_holds_the_whole_list_in_its_tooltip() {
    on_ui_thread(|| {
        let numbers: Vec<String> = (901..=917).map(|n| n.to_string()).collect();
        let indices: Vec<&str> = numbers.iter().map(String::as_str).collect();
        let ui = table(vec![row(0, "G1", 0, &indices, "")], 900);
        assert!(exists(&ui, &format!("Index List: {}", indices.join("-"))));
        assert_eq!(count(&ui, "Index Chip 901"), 0);
        assert!(!exists(&ui, "Selected Step"));

        let page = include_str!("../../../../ui/components/cutting_table.slint");
        assert!(page.contains(r#"Tooltip { TooltipText { text: @markdown("\{row.index_val}"); } }"#));
    });
}
