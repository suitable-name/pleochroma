//! Mutations of persisted settings, separate from the serialized fields.
use super::{
    AppSettings, DEFAULT_REMOTE_BATCH_LANES, LegacyWorkerMigration, UiMode, WorkerSettings,
    clamp_remote_batch_lanes, clamp_remote_preview_batch_size, migrate_legacy_workers,
};
use crate::settings::model::recent_files::{forget, record};
use pleochroma_editor::{
    metric_deltas::normalize_display_tilt_window_deg, preferences::normalize_ui_scale_percent,
};

impl AppSettings {
    /// The remote endpoint's connection settings, if one is configured -- what every
    /// render/library code path connects with.
    #[must_use]
    pub fn remote_worker(&self) -> Option<WorkerSettings> {
        self.remote.as_ref().map(|r| r.connection.clone())
    }

    /// Folds a legacy multi-worker `remote_workers` list into [`Self::remote`] -- see
    /// [`migrate_legacy_workers`]. Called by `settings::store::load_for_session` right
    /// after parsing; idempotent (a second call finds the legacy list empty).
    pub fn migrate_legacy_remote_workers(&mut self) -> Option<LegacyWorkerMigration> {
        migrate_legacy_workers(&mut self.legacy_remote_workers, &mut self.remote)
    }

    /// Sets [`Self::remote_batch_lanes`], limited to `1..=32` -- the only way the
    /// running app changes it.
    pub fn set_remote_batch_lanes(&mut self, lanes: u32) {
        self.remote_batch_lanes = clamp_remote_batch_lanes(lanes);
        self.remote_flags.remote_batch_lanes_user_set = true;
    }

    /// Takes back a chosen lane count: the usual number again, and the app decides how many
    /// to use from what the remote can do.
    pub const fn clear_remote_batch_lanes(&mut self) {
        self.remote_batch_lanes = DEFAULT_REMOTE_BATCH_LANES;
        self.remote_flags.remote_batch_lanes_user_set = false;
    }

    /// Sets [`Self::remote_preview_batch_size`], limited to `1..=32`.
    pub fn set_remote_preview_batch_size(&mut self, size: u32) {
        self.remote_preview_batch_size = clamp_remote_preview_batch_size(size);
    }

    /// Puts `path` in front of the list. The same file in another spelling (see
    /// `recent_files`) is replaced, so a file stands there once. The callers record design
    /// files (`.psdd`) only.
    pub fn record_recent_native_file(&mut self, path: String) {
        record(&mut self.recent_native_files, path);
    }

    /// Removes `path` from [`Self::recent_native_files`] (the startup offer's Discard), so it is
    /// neither offered at the next start nor listed under File > Open Recent. The file itself is
    /// not touched.
    pub fn forget_recent_native_file(&mut self, path: &str) {
        forget(&mut self.recent_native_files, path);
    }

    /// Whether the confirm prompt named `key` has been silenced -- see
    /// [`Self::suppressed_confirmations`]'s own doc comment.
    #[must_use]
    pub fn is_confirm_suppressed(&self, key: &str) -> bool {
        self.suppressed_confirmations.contains(key)
    }

    /// Silences the confirm prompt named `key` -- idempotent, like every other
    /// `BTreeSet::insert`.
    pub fn suppress_confirm(&mut self, key: impl Into<String>) {
        self.suppressed_confirmations.insert(key.into());
    }

    /// The settings of somebody who already uses the program and whose values could not be
    /// read: the defaults, with the Advanced interface and without the welcome tour.
    #[must_use]
    pub fn of_existing_install() -> Self {
        let mut settings = Self::default();
        settings.treat_as_existing_install();
        settings
    }

    /// Turns a brand-new-install default into an existing install's: the full (Advanced)
    /// interface and no welcome tour. Used when a settings file existed but could not be
    /// read -- its owner is not a newcomer, and must not lose their controls to a reset.
    pub const fn treat_as_existing_install(&mut self) {
        self.ui_mode = UiMode::Advanced;
        self.ui_flags.first_run_tour_done = true;
    }

    /// Sets [`Self::ui_scale_percent`] through the one rule for it: `0` or an offered
    /// percentage is kept, anything else becomes `0` (Automatic).
    pub fn set_ui_scale_percent(&mut self, percent: i32) {
        self.ui_scale_percent = normalize_ui_scale_percent(i64::from(percent));
    }

    /// Sets [`Self::tilt_average_range_deg`] through the one rule for it: an offered range
    /// (15, 20, 30, 45, 60 or 90) is kept, anything else becomes 90.
    pub fn set_tilt_average_range_deg(&mut self, degrees: i32) {
        self.tilt_average_range_deg = normalize_display_tilt_window_deg(i64::from(degrees));
    }

    /// "Reset tutorial progress": forgets every finished tutorial. The welcome tour has
    /// its own switch ([`Self::show_tour_again`]) and is left alone.
    pub fn reset_tutorials(&mut self) {
        self.tutorials_completed.clear();
    }

    /// "Show the welcome tour again": the next start-up (or the preferences action that
    /// asked for it) runs the tour once more.
    pub const fn show_tour_again(&mut self) {
        self.ui_flags.first_run_tour_done = false;
    }
}
