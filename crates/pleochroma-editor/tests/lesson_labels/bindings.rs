// The editor checks the caption contract against its own inventories and values.
// Platform tests can include these source expectations and verify the actual bindings.
// Each row holds a workspace-relative source path and the exact fragments it must carry.

pub const WEB: &[(&str, &[&str])] = &[
    (
        "apps/pleochroma-web/src/editor/sweep/push.rs",
        &["set_use_label"],
    ),
    (
        "apps/pleochroma-web/src/planner/results.rs",
        &["fn save_label"],
    ),
    (
        "crates/pleochroma-web-core/src/design_color.rs",
        &["color_entries_for_design", "axis_rows"],
    ),
    (
        "apps/pleochroma-web/src/editor/inspector/surface.rs",
        &["set_grade_names"],
    ),
    (
        "apps/pleochroma-web/src/editor/material_editor/dispersion.rs",
        &["set_disp_kind_options", "set_disp_copy_options"],
    ),
    (
        "apps/pleochroma-web/src/editor/material_editor/mod.rs",
        &["set_template_options"],
    ),
    (
        "apps/pleochroma-web/ui/editor/material_editor/per_axis_curves.slint",
        &["text: \"Per-Axis Curves:\";"],
    ),
    (
        "apps/pleochroma-web/ui/editor/material_editor.slint",
        &["text: \"Load Preset Template:\";"],
    ),
    (
        "apps/pleochroma-web/src/editor/color_pattern/push.rs",
        &[
            "gallery(&GallerySource",
            "zone.name.as_str()",
            "spec.caption",
        ],
    ),
    (
        "apps/pleochroma-web/src/editor/stone/structure.rs",
        &["PATTERN_LABELS"],
    ),
    (
        "apps/pleochroma-web/ui/editor/stone_structure_card.slint",
        &[
            "\"Pattern\"",
            "\"Color Range, Low End\"",
            "\"Color Range, High End\"",
            "\"Purity\"",
            "\"Coverage\"",
            "\"Reseed\"",
            "\"Show \" + StructureCardModel.title",
            "selected <=> StructureCardModel.pattern",
            "labels: StructureCardModel.pattern-labels",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/stone_clarity_card.slint",
        &[
            "\"INCLUSIONS\"",
            "\"Preset\"",
            "\"None\"",
            "\"Density\"",
            "\"Set Silk Turn\"",
            "\"Silk Turn\"",
            "\"Sheen\"",
            "\"Silk Color\"",
            "\"Show Silk Directions\"",
            "for name[index] in ClarityModel.names: ClarityPresetButton {",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/stone_tab.slint",
        &["title: \"Crystal Axis\"", "title: \"Clarity\""],
    ),
    (
        "apps/pleochroma-web/ui/editor/stone_axis_card.slint",
        &[
            "\"Through the Table\"",
            "\"In the Table Plane\"",
            "\"Along the Width\"",
            "\"Azimuth\"",
            "\"Tilt\"",
            "\"As Material\"",
            "\"Set for This Stone\"",
            "\"Second Axis\"",
            "labels: [\"Not Set\", \"Set\"]",
            "\"Turn\"",
            "for name[index] in AxisCardModel.color-labels: PresetButton {",
        ],
    ),
    (
        "crates/pleochroma-web-core/src/stone_tab.rs",
        &["preset.id.label()"],
    ),
    (
        "apps/pleochroma-web/ui/components/crystal_axis_overlay.slint",
        &[
            "letter: root.biaxial ? \"Z (γ)\" : \"c-axis\";",
            "letter: \"X (α)\";",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/optimize_tab.slint",
        &["\"Optimize\"", "\"Paths\""],
    ),
    (
        "apps/pleochroma-web/ui/editor/paths_view.slint",
        &[
            "\"Look at This Design\"",
            "\"Explore Paths\"",
            "\"Quick\"",
            "\"Standard\"",
            "\"Thorough\"",
        ],
    ),
    (
        "apps/pleochroma-web/ui/editor/path_card.slint",
        &["\"Preview\"", "\"More\"", "\"Apply\""],
    ),
    (
        "apps/pleochroma-web/ui/editor/paths_gallery.slint",
        &["\"Back to Paths\""],
    ),
    (
        "apps/pleochroma-web/ui/editor/path_detail.slint",
        &["\"All Paths\""],
    ),
    (
        "apps/pleochroma-web/ui/components/export_dialog.slint",
        &["\"Add to Queue\""],
    ),
    (
        "apps/pleochroma-web/ui/components/still_jobs.slint",
        &[
            "\"Start Queue\"",
            "\"Pause Queue\"",
            "\"Stop After This Job\"",
            "\"Clear Finished\"",
            "\"Resume\"",
            "\"Restart\"",
            "\"Duplicate\"",
        ],
    ),
];

pub const DESKTOP: &[(&str, &[&str])] = &[
    (
        "apps/pleochroma-cut/ui/components/material_editor/dispersion_coefficients.slint",
        &["copy_names: DispersionEditorModel.copy_options(root.kind);"],
    ),
    (
        "apps/pleochroma-cut/ui/components/material_editor/axis_curves.slint",
        &["text: \"Per-Axis Curves:\";"],
    ),
    (
        "apps/pleochroma-cut/ui/components/material_editor/template_selector.slint",
        &["text: \"Load Preset Template:\";"],
    ),
];
