//! The inventory has a common part and separate additions for each UI.
//! Keep visibility evidence independent of the set of permitted names.

use super::{desktop::DESKTOP, shared::SHARED, web::WEB};
use pleochroma_editor::guide::Platform;

pub fn approved(platform: Platform) -> Vec<&'static str> {
    let extra = match platform {
        Platform::Desktop => DESKTOP,
        Platform::Web => WEB,
    };
    let mut names = SHARED.to_vec();
    names.extend_from_slice(extra);
    names.sort_unstable();
    names.dedup();
    names
}

#[test]
fn the_inventory_includes_the_known_platform_captions() {
    let floors: [(Platform, &[&str]); 2] = [
        (
            Platform::Desktop,
            &[
                "Add This Tier",
                "Add Tier",
                "Complete Orbit",
                "Adopt All",
                "Move Up",
                "Tier",
                "Tiers",
                "View",
                "Table",
                "Girdle Facet Preset",
                "New Design...",
            ],
        ),
        (
            Platform::Web,
            &[
                "Add Tier",
                "Complete Orbit",
                "Adopt All",
                "Automatic",
                "Open Design",
                "Cutting Instructions",
                "New Design...",
                "New Design... (Alt+N)",
                "Library... (Alt+L)",
                "Diagram Tab",
                "Toggle Slice Mode",
                "Deep Solve",
            ],
        ),
    ];
    for (platform, floor) in floors {
        let names = approved(platform);
        assert!(
            names.len() > 300,
            "{platform:?}: only {} distinct captions",
            names.len()
        );
        for name in floor {
            assert!(names.contains(name), "{platform:?}: missing {name:?}");
        }
    }
}

#[test]
fn visibility_rules_only_name_reviewed_controls() {
    for (platform, gated) in [
        (Platform::Desktop, super::ADVANCED_ONLY),
        (Platform::Web, super::WEB_ADVANCED_ONLY),
    ] {
        let names = approved(platform);
        for caption in gated {
            assert!(
                names.contains(caption),
                "{platform:?}: missing gated control {caption:?}"
            );
        }
    }
}
