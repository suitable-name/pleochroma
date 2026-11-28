//! Pins the widths at which layouts change:
//!
//! - the Material Reference table folds its less important columns: the desktop page
//!   (`ui/components/material_reference/ref_table.slint`) and the web editor's page
//!   (`apps/pleochroma-web/ui/editor/material_reference.slint`) fold at the same 760 px, so a
//!   material looks the same in both;
//! - the Design place's row is wide or stacked by the Tiers width of the one side panel, whatever
//!   tab is open (`ui/components/app/window_state.slint`), and the library folds by the same
//!   budget;
//! - the picture's toolbar shows its poses in a menu under 1040 px and stacks its rows under
//!   600 px (`ui/components/solid_viewport/toolbar.slint`).
//!
//! It only reads the `.slint` sources as text.

use std::{fs, path::Path};

/// The width, in logical pixels, both pages fold at.
const FOLD_WIDTH: u32 = 760;

/// The text of `relative` under the `apps/` folder.
fn read_app_file(relative: &str) -> String {
    let apps = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crate sits in apps/");
    let path = apps.join(relative);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

/// The pixel width in the first `property <bool> {name}: root.width {operator} <n>px` of `source`.
fn fold_width(source: &str, name: &str, operator: &str) -> Option<u32> {
    let head = format!("property <bool> {name}: root.width {operator} ");
    let start = source.find(&head)? + head.len();
    let digits: String = source[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    if !source[start + digits.len()..].starts_with("px") {
        return None;
    }
    digits.parse().ok()
}

#[test]
fn the_desktop_table_folds_at_760_px() {
    let source = read_app_file("pleochroma-cut/ui/components/material_reference/ref_table.slint");
    assert_eq!(
        fold_width(&source, "mid", ">="),
        Some(FOLD_WIDTH),
        "ref_table.slint: `mid` must be `root.width >= 760px`"
    );
}

/// `source` with every run of whitespace collapsed to one space.
fn squeezed(source: &str) -> String {
    source.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn the_design_row_is_wide_by_the_tiers_width_whatever_tab_is_open() {
    let source = squeezed(&read_app_file(
        "pleochroma-cut/ui/components/app/window_state.slint",
    ));
    assert!(
        source.contains(
            "out property <bool> edit_wide: root.window_width - 24px - root.library_column >= 380px + 600px + 6px + 24px + root.guide_column;"
        ),
        "window_state.slint: `edit_wide` must be counted for the Tiers width (picture 380 + panel 600 + handle 6 + padding 24 + guide column)"
    );
    assert!(
        source.contains("root.window_width - 24px - 352px < 1010px + root.guide_column;"),
        "window_state.slint: the library folds when the window cannot hold it open (352 px) beside the 1010 px row and the guide column"
    );
    // The panel's open tab and its fold state never reach the rule.
    let rule_start = source
        .find("property <bool> library_wants_auto_collapse")
        .expect("window_state.slint must keep `library_wants_auto_collapse`");
    let rule = &source[rule_start
        ..source[rule_start..]
            .find(';')
            .map_or(source.len(), |end| rule_start + end)];
    assert!(
        !rule.contains("ParametersModel"),
        "the library's auto-fold rule must not read the side panel's state: {rule}"
    );
}

#[test]
fn the_picture_toolbar_folds_its_poses_under_1040_px_and_stacks_under_600_px() {
    let source = read_app_file("pleochroma-cut/ui/components/solid_viewport/toolbar.slint");
    assert!(
        source.contains("property <bool> narrow: root.width < 1040px;"),
        "toolbar.slint: `narrow` must be `root.width < 1040px`"
    );
    assert!(
        source.contains("property <bool> stacked: root.width < 600px;"),
        "toolbar.slint: `stacked` must be `root.width < 600px`"
    );
}

#[test]
fn the_web_table_folds_at_760_px() {
    let source = read_app_file("pleochroma-web/ui/editor/material_reference.slint");
    assert_eq!(
        fold_width(&source, "narrow", "<"),
        Some(FOLD_WIDTH),
        "web material_reference.slint: `narrow` must be `root.width < 760px`"
    );
}
