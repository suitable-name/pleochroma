//! The place of every name an offered web step marks: the file that draws the control, under
//! the surface it belongs to. A new name, a name no step marks any more, a name placed twice
//! and a control whose label left its file all fail here; `surfaces` and `menu` read the
//! controls on the running page.

mod screens;
mod window;

use std::collections::BTreeMap;

/// Names whose label is longer than the name or put together at run time:
/// `(name, the whole string literal its file holds)`.
const BUILT_LABELS: &[(&str, &str)] = &[
    ("Command Palette...", "Command Palette... (Ctrl+K)"),
    ("Cutting Mode...", "Cutting Mode... (Alt+C)"),
    ("Open...", "Open... (Ctrl+O)"),
    ("Save .asc", "Save .asc (Ctrl+Shift+S)"),
    ("Save Design (.psdd)", "Save Design (.psdd) (Ctrl+S)"),
    ("Facet Names", "Facet Names (comma-separated)"),
    (
        "Girdle Facet Preset",
        "Girdle Facet Preset (90\u{b0}, Scale = 1)",
    ),
    (
        "Vary Anchored Tiers",
        "Vary Anchored Tiers (Keeps Each Facet's Girdle Edge)",
    ),
    ("Dispersion", "Dispersion (Fire \u{394}nF-C):"),
    ("Load Preset Template", "Load Preset Template:"),
    ("Per-Axis Curves", "Per-Axis Curves:"),
    (
        "Save 1 Starred...",
        "Save {keep_count} Starred...",
    ),
    (
        "Save 2 Starred...",
        "Save {keep_count} Starred...",
    ),
    ("Show Play-of-Color", "Play-of-Color"),
    ("Show Schiller", "Schiller"),
    ("Jobs: 1 waiting", "Jobs: {waiting} waiting"),
    ("Keyboard Shortcuts", "Keyboard Shortcuts (?)"),
];

/// Words that more than one file draws: the place of each step's use is decided in
/// [`DECIDED`], not by the tables.
const SHARED: &[&str] = &[
    "Angle",
    "Apply",
    "Baseline",
    "Block",
    "Close",
    "Crystal Axis",
    "Custom",
    "Cylinder",
    "Deep Solve",
    "Delete",
    "Diameter",
    "Done",
    "Front",
    "Keep",
    "Material",
    "Off",
    "Open",
    "Redo",
    "Reset",
    "Save",
    "Save as Variant...",
    "Set",
    "Set as Baseline",
    "Tilt",
    "Top",
    "Undo",
    "Watermelon",
    "Yellow",
];

const COMMANDS: &str = "apps/pleochroma-web/ui/editor/tier_table_commands.slint";
const TIER_FORM: &str = "apps/pleochroma-web/ui/editor/inspector_tier.slint";
const TOOLBAR: &str = "apps/pleochroma-web/ui/editor/tier_table_toolbar.slint";
const MATERIAL_EDITOR: &str = "apps/pleochroma-web/ui/editor/material_editor.slint";
const PATTERN: &str = "apps/pleochroma-web/ui/editor/color_pattern.slint";
const PREFERENCES: &str = "apps/pleochroma-web/ui/components/preferences_dialog.slint";
const SOLID: &str = "apps/pleochroma-web/ui/components/solid_toolbar.slint";
const STONE_TAB: &str = "apps/pleochroma-web/ui/editor/stone_tab.slint";
const AXIS_CARD: &str = "apps/pleochroma-web/ui/editor/stone_axis_card.slint";
const COLOR_TILES: &str = "apps/pleochroma-web/ui/editor/stone_color_tiles.slint";
const PATH_CARD: &str = "apps/pleochroma-web/ui/editor/path_card.slint";
const VARIANT_PAGES: &str = "apps/pleochroma-web/ui/editor/variant_pages.slint";
const PREFORM: &str = "apps/pleochroma-web/ui/editor/inspector_preform.slint";
const ROUGH_CARD: &str = "apps/pleochroma-web/ui/planner/rough_card.slint";
const PLANNER_AXIS: &str = "apps/pleochroma-web/ui/planner/axis_card.slint";
const FIT_VIEW: &str = "apps/pleochroma-web/ui/planner/fit_view.slint";
const COLOR_EDITOR: &str = "apps/pleochroma-web/ui/components/lch_editor.slint";
const VARIANT_CARDS: &str = "apps/pleochroma-web/ui/editor/variants_section.slint";
const RETARGET: &str = "apps/pleochroma-web/ui/editor/retarget_dialog.slint";
const SWEEP: &str = "apps/pleochroma-web/ui/editor/sweep_dialog.slint";

