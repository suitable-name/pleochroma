//! The settings a remote administrator may change.

use super::snapshot::RenderMode;
use serde::{Deserialize, Serialize};

/// How a render computer is told to compress network traffic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NetworkCompression {
    /// The coordinator's default (zstd).
    Default,
    /// Faster, larger (lz4), for gigabit networks.
    Fast,
    /// None.
    Off,
}

/// A change to the coordinator's safe settings.
///
/// Every field is optional: `None` leaves the setting as it is. The ranges and text rules are
/// checked by [`crate::admin::validate::patch`], which the coordinator calls before it applies
/// a patch; this type holds none of them.
///
/// Never remote: network, port and bind changes, the remote-administration switch, CA
/// reset, rotating the issuing secret, backup export. They are deliberately not fields.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsPatch {
    // Performance
    /// Most memory one job may use, in MiB.
    pub max_job_memory_mib: Option<u32>,
    /// Longest a whole-image render may take, in seconds, before it is split.
    pub whole_image_seconds: Option<u32>,
    /// Most pixels of a whole-image render before it is split.
    pub whole_image_pixels: Option<u64>,
    /// Jobs one device may have at once.
    pub jobs_per_device: Option<u32>,
    /// Render computers used for live previews.
    pub interactive_workers: Option<u32>,
    /// A render computer name pinned for live previews; an empty string clears the pin.
    pub pinned_worker: Option<String>,
    /// Network compression.
    pub network_compression: Option<NetworkCompression>,
    /// Whether render computers may join.
    pub accept_render_computers: Option<bool>,
    /// CPU threads for rendering (0 = automatic).
    pub cpu_threads: Option<u32>,
    // Storage
    /// Days a finished job's result is kept.
    pub job_retention_days: Option<u32>,
    /// Size of the asset cache, in MiB.
    pub cache_size_mib: Option<u32>,
    // Security and discovery
    /// Whether new devices may pair.
    pub allow_pairing: Option<bool>,
    /// Whether the coordinator announces itself on the network.
    pub discovery: Option<bool>,
    // Render on this computer
    /// Whether the own render lane is on.
    pub render_enabled: Option<bool>,
    /// The own lane's mode.
    pub render_mode: Option<RenderMode>,
    /// CPU threads of the own lane (0 = automatic).
    pub render_threads: Option<u32>,
    // General
    /// The display name.
    pub display_name: Option<String>,
}

impl SettingsPatch {
    /// True if no field is set (applying it changes nothing).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// True if any field is set besides those a running coordinator takes at once.
    ///
    /// Those are `whole_image_seconds`, `whole_image_pixels`, `jobs_per_device` and the own
    /// render lane (`render_enabled`, `render_mode`, `render_threads`, `cpu_threads`). A
    /// coordinator with no settings file can apply a patch only when this is false.
    #[must_use]
    pub fn sets_restart_fields(&self) -> bool {
        let mut rest = self.clone();
        rest.whole_image_seconds = None;
        rest.whole_image_pixels = None;
        rest.jobs_per_device = None;
        rest.render_enabled = None;
        rest.render_mode = None;
        rest.render_threads = None;
        rest.cpu_threads = None;
        !rest.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_patch_round_trips_and_default_is_empty() {
        assert!(SettingsPatch::default().is_empty());
        let patch = SettingsPatch {
            max_job_memory_mib: Some(4096),
            pinned_worker: Some(String::new()),
            network_compression: Some(NetworkCompression::Fast),
            job_retention_days: Some(7),
            allow_pairing: Some(false),
            render_mode: Some(RenderMode::CpuOnly),
            render_threads: Some(8),
            display_name: Some("Studio PC".to_string()),
            ..SettingsPatch::default()
        };
        assert!(!patch.is_empty());
        let text = serde_json::to_string(&patch).unwrap();
        assert_eq!(serde_json::from_str::<SettingsPatch>(&text).unwrap(), patch);
        let bytes = postcard::to_allocvec(&patch).unwrap();
        assert_eq!(
            postcard::from_bytes::<SettingsPatch>(&bytes).unwrap(),
            patch
        );
    }

    #[test]
    fn only_the_fields_a_running_coordinator_takes_at_once_need_no_restart() {
        let live = SettingsPatch {
            whole_image_seconds: Some(60),
            whole_image_pixels: Some(1 << 20),
            jobs_per_device: Some(4),
            ..SettingsPatch::default()
        };
        assert!(!live.sets_restart_fields());
        let lane = SettingsPatch {
            render_enabled: Some(true),
            render_mode: Some(RenderMode::CpuOnly),
            render_threads: Some(2),
            cpu_threads: Some(2),
            ..live.clone()
        };
        assert!(!lane.sets_restart_fields());
        let with_name = SettingsPatch {
            display_name: Some("Studio PC".to_string()),
            ..live
        };
        assert!(with_name.sets_restart_fields());
    }
}
