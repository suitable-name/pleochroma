//! Adapter-free checks of the sorted wavefront's generated units (`renderer::gpu::frame::sorted`).
//!
//! Both parse and validate with `naga`. The `sorted_*.wgsl` sources initialise every `var` where
//! it is declared, and they declare no function-scope array. The bindings each entry point reaches are compared
//! with the host's table in `frame::sorted_tests`, which needs the `gpu` feature.

use super::shader_validation_tests::module_cache::validated;
use crate::shader_fixtures::shader_test_source;

/// The sources as written, by name.
const SOURCES: [(&str, &str); 3] = [
    (
        "sorted_queues.wgsl",
        include_str!("shaders/sorted_queues.wgsl"),
    ),
    (
        "sorted_prepare.wgsl",
        include_str!("shaders/sorted_prepare.wgsl"),
    ),
    (
        "sorted_wavefront.wgsl",
        include_str!("shaders/sorted_wavefront.wgsl"),
    ),
];

#[test]
fn both_sorted_units_parse_and_validate() {
    for (name, source) in [
        (
            "sorted_wavefront.generated.wgsl",
            shader_test_source!("sorted_wavefront.generated.wgsl"),
        ),
        (
            "sorted_prepare.generated.wgsl",
            shader_test_source!("sorted_prepare.generated.wgsl"),
        ),
    ] {
        validated(name, source);
    }
}

#[test]
fn the_new_wgsl_initialises_every_var_and_declares_no_array() {
    let mut arrays = Vec::new();
    for (name, source) in SOURCES {
        for (index, line) in source.lines().enumerate() {
            let code = line.split("//").next().unwrap_or_default().trim();
            let Some(declaration) = code
                .strip_prefix("var ")
                .or_else(|| code.strip_prefix("for (var "))
            else {
                continue;
            };
            assert!(
                declaration.contains('='),
                "{name}:{}: a var without an initialiser: {line}",
                index + 1
            );
            if declaration
                .split('=')
                .next()
                .is_some_and(|ty| ty.contains("array<"))
            {
                arrays.push(format!("{name}:{}", index + 1));
            }
        }
    }
    assert!(
        arrays.is_empty(),
        "the sorted sources declare a function-scope array: {arrays:?}"
    );
}