/// `(shared name, lesson or "" for every other, step or "" for all of the lesson, file)`.
const DECIDED: &[(&str, &str, &str, &str)] = &[
    ("Angle", "", "", TIER_FORM),
    // The lesson means the angle cell of a row of the tier table.
    (
        "Angle",
        "solving-trials",
        "",
        "apps/pleochroma-web/ui/editor/tier_table_angle_cell.slint",
    ),
    ("Apply", "", "", PATH_CARD),
    (
        "Apply",
        "solving-raw-text",
        "",
        "apps/pleochroma-web/ui/editor/raw_text_dialog.slint",
    ),
    ("Apply", "optimizing-retarget-shift", "", RETARGET),
    ("Apply", "optimizing-retarget-optimize", "", RETARGET),
    ("Baseline", "", "", COMMANDS),
    (
        "Baseline",
        "solving-raw-text",
        "Edit the instructions as text",
        "apps/pleochroma-web/ui/editor/raw_text_dialog.slint",
    ),
    ("Block", "", "", ROUGH_CARD),
    ("Block", "solving-preform", "", PREFORM),
    (
        "Close",
        "",
        "",
        "apps/pleochroma-web/ui/editor/baseline_compare.slint",
    ),
    (
        "Close",
        "app-help-viewer",
        "",
        "apps/pleochroma-web/ui/components/user_guide_dialog.slint",
    ),
    ("Close", "optimizing-sweep", "", SWEEP),
    ("Close", "optimizing-sweep-two-tiers", "", SWEEP),
    ("Crystal Axis", "", "", SOLID),
    ("Crystal Axis", "materials-silk-sapphire", "", STONE_TAB),
    (
        "Crystal Axis",
        "materials-best-blue-tanzanite",
        "",
        STONE_TAB,
    ),
    (
        "Crystal Axis",
        "planning-override-orientation",
        "",
        "apps/pleochroma-web/ui/planner/rough_planner_left.slint",
    ),
    ("Custom", "", "", COLOR_TILES),
    ("Cylinder", "", "", ROUGH_CARD),
    ("Cylinder", "solving-preform", "", PREFORM),
    (
        "Deep Solve",
        "",
        "",
        "apps/pleochroma-web/ui/editor/optimize_tab.slint",
    ),
    // The lesson means the command palette's row.
    (
        "Deep Solve",
        "app-command-palette",
        "",
        "crates/pleochroma-web-core/src/palette/table.rs",
    ),
    ("Delete", "", "", TOOLBAR),
    ("Delete", "viewing-custom-material", "", MATERIAL_EDITOR),
    ("Delete", "solving-variants", "", VARIANT_CARDS),
    ("Diameter", "", "", ROUGH_CARD),
    ("Done", "", "", PATTERN),
    ("Done", "prefs-high-contrast", "", PREFERENCES),
    ("Done", "prefs-interface-scale", "", PREFERENCES),
    ("Done", "prefs-larger-handles", "", PREFERENCES),
    ("Done", "materials-scratch-direction", "", PREFERENCES),
    ("Done", "planning-override-orientation", "", PLANNER_AXIS),
    ("Front", "", "", SOLID),
    ("Front", "library-planner-model-rough", "", FIT_VIEW),
    (
        "Keep",
        "",
        "",
        "apps/pleochroma-web/ui/components/manipulate_hint.slint",
    ),
    ("Material", "", "", STONE_TAB),
    ("Material", "planning-override-orientation", "", ROUGH_CARD),
    ("Off", "", "", COMMANDS),
    ("Open", "", "", VARIANT_CARDS),
    (
        "Open",
        "library-planner-saved-plans",
        "",
        "apps/pleochroma-web/ui/planner/saved_list.slint",
    ),
    ("Redo", "", "", COMMANDS),
    (
        "Redo",
        "library-planner-model-rough",
        "",
        "apps/pleochroma-web/ui/planner/rough_planner_header.slint",
    ),
    ("Reset", "", "", SOLID),
    ("Reset", "library-planner-model-rough", "", FIT_VIEW),
    ("Save", "", "", MATERIAL_EDITOR),
    ("Save", "solving-variants", "", VARIANT_PAGES),
    ("Save", "materials-color-variants", "", COLOR_EDITOR),
    (
        "Save",
        "library-planner-saved-plans",
        "",
        "apps/pleochroma-web/ui/planner/save_name_row.slint",
    ),
    ("Save as Variant...", "", "", VARIANT_CARDS),
    (
        "Save as Variant...",
        "materials-color-variants",
        "",
        COLOR_EDITOR,
    ),
    ("Set", "", "", TIER_FORM),
    ("Set as Baseline", "", "", COMMANDS),
    (
        "Set as Baseline",
        "solving-trials",
        "",
        "apps/pleochroma-web/ui/editor/trials_view.slint",
    ),
    ("Set", "materials-silk-sapphire", "", AXIS_CARD),
    ("Set", "materials-best-blue-tanzanite", "", AXIS_CARD),
    ("Set", "planning-override-orientation", "", PLANNER_AXIS),
    ("Tilt", "", "", AXIS_CARD),
    ("Tilt", "planning-override-orientation", "", PLANNER_AXIS),
    ("Top", "", "", SOLID),
    ("Top", "library-planner-model-rough", "", FIT_VIEW),
    ("Undo", "", "", COMMANDS),
    (
        "Undo",
        "library-planner-model-rough",
        "",
        "apps/pleochroma-web/ui/planner/rough_planner_header.slint",
    ),
    (
        "Watermelon",
        "",
        "",
        "crates/pleochroma-editor/src/color_pattern/gallery.rs",
    ),
    (
        "Watermelon",
        "materials-zone-colors-from-variants",
        "",
        "apps/pleochroma-web/ui/editor/stone_pattern_card.slint",
    ),
    ("Yellow", "", "", COLOR_TILES),
];

