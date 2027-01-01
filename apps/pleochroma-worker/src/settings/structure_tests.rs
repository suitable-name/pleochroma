//! Obligations of the settings and admin code that are about its shape and cannot be seen from
//! its behaviour: what was removed stays removed, and one helper does each job.

/// Whether the item starting with `item` in `source` is compiled for tests only (its
/// `#[must_use]`, if any, may stand between).
fn is_test_only(source: &str, item: &str) -> bool {
    source.find(item).is_some_and(|at| {
        let before = source[..at].trim_end();
        before
            .strip_suffix("#[must_use]")
            .map_or(before, str::trim_end)
            .ends_with("#[cfg(test)]")
    })
}

/// Fails when a helper without a production caller comes back, or one that only the tests use is
/// compiled into the program.
#[test]
fn uncalled_admin_and_settings_items_stay_removed() {
    let session_io = include_str!("../admin/io.rs");
    let restart = include_str!("../admin/restart.rs");
    let admin = include_str!("../admin/mod.rs");
    let log = include_str!("log.rs");

    assert!(!session_io.contains("fn is_timeout"));
    assert!(admin.contains("pub use session::serve_connection;"));
    assert!(is_test_only(restart, "pub fn clear_hook()"));
    assert!(is_test_only(log, "pub fn subscribe() -> Receiver<LogLine>"));
}

/// Fails when a settings file that was reset loses its notice, or the window no longer shows the
/// notice on its banner.
#[test]
fn the_window_shows_the_notice_of_a_settings_file_that_was_set_aside() {
    let dir = crate::test_support::TempDir::new("settings-banner");
    let file = dir.join("coordinator.toml");
    std::fs::write(&file, "name = = nonsense [[[").expect("write");

    let outcome = super::CoordinatorSettings::load(&file);

    assert!(
        outcome
            .notice
            .is_some_and(|n| n.contains("coordinator.toml.broken-"))
    );
    let window = include_str!("../gui/app.rs");
    assert!(window.contains("if let Some(notice) = &loaded.notice {"));
    assert!(window.contains("shell.set_banner_text(notice.as_str().into());"));
}

/// Fails when a settings file is written without a sync before its rename, or through a temporary
/// file and a rename of its own.
#[test]
fn every_settings_file_is_replaced_by_the_shared_atomic_writer() {
    let writer = include_str!("../../../../crates/pleochroma-net/src/atomic_write.rs");
    let staged = &writer[writer
        .find("fn stage_and_rename(")
        .expect("the writer's rename step")..];
    // The rename step takes its sync as a parameter, and the public writer gives it
    // `File::sync_all`. The order at run time is proven through that parameter beside the
    // writer (`the_file_is_synced_before_the_rename_and_the_folder_after_it`).
    assert!(
        writer
            .contains("write_atomic_steps(path, fill, File::sync_all, before_rename, sync_folder)")
    );
    assert!(staged.contains(".create_new(true).open(temp)?"));
    let synced = staged.find("sync_file(&file)?");
    assert!(synced.is_some() && synced < staged.find("fs::rename(temp, target)"));
    let model = include_str!("model/file.rs");
    let remotes = include_str!("remotes.rs");
    let backup = include_str!("backup.rs");

    assert!(model.contains("write_atomic(path, format!(\"{FILE_HEADER}{body}\").as_bytes())"));
    assert!(remotes.contains("write_atomic(&base.join(REMOTES_FILE), text.as_bytes())"));
    assert!(backup.contains("atomic_write::write_atomic_with(out,"));
    for source in [model, remotes, backup] {
        assert!(!source.contains("with_extension(\"tmp"));
        assert!(!source.contains(".toml.tmp"));
    }
}

/// Fails when the program warns about a log folder it cannot use more than once, or not at all.
#[test]
fn an_unusable_log_folder_is_warned_about_in_one_place() {
    let program = include_str!("../main.rs");

    assert_eq!(program.matches("the log file is off: {error}").count(), 1);
    let kept_for_later = "Err(error) => file_error = Some(error),";
    assert!(program.contains(kept_for_later));
}
