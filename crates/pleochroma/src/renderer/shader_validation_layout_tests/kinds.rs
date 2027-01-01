//! The negative cases of the struct layout check: a WGSL member of another scalar type than the
//! Rust field fails it, though size and offsets agree.

use super::{WgslKind, check_struct, parse_with_layout};

/// The layout check compares the scalar kind and width of every member, not only the
/// offsets: a `u32` declared where Rust uploads an `f32`, an `i32` for a `u32` and a
/// `vec3<u32>` for a `vec3<f32>` each fail, and the matching declaration passes.
#[test]
fn a_wgsl_member_of_another_scalar_type_fails_the_layout_check() {
    // A: `b` is `f32` in WGSL, `u32` in Rust.
    let case_a = "struct S { a: f32, b: f32 }";
    // B: `a` is `i32` in WGSL, `u32` in Rust.
    let case_b = "struct S { a: i32, b: u32 }";
    // C: `v` is `vec3<u32>` in WGSL, `vec3<f32>` in Rust.
    let case_c = "struct S { v: vec3<u32>, w: f32 }";
    // D: every member has its Rust kind.
    let case_d = "struct S { a: f32, b: u32 }";
    let rust_ab = [("a", 0, WgslKind::F32), ("b", 4, WgslKind::U32)];
    let rust_all_u32 = [("a", 0, WgslKind::U32), ("b", 4, WgslKind::U32)];
    let rust_c = [("v", 0, WgslKind::Vec3F32), ("w", 12, WgslKind::F32)];

    let run = |source: &str, size: usize, fields: &[(&'static str, usize, WgslKind)]| {
        let (module, layouter) = parse_with_layout(source);
        check_struct(&module.0, &layouter, "S", size, fields)
    };
    let error = run(case_a, 8, &rust_ab).expect_err("an f32 where Rust has a u32 must fail");
    assert!(error.contains("S.b"), "{error}");
    let error = run(case_b, 8, &rust_all_u32).expect_err("an i32 where Rust has a u32 must fail");
    assert!(error.contains("S.a"), "{error}");
    let error =
        run(case_c, 16, &rust_c).expect_err("a vec3<u32> where Rust has a vec3<f32> must fail");
    assert!(error.contains("S.v"), "{error}");
    run(case_d, 8, &rust_ab).expect("the matching declaration passes");
}
