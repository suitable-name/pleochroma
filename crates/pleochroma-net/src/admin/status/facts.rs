//! Small typed facts of the coordinator status that a window would otherwise read back from
//! display text: the kind of a render route, the accepted client certificates and the name of
//! a setting.

use serde::{Deserialize, Serialize};

/// Which client certificates the coordinator lets in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientCertificates {
    /// Only devices on the allowlist (the normal mode).
    #[default]
    Allowlisted,
    /// Any client certificate of the right role is accepted and the allowlist is skipped.
    AnyAccepted,
}

/// Who traces a render, as a kind (the text of the route is for display only).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RouteKind {
    /// Only this computer's own render lane.
    #[default]
    ThisComputer,
    /// Joined render computers only.
    RenderComputers,
    /// This computer's own lane and joined render computers together.
    ThisComputerAndRenderComputers,
}

impl RouteKind {
    /// True when this computer's own render lane takes part.
    #[must_use]
    pub const fn uses_this_computer(self) -> bool {
        matches!(
            self,
            Self::ThisComputer | Self::ThisComputerAndRenderComputers
        )
    }
}

/// One setting a remote administrator may change: one entry for each field of
/// [`super::SettingsPatch`], in the same order.
///
/// [`super::CoordinatorStatus::settings_differ`] lists the settings whose saved value is not the
/// one the running coordinator uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SettingField {
    /// `max_job_memory_mib`.
    MaxJobMemory,
    /// `whole_image_seconds`.
    WholeImageSeconds,
    /// `whole_image_pixels`.
    WholeImagePixels,
    /// `jobs_per_device`.
    JobsPerDevice,
    /// `interactive_workers`.
    InteractiveWorkers,
    /// `pinned_worker`.
    PinnedWorker,
    /// `network_compression`.
    NetworkCompression,
    /// `accept_render_computers`.
    AcceptRenderComputers,
    /// `cpu_threads`.
    CpuThreads,
    /// `job_retention_days`.
    JobRetentionDays,
    /// `cache_size_mib`.
    CacheSize,
    /// `allow_pairing`.
    AllowPairing,
    /// `discovery`.
    Discovery,
    /// `render_enabled`.
    RenderEnabled,
    /// `render_mode`.
    RenderMode,
    /// `render_threads`.
    RenderThreads,
    /// `display_name`.
    DisplayName,
}