/// The entry of [`DECIDED`] that places `name` in that step: the step's own, else the
/// lesson's, else the general one.
fn decision(name: &str, lesson: &str, step: &str) -> Option<usize> {
    [(lesson, step), (lesson, ""), ("", "")]
        .iter()
        .find_map(|&(of, title)| {
            DECIDED
                .iter()
                .position(|&(word, l, s, _)| (word, l, s) == (name, of, title))
        })
}

/// The file that draws the control `name` means in step `step` of `lesson`: a shared word's
/// decision, else the file the tables list. `None` for a name with no place.
pub(super) fn file_of(name: &str, lesson: &str, step: &str) -> Option<&'static str> {
    if SHARED.contains(&name) {
        return decision(name, lesson, step).map(|at| DECIDED[at].3);
    }
    placed()
        .find(|&(placed, _)| placed == name)
        .map(|(_, file)| file)
}

/// Fails when a step uses a shared word that no entry places, when an entry places no
/// step's word, and when an entry decides a word that is not listed as shared.
#[test]
fn every_shared_word_is_placed_for_each_step_that_uses_it() {
    let mut used = vec![false; DECIDED.len()];
    let mut undecided = Vec::new();
    for guide in super::offered() {
        for step in &guide.steps {
            for name in super::named(step) {
                if !SHARED.contains(&name) {
                    continue;
                }
                match decision(name, &guide.id, &step.title) {
                    Some(at) => used[at] = true,
                    None => undecided.push(format!("{} / {:?}: [[{name}]]", guide.id, step.title)),
                }
            }
        }
    }
    let unused: Vec<&(&str, &str, &str, &str)> = DECIDED
        .iter()
        .zip(used)
        .filter(|&(entry, used)| !used || !SHARED.contains(&entry.0))
        .map(|(entry, _)| entry)
        .collect();
    assert!(
        undecided.is_empty() && unused.is_empty(),
        "shared words with no place:\n{}\nentries no step needs: {unused:?}",
        undecided.join("\n")
    );
}

/// Every `(name, file)` of the two tables.
pub(super) fn placed() -> impl Iterator<Item = (&'static str, &'static str)> {
    window::PLACES
        .iter()
        .chain(screens::PLACES)
        .flat_map(|&(file, names)| names.iter().map(move |&name| (name, file)))
}

/// `text` with the `\u{XXXX}` escapes of its string literals replaced by their characters.
fn unescaped(text: &str) -> String {
    let mut parts = text.split("\\u{");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let decoded = part.split_once('}').and_then(|(code, rest)| {
            let code = u32::from_str_radix(code, 16).ok()?;
            Some((char::from_u32(code)?, rest))
        });
        if let Some((character, rest)) = decoded {
            out.push(character);
            out.push_str(rest);
        } else {
            out.push_str("\\u{");
            out.push_str(part);
        }
    }
    out
}

/// Whether `file` still holds the label of `name`.
fn draws(file: &str, name: &str) -> bool {
    let path = format!("{}/../../{file}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    let label = BUILT_LABELS
        .iter()
        .find(|&&(built, _)| built == name)
        .map_or(name, |&(_, label)| label);
    unescaped(&text).contains(&format!("\"{label}\""))
}

/// Fails when an offered step marks a name that has no place, when a place is listed
/// for a name no step marks, and when a listed file no longer draws the name.
#[test]
fn every_name_of_an_offered_step_has_its_place() {
    let guides = super::offered();
    let names = super::offered_names(&guides);
    let mut places = BTreeMap::new();
    for (name, file) in placed() {
        assert!(
            places.insert(name, file).is_none(),
            "{name:?} is placed twice"
        );
    }
    assert!(!names.is_empty(), "no offered step marks a name");
    let unmapped: Vec<String> = names
        .iter()
        .filter(|(name, _)| !places.contains_key(*name))
        .map(|(name, (lesson, step))| format!("{lesson} / {step:?}: [[{name}]]"))
        .collect();
    let stale: Vec<&str> = places
        .keys()
        .copied()
        .filter(|name| !names.contains_key(name))
        .collect();
    assert!(
        unmapped.is_empty() && stale.is_empty(),
        "names with no place:\n{}\nplaces of names no step marks: {stale:?}",
        unmapped.join("\n")
    );
    let gone: Vec<String> = places
        .iter()
        .filter(|&(name, file)| !draws(file, name))
        .map(|(name, file)| format!("[[{name}]] is no longer in {file}"))
        .collect();
    assert!(gone.is_empty(), "{}", gone.join("\n"));
}
