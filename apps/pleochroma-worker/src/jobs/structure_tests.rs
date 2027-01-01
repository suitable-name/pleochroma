//! Where shared server code lives: one payload reader, one folder rule, the tray outside the
//! decoded-map registry and a render entry no other module can call. Behavior tests cannot
//! see a second copy, so these read the sources.

/// The text of the source file `path` below `src/`.
fn code_of(path: &str) -> String {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join(path);
    std::fs::read_to_string(&file)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", file.display()))
}

/// An uploaded payload is read, and its failures mapped, by one function that
/// the viewer path and the durable-job path share. Fails when either reads a payload itself.
#[test]
fn an_uploaded_payload_is_read_by_one_function_for_viewers_and_jobs() {
    let fetch = code_of("assets/fetch.rs");
    let jobs = code_of("jobs/mod.rs");
    assert_eq!(fetch.matches("read_asset_payload(&mut").count(), 1);
    assert_eq!(
        fetch
            .matches("read_verified_asset(stream, &header, waits.idle)")
            .count(),
        1
    );
    assert_eq!(jobs.matches("read_asset_payload").count(), 0);
    assert_eq!(jobs.matches("assets::read_verified_asset(").count(), 1);
}

/// The asset folder and the job folder follow one rule. Fails when either
/// module resolves its folder on its own.
#[test]
fn the_asset_and_job_folders_resolve_through_one_rule() {
    let assets = code_of("assets/mod.rs");
    let jobs = code_of("jobs/mod.rs");
    assert_eq!(assets.matches("fn storage_dir(").count(), 1);
    assert_eq!(jobs.matches("fn storage_dir(").count(), 0);
    assert_eq!(jobs.matches("assets::storage_dir(").count(), 1);
    assert_eq!(
        assets
            .matches("storage_dir(environment.0, stored.0, anchor, DEFAULT_DIR_NAME)")
            .count(),
        1
    );
}

/// The Stone Shadow and the Tray Reflection are resolved in their own module,
/// not in the decoded-map registry. Fails when the code moves back.
#[test]
fn the_tray_is_resolved_outside_the_decoded_map_registry() {
    let tray = code_of("assets/tray.rs");
    let registry = code_of("assets/registry.rs") + &code_of("assets/decoded.rs");
    for item in [
        "fn resolve_tray(",
        "struct TrayPin",
        "fn mirror_for_scene(",
        "fn shadow_for_scene(",
    ] {
        assert_eq!(tray.matches(item).count(), 1, "{item}");
        assert_eq!(registry.matches(item).count(), 0, "{item}");
    }
}

/// The render of one job is private to the jobs module. Fails when it is made
/// public or exported again.
#[test]
fn the_render_of_a_job_is_private_to_the_jobs_module() {
    let render = code_of("jobs/render.rs");
    let jobs = code_of("jobs/mod.rs");
    assert_eq!(render.matches("pub(super) fn render_job(").count(), 1);
    assert_eq!(jobs.matches("\nmod render;").count(), 1);
    assert_eq!(jobs.matches("render_job").count(), 0);
}