impl SettingField {
    /// Every setting, in the order of the fields of [`super::SettingsPatch`].
    pub const ALL: [Self; 17] = [
        Self::MaxJobMemory,
        Self::WholeImageSeconds,
        Self::WholeImagePixels,
        Self::JobsPerDevice,
        Self::InteractiveWorkers,
        Self::PinnedWorker,
        Self::NetworkCompression,
        Self::AcceptRenderComputers,
        Self::CpuThreads,
        Self::JobRetentionDays,
        Self::CacheSize,
        Self::AllowPairing,
        Self::Discovery,
        Self::RenderEnabled,
        Self::RenderMode,
        Self::RenderThreads,
        Self::DisplayName,
    ];
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            ActiveRender, CoordinatorState, CoordinatorStatus, JobsSummary, LibraryStatus,
            NetworkCompression, RenderComputerStatus, RenderHardware, RenderKind, RenderMode,
            SettingsPatch, WorkerId,
        },
        *,
    };

    /// A status with every field of this protocol round set to a value that is not the default.
    fn full_status() -> CoordinatorStatus {
        let mut status =
            CoordinatorStatus::minimal("Studio PC", "0.12.0", 49, CoordinatorState::Running);
        status.now = 1_700_000_500;
        status.client_certificates = ClientCertificates::AnyAccepted;
        status.library = LibraryStatus {
            path: Some("D:/Gems/facet_diagrams.sqlite".to_string()),
            designs: Some(4812),
            read_only: true,
            problem: Some("The file is locked by another program.".to_string()),
        };
        status.jobs_summary = JobsSummary {
            retention_days: Some(7),
            retention_secs: Some(7 * 86_400),
            stored: 3,
            max_jobs: 256,
            max_active_per_owner: 8,
            used_bytes: 12_345,
            limit_bytes: Some(8 << 30),
            folder: "D:/jobs".to_string(),
        };
        status.saved_settings = Some(SettingsPatch {
            max_job_memory_mib: Some(2048),
            whole_image_seconds: Some(30),
            whole_image_pixels: Some(1 << 24),
            jobs_per_device: Some(2),
            interactive_workers: Some(3),
            pinned_worker: Some("garage".to_string()),
            network_compression: Some(NetworkCompression::Fast),
            accept_render_computers: Some(true),
            cpu_threads: Some(8),
            job_retention_days: Some(14),
            cache_size_mib: Some(4096),
            allow_pairing: Some(false),
            discovery: Some(true),
            render_enabled: Some(true),
            render_mode: Some(RenderMode::GpuOnly),
            render_threads: Some(4),
            display_name: Some("Studio PC".to_string()),
        });
        status.settings_differ = SettingField::ALL.to_vec();
        status.render_computers.push(RenderComputerStatus {
            id: WorkerId(3),
            name: "garage-rig".to_string(),
            fingerprint: "cd".repeat(32),
            own_lane: false,
            hardware: RenderHardware::Gpu,
            hardware_name: "RTX 4070".to_string(),
            threads: 24,
            slots: 2,
            busy: 1,
            rate: Some(12.123_456_789_012_345),
            platform: "Worker".to_string(),
            connected_since: Some(1_700_000_100),
            activity: "Rendering".to_string(),
            address: Some("192.168.178.40".to_string()),
            source_differs: true,
        });
        status.renders.push(ActiveRender {
            id: 7,
            device: "Phone 1".to_string(),
            fingerprint: "ab".repeat(32),
            kind: RenderKind::FinalImage,
            engine: "Path-Traced".to_string(),
            width: 1920,
            height: 1080,
            samples_done: 128,
            samples_target: Some(512),
            started_unix: 1_700_000_300,
            route: "This computer + 1 render computer".to_string(),
            route_kind: RouteKind::ThisComputerAndRenderComputers,
            rate_mps: Some(4.2),
            preparing: Some((12, 40)),
        });
        status
    }

    #[test]
    fn every_new_status_field_round_trips_through_postcard_and_json() {
        let status = full_status();
        let bytes = postcard::to_allocvec(&status).unwrap();
        let back: CoordinatorStatus = postcard::from_bytes(&bytes).unwrap();
        assert_eq!(back, status);
        assert_eq!(back.now, 1_700_000_500);
        assert_eq!(back.client_certificates, ClientCertificates::AnyAccepted);
        assert_eq!(
            back.library.problem.as_deref(),
            Some("The file is locked by another program.")
        );
        assert_eq!(back.jobs_summary.retention_secs, Some(7 * 86_400));
        assert_eq!(back.jobs_summary.max_active_per_owner, 8);
        assert_eq!(back.settings_differ.len(), SettingField::ALL.len());
        assert_eq!(
            back.render_computers[0].rate,
            Some(12.123_456_789_012_345),
            "the rate keeps every bit of an f64"
        );
        assert_eq!(
            back.renders[0].route_kind,
            RouteKind::ThisComputerAndRenderComputers
        );
        let text = serde_json::to_string(&status).unwrap();
        assert_eq!(
            serde_json::from_str::<CoordinatorStatus>(&text).unwrap(),
            status
        );
    }

    /// A reader that does not send the new fields must not decode a status as one: they are
    /// positional parts of the snapshot like every other field.
    #[test]
    fn a_status_without_a_new_field_does_not_decode() {
        for key in ["now", "client_certificates", "settings_differ"] {
            let mut value = serde_json::to_value(full_status()).unwrap();
            value.as_object_mut().unwrap().remove(key);
            assert!(
                serde_json::from_value::<CoordinatorStatus>(value).is_err(),
                "{key} is required"
            );
        }
    }

    #[test]
    fn a_new_status_has_no_saved_settings_and_no_difference() {
        let minimal = CoordinatorStatus::minimal("A", "0.12.0", 49, CoordinatorState::Running);
        assert_eq!(minimal.saved_settings, None);
        assert_eq!(minimal.settings_differ, [] as [SettingField; 0]);
        assert_eq!(minimal.now, 0);
        assert_eq!(minimal.client_certificates, ClientCertificates::Allowlisted);
        assert_eq!(minimal.library.problem, None);
    }

    #[test]
    fn both_certificate_modes_round_trip() {
        for mode in [
            ClientCertificates::Allowlisted,
            ClientCertificates::AnyAccepted,
        ] {
            let mut status =
                CoordinatorStatus::minimal("A", "0.12.0", 49, CoordinatorState::Running);
            status.client_certificates = mode;
            let bytes = postcard::to_allocvec(&status).unwrap();
            let back: CoordinatorStatus = postcard::from_bytes(&bytes).unwrap();
            assert_eq!(back.client_certificates, mode);
            let text = serde_json::to_string(&status).unwrap();
            let again: CoordinatorStatus = serde_json::from_str(&text).unwrap();
            assert_eq!(again.client_certificates, mode);
        }
    }

    #[test]
    fn route_kind_says_whether_this_computer_takes_part() {
        assert!(RouteKind::ThisComputer.uses_this_computer());
        assert!(RouteKind::ThisComputerAndRenderComputers.uses_this_computer());
        assert!(!RouteKind::RenderComputers.uses_this_computer());
        for kind in [
            RouteKind::ThisComputer,
            RouteKind::RenderComputers,
            RouteKind::ThisComputerAndRenderComputers,
        ] {
            let bytes = postcard::to_allocvec(&kind).unwrap();
            assert_eq!(postcard::from_bytes::<RouteKind>(&bytes).unwrap(), kind);
        }
    }

    /// `SettingField::ALL` has one entry per field of the patch: setting every field of a patch
    /// to something and clearing it again leaves nothing out.
    #[test]
    fn the_setting_list_has_one_entry_per_patch_field() {
        let mut seen = std::collections::HashSet::new();
        for field in SettingField::ALL {
            assert!(seen.insert(field), "{field:?} is listed twice");
        }
        assert_eq!(seen.len(), 17);
        let full = full_status().saved_settings.unwrap();
        let json = serde_json::to_value(&full).unwrap();
        assert_eq!(
            json.as_object().unwrap().len(),
            SettingField::ALL.len(),
            "a field was added to the patch without a SettingField"
        );
    }
}
