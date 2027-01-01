//! Pins the widths at which layouts change:
//!
//! - the Material Reference table folds its less important columns: the desktop page
//!   (`ui/components/material_reference/ref_table.slint`) and the web editor's page
//!   (`apps/pleochroma-web/ui/editor/material_reference_dialog.slint`) fold at the same 760 px, so a
//!   material looks the same in both;
//! - the Design place's row is wide or stacked by the Tiers width of the one side panel, whatever
//!   tab is open (`ui/components/app/window_state.slint`), and the library folds by the same
//!   budget;
//! - the picture's toolbar shows its poses in a menu under 1040 px and stacks its rows under
//!   600 px (`ui/components/solid_viewport/toolbar.slint`);
//! - the header takes two rows when one does not hold its two clusters, and always under a
//!   1160 px window (`ui/components/header.slint`).
//!
//! It reads the bindings of the `.slint` sources, so a width that only a comment holds is no pin.

use pleochroma_cut_test_support::app_source::{folded_tree, source};
use pleochroma_rules::{SourceText, flat};

/// The width, in logical pixels, both pages fold at.
const FOLD_WIDTH: u32 = 760;

/// The value a component of the file at `path` gives its own property `name`, white space folded.
fn binding(path: &str, name: &str) -> String {
    binding_in(&source(path), name)
}

/// The value of the one binding of `name` that a component of `source` makes itself. A binding
/// that hands the property on to a child is another binding.
///
/// # Panics
///
/// Panics with the path and the name when there is no such binding or more than one.
fn binding_in(source: &SourceText, name: &str) -> String {
    let tree = folded_tree(source);
    let mut values: Vec<String> = (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].component.is_some())
        .flat_map(|id| tree.bindings(id))
        .filter(|binding| binding.name == name)
        .map(|binding| binding.value)
        .collect();
    assert_eq!(
        values.len(),
        1,
        "{}: `{name}` stands {} times",
        source.path(),
        values.len()
    );
    values.remove(0)
}

fn sample(text: &str) -> SourceText {
    SourceText::new("sample.slint", text).unwrap_or_else(|| panic!("read sample"))
}

#[test]
fn a_width_in_a_comment_is_no_pin() {
    let text = "component A inherits Rectangle {\n\
                // property <bool> narrow: root.width < 1040px;\n\
                property <bool> narrow: root.width\n\
                < 900px;\n\
                Bar { narrow: root.narrow; }\n\
                }";
    assert_eq!(binding_in(&sample(text), "narrow"), "root.width < 900px");
}

#[test]
#[should_panic(expected = "sample.slint: `narrow` stands 0 times")]
fn a_missing_width_fails_by_name() {
    let text = "component A inherits Rectangle { Bar { narrow: root.narrow; } }";
    let _ = binding_in(&sample(text), "narrow");
}

#[test]
#[should_panic(expected = "sample.slint: `narrow` stands 2 times")]
fn a_width_that_stands_twice_fails_by_name() {
    let text = "component A { property <bool> narrow: true; }\n\
                component B { property <bool> narrow: false; }";
    let _ = binding_in(&sample(text), "narrow");
}

#[test]
fn the_desktop_table_folds_at_760_px() {
    assert_eq!(
        binding("ui/components/material_reference/ref_table.slint", "mid"),
        format!("root.width >= {FOLD_WIDTH}px")
    );
}

#[test]
fn the_design_row_is_wide_by_the_tiers_width_whatever_tab_is_open() {
    let path = "ui/components/app/window_state.slint";
    assert_eq!(
        binding(path, "edit-wide"),
        "root.window-width - 24px - root.library-column >= 380px + 600px + 6px + 24px + root.guide-column",
        "`edit_wide` must be counted for the Tiers width (picture 380 + panel 600 + handle 6 + padding 24 + guide column)"
    );
    let fold = binding(path, "library-wants-auto-collapse");
    assert!(
        fold.contains("root.window-width - 24px - 352px < 1010px + root.guide-column"),
        "the library folds when the window cannot hold it open (352 px) beside the 1010 px row and the guide column: {fold}"
    );
    // The panel's open tab and its fold state never reach the rule.
    assert!(
        !fold.contains("ParametersModel"),
        "the library's auto-fold rule must not read the side panel's state: {fold}"
    );
}

#[test]
fn the_picture_toolbar_folds_its_poses_under_1040_px_and_stacks_under_600_px() {
    let path = "ui/components/solid_viewport/toolbar.slint";
    assert_eq!(binding(path, "narrow"), "root.width < 1040px");
    assert_eq!(binding(path, "stacked"), "root.width < 600px");
}

#[test]
fn the_header_is_never_one_row_under_a_window_of_1160_px() {
    const PLAIN_ROW: u32 = 1136;
    const PADDING: u32 = 12;
    let header = flat(&source("ui/components/header.slint").code_and_strings());
    let app = source("ui/app.slint").code_and_strings();
    let mount = app
        .find("header_toolbar := HeaderToolbar {")
        .expect("app.slint mounts the header");
    let column = app[..mount]
        .rfind("VerticalLayout {")
        .expect("the header sits in a column");
    let end = mount
        + app[mount..]
            .find("search_focused")
            .expect("the mount handles the search focus");

    assert_eq!(PLAIN_ROW + 2 * PADDING, 1160);
    for wanted in [
        format!("property <length> plain_row_w: {PLAIN_ROW}px;"),
        "out property <length> one_row_w: max(root.plain_row_w,".to_owned(),
        "out property <bool> compact: root.width < root.one_row_w;".to_owned(),
    ] {
        assert!(header.contains(&flat(&wanted)), "header.slint: {wanted}");
    }
    assert!(app[column..mount].contains(&format!("padding: {PADDING}px;")));
    assert!(!app[mount..end].contains("compact"));
    assert!(!app.contains("1160px"));
}

#[test]
fn the_web_table_folds_at_760_px() {
    assert_eq!(
        binding(
            "../pleochroma-web/ui/editor/material_reference_dialog.slint",
            "narrow"
        ),
        format!("root.width < {FOLD_WIDTH}px")
    );
}
