//! Compiles the component test windows with element names for queries.

fn main() {
    slint_build::compile_with_config(
        "ui/units.slint",
        slint_build::CompilerConfiguration::new()
            .with_style("fluent-dark".to_string())
            .with_library_paths(pleochroma_ui_kit::library_paths())
            .with_debug_info(true),
    )
    .unwrap();
}
