//! Changing settings with a patch, and naming what a change touched.

use super::CoordinatorSettings;
use pleochroma_net::admin::status::SettingsPatch;

impl CoordinatorSettings {
    /// The settings after `patch`: every set field is validated first, and nothing changes on an
    /// error. The coordinator applies this to a patch from the window or from another computer.
    ///
    /// # Errors
    ///
    /// A message in plain words naming the field and its range.
    pub fn with_patch(&self, patch: &SettingsPatch) -> Result<Self, String> {
        let mut next = self.clone();
        if let Some(v) = patch.max_job_memory_mib {
            next.max_job_memory_mib = v;
        }
        if let Some(v) = patch.whole_image_seconds {
            next.whole_image_seconds = v;
        }
        if let Some(v) = patch.whole_image_pixels {
            next.whole_image_pixels = v;
        }
        if let Some(v) = patch.jobs_per_device {
            next.jobs_per_device = v;
        }
        if let Some(v) = patch.interactive_workers {
            next.interactive_workers = v;
        }
        if let Some(v) = &patch.pinned_worker {
            v.trim().clone_into(&mut next.pinned_worker);
        }
        if let Some(v) = patch.network_compression {
            next.network_compression = v;
        }
        if let Some(v) = patch.accept_render_computers {
            next.sharing.accept_render_computers = v;
        }
        if let Some(v) = patch.cpu_threads {
            next.cpu_threads = v;
        }
        if let Some(v) = patch.job_retention_days {
            next.job_retention_days = v;
        }
        if let Some(v) = patch.cache_size_mib {
            next.cache_size_mib = v;
        }
        if let Some(v) = patch.allow_pairing {
            next.security.allow_pairing = v;
        }
        if let Some(v) = patch.discovery {
            next.security.discovery = v;
        }
        if let Some(v) = patch.render_enabled {
            next.wizard.render = v;
        }
        if let Some(v) = patch.render_mode {
            next.render_mode = v.into();
        }
        if let Some(v) = patch.render_threads {
            next.render_threads = v;
        }
        if let Some(v) = &patch.display_name {
            // A blank name means "use the computer's own name": none is saved.
            v.trim().clone_into(&mut next.name);
        }
        next.validate()?;
        Ok(next)
    }

    /// A patch that sets the same fields as `patch`, to the values these settings hold: what
    /// was saved, not what was asked (the saved name is trimmed, a value that was refused or
    /// replaced by an earlier change is the one in the file). The running coordinator applies
    /// this, so it follows the file.
    #[must_use]
    pub fn committed_patch(&self, patch: &SettingsPatch) -> SettingsPatch {
        SettingsPatch {
            max_job_memory_mib: patch.max_job_memory_mib.map(|_| self.max_job_memory_mib),
            whole_image_seconds: patch.whole_image_seconds.map(|_| self.whole_image_seconds),
            whole_image_pixels: patch.whole_image_pixels.map(|_| self.whole_image_pixels),
            jobs_per_device: patch.jobs_per_device.map(|_| self.jobs_per_device),
            interactive_workers: patch.interactive_workers.map(|_| self.interactive_workers),
            pinned_worker: patch
                .pinned_worker
                .as_ref()
                .map(|_| self.pinned_worker.clone()),
            network_compression: patch.network_compression.map(|_| self.network_compression),
            accept_render_computers: patch
                .accept_render_computers
                .map(|_| self.sharing.accept_render_computers),
            cpu_threads: patch.cpu_threads.map(|_| self.cpu_threads),
            job_retention_days: patch.job_retention_days.map(|_| self.job_retention_days),
            cache_size_mib: patch.cache_size_mib.map(|_| self.cache_size_mib),
            allow_pairing: patch.allow_pairing.map(|_| self.security.allow_pairing),
            discovery: patch.discovery.map(|_| self.security.discovery),
            render_enabled: patch.render_enabled.map(|_| self.wizard.render),
            render_mode: patch.render_mode.map(|_| self.render_mode.into()),
            render_threads: patch.render_threads.map(|_| self.render_threads),
            display_name: patch.display_name.as_ref().map(|_| self.name.clone()),
        }
    }

