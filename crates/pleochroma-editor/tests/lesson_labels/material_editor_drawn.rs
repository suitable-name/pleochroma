//! Reviewed bindings for the Material Editor options and punctuated captions.

pub const DRAWN: &[(&str, &str, &str)] = &[
    (
        "Sellmeier, 3 Terms",
        "apps/pleochroma-web/src/editor/material_editor/dispersion.rs",
        "set_disp_kind_options",
    ),
    (
        "Glass (N-BK7)",
        "apps/pleochroma-web/src/editor/material_editor/dispersion.rs",
        "set_disp_copy_options",
    ),
    (
        "Cauchy",
        "apps/pleochroma-web/src/editor/material_editor/dispersion.rs",
        "set_disp_kind_options",
    ),
    (
        "Sapphire",
        "apps/pleochroma-web/src/editor/material_editor/mod.rs",
        "set_template_options",
    ),
];

/// Captions the Gem Material Editor draws with a trailing colon: the label reads
/// "Per-Axis Curves:" or "Load Preset Template:", and a lesson names the control without the
/// colon.
///
/// Each entry is the caption, the browser UI file, the desktop UI file, both below the
/// repository root, and the literal both files hold.
pub const COLON_DRAWN: &[(&str, &str, &str, &str)] = &[
    (
        "Per-Axis Curves",
        "apps/pleochroma-web/ui/editor/material_editor/per_axis_curves.slint",
        "apps/pleochroma-cut/ui/components/material_editor/axis_curves.slint",
        "text: \"Per-Axis Curves:\";",
    ),
    (
        "Load Preset Template",
        "apps/pleochroma-web/ui/editor/material_editor.slint",
        "apps/pleochroma-cut/ui/components/material_editor/template_selector.slint",
        "text: \"Load Preset Template:\";",
    ),
];

/// The desktop's Gem Material Editor source that fills its Copy From combo from Rust.
///
/// The desktop dialog binds its Copy From combo to `copy_options` through the marker below.
pub const DESKTOP_COPY_SOURCE: (&str, &str) = (
    "apps/pleochroma-cut/ui/components/material_editor/dispersion_coefficients.slint",
    "copy_names: DispersionEditorModel.copy_options(root.kind);",
);
