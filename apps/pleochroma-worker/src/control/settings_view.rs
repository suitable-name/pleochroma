//! The saved settings as the status carries them, and which of them differ from what runs.
//!
//! The settings file can change while the coordinator runs; some values reach the running
//! coordinator at once, others only at the next start. [`differing`] compares every saved
//! value with the value in force and lists the ones that are not the same, so a window can
//! say "restart to apply" without guessing. The display name is read live by the status, so
//! it never differs.

use super::status::ServeInfo;
use crate::{serve::ServeCore, settings::CoordinatorSettings};
use pleochroma_net::admin::status::{CoordinatorStatus, RenderMode, SettingField, SettingsPatch};

/// What a running job scheduler is using, when there is one: whole-image seconds, whole-image
/// pixel samples and jobs per viewer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveJobConfig {
    /// Seconds below which a whole-image render stays on one computer.
    pub whole_image_secs: f64,
    /// The same decision by width x height x samples.
    pub whole_image_pixel_samples: u64,
    /// Jobs one device may have at once.
    pub jobs_per_viewer: u32,
}

/// Fills the saved settings and the list of those that differ into `status`; both stay empty
/// when no settings file is loaded (a headless `serve` has none).
pub fn fill(status: &mut CoordinatorStatus, handle: &ServeCore) {
    if crate::settings::settings_file().is_none() {
        return;
    }
    let saved = crate::settings::current();
    #[cfg(feature = "worker")]
    let live_job = handle.coordinator.as_ref().map(|coordinator| {
        let config = coordinator.job_config();
        LiveJobConfig {
            whole_image_secs: config.whole_image_secs,
            whole_image_pixel_samples: config.whole_image_pixel_samples,
            jobs_per_viewer: config.jobs_per_viewer,
        }
    });
    #[cfg(not(feature = "worker"))]
    let live_job = None;
    // The own lane as it is now: a lane switched while running is not waiting for a restart.
    let running = super::live_lane::running_info(handle);
    status.settings_differ = differing(
        &saved,
        &running,
        live_job,
        status.jobs_summary.retention_secs,
    );
    status.saved_settings = Some(saved_patch(&saved));
}

/// The saved settings as a patch with every field set.
#[must_use]
pub fn saved_patch(saved: &CoordinatorSettings) -> SettingsPatch {
    SettingsPatch {
        max_job_memory_mib: Some(saved.max_job_memory_mib),
        whole_image_seconds: Some(saved.whole_image_seconds),
        whole_image_pixels: Some(saved.whole_image_pixels),
        jobs_per_device: Some(saved.jobs_per_device),
        interactive_workers: Some(saved.interactive_workers),
        pinned_worker: Some(saved.pinned_worker.clone()),
        network_compression: Some(saved.network_compression),
        accept_render_computers: Some(saved.sharing.accept_render_computers),
        cpu_threads: Some(saved.cpu_threads),
        job_retention_days: Some(saved.job_retention_days),
        cache_size_mib: Some(saved.cache_size_mib),
        allow_pairing: Some(saved.security.allow_pairing),
        discovery: Some(saved.security.discovery),
        render_enabled: Some(saved.wizard.render),
        render_mode: Some(RenderMode::from(saved.render_mode)),
        render_threads: Some(saved.render_threads),
        display_name: Some(saved.display_name()),
    }
}

