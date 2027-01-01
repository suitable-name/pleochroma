//! Color rows are refused for another stone than the one they were solved for.

use pleochroma::optics::materials::{AbsorptionUnit, GemMaterial};

use super::{ColorSubject, MATERIAL_CHANGED, OTHER_DESIGN, UNITS_CHANGED, WIDTH_CHANGED};

#[test]
fn a_color_is_refused_for_another_design_material_width_or_unit() {
    let sapphire = GemMaterial::sapphire();
    let mut own = sapphire.clone();
    own.absorption_unit = AbsorptionUnit::PerMm;
    assert_ne!(sapphire.absorption_unit, own.absorption_unit);
    let subject = ColorSubject::new;
    let bound = subject(4, Some("Sapphire"), Some(9.0), Some(&sapphire));
    let cases = [
        (subject(4, Some("Sapphire"), Some(9.0), Some(&sapphire)), None),
        (
            subject(5, Some("Sapphire"), Some(9.0), Some(&sapphire)),
            Some(OTHER_DESIGN),
        ),
        (
            subject(4, Some("Ruby"), Some(9.0), Some(&sapphire)),
            Some(MATERIAL_CHANGED),
        ),
        (
            subject(4, None, Some(9.0), Some(&sapphire)),
            Some(MATERIAL_CHANGED),
        ),
        (
            subject(4, Some("Sapphire"), Some(9.5), Some(&sapphire)),
            Some(WIDTH_CHANGED),
        ),
        (
            subject(4, Some("Sapphire"), None, Some(&sapphire)),
            Some(WIDTH_CHANGED),
        ),
        (
            subject(4, Some("Sapphire"), Some(9.0), Some(&own)),
            Some(UNITS_CHANGED),
        ),
        (
            subject(4, Some("Sapphire"), Some(9.0), None),
            Some(UNITS_CHANGED),
        ),
        (
            subject(5, Some("Ruby"), Some(9.5), Some(&sapphire)),
            Some(OTHER_DESIGN),
        ),
        (
            subject(4, Some("Ruby"), Some(9.5), Some(&sapphire)),
            Some(MATERIAL_CHANGED),
        ),
    ];
    for (at, (now, expected)) in cases.iter().enumerate() {
        assert_eq!(bound.refusal(now), *expected, "case {}", at + 1);
    }
    // No width is the default stone of 7 mm.
    let unset = subject(4, Some("Sapphire"), None, Some(&sapphire));
    let seven = subject(4, Some("Sapphire"), Some(7.0), Some(&sapphire));
    assert_eq!(unset.refusal(&seven), None);

    assert_eq!(
        OTHER_DESIGN,
        "A different design is open now. Open the color editor again."
    );
    assert_eq!(
        MATERIAL_CHANGED,
        "The material changed since this color was matched. Open the color editor again."
    );
    assert_eq!(
        WIDTH_CHANGED,
        "The girdle width changed since this color was matched. Open the color editor again."
    );
    assert_eq!(
        UNITS_CHANGED,
        "The material's color units changed since this color was matched. Open the color editor \
         again."
    );
}
