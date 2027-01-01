//! The tile error kernel's power rule. The non-finite half of the rule is
//! pinned beside the constants pins (`the_tile_error_kernel_treats_a_non_finite_pixel_error_as_maximal`).
//!
//! This is a child of `shader_validation_tests`.

use super::{constants::wgsl_calls_of, perf_pins::code};

/// The tile error kernel calls no `pow` builtin. Its precision differs from driver to
/// driver, so the kernel writes a power as `exp(log(x) * e)` or through `pow7`, as the CPU twin
/// does with `exp`, `ln` and repeated multiplication.
#[test]
fn the_tile_error_kernel_calls_no_pow_builtin() {
    let source = include_str!("../shaders/adaptive_tile_error.wgsl");
    assert_eq!(
        wgsl_calls_of(source, "pow"),
        0,
        "adaptive_tile_error.wgsl calls the pow builtin"
    );
    assert!(wgsl_calls_of(source, "pow7") >= 2, "the kernel calls pow7");
    assert!(
        code(source).matches("exp(log(").count() >= 3,
        "the kernel writes its powers as exp(log(x) * e)"
    );
    // The counter sees a call and ignores a declaration, a longer name and a comment.
    assert_eq!(wgsl_calls_of("let a = pow(x, 2.0);", "pow"), 1);
    assert_eq!(
        wgsl_calls_of(
            "fn pow7(x: f32) -> f32 { return x; } let b = pow7(y); // pow(",
            "pow"
        ),
        0
    );
}