/// The saved settings whose value is not the one in force.
///
/// `live_job` is what the job scheduler uses now (when there is one; else the start-up values
/// of `info` count) and `retention_secs` what the job store keeps results for (`None` without
/// a job store: then the retention is not compared). The cache size is compared only when
/// an asset cache opened.
#[must_use]
pub fn differing(
    saved: &CoordinatorSettings,
    info: &ServeInfo,
    live_job: Option<LiveJobConfig>,
    retention_secs: Option<u64>,
) -> Vec<SettingField> {
    let run = &info.running;
    let job = live_job.unwrap_or(LiveJobConfig {
        whole_image_secs: run.whole_image_secs,
        whole_image_pixel_samples: run.whole_image_pixel_samples,
        jobs_per_viewer: run.jobs_per_viewer,
    });
    let pinned = Some(saved.pinned_worker.trim().to_owned()).filter(|name| !name.is_empty());
    let threads_field = if saved.render_threads == 0 {
        SettingField::CpuThreads
    } else {
        SettingField::RenderThreads
    };
    let checks = [
        (
            SettingField::MaxJobMemory,
            saved.max_job_memory_mib != run.max_job_memory_mib,
        ),
        (
            SettingField::WholeImageSeconds,
            f64::from(saved.whole_image_seconds).to_bits() != job.whole_image_secs.to_bits(),
        ),
        (
            SettingField::WholeImagePixels,
            saved.whole_image_pixels != job.whole_image_pixel_samples,
        ),
        (
            SettingField::JobsPerDevice,
            saved.jobs_per_device.max(1) != job.jobs_per_viewer,
        ),
        (
            SettingField::InteractiveWorkers,
            saved.interactive_workers != run.interactive_workers,
        ),
        (
            SettingField::PinnedWorker,
            pinned != run.pin_interactive_worker,
        ),
        (
            SettingField::NetworkCompression,
            saved.payload_encoding() != run.payload_encoding,
        ),
        (
            SettingField::AcceptRenderComputers,
            saved.sharing.accept_render_computers != run.accept_render_computers,
        ),
        (threads_field, saved.lane_threads() != info.threads),
        (
            SettingField::JobRetentionDays,
            retention_secs.is_some_and(|secs| u64::from(saved.job_retention_days) * 86_400 != secs),
        ),
        (
            SettingField::CacheSize,
            run.cache_mib
                .is_some_and(|mib| u64::from(saved.cache_size_mib) != mib),
        ),
        (
            SettingField::AllowPairing,
            info.access.encrypted && saved.security.allow_pairing != info.access.allow_pairing,
        ),
        (
            SettingField::Discovery,
            saved.security.discovery != run.discovery_requested,
        ),
        (
            SettingField::RenderEnabled,
            saved.wizard.render != info.render,
        ),
        (
            SettingField::RenderMode,
            saved.compute_mode() != info.compute_mode,
        ),
    ];
    let mut out: Vec<SettingField> = checks
        .into_iter()
        .filter_map(|(field, differs)| differs.then_some(field))
        .collect();
    // The list follows the order of the patch fields.
    out.sort_by_key(|field| SettingField::ALL.iter().position(|f| f == field));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cli::ComputeMode,
        settings::{RenderChoice, SecuritySwitches, SharingSwitches, WizardSwitches},
    };
    use pleochroma_net::admin::status::NetworkCompression;
    use std::path::{Path, PathBuf};

    fn info_for(saved: &CoordinatorSettings) -> ServeInfo {
        let args = saved
            .serve_args(Path::new("data"))
            .expect("the defaults make serve arguments");
        let mut info = ServeInfo::new(&args, PathBuf::from("library.sqlite"), false, false);
        info.running.discovery_requested = saved.security.discovery;
        info
    }

    #[test]
    fn the_saved_patch_sets_every_field() {
        let saved = CoordinatorSettings {
            pinned_worker: "garage".to_owned(),
            wizard: WizardSwitches {
                render: true,
                ..WizardSwitches::default()
            },
            render_mode: RenderChoice::Cpu,
            name: "Studio".to_owned(),
            ..CoordinatorSettings::default()
        };
        let patch = saved_patch(&saved);
        assert_eq!(patch.pinned_worker.as_deref(), Some("garage"));
        assert_eq!(patch.render_enabled, Some(true));
        assert_eq!(patch.render_mode, Some(RenderMode::CpuOnly));
        assert_eq!(patch.display_name.as_deref(), Some("Studio"));
        assert_eq!(patch.job_retention_days, Some(saved.job_retention_days));
        assert_eq!(patch.cache_size_mib, Some(saved.cache_size_mib));
        assert!(patch.network_compression.is_some() && patch.cpu_threads.is_some());
        assert!(patch.interactive_workers.is_some() && patch.render_threads.is_some());
    }

    #[test]
    fn saved_settings_equal_to_the_running_ones_differ_in_nothing() {
        let saved = CoordinatorSettings::default();
        let mut info = info_for(&saved);
        assert_eq!(
            differing(&saved, &info, None, None),
            [] as [SettingField; 0]
        );
        info.running.cache_mib = Some(u64::from(saved.cache_size_mib));
        let retention = u64::from(saved.job_retention_days) * 86_400;
        assert_eq!(
            differing(&saved, &info, None, Some(retention)),
            [] as [SettingField; 0]
        );
    }

    #[test]
    fn each_changed_saved_value_is_listed_in_patch_order() {
        let running = CoordinatorSettings::default();
        let info = info_for(&running);
        let saved = CoordinatorSettings {
            max_job_memory_mib: running.max_job_memory_mib + 1,
            whole_image_seconds: running.whole_image_seconds + 3,
            whole_image_pixels: running.whole_image_pixels + 1,
            jobs_per_device: running.jobs_per_device + 1,
            interactive_workers: 0,
            pinned_worker: " garage ".to_owned(),
            network_compression: NetworkCompression::Off,
            sharing: SharingSwitches {
                accept_render_computers: false,
                ..SharingSwitches::default()
            },
            render_threads: 3,
            security: SecuritySwitches {
                allow_pairing: false,
                discovery: false,
                ..SecuritySwitches::default()
            },
            wizard: WizardSwitches {
                render: true,
                ..WizardSwitches::default()
            },
            render_mode: RenderChoice::Cpu,
            ..running
        };
        let list = differing(&saved, &info, None, None);
        assert_eq!(
            list,
            vec![
                SettingField::MaxJobMemory,
                SettingField::WholeImageSeconds,
                SettingField::WholeImagePixels,
                SettingField::JobsPerDevice,
                SettingField::InteractiveWorkers,
                SettingField::PinnedWorker,
                SettingField::NetworkCompression,
                SettingField::AcceptRenderComputers,
                SettingField::AllowPairing,
                SettingField::Discovery,
                SettingField::RenderEnabled,
                SettingField::RenderMode,
                SettingField::RenderThreads,
            ]
        );
        assert_eq!(info.compute_mode, ComputeMode::Hybrid);
    }

    #[test]
    fn the_retention_and_the_cache_are_compared_only_when_known() {
        let running = CoordinatorSettings::default();
        let mut info = info_for(&running);
        let saved = CoordinatorSettings {
            job_retention_days: running.job_retention_days + 1,
            cache_size_mib: running.cache_size_mib + 1,
            cpu_threads: 2,
            ..running.clone()
        };
        assert_eq!(
            differing(&saved, &info, None, None),
            vec![SettingField::CpuThreads]
        );
        let retention = u64::from(running.job_retention_days) * 86_400;
        assert_eq!(
            differing(&saved, &info, None, Some(retention)),
            vec![SettingField::CpuThreads, SettingField::JobRetentionDays]
        );
        info.running.cache_mib = Some(u64::from(running.cache_size_mib));
        assert_eq!(
            differing(&saved, &info, None, None),
            vec![SettingField::CpuThreads, SettingField::CacheSize]
        );
        assert_eq!(
            differing(&saved, &info, None, Some(retention)),
            vec![
                SettingField::CpuThreads,
                SettingField::JobRetentionDays,
                SettingField::CacheSize,
            ]
        );
    }

    #[test]
    fn a_live_job_config_wins_over_the_start_up_values() {
        let running = CoordinatorSettings::default();
        let info = info_for(&running);
        let live = LiveJobConfig {
            whole_image_secs: 40.0,
            whole_image_pixel_samples: running.whole_image_pixels,
            jobs_per_viewer: running.jobs_per_device,
        };
        assert_eq!(
            differing(&running, &info, Some(live), None),
            vec![SettingField::WholeImageSeconds]
        );
        let same = LiveJobConfig {
            whole_image_secs: f64::from(running.whole_image_seconds),
            ..live
        };
        assert_eq!(
            differing(&running, &info, Some(same), None),
            [] as [SettingField; 0]
        );
    }

    /// The list is computed from the settings and the running
    /// state each time, with no latch. A restart-only setting that is changed is listed; a
    /// restart takes the saved values and the list is empty; saving the old value back empties
    /// it too.
    #[test]
    fn a_restart_takes_the_saved_values_and_the_list_empties() {
        let running = CoordinatorSettings::default();
        let before = info_for(&running);
        let saved = CoordinatorSettings {
            max_job_memory_mib: running.max_job_memory_mib + 1,
            interactive_workers: 0,
            sharing: SharingSwitches {
                accept_render_computers: false,
                ..SharingSwitches::default()
            },
            security: SecuritySwitches {
                allow_pairing: false,
                ..SecuritySwitches::default()
            },
            ..running.clone()
        };
        let listed = differing(&saved, &before, None, None);
        assert_eq!(
            listed,
            vec![
                SettingField::MaxJobMemory,
                SettingField::InteractiveWorkers,
                SettingField::AcceptRenderComputers,
                SettingField::AllowPairing,
            ],
            "the changed restart-only settings are listed"
        );
        assert_eq!(
            differing(&saved, &before, None, None),
            listed,
            "asking again gives the same answer"
        );

        let after_restart = info_for(&saved);
        assert!(
            differing(&saved, &after_restart, None, None).is_empty(),
            "a restart runs the saved values"
        );
        assert!(
            differing(&running, &before, None, None).is_empty(),
            "the old value saved back leaves nothing waiting"
        );
    }

    /// The status of a running coordinator with a settings file loaded carries the saved
    /// settings and lists the restart-only setting that was saved with another value than the
    /// one running; saving the running value back empties the entry again. Fails when `fill`
    /// does not set `settings_differ` or `saved_settings`. Runs in every build: the status and
    /// the settings do not need the worker.
    #[test]
    fn the_status_lists_a_saved_restart_only_setting_and_carries_the_saved_values() {
        use crate::{
            control::status::status,
            test_support::{TempDir, args::insecure_args},
        };
        let dir = TempDir::new("settings-view-status");
        let _store = crate::settings::init_for_test(dir.join("coordinator.toml"));
        let handle = crate::serve::start_headless(&insecure_args(dir.join("absent.sqlite")))
            .expect("the coordinator starts");
        let running = handle.running_info().running.max_job_memory_mib;

        crate::settings::update(|saved| saved.max_job_memory_mib = running)
            .expect("the settings are saved");
        let same = status(&handle);
        assert!(
            !same.settings_differ.contains(&SettingField::MaxJobMemory),
            "{:?}",
            same.settings_differ
        );
        assert_eq!(
            same.saved_settings
                .expect("the saved values")
                .max_job_memory_mib,
            Some(running)
        );

        crate::settings::update(|saved| saved.max_job_memory_mib = running + 1)
            .expect("the settings are saved");
        let changed = status(&handle);
        assert!(
            changed
                .settings_differ
                .contains(&SettingField::MaxJobMemory),
            "{:?}",
            changed.settings_differ
        );
        assert_eq!(
            changed
                .saved_settings
                .expect("the saved values")
                .max_job_memory_mib,
            Some(running + 1)
        );
        assert!(
            handle
                .shutdown(std::time::Duration::from_secs(10))
                .is_clean()
        );
    }

    /// The retention the running job store keeps results for is compared with the saved one, so
    /// a saved value that differs is listed as waiting for a restart. Fails when `fill` stops
    /// handing the store's retention to the comparison.
    #[cfg(feature = "worker")]
    #[test]
    fn a_saved_retention_that_differs_from_the_running_store_is_listed() {
        use crate::{
            control::status::status,
            jobs::Limits,
            test_support::{TempDir, args::insecure_args},
        };
        let dir = TempDir::new("settings-view-retention");
        let _store = crate::settings::init_for_test(dir.join("coordinator.toml"));
        let mut args = insecure_args(dir.join("absent.sqlite"));
        args.render = true;
        args.compute_mode = ComputeMode::OnlyCpu;
        let handle = crate::serve::start_headless(&args).expect("the coordinator starts");
        let kept = status(&handle)
            .jobs_summary
            .retention_secs
            .expect("the job store is open");
        assert_eq!(
            u64::try_from(Limits::default().retention_secs),
            Ok(kept),
            "the settings file holds the default retention"
        );
        let days = u32::try_from(kept / 86_400).expect("a retention in days");

        crate::settings::update(|saved| saved.job_retention_days = days)
            .expect("the settings are saved");
        let same = status(&handle).settings_differ;
        assert!(!same.contains(&SettingField::JobRetentionDays), "{same:?}");

        crate::settings::update(|saved| saved.job_retention_days = days + 1)
            .expect("the settings are saved");
        let changed = status(&handle).settings_differ;
        assert!(
            changed.contains(&SettingField::JobRetentionDays),
            "{changed:?}"
        );
        assert!(
            handle
                .shutdown(std::time::Duration::from_secs(10))
                .is_clean()
        );
    }

    #[cfg(feature = "worker")]
    #[test]
    fn the_status_compares_the_cap_of_the_cache_that_opened() {
        use crate::{
            assets::configured_location,
            control::status::status,
            test_support::{TempDir, args::insecure_args},
        };
        use std::{fs, time::Duration};

        let dir = TempDir::new("settings-view-cache-cap");
        let _store = crate::settings::init_for_test(dir.join("coordinator.toml"));
        let anchor = dir.join("absent.sqlite");
        let cache_dir = dir.join("cache");
        let blocked = dir.join("blocked");
        fs::write(&blocked, b"an occupied cache path").expect("the cache path is occupied");
        let mut args = insecure_args(anchor.clone());
        args.asset_cache_dir = Some(cache_dir.clone());
        let (_, cap) = configured_location(Some(&cache_dir), &anchor);
        let mib = cap / (1024 * 1024);
        let saved_mib = if mib == 2048 { 2049 } else { 2048 };

        let available = crate::serve::start_headless(&args).expect("the coordinator starts");
        assert!(cache_dir.is_dir());
        assert_eq!(available.running_info().running.cache_mib, Some(mib));
        crate::settings::update(|saved| saved.cache_size_mib = saved_mib)
            .expect("the settings are saved");
        let running = status(&available);
        assert!(running.settings_differ.contains(&SettingField::CacheSize));
        assert_eq!(
            running
                .saved_settings
                .expect("the saved values")
                .cache_size_mib,
            Some(saved_mib)
        );
        assert!(available.shutdown(Duration::from_secs(10)).is_clean());

        args.asset_cache_dir = Some(blocked);
        let unavailable = crate::serve::start_headless(&args).expect("the coordinator starts");
        assert_eq!(unavailable.running_info().running.cache_mib, None);
        let running = status(&unavailable);
        assert!(!running.settings_differ.contains(&SettingField::CacheSize));
        assert_eq!(
            running
                .saved_settings
                .expect("the saved values")
                .cache_size_mib,
            Some(saved_mib)
        );
        assert!(unavailable.shutdown(Duration::from_secs(10)).is_clean());
    }

    #[test]
    fn pairing_is_not_compared_without_encryption() {
        let running = CoordinatorSettings::default();
        let mut info = info_for(&running);
        info.access.encrypted = false;
        info.access.allow_pairing = false;
        assert_eq!(
            differing(&running, &info, None, None),
            [] as [SettingField; 0]
        );
    }
}
