//! The names drawn by dialogs, full-window screens and lists built in Rust.

/// `(file below the workspace, names it draws)`.
pub const PLACES: &[(&str, &[&str])] = &[
    // Angle Sweep dialog.
    (
        "apps/pleochroma-web/ui/editor/sweep_dialog.slint",
        &["Copy CSV", "Save CSV..."],
    ),
    (
        "apps/pleochroma-web/ui/editor/sweep_dialog/sweep_form.slint",
        &["Run Sweep"],
    ),
    (
        "apps/pleochroma-web/ui/editor/sweep_dialog/sweep_table.slint",
        &["Angle"],
    ),
    (
        "apps/pleochroma-web/ui/editor/sweep_dialog/sweep_two_tier.slint",
        &["Outline the Best Cells", "Two Tiers", "Use These Angles"],
    ),
    // Color Pattern window.
    (
        "apps/pleochroma-web/ui/editor/color_pattern.slint",
        &[
            "Cancel",
            "Done",
            "Redo",
            "Save to Material",
            "Start From...",
            "Undo",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/color_pattern/gallery.slint",
        &["Delete", "My Presets", "Save", "Start From"],
    ),
    (
        "apps/pleochroma-web/ui/components/render_settings_panel.slint",
        &["Path-Traced"],
    ),
    (
        "apps/pleochroma-web/ui/components/guide_panel.slint",
        &["Next"],
    ),
    (
        "apps/pleochroma-web/ui/editor/color_pattern/picker.slint",
        &["Hue", "Use Color"],
    ),
    (
        "apps/pleochroma-web/ui/editor/color_pattern/stage.slint",
        &["Tilt"],
    ),
    (
        "apps/pleochroma-web/ui/editor/color_pattern/zone_properties.slint",
        &["From variant"],
    ),
    (
        "crates/pleochroma-editor/src/color_pattern/form.rs",
        &["Across c", "Along c"],
    ),
    (
        "crates/pleochroma-editor/src/color_pattern/gallery.rs",
        &["Core and Rim", "Watermelon"],
    ),
    (
        "crates/pleochroma-cut-core/src/material/pattern/templates.rs",
        &["Core"],
    ),
    // Cutting Mode, Library, History.
    (
        "apps/pleochroma-web/ui/editor/cutting_mode.slint",
        &["Indices", "Mark Step Done", "Reset"],
    ),
    (
        "apps/pleochroma-web/ui/library/library_detail.slint",
        &["Open Design"],
    ),
    (
        "apps/pleochroma-web/ui/library/library_screen.slint",
        &["Concave Only", "Import Designs...", "Shape", "Tag"],
    ),
    (
        "apps/pleochroma-web/ui/editor/trials_view.slint",
        &["Restore", "Save as Variant..."],
    ),
    (
        "apps/pleochroma-web/ui/components/lch_editor.slint",
        &["Variant Name"],
    ),
    (
        "apps/pleochroma-web/ui/editor/variants_section.slint",
        &[
            "COMPARE TWO DESIGNS",
            "Compare Pictures",
            "Compare Text",
            "Note",
            "Open",
            "Rename",
        ],
    ),
    // Material Editor and Material Reference.
    (
        "apps/pleochroma-web/ui/editor/material_editor.slint",
        &[
            "Dispersion",
            "Gem Material Editor",
            "Keep",
            "Load Preset Template",
            "Material Name",
            "Pick...",
            "Save & Apply",
            "Yellow",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/material_editor/color_pattern_section.slint",
        &["Add Pattern...", "Edit Pattern..."],
    ),
    (
        "apps/pleochroma-web/ui/editor/material_editor/per_axis_curves.slint",
        &["Curve For", "Curves", "Per-Axis Curves"],
    ),
    (
        "apps/pleochroma-web/ui/editor/material_editor/rindex_curve.slint",
        &["Coefficients", "Copy From"],
    ),
    (
        "apps/pleochroma-web/ui/editor/material_reference_dialog.slint",
        &["Material"],
    ),
    (
        "crates/pleochroma-editor/src/material_editor/dispersion.rs",
        &["Cauchy", "Sellmeier, 3 Terms"],
    ),
    (
        "crates/pleochroma-editor/src/structure_card.rs",
        &["Broad Flash", "Pinfire", "Schiller", "Show Schiller"],
    ),
    // Rough Planner.
    (
        "apps/pleochroma-web/src/planner/results.rs",
        &["Save 1 Starred...", "Save 2 Starred..."],
    ),
    (
        "apps/pleochroma-web/ui/planner/axis_card.slint",
        &[
            "Align to Edge",
            "Align to Face",
            "Change",
            "Find the Axis",
            "Fit to Crystal Length",
            "Known",
            "Turn",
            "Unknown",
        ],
    ),
    (
        "apps/pleochroma-web/ui/planner/cut_list.slint",
        &["Corner", "Edge", "Face", "Face from View"],
    ),
    (
        "apps/pleochroma-web/ui/planner/fit_view.slint",
        &["Front", "Rough", "Side", "Top"],
    ),
    (
        "apps/pleochroma-web/ui/planner/inclusion_section.slint",
        &["Diameter", "File units"],
    ),
    ("apps/pleochroma-web/ui/planner/plan_block.slint", &["Plan"]),
    (
        "apps/pleochroma-web/ui/planner/plan_form.slint",
        &[
            "Candidate designs",
            "Designs, up to",
            "Filter",
            "No limit",
            "Stones, up to",
        ],
    ),
    (
        "apps/pleochroma-web/ui/planner/result_card.slint",
        &[
            "All figures",
            "Cut Plan",
            "Hide figures",
            "Open in Editor",
            "Show in Library",
        ],
    ),
    (
        "apps/pleochroma-web/ui/planner/results_panel.slint",
        &["Saved Plans"],
    ),
    (
        "apps/pleochroma-web/ui/planner/rough_card.slint",
        &[
            "3D Scan",
            "Block",
            "Carat",
            "Cylinder",
            "Fit to Weight",
            "Length",
            "Pebble",
            "Rough X",
            "Rough Y",
            "Rough Z",
            "Size (bounding box)",
        ],
    ),
    (
        "apps/pleochroma-web/ui/planner/rough_planner_left.slint",
        &["Plan Settings", "Shape Cuts"],
    ),
    (
        "apps/pleochroma-web/ui/planner/rule_editor.slint",
        &[
            "Default",
            "Ignore the Axis",
            "Preferred",
            "Reason",
            "Required",
            "Tolerance",
        ],
    ),
    (
        "apps/pleochroma-web/ui/planner/save_name_row.slint",
        &["Replace"],
    ),
    (
        "apps/pleochroma-web/ui/planner/stone_rows.slint",
        &["Lock", "Pose"],
    ),
    (
        "apps/pleochroma-web/ui/models/rough_plan_model.slint",
        &["Save All..."],
    ),
    // Other dialogs.
    (
        "apps/pleochroma-web/ui/components/export_dialog.slint",
        &[
            "Add to Queue",
            "Export",
            "Include Optical Diagnostics (4 Samples/Pixel)",
        ],
    ),
    // The Render Jobs window, its row menu and the header's chip, whose text the queue's view
    // builds.
    (
        "apps/pleochroma-web/ui/components/still_jobs.slint",
        &[
            "Clear Finished",
            "Duplicate",
            "Pause Queue",
            "Restart",
            "Resume",
            "Start Queue",
            "Stop After This Job",
        ],
    ),
    (
        "crates/pleochroma-render-jobs/src/rows.rs",
        &["Jobs: 1 waiting"],
    ),
    (
        "apps/pleochroma-web/ui/components/glossary_dialog.slint",
        &["Search the Terms"],
    ),
    (
        "apps/pleochroma-web/ui/components/preferences_dialog.slint",
        &[
            "Direct Manipulation",
            "High Contrast",
            "Interface Scale",
            "Larger Handles",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/baseline_compare.slint",
        &["After", "Before", "Close", "Compare Visually..."],
    ),
    (
        "apps/pleochroma-web/ui/editor/new_design_dialog.slint",
        &["Create"],
    ),
    (
        "apps/pleochroma-web/ui/editor/printed_proportions.slint",
        &["Apply Printed", "H/W"],
    ),
    (
        "apps/pleochroma-web/ui/editor/quick_add.slint",
        &["Culet", "Girdle", "Table"],
    ),
    (
        "apps/pleochroma-web/ui/editor/raw_text_dialog.slint",
        &[
            "Back to the Text",
            "Baseline",
            "Compare With...",
            "Saved File on Disk",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/retarget_dialog.slint",
        &["Cancel Search"],
    ),
    // Lists and labels built in Rust.
    (
        "crates/pleochroma-cut-core/src/crystal_axis/presets.rs",
        &["Best Blue Face-Up", "Violet Face-Up"],
    ),
    (
        "crates/pleochroma-cut-core/src/design/surface.rs",
        &[
            "Commercial",
            "Ground (Coarse)",
            "Ground (Fine)",
            "Ideal",
            "Prepolish",
        ],
    ),
    (
        "crates/pleochroma-cut-core/src/material/gem_data/table/rows_1.rs",
        &["Sapphire"],
    ),
    (
        "crates/pleochroma-cut-core/src/material/gem_data/table/rows_3.rs",
        &["Glass (N-BK7)"],
    ),
    (
        "crates/pleochroma-editor/src/lch_color.rs",
        &["Along the Axis"],
    ),
    (
        "crates/pleochroma-editor/src/preferences.rs",
        &["Automatic"],
    ),
    (
        "crates/pleochroma-web-core/src/library_view.rs",
        &["Oldest First"],
    ),
    (
        "crates/pleochroma-web-core/src/palette/table.rs",
        &[
            "Diagram Tab",
            "Toggle Slice Mode",
            "Use the Advanced Interface",
            "Use the Simple Interface",
        ],
    ),
    (
        "crates/pleochroma/src/optics/inclusions/catalogue.rs",
        &["Cat's-Eye Silk", "Fine Silk", "Rutile Silk", "Star Silk"],
    ),
    (
        "apps/pleochroma-web/ui/models/library_model.slint",
        &["All Gears", "All Shapes"],
    ),
];
