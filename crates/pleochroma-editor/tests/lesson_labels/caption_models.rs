//! Public editor values and reviewed bindings are independent of lesson markup.

use super::{
    approved, bindings, check_labels, clarity_drawn, color_pattern_drawn, crystal_axis_drawn,
    crystal_presets_drawn, grades, is_drawn, material_editor_drawn, reference,
};
use pleochroma_editor::{
    guide::Platform,
    material_editor::{
        dispersion::{KIND_LABELS, ModelKind, copy_options},
        template_labels,
    },
};

fn check_binding(platform: Platform, source: &str, marker: &str) {
    let files = match platform {
        Platform::Desktop => bindings::DESKTOP,
        Platform::Web => bindings::WEB,
    };
    assert!(
        files
            .iter()
            .any(|&(file, fragments)| file == source && fragments.contains(&marker)),
        "missing {platform:?} binding for {marker:?} in {source}"
    );
}

/// Every model caption needs both an independent inventory entry and a binding
/// in the list passed to the platform's source tests.
#[test]
fn web_model_captions_have_reviewed_labels_and_bindings() {
    let web = approved(Platform::Web);
    for group in [
        reference::RUST_DRAWN,
        grades::GRADE_CAPTIONS,
        crystal_presets_drawn::DRAWN,
        crystal_axis_drawn::DRAWN,
        clarity_drawn::DRAWN,
        material_editor_drawn::DRAWN,
        color_pattern_drawn::DRAWN,
    ] {
        assert_ne!(group, [] as [(&str, &str, &str); 0]);
        for &(caption, source, marker) in group {
            assert!(
                is_drawn(&web, caption),
                "unreviewed web caption {caption:?}"
            );
            check_binding(Platform::Web, source, marker);
        }
    }
}

#[test]
fn material_editor_options_match_both_platforms() {
    let (source, marker) = material_editor_drawn::DESKTOP_COPY_SOURCE;
    check_binding(Platform::Desktop, source, marker);
    assert_eq!(
        KIND_LABELS,
        ["Sellmeier, 1 Term", "Sellmeier, 3 Terms", "Cauchy"]
    );
    let options = copy_options(ModelKind::Sellmeier3);
    let templates = template_labels();
    for &(caption, _, binding) in material_editor_drawn::DRAWN {
        check_labels(Platform::Desktop, &[caption]);
        let offered = match binding {
            "set_disp_kind_options" => KIND_LABELS.contains(&caption),
            "set_disp_copy_options" => options.iter().any(|name| name == caption),
            "set_template_options" => templates.contains(&caption),
            _ => panic!("unknown material option binding {binding:?}"),
        };
        assert!(offered, "{binding} lacks {caption:?}");
    }
}

#[test]
fn material_editor_lessons_use_the_labels_without_the_trailing_colon() {
    for &(caption, web, desktop, literal) in material_editor_drawn::COLON_DRAWN {
        assert_eq!(literal, format!("text: \"{caption}:\";"));
        check_binding(Platform::Web, web, literal);
        check_binding(Platform::Desktop, desktop, literal);
        for platform in [Platform::Desktop, Platform::Web] {
            check_labels(platform, &[caption]);
        }
    }
}

#[test]
fn shared_command_groups_and_interface_scale_keep_their_labels() {
    use pleochroma_editor::{commands::registry::Category, preferences::ui_scale_labels};

    let categories = [
        Category::File,
        Category::Edit,
        Category::View,
        Category::Tiers,
        Category::Solve,
        Category::Tools,
        Category::Help,
    ];
    assert_eq!(
        categories.map(Category::label),
        ["File", "Edit", "View", "Tiers", "Solve", "Tools", "Help"]
    );
    assert_eq!(
        ui_scale_labels(),
        [
            "Automatic",
            "75 %",
            "90 %",
            "100 %",
            "110 %",
            "125 %",
            "150 %",
            "175 %",
            "200 %",
        ]
    );
    for platform in [Platform::Desktop, Platform::Web] {
        check_labels(platform, &["Automatic"]);
    }
}

#[test]
fn web_design_colors_and_planner_counts_match_the_reviewed_web_names() {
    use pleochroma::optics::materials::{GemMaterial, variants::TensorRank};
    use pleochroma_editor::{lch_color::axis_rows, material::color_entries};

    let sapphire = GemMaterial::by_name("Sapphire").expect("Sapphire is built in");
    let colors = color_entries(&sapphire, &[]);
    assert!(colors.iter().any(|entry| entry.label == "Yellow"));
    assert_eq!(axis_rows(TensorRank::Uniaxial)[0].label, "Along the Axis");
    check_labels(
        Platform::Web,
        &[
            "Yellow",
            "Along the Axis",
            "Save All...",
            "Save 1 Starred...",
            "Save 12 Starred...",
        ],
    );
    let labels = approved(Platform::Web);
    assert!(!is_drawn(&labels, "Save many Starred..."));
}

#[test]
fn a_sweep_pick_uses_the_magnitude_and_two_decimals() {
    use pleochroma_editor::sweep::{
        RowMetrics, SweepOutcome, SweepRow,
        dialog::{SweepDialog, use_label},
    };

    let row = SweepRow {
        angle_deg: -42.0,
        is_current: false,
        metrics: Some(RowMetrics {
            brilliance_pct: 0.0,
            windowing_pct: 0.0,
            extinction_pct: 0.0,
            fire_index: 0.0,
            scintillation_pct: 0.0,
            yield_pct: None,
            warning_count: 0,
            has_girdle: true,
            active_energy: None,
            budget: None,
            appearance: None,
            ladder: None,
            fire_unpaired_pct: None,
            fire_spread_deg: None,
            rock_difference: None,
            tilt: None,
            aset: None,
        }),
        notes: Vec::new(),
    };
    let mut dialog = SweepDialog::new();
    dialog.outcome = Some(SweepOutcome {
        tier: 0,
        tier_name: "P1".to_owned(),
        current_deg: -41.0,
        requested: 1,
        cancelled: false,
        tilt_average: false,
        rows: vec![row],
    });
    assert!(dialog.select(0));
    let label = use_label(&dialog);
    assert_eq!(label, "Use 42.00°");
    check_labels(Platform::Web, &[&label]);
}
