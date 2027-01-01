//! Text facts of the Design Paths run card. The Slint and Rust files are read without their
//! comments: the help text and the spin box bounds are one model limit.

use pleochroma_cut_test_support::{
    app_source::{parts_text, source},
    markdown::Page,
};
use pleochroma_rules::{SlintTree, SourceText};
use std::path::Path;

const GALLERY: &str = "ui/components/paths_gallery.slint";
const PATHS_WINDOW: &str = "ui/paths_window.slint";
const SECONDARY_WINDOWS: &str = "src/harness_kit/secondary.rs";
const PATHS_VIEW: &str = "ui/components/editor_inspector/paths_view.slint";
const PATHS_MODEL: &str = "ui/models/paths.slint";
const PATHS_MANUAL: &str = "docs/manual/31-design-paths.md";
const OPTIMIZE_TAB: &str = "ui/components/editor_inspector/optimize_tab.slint";
const OPTION_ROW: &str = "ui/components/editor_inspector/option_row.slint";

/// The app's file at `path` with its comments blank.
fn code(path: &str) -> String {
    source(path).code_and_strings()
}

/// The value bound to `name` in the component or global `component` of a Slint file.
fn bound(path: &str, text: &str, component: &str, name: &str) -> String {
    let source = SourceText::new(path, text).expect("a Slint file");
    let tree = SlintTree::new(&source);
    let id = tree
        .blocks()
        .iter()
        .position(|block| block.component.as_deref() == Some(component))
        .unwrap_or_else(|| panic!("{path} has no {component}"));
    tree.bindings(id)
        .into_iter()
        .find(|binding| binding.name == name)
        .unwrap_or_else(|| panic!("{path}: {component} binds no {name}"))
        .value
}

/// A sum of names: no number with a unit, and no digit but the factor 2.
fn assert_computed(value: &str, what: &str) {
    let typed = value
        .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'))
        .filter(|word| word.starts_with(|ch: char| ch.is_ascii_digit()))
        .find(|&word| word != "2");
    assert_eq!(typed, None, "{what} is typed by hand: {value}");
}

fn assert_layout_sums(path: &str, text: &str) {
    for name in ["chrome", "split-min"] {
        let value = bound(path, text, "PathsMetrics", name);
        assert_computed(&value, &format!("{path}: {name}"));
    }
    for literal in ["32px", "372px", "1116px"] {
        assert!(!text.contains(literal), "{path} still holds {literal}");
    }
}

/// The pixels of a plain length of `PathsMetrics` in the desktop gallery.
fn metric(name: &str) -> u32 {
    let value = bound("paths_gallery.slint", &code(GALLERY), "PathsMetrics", name);
    value
        .strip_suffix("px")
        .and_then(|number| number.parse().ok())
        .unwrap_or_else(|| panic!("{name} is not a length: {value}"))
}

/// The gallery's layout numbers are written once and summed, in both apps; the harness's
/// minimum of the Paths window is that sum.
#[test]
fn the_layout_numbers_are_sums() {
    assert_layout_sums("paths_gallery.slint", &code(GALLERY));
    let window = code(PATHS_WINDOW);
    let min_width = bound("paths_window.slint", &window, "PathsWindow", "min-width");
    assert_computed(&min_width, "the window's min-width");
    assert!(!window.contains("372"));

    let narrowest = metric("card-min") + 2 * metric("frame-padding") + metric("scroll-bar");
    assert_eq!(narrowest, 378);
    assert!(
        code(SECONDARY_WINDOWS)
            .contains(&format!("SecondaryWindow::Paths => ({narrowest}, 480)"))
    );

    let browser = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../pleochroma-web/ui/editor/paths_model.slint");
    match std::fs::read_to_string(&browser) {
        Ok(text) => assert_layout_sums("paths_model.slint", &text),
        Err(error) => pleochroma_cut_test_support::skip::report(
            "the_layout_numbers_are_sums",
            &format!("the browser's numbers are not there ({error})"),
        ),
    }
}

