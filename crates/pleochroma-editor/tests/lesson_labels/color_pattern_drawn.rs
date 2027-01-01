//! Expected model bindings for the Color Pattern gallery, zone names, and tile captions.

use super::{check_labels, check_web_lesson};
use pleochroma_cut_core::material::pattern::{
    PatternAxis, PatternColor, TemplateId, ZoneColor, template,
};
use pleochroma_editor::{color_pattern::form::tile_specs, guide::Platform};

pub const DRAWN: &[(&str, &str, &str)] = &[
    (
        "Watermelon",
        "apps/pleochroma-web/src/editor/color_pattern/push.rs",
        "gallery(&GallerySource",
    ),
    (
        "Core and Rim",
        "apps/pleochroma-web/src/editor/color_pattern/push.rs",
        "gallery(&GallerySource",
    ),
    (
        "Core",
        "apps/pleochroma-web/src/editor/color_pattern/push.rs",
        "zone.name.as_str()",
    ),
    (
        "Along c",
        "apps/pleochroma-web/src/editor/color_pattern/push.rs",
        "spec.caption",
    ),
    (
        "Across c",
        "apps/pleochroma-web/src/editor/color_pattern/push.rs",
        "spec.caption",
    ),
];

#[test]
fn the_zone_lesson_uses_the_reviewed_web_controls() {
    check_web_lesson(
        "materials-zone-colors-from-variants",
        &[
            "Edit...",
            "From variant",
            "Done",
            "Start From",
            "My Presets",
            "Watermelon",
            "Along c",
            "Across c",
            "Use Color",
        ],
    );
}

#[test]
fn the_color_pattern_lesson_uses_the_reviewed_web_controls() {
    check_web_lesson(
        "viewing-color-pattern",
        &[
            "Core and Rim",
            "Watermelon",
            "Core",
            "Load Preset Template",
            "Material Name",
            "Pick...",
            "Tone",
            "Saturation",
            "Hue",
            "Apply Color",
            "Save & Apply",
            "Add Pattern...",
            "Start From...",
            "Slice",
            "Save to Material",
            "Edit Pattern...",
        ],
    );
}

#[test]
fn editor_templates_zones_and_color_slots_match_both_platforms() {
    let watermelon = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    assert_eq!(watermelon.base.name, "Rim");
    assert_eq!(watermelon.zones[0].name, "Core");
    let tiles = tile_specs(&PatternColor::Dichroic {
        along: ZoneColor::unsolved([50.0, 20.0, 90.0]),
        across: ZoneColor::unsolved([60.0, 30.0, 120.0]),
    });
    let captions = [
        TemplateId::Watermelon.label(),
        TemplateId::CoreAndRim.label(),
        watermelon.zones[0].name.as_str(),
        tiles[0].caption,
        tiles[1].caption,
    ];
    let reviewed: Vec<_> = DRAWN.iter().map(|row| row.0).collect();
    assert_eq!(reviewed, captions);
    for platform in [Platform::Web, Platform::Desktop] {
        check_labels(platform, &captions);
    }
}