    /// The groups of settings that differ between `self` and `other`, for the activity line
    /// ("performance, storage"). `"settings"` when none of the groups differ.
    #[must_use]
    pub fn summary_of_change(&self, other: &Self) -> String {
        let groups = [
            ("general", self.general_differs(other)),
            ("network", self.network_differs(other)),
            ("security", self.security_differs(other)),
            ("performance", self.performance_differs(other)),
            (
                "render on this computer",
                (self.wizard.render, self.render_mode) != (other.wizard.render, other.render_mode),
            ),
            ("storage", self.storage_differs(other)),
            ("help another coordinator", self.worker_differs(other)),
        ];
        let changed: Vec<&str> = groups
            .iter()
            .filter(|(_, differs)| *differs)
            .map(|(name, _)| *name)
            .collect();
        if changed.is_empty() {
            "settings".to_owned()
        } else {
            changed.join(", ")
        }
    }

    /// Whether the general group (name, mode, awake, login, contrast, tray, update check)
    /// differs.
    fn general_differs(&self, b: &Self) -> bool {
        (
            &self.name,
            self.run,
            self.wizard.keep_awake,
            self.wizard.start_at_login,
            self.general,
        ) != (
            &b.name,
            b.run,
            b.wizard.keep_awake,
            b.wizard.start_at_login,
            b.general,
        )
    }

    /// Whether the network group (address, ports, discovery, limits) differs.
    fn network_differs(&self, b: &Self) -> bool {
        (
            self.listen,
            &self.bind_address,
            self.port,
            self.security.discovery,
            self.max_connections,
            self.max_per_address,
        ) != (
            b.listen,
            &b.bind_address,
            b.port,
            b.security.discovery,
            b.max_connections,
            b.max_per_address,
        ) || (
            self.viewer_port,
            self.viewer_enroll_port,
            self.worker_port,
            self.worker_enroll_port,
        ) != (
            b.viewer_port,
            b.viewer_enroll_port,
            b.worker_port,
            b.worker_enroll_port,
        )
    }

    /// Whether the security group (pairing, trust, certificate names, remote administration)
    /// differs.
    fn security_differs(&self, b: &Self) -> bool {
        (
            self.security.allow_pairing,
            self.security.accept_any_client_cert,
            &self.extra_cert_names,
            self.sharing.allow_remote_admin,
        ) != (
            b.security.allow_pairing,
            b.security.accept_any_client_cert,
            &b.extra_cert_names,
            b.sharing.allow_remote_admin,
        )
    }

    /// Whether the performance group differs.
    fn performance_differs(&self, b: &Self) -> bool {
        (
            self.max_job_memory_mib,
            self.whole_image_seconds,
            self.whole_image_pixels,
            self.jobs_per_device,
            self.interactive_workers,
            &self.pinned_worker,
        ) != (
            b.max_job_memory_mib,
            b.whole_image_seconds,
            b.whole_image_pixels,
            b.jobs_per_device,
            b.interactive_workers,
            &b.pinned_worker,
        ) || (
            self.network_compression,
            self.sharing.accept_render_computers,
            self.cpu_threads,
            self.render_threads,
        ) != (
            b.network_compression,
            b.sharing.accept_render_computers,
            b.cpu_threads,
            b.render_threads,
        )
    }

    /// Whether the storage group (retention, cache, data folder, library) differs.
    fn storage_differs(&self, b: &Self) -> bool {
        (
            self.job_retention_days,
            self.cache_size_mib,
            &self.data_folder,
            &self.library,
        ) != (
            b.job_retention_days,
            b.cache_size_mib,
            &b.data_folder,
            &b.library,
        )
    }

    /// Whether the "help another coordinator" group differs.
    fn worker_differs(&self, b: &Self) -> bool {
        (
            &self.worker_coordinator,
            &self.worker_coordinator_name,
            &self.worker_cert_dir,
            self.worker_slots,
            self.worker_mode,
            self.worker_threads,
        ) != (
            &b.worker_coordinator,
            &b.worker_coordinator_name,
            &b.worker_cert_dir,
            b.worker_slots,
            b.worker_mode,
            b.worker_threads,
        )
    }
}
