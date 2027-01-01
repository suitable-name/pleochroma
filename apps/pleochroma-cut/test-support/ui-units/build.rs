//! Compiles the component test windows with element names for queries.

fn main() {
    let library_paths = library_paths();
    slint_build::compile_with_config(
        "ui/units.slint",
        slint_build::CompilerConfiguration::new()
            .with_style("fluent-dark".to_string())
            .with_library_paths(library_paths)
            .with_debug_info(true),
    )
    .unwrap();
}

fn library_paths() -> std::collections::HashMap<String, std::path::PathBuf> {
    let mut paths = pleochroma_ui_kit::library_paths();
    paths.insert(
        "tier-delegate".to_owned(),
        "../../ui/components/editor_tier_table/delegate.slint".into(),
    );
    paths
}
