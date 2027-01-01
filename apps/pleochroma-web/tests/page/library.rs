//! The design library's filter lists: each one's first entry names it, as the lesson says,
//! and narrows the list on its own.

use pleochroma_cut_core::{
    design::{ConstraintTier, Design},
    native::{DesignExtras, DesignMetadata, design_to_string},
    templates::TEMPLATES,
};
use pleochroma_web::{
    GuideModel, LibraryModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, Model};

/// The text of a design file with its library facts: a round girdle and a pavilion on a
/// `gear`-tooth wheel.
fn listed(title: &str, shape: &str, gear: i32, tag: &str) -> String {
    let spec = &TEMPLATES[0];
    let fresh = spec.fresh_spec(spec.default_material_selection());
    let empty = Design::try_fresh_from_spec(fresh).expect("the template's schedule is valid");
    let tier = |name: &str, angle_deg: f64, step: usize, mast: f64| ConstraintTier {
        angle_deg,
        name: name.to_owned(),
        indices: (0..gear).step_by(step).map(f64::from).collect(),
        constraint: pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference(mast),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let tiers = vec![
        tier("G1", 90.0, 4, 1.0),
        tier("P1", -41.0, 8, 0.65),
        tier("C1", 34.5, 8, 0.6),
    ];
    let mut design = Design::new(empty.preform, empty.meta, tiers);
    design.material = empty.material;
    design.meta.gear_teeth = gear;
    let metadata = DesignMetadata {
        title: title.to_owned(),
        shape: shape.to_owned(),
        tags: vec![tag.to_owned()],
        ..DesignMetadata::default()
    };
    let extras = DesignExtras {
        metadata: Some(&metadata),
        ..DesignExtras::default()
    };
    design_to_string(&design, None, &extras).expect("the design saves")
}

/// Opens the library and imports three designs through Import Designs.
pub fn fill_library(page: &Page) {
    page.click_id("LibraryButton::press");
    page.wait_ms(500);
    for (file, text) in [
        ("first.psdd", listed("First", "Oval", 96, "red")),
        ("second.psdd", listed("Second", "Pear", 64, "blue")),
        ("third.psdd", listed("Third", "Oval", 96, "blue")),
    ] {
        page.pick_file(file, text.into_bytes());
        page.click("Import Designs...");
        page.wait_ms(1000);
    }
    assert_eq!(titles(page), ["First", "Second", "Third"]);
}

/// The titles listed, sorted.
fn titles(page: &Page) -> Vec<String> {
    let mut titles: Vec<String> = page
        .ui()
        .global::<LibraryModel>()
        .get_rows()
        .iter()
        .map(|row| row.title.to_string())
        .collect();
    titles.sort();
    titles
}

/// Moves the list labelled `label` by `entries` with its open list's arrow keys.
fn choose(page: &Page, label: &str, entries: i32) {
    page.click(label);
    let key = if entries > 0 { "Down" } else { "Up" };
    for _ in 0..entries.unsigned_abs() {
        page.press(key);
    }
    page.press("Return");
}

fn shown(page: &Page) -> [String; 3] {
    ["Shape", "Gear", "Tag"].map(|label| page.value_of(label))
}

/// Fails when a filter list shows another list's first entry (gear and tag captions
/// swapped), when a list filters something else than its caption says, or when putting one
/// back clears another.
#[test]
fn each_filter_list_is_named_by_its_own_first_entry() {
    Browser::new().page(|page| {
        fill_library(page);
        assert_eq!(shown(page), ["All Shapes", "All Gears", "All Tags"]);

        for (label, entries, value, kept) in [
            ("Shape", 1, "Oval", vec!["First", "Third"]),
            ("Gear", 1, "64", vec!["Second"]),
            ("Tag", 2, "red", vec!["First"]),
        ] {
            choose(page, label, entries);
            assert_eq!(page.value_of(label), value);
            assert_eq!(titles(page), kept, "{label}");
            choose(page, label, -entries);
            assert_eq!(shown(page), ["All Shapes", "All Gears", "All Tags"]);
            assert_eq!(titles(page), ["First", "Second", "Third"], "{label}");
        }

        choose(page, "Shape", 1);
        choose(page, "Gear", 2);
        choose(page, "Tag", 2);
        assert_eq!(titles(page), ["First"]);
        choose(page, "Tag", -2);
        assert_eq!(shown(page), ["Oval", "96", "All Tags"]);
        assert_eq!(titles(page), ["First", "Third"]);
    });
}

/// Fails when a design can be chosen and opened only with the mouse.
#[test]
fn a_design_of_the_library_is_opened_without_a_mouse() {
    Browser::new().page(|page| {
        page.press("Alt+L");
        page.wait_ms(500);
        for (file, text) in [
            ("first.psdd", listed("First", "Oval", 96, "red")),
            ("second.psdd", listed("Second", "Pear", 64, "blue")),
        ] {
            page.pick_file(file, text.into_bytes());
            page.click("Import Designs...");
            page.wait_ms(1000);
        }
        let second = page
            .ui()
            .global::<LibraryModel>()
            .get_rows()
            .row_data(1)
            .expect("two designs are listed");
        let gear = if second.title == "First" { 96 } else { 64 };

        for _ in 0..40 {
            page.press("Tab");
            if page.focused_label().as_deref() == Some("Designs") {
                break;
            }
        }
        assert_eq!(page.focused_label().as_deref(), Some("Designs"));
        page.press("Down");
        page.wait_ms(300);
        page.press("Down");
        page.wait_ms(300);
        page.press("Return");
        page.wait_ms(1000);
        page.workers().finish_solves();

        assert!(!page.ui().global::<LibraryModel>().get_open());
        let app = page.app();
        let open = app.design.as_ref().expect("a design is open");
        assert_eq!(open.session.design.meta.gear_teeth, gear);
    });
}

/// Fails when the lesson's last step names other captions than the lists show.
#[test]
fn the_filter_lesson_names_the_captions_on_screen() {
    Browser::new().page(|page| {
        fill_library(page);
        let captions = shown(page);
        page.ui()
            .global::<GuideModel>()
            .invoke_start_guide("library-filters".into());
        page.settle();
        let steps = page.ui().global::<GuideModel>().get_steps();
        let last = steps.row_data(3).expect("the lesson has four steps");
        let [shape, gear, tag] = captions;
        let named = format!("the drop-downs read {shape}, {gear} and {tag}");
        assert!(
            last.check.contains(&named),
            "{:?} lacks {named:?}",
            last.check
        );
    });
}
