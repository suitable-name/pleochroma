//! The editor supplies the inclusion presets. The reviewed web contract
//! independently records the Clarity controls and the names the lesson teaches.

use super::{check_labels, check_web_lesson, clarity_drawn};
use pleochroma_editor::{guide::Platform, inclusions::preset_rows};
use std::collections::BTreeSet;

#[test]
fn the_clarity_card_controls_match_the_web_contract() {
    check_labels(
        Platform::Web,
        &[
            "Clarity",
            "INCLUSIONS",
            "Preset",
            "None",
            "Density",
            "Set Silk Turn",
            "Silk Turn",
            "Sheen",
            "Preset's Own",
            "Soft",
            "Sharp",
            "Silk Color",
            "Gray",
            "Slightly Blue",
            "Blue",
            "Show Silk Directions",
        ],
    );
}

#[test]
fn each_clarity_caption_belongs_to_the_expected_material() {
    let presets: &[(&str, &[&str])] = &[
        ("Sapphire", &["Fine Silk", "Rutile Silk", "Star Silk"]),
        ("Chrysoberyl (Yellow)", &["Cat's-Eye Silk"]),
        ("Tourmaline", &["Growth Tubes"]),
        ("Emerald", &["Rain"]),
        ("Aquamarine", &["Rain"]),
        ("Quartz", &["Rutilated"]),
        ("Moonstone", &["Adularescence"]),
    ];
    let mut offered = BTreeSet::new();
    for &(material, expected) in presets {
        let names: Vec<_> = preset_rows(material, true)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(names, expected, "{material}");
        offered.extend(names);
    }
    let reviewed: BTreeSet<_> = clarity_drawn::DRAWN.iter().map(|row| row.0).collect();
    assert_eq!(offered, reviewed);
    assert_eq!(
        preset_rows("Chrysoberyl (Yellow)", false),
        [("Cat's-Eye Silk", true)]
    );
}

#[test]
fn the_silk_lesson_uses_the_reviewed_web_controls() {
    check_web_lesson(
        "materials-silk-sapphire",
        &[
            "Clarity",
            "Set Silk Turn",
            "Silk Color",
            "Star Silk",
            "Fine Silk",
            "Rutile Silk",
            "Cat's-Eye Silk",
            "Crystal Axis",
            "Set",
            "Through the Table",
            "None",
            "Undo",
        ],
    );
}
