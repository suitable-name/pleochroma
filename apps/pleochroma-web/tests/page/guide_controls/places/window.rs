//! The names drawn by the window itself: its menus, toolbars, tier table and inspector.

/// `(file below the workspace, names it draws)`.
pub const PLACES: &[(&str, &[&str])] = &[
    // Menu bar.
    (
        "apps/pleochroma-web/ui/app.slint",
        &[
            "Angle Sweep...",
            "Command Palette...",
            "Cutting Mode...",
            "Design",
            "Library... (Alt+L)",
            "Download Cutting Sheet (HTML)",
            "Download Cutting Sheet (PDF)",
            "Download Diagram PNG",
            "Edit",
            "Edit as Text...",
            "Export .gcs",
            "Export PNG...",
            "File",
            "Glossary",
            "Guided Walkthrough",
            "Help",
            "Keyboard Shortcuts",
            "Library",
            "Open...",
            "Open... (Ctrl+O)",
            "Optimize Angles...",
            "Plan Rough...",
            "Preferences... (Ctrl+,)",
            "Render Jobs...",
            "Retarget for Material...",
            "Save .asc",
            "Save Design (.psdd)",
            "Save to Library",
            "Tutorials...",
            "User Guide",
        ],
    ),
    // Tier table and command bar.
    (
        "apps/pleochroma-web/ui/editor/tier_table_commands.slint",
        &[
            "+ Add Concave Tier",
            "+ Add Tier",
            "3 s",
            "300 ms",
            "Auto:",
            "Quick Add",
            "Set as Baseline",
            "Solve",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/tier_table_header.slint",
        &["MAST", "SOLVE"],
    ),
    (
        "apps/pleochroma-web/ui/editor/tier_table_row.slint",
        &["Adopt"],
    ),
    (
        "apps/pleochroma-web/ui/editor/tier_table_toolbar.slint",
        &[
            "Adopt All",
            "Adopt Sel.",
            "Clear",
            "Generate",
            "Offset",
            "Select",
            "Steps / Mirror",
        ],
    ),
    // Inspector tabs.
    (
        "apps/pleochroma-web/ui/editor/inspector.slint",
        &[
            "Add Concave Tier",
            "Add Tier",
            "History",
            "Optimize",
            "Preform",
            "Save Concave Tier",
            "Save Tier",
            "Cutting Instructions",
            "Stone",
            "Tier",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/inspector_history.slint",
        &["Keep as Trial", "Steps", "Trials", "Variants"],
    ),
    (
        "apps/pleochroma-web/ui/editor/inspector_preform.slint",
        &[
            "Apply Preform",
            "Apply Yield Inputs",
            "SG (carat estimate only)",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/inspector_schedule.slint",
        &[
            "ANGLE",
            "Cutting Sheet (HTML)",
            "Cutting Sheet (PDF)",
            "Diagram (PNG)",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/inspector_surface.slint",
        &[
            "Custom Angle",
            "No Sweep",
            "Show Surface Finish",
            "Surface Finish",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/inspector_tier.slint",
        &[
            "+ Add",
            "Exact Scale Value",
            "Facet Names",
            "Girdle Facet Preset",
            "Meets",
            "Mirror",
            "Name",
            "Named Facet(s)",
            "Pick in View",
            "Remove Relation",
            "Rotate >",
            "Set",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/optimize_tab.slint",
        &[
            "Apply Optimize Result",
            "DELTA",
            "Deep Solve",
            "Evaluation Budget / Seed",
            "Keep the Design's Look",
            "Only Selected Tiers",
            "Paths",
            "Pin",
            "Polish",
            "Search",
            "Tune",
            "Vary Anchored Tiers",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/stone_axis_card.slint",
        &[
            "Along the Width",
            "As Material",
            "Azimuth",
            "In the Table Plane",
            "Not Set",
            "Second Axis",
            "Set for This Stone",
            "Through the Table",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/stone_clarity_card.slint",
        &["None", "Set Silk Turn", "Silk Color"],
    ),
    (
        "apps/pleochroma-web/ui/editor/stone_pattern_card.slint",
        &["Edit..."],
    ),
    (
        "apps/pleochroma-web/ui/editor/stone_structure_card.slint",
        &[
            "Color Range, Low End",
            "Coverage",
            "Pattern",
            "Play-of-Color",
            "Reseed",
            "Show Play-of-Color",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/stone_tab.slint",
        &[
            "Choose Color...",
            "Clarity",
            "Crystal Axis",
            "Edge Rounding",
            "Frosted Girdle",
            "Girdle & Edges",
            "Girdle Width",
            "Inclusion Haze",
            "Material Menu",
            "Material Reference...",
            "New/Edit Material...",
            "Off",
            "RI Override",
        ],
    ),
    // Tune and Paths views.
    (
        "apps/pleochroma-web/ui/editor/tune_tab.slint",
        &[
            "+0.1",
            "Accept",
            "Accept and Next",
            "Dn",
            "Jump to Best",
            "Next Tier",
            "Show sweep",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/path_card.slint",
        &["Apply", "Compare...", "More", "Preview"],
    ),
    (
        "apps/pleochroma-web/ui/editor/path_detail.slint",
        &["All Paths"],
    ),
    (
        "apps/pleochroma-web/ui/editor/paths_gallery.slint",
        &["Back to Paths"],
    ),
    (
        "apps/pleochroma-web/ui/editor/paths_view.slint",
        &["Explore Paths", "Look at This Design", "Quick", "Run"],
    ),
    // View toolbars, header and overlays.
    (
        "apps/pleochroma-web/ui/components/crystal_axis_overlay.slint",
        &["c-axis"],
    ),
    (
        "apps/pleochroma-web/ui/components/diagram_toolbar.slint",
        &["Crown", "Pavilion"],
    ),
    (
        "apps/pleochroma-web/ui/components/empty_state.slint",
        &["New Design..."],
    ),
    ("apps/pleochroma-web/src/app/callbacks.rs", &["Empty"]),
    (
        "apps/pleochroma-web/ui/components/faceting_machine_section.slint",
        &[
            "Arm Points at the Lap Center",
            "Custom",
            "Mast to the Side",
            "Reset to the Plain Machine",
            "Wide",
        ],
    ),
    (
        "apps/pleochroma-web/ui/components/header.slint",
        &["Cut Mode", "Diagram", "Lighting", "Render", "Solid"],
    ),
    (
        "apps/pleochroma-web/ui/components/lch_editor.slint",
        &["Apply Color", "Saturation", "Tone"],
    ),
    (
        "apps/pleochroma-web/ui/components/manipulate_hint.slint",
        &["Flip", "Symmetric"],
    ),
    (
        "apps/pleochroma-web/ui/components/mode_switch.slint",
        &["Advanced"],
    ),
    (
        "apps/pleochroma-web/ui/components/optical_panel.slint",
        &[
            "Brilliance (Dots)",
            "Enable Optical Diagnostics",
            "Extinction (X)",
            "Fire (Dispersion Potential)",
            "Windowing (/)",
        ],
    ),
    (
        "apps/pleochroma-web/ui/components/render_settings_panel.slint",
        &[
            "Forget for This Design",
            "Light Azimuth",
            "Light Elevation",
            "Ray-Traced",
            "Render Settings",
            "Use This Lighting for This Design",
        ],
    ),
    (
        "apps/pleochroma-web/ui/components/solid_toolbar.slint",
        &["Slice", "Snap", "Tilt Chart"],
    ),
    (
        "apps/pleochroma-web/ui/views/render.slint",
        &["Diagnostics", "Settings"],
    ),
];