/// The number after `property <int> <name>:` in the model.
fn model_limit(name: &str) -> u32 {
    let model = code(PATHS_MODEL);
    let key = format!("out property <int> {name}: ");
    let at = model.find(&key).expect("the limit is in the model") + key.len();
    let digits: String = model[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().expect("a number")
}

/// Doc fact: the manual's sentence about "Paths to Show" names the
/// model's own limits and does not call the maximum a ceiling.
#[test]
fn the_manual_names_the_paths_to_show_limits_of_the_model() {
    let (low, high) = (model_limit("max_paths_min"), model_limit("max_paths_max"));
    let manual = Page::open(PATHS_MANUAL);
    assert!(
        manual.flat().contains(&format!("allows {low} to {high}")),
        "the manual states the {low} to {high} the control accepts"
    );
    assert!(manual.flat().contains("is an upper limit, not a target"));
    assert!(!manual.flat().contains("is a ceiling, not a target"));
}

/// Both panels use the one shared option row, with the focus ring, the
/// controlled mode and the shrinkable label; the folded-section heading has a focus ring too.
#[test]
fn both_panels_use_the_one_shared_option_row_and_fold_head_shows_focus() {
    let option_row = code(OPTION_ROW);
    assert!(option_row.contains("export component OptionRow"));
    assert!(option_row.contains("in property <bool> controlled"));
    assert!(option_row.contains("min-width: 0px;"));
    assert!(option_row.contains("option_focus.has-focus"));
    for panel in [code(PATHS_VIEW), parts_text(OPTIMIZE_TAB)] {
        assert!(panel.contains("import { OptionRow } from \"option_row.slint\";"));
        assert!(!panel.contains("component OptionRow"), "no private copy");
    }
    let view = code(PATHS_VIEW);
    let fold_head = view
        .split("component FoldHead")
        .nth(1)
        .expect("FoldHead is in paths_view");
    assert!(fold_head.contains("press.held"));
}

/// With every card dismissed the gallery section of the inspector is gone,
/// so the inspector itself offers "Show dismissed" for exactly that case.
#[test]
fn the_inspector_offers_the_way_back_when_every_card_is_dismissed() {
    let view = code(PATHS_VIEW);
    let at = view
        .find("if PathsModel.has_result && PathsModel.cards.length == 0 && PathsModel.dismissed_count > 0:")
        .expect("the inspector has a restore route for an empty gallery");
    let route = &view[at..];
    let route = &route[..route.find("breadcrumb").unwrap_or(route.len())];
    assert!(route.contains("PathsModel.show_dismissed();"));
    assert!(route.contains("Show dismissed ("));
}

/// The limits the model offers to the spin box and the help text are
/// the limits the engine and the form clamp to: the Slint literals were a copy of two Rust
/// constants with nothing tying them.
#[test]
fn the_models_paths_to_show_limits_are_the_engines() {
    assert_eq!(
        model_limit("max_paths_min"),
        pleochroma_editor::explore_view::form::MIN_PATHS_TO_SHOW,
        "the spin box's lowest value is the form's lowest"
    );
    assert_eq!(
        usize::try_from(model_limit("max_paths_max")).expect("small"),
        pleochroma_cut_core::explore::MAX_PATHS,
        "the spin box's highest value is the engine's highest"
    );
}

/// The "Paths to Show" spin box takes its bounds from the model and
/// the help text prints the same two numbers, so it can no longer call eight a ceiling while
/// the box accepts ten.
#[test]
fn paths_to_show_help_text_and_bounds_come_from_one_model_limit() {
    let view = code(PATHS_VIEW);
    assert!(view.contains("minimum: PathsModel.max_paths_min;"));
    assert!(view.contains("maximum: PathsModel.max_paths_max;"));
    assert!(view.contains("PathsModel.max_paths_min + \" to \" + PathsModel.max_paths_max"));
    assert!(!view.contains("Eight is a ceiling"));
}
