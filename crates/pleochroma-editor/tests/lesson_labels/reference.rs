//! Editor-owned caption contract, reviewed against the controls and model
//! tables named beside the entries. A new caption needs independent review
//! for each applicable interface. Neither authoring a lesson nor changing
//! application text can extend this inventory. It cannot verify the running UI.

mod approved;
mod desktop;
mod shared;
mod web;

pub use approved::approved;

// Desktop visibility comes from the control's own gate. Some controls
// sharing a caption have an additional context check in the audit.
pub const ADVANCED_ONLY: &[&str] = &[
    // editor_tier_table/tier_row_actions and tier_table_toolbar
    "Complete Orbit",
    "Adopt",
    "Pin",
    "Detach",
    // tier_table_toolbar gates the Adopt All menu item and the ladder
    // form (advanced && generate_steps_open). The preview_batch_dialog
    // button also reads Generate and is available in Simple.
    "Adopt All",
    "Steps / Mirror",
    "Generate",
    // editor_inspector/tier_facets_section. The Solid view also has a
    // Surface Finish toggle available without opening the tier form.
    "Rotate",
    "Rotate Up",
    "Rotate Down",
    "Cheater Offset",
    "Cheater Offset (deg)",
    "Surface Finish",
    // editor_inspector/preform_tab
    "Specific Gravity Override",
    "Specific Gravity Used",
    "Eff. RI",
    "SG",
    "Girdle offset",
    // editor_design_settings
    "Index offset",
    "Index offset (teeth)",
    "Proportions",
    // parameters_panel/lighting_tab gates the Viewer card and the Spin
    // pose row with shows_advanced(). Tilt and Turn also name axis controls.
    "Viewer",
    "Surface Glare",
    "Head Shadow",
    "Spin",
    // parameters_panel/stone_tab gates both the RI menu item and its field.
    "RI Override",
    "Preview As...",
    // editor_inspector/history_tab and optimize_tab. The Paths run card
    // also has a Steps field available in Simple.
    "Trials",
    "Variants",
    "Tune",
    // editor_inspector/optimize_tab gates the open angle ranges table
    // (advanced && ranges_open) and the entire Run settings card.
    "MIN",
    "MAX",
    "Reset Ranges",
    "Budget",
    "Candidates",
    // material_editor/axis_curves and dispersion_coefficients
    "Per-Axis Curves",
    "Curves",
    "Coefficients",
];

/// Browser visibility metadata shared with the web preference contract.
/// These lists do not grant approval to a caption.
pub const WEB_ADVANCED_ONLY: &[&str] = pleochroma_editor::guide::WEB_ADVANCED_ONLY;
pub const PARKED_FILES: &[(&str, &str)] = pleochroma_editor::guide::PARKED_FILES;

/// Reviewed examples of model-backed browser captions, with their binding
/// locations for future reviews. The inventory is maintained separately.
pub const RUST_DRAWN: &[(&str, &str, &str)] = &[
    // src/editor/sweep/push.rs sets `SweepModel.use-label` from the shared `use_label`, the
    // Use button's label naming the picked angle to two decimals.
    (
        "Use 42.00\u{b0}",
        "apps/pleochroma-web/src/editor/sweep/push.rs",
        "set_use_label",
    ),
    // src/planner/results.rs draws the footer's Save button text from `save_label`: it counts
    // the starred layouts ("Save 1 Starred...", "Save 2 Starred...") and reads "Save All..." when
    // none is starred.
    (
        "Save {} Starred...",
        "apps/pleochroma-web/src/planner/results.rs",
        "fn save_label",
    ),
    (
        "Save All...",
        "apps/pleochroma-web/src/planner/results.rs",
        "fn save_label",
    ),
    // design_color.rs lists the COLOR tiles through `color_entries_for_design`, whose rows
    // carry the material's built-in variant labels, such as Sapphire's Yellow.
    (
        "Yellow",
        "crates/pleochroma-web-core/src/design_color.rs",
        "color_entries_for_design",
    ),
    // design_color.rs takes the Custom editor's direction chips from `axis_rows`, the shared
    // labels "Along the Axis", "Across the Axis" and the Greek letters.
    (
        "Along the Axis",
        "crates/pleochroma-web-core/src/design_color.rs",
        "axis_rows",
    ),
    // src/editor/stone/structure.rs fills the Stone tab's Play-of-Color (Schiller) card from
    // the editor's `structure_card` rules: the title (`title_for`) and the switch's text
    // `"Show " + title` in `ui/editor/stone_structure_card.slint` are "Play-of-Color" or
    // "Schiller", and the pattern pills list the shared `PATTERN_LABELS`.
    (
        "Play-of-Color",
        "apps/pleochroma-web/ui/editor/stone_structure_card.slint",
        "\"Show \" + StructureCardModel.title",
    ),
    (
        "Schiller",
        "apps/pleochroma-web/ui/editor/stone_structure_card.slint",
        "\"Show \" + StructureCardModel.title",
    ),
    (
        "Show Play-of-Color",
        "apps/pleochroma-web/ui/editor/stone_structure_card.slint",
        "\"Show \" + StructureCardModel.title",
    ),
    (
        "Show Schiller",
        "apps/pleochroma-web/ui/editor/stone_structure_card.slint",
        "\"Show \" + StructureCardModel.title",
    ),
    (
        "Pinfire",
        "apps/pleochroma-web/src/editor/stone/structure.rs",
        "PATTERN_LABELS",
    ),
    (
        "Harlequin",
        "apps/pleochroma-web/src/editor/stone/structure.rs",
        "PATTERN_LABELS",
    ),
    (
        "Broad Flash",
        "apps/pleochroma-web/src/editor/stone/structure.rs",
        "PATTERN_LABELS",
    ),
];

/// The planner save footer uses a nonzero, unpadded decimal count.
/// The zero-star case is a different command, "Save All...".
fn starred_count(name: &str) -> bool {
    name.strip_prefix("Save ")
        .and_then(|tail| tail.strip_suffix(" Starred..."))
        .is_some_and(|count| {
            !count.starts_with('0')
                && !count.is_empty()
                && count.bytes().all(|byte| byte.is_ascii_digit())
        })
}

/// Match only reviewed names. A mark may omit the units of certain parked
/// controls. Keep the corresponding visibility check effective in that case.
pub fn is_drawn(names: &[&str], name: &str) -> bool {
    if names.contains(&name) {
        return true;
    }
    let full = match name {
        "Index offset" => "Index offset (teeth)",
        "Girdle Y-Offset" => {
            "Girdle Y-Offset (mm; positive moves the girdle plane toward the crown)"
        }
        "Vary Anchored Tiers (Keeps Each Facet's Girdle Edge)" => "Vary Anchored Tiers",
        _ if starred_count(name) => "Save {} Starred...",
        _ => return false,
    };
    names.contains(&full)
}
