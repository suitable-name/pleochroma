//! Tests of the surface check's own expectations (no GPU needed).

use super::*;

/// The packed-word check compares the shader's angle decoder for every word, also one
/// without the Custom Angle bit (the CPU's `custom_angle_deg` is `None` there, and the GPU
/// value must not go unchecked). With the bit set the expectation is the CPU decoder's value.
#[test]
fn the_word_check_expects_an_angle_for_words_without_the_custom_angle_bit() {
    // Angle field 512 of 1023, bit 30 clear: a word only the shader decodes.
    let forged = 512u32 << 20;
    assert!(
        FacetSurface::from_packed(forged)
            .custom_angle_deg()
            .is_none()
    );
    let expected = 512.0 * (180.0 / 1023.0);
    assert!((custom_angle_field_deg(forged) - expected).abs() < 1e-4);

    let custom = FacetSurface::ground(0.12, 2.0).with_custom_angle(120.0);
    let cpu = custom
        .custom_angle_deg()
        .expect("the Custom Angle bit is set");
    assert!((custom_angle_field_deg(custom.packed()) - cpu).abs() < 1e-6);
    assert!((cpu - 120.0).abs() < 0.2);

    // A word with no angle at all expects zero.
    assert!(custom_angle_field_deg(FacetSurface::frosted().packed()).abs() < 1e-9);
}

/// The ground-event bank reaches near-normal (0.999), grazing (0.05) and exact normal
/// incidence, an incidence past the critical angle, and both branches of the evaluation.
#[test]
fn the_ground_event_bank_reaches_normal_grazing_and_critical_incidence() {
    let cases = ground_cases();
    assert!(
        cases.iter().any(|c| c.cos_i >= 1.0),
        "no exact normal incidence"
    );
    assert!(
        cases.iter().any(|c| c.cos_i > 0.99 && c.cos_i < 1.0),
        "no near-normal incidence"
    );
    assert!(
        cases.iter().any(|c| c.cos_i <= 0.05),
        "no grazing incidence"
    );
    assert!(
        cases.iter().any(|c| c.sin2_t > 1.0),
        "no case past the critical angle"
    );
    assert!(cases.iter().any(|c| c.reflect_eval == 1) && cases.iter().any(|c| c.reflect_eval == 0));
}
