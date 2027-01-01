//! Checks on the values of an administration request, so a remote administrator gets a plain
//! refusal before the coordinator touches its settings.
//!
//! This module owns the limits: the ranges below and the text rule of [`text`]. The worker's
//! settings model (`apps/pleochroma-worker/src/settings/model.rs`) takes them from here
//! instead of keeping copies, so the coordinator's own check and the remote administrator's
//! check can never disagree about what a legal value is.

use super::{protocol::AdminRequest, status::SettingsPatch};

/// Most characters of a name (a device, the display name, a pinned render computer).
pub const MAX_NAME_CHARS: usize = 64;

/// Job memory in MiB: the inclusive range of `max_job_memory_mib`. The limits of this block
/// are pinned by `range_bounds_are_inclusive_and_one_past_fails`.
pub const JOB_MEMORY_MIB: (u32, u32) = (64, 1_048_576);

/// Seconds a whole-image render may take: the inclusive range of `whole_image_seconds`.
pub const WHOLE_IMAGE_SECONDS: (u32, u32) = (1, 3600);

/// Pixels of a whole-image render: the inclusive range of `whole_image_pixels`, the upper end
/// being 1 << 40. The settings model and the window's size field read this constant.
pub const WHOLE_IMAGE_PIXELS: (u64, u64) = (1, 1 << 40);

/// Jobs one device may have at once: the inclusive range of `jobs_per_device`.
pub const JOBS_PER_DEVICE: (u32, u32) = (1, 256);

/// CPU threads (0 = automatic), for `cpu_threads` and `render_threads`: the inclusive range of
/// both.
pub const CPU_THREADS: (u32, u32) = (0, 1024);

/// Days a finished job is kept: the inclusive range of `job_retention_days`.
pub const JOB_RETENTION_DAYS: (u32, u32) = (1, 3650);

/// The asset cache size in MiB: the inclusive range of `cache_size_mib`.
pub const CACHE_SIZE_MIB: (u32, u32) = (64, 4_194_304);

/// `Ok` when `lo <= value <= hi`, otherwise a sentence naming `what` and the range.
fn range<T: PartialOrd + Copy + std::fmt::Display>(
    what: &str,
    value: Option<T>,
    (lo, hi): (T, T),
) -> Result<(), String> {
    match value {
        Some(v) if v < lo || v > hi => Err(format!("{what} must be between {lo} and {hi}.")),
        _ => Ok(()),
    }
}

/// Checks a short single-line text.
///
/// At most [`MAX_NAME_CHARS`] characters as given (not trimmed
/// first), no control characters, and not blank unless `may_be_empty` (pinned by
/// `the_text_rule_does_not_trim_before_it_counts_or_looks_for_control_characters`).
///
/// # Errors
///
/// A sentence naming `what` and the rule it breaks.
pub fn text(what: &str, value: &str, may_be_empty: bool) -> Result<(), String> {
    if !may_be_empty && value.trim().is_empty() {
        return Err(format!("{what} cannot be empty."));
    }
    if value.chars().count() > MAX_NAME_CHARS {
        return Err(format!(
            "{what} can have at most {MAX_NAME_CHARS} characters."
        ));
    }
    if value.chars().any(char::is_control) {
        return Err(format!("{what} cannot contain control characters."));
    }
    Ok(())
}

/// Checks a device name (for `IssueToken` and `Rename`): not empty, short, one line.
///
/// # Errors
///
/// A sentence in plain words.
pub fn name(value: &str) -> Result<(), String> {
    text("The name", value, false)
}

/// Checks every set field of a settings patch against the allowed ranges.
///
/// Unset fields are not checked. An empty patch passes. A blank display name passes too: it means the computer's
/// own name, and a blank pinned render computer clears the pin (pinned by
/// `a_blank_display_name_means_the_computers_name_and_an_odd_one_is_refused` and
/// `the_pinned_computer_may_be_empty_to_clear_the_pin`).
///
/// # Errors
///
/// The first problem, as a sentence naming the setting and its range.
pub fn patch(patch: &SettingsPatch) -> Result<(), String> {
    range("Job memory (MiB)", patch.max_job_memory_mib, JOB_MEMORY_MIB)?;
    range(
        "The whole-image time",
        patch.whole_image_seconds,
        WHOLE_IMAGE_SECONDS,
    )?;
    range(
        "The whole-image size",
        patch.whole_image_pixels,
        WHOLE_IMAGE_PIXELS,
    )?;
    range("Jobs per device", patch.jobs_per_device, JOBS_PER_DEVICE)?;
    range("CPU threads", patch.cpu_threads, CPU_THREADS)?;
    range(
        "CPU threads of this computer",
        patch.render_threads,
        CPU_THREADS,
    )?;
    range(
        "Job retention (days)",
        patch.job_retention_days,
        JOB_RETENTION_DAYS,
    )?;
    range("The cache size (MiB)", patch.cache_size_mib, CACHE_SIZE_MIB)?;
    if let Some(pinned) = &patch.pinned_worker {
        text("The pinned render computer", pinned, true)?;
    }
    if let Some(display) = &patch.display_name {
        // Blank means "use the computer's own name" (the coordinator resolves it).
        text("The name", display, true)?;
    }
    Ok(())
}

/// Checks a certificate fingerprint (for `Revoke`, `Rename` and `DisconnectWorker`): exactly
/// 64 hex digits.
///
/// # Errors
///
/// A sentence in plain words.
pub fn fingerprint(value: &str) -> Result<(), String> {
    crate::tls::fingerprint_from_hex(value)
        .map(|_| ())
        .ok_or_else(|| "The fingerprint must be 64 hexadecimal characters.".to_string())
}

/// Checks the values inside a request: device names, fingerprints and the settings patch.
/// Requests with nothing to check pass.
///
/// # Errors
///
/// The first problem, as a sentence.
pub fn request(req: &AdminRequest) -> Result<(), String> {
    match req {
        AdminRequest::IssueToken { name: n, .. } => name(n),
        AdminRequest::Rename {
            name: n,
            fingerprint: fp,
            ..
        } => {
            fingerprint(fp)?;
            name(n)
        }
        AdminRequest::Revoke {
            fingerprint: fp, ..
        }
        | AdminRequest::DisconnectWorker {
            fingerprint: fp, ..
        } => fingerprint(fp),
        AdminRequest::ApplySettings { patch: p, .. } => patch(p),
        AdminRequest::Subscribe { .. }
        | AdminRequest::Status { .. }
        | AdminRequest::CancelToken { .. }
        | AdminRequest::CancelJob { .. }
        | AdminRequest::DeleteJob { .. }
        | AdminRequest::Restart { .. }
        | AdminRequest::FetchResult { .. } => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::PeerRole;

    fn with(f: impl FnOnce(&mut SettingsPatch)) -> SettingsPatch {
        let mut p = SettingsPatch::default();
        f(&mut p);
        p
    }

    #[test]
    fn an_empty_patch_passes() {
        assert_eq!(patch(&SettingsPatch::default()), Ok(()));
    }

    #[test]
    fn range_bounds_are_inclusive_and_one_past_fails() {
        // (lower bound ok, one below fails, upper bound ok, one above fails)
        assert!(patch(&with(|p| p.max_job_memory_mib = Some(64))).is_ok());
        assert!(patch(&with(|p| p.max_job_memory_mib = Some(63))).is_err());
        assert!(patch(&with(|p| p.max_job_memory_mib = Some(1_048_576))).is_ok());
        assert!(patch(&with(|p| p.max_job_memory_mib = Some(1_048_577))).is_err());

        assert!(patch(&with(|p| p.whole_image_seconds = Some(1))).is_ok());
        assert!(patch(&with(|p| p.whole_image_seconds = Some(0))).is_err());
        assert!(patch(&with(|p| p.whole_image_seconds = Some(3600))).is_ok());
        assert!(patch(&with(|p| p.whole_image_seconds = Some(3601))).is_err());

        assert!(patch(&with(|p| p.whole_image_pixels = Some(1))).is_ok());
        assert!(patch(&with(|p| p.whole_image_pixels = Some(0))).is_err());
        assert!(patch(&with(|p| p.whole_image_pixels = Some(1 << 40))).is_ok());
        assert!(patch(&with(|p| p.whole_image_pixels = Some((1 << 40) + 1))).is_err());

        assert!(patch(&with(|p| p.jobs_per_device = Some(1))).is_ok());
        assert!(patch(&with(|p| p.jobs_per_device = Some(0))).is_err());
        assert!(patch(&with(|p| p.jobs_per_device = Some(256))).is_ok());
        assert!(patch(&with(|p| p.jobs_per_device = Some(257))).is_err());

        assert!(patch(&with(|p| p.cpu_threads = Some(0))).is_ok());
        assert!(patch(&with(|p| p.cpu_threads = Some(1024))).is_ok());
        assert!(patch(&with(|p| p.cpu_threads = Some(1025))).is_err());
        assert!(patch(&with(|p| p.render_threads = Some(0))).is_ok());
        assert!(patch(&with(|p| p.render_threads = Some(1024))).is_ok());
        assert!(patch(&with(|p| p.render_threads = Some(1025))).is_err());

        assert!(patch(&with(|p| p.job_retention_days = Some(1))).is_ok());
        assert!(patch(&with(|p| p.job_retention_days = Some(0))).is_err());
        assert!(patch(&with(|p| p.job_retention_days = Some(3650))).is_ok());
        assert!(patch(&with(|p| p.job_retention_days = Some(3651))).is_err());

        assert!(patch(&with(|p| p.cache_size_mib = Some(64))).is_ok());
        assert!(patch(&with(|p| p.cache_size_mib = Some(63))).is_err());
        assert!(patch(&with(|p| p.cache_size_mib = Some(4_194_304))).is_ok());
        assert!(patch(&with(|p| p.cache_size_mib = Some(4_194_305))).is_err());
    }

    #[test]
    fn a_range_error_names_the_setting_and_the_range() {
        let err = patch(&with(|p| p.jobs_per_device = Some(0))).unwrap_err();
        assert_eq!(err, "Jobs per device must be between 1 and 256.");
        let err = patch(&with(|p| p.cache_size_mib = Some(1))).unwrap_err();
        assert!(err.contains("cache") && err.contains("64") && err.contains("4194304"));
    }

    #[test]
    fn a_blank_display_name_means_the_computers_name_and_an_odd_one_is_refused() {
        // Blank is how a name goes back to the computer's own; refusing it would leave a
        // remote administrator no way to undo a rename.
        assert!(patch(&with(|p| p.display_name = Some("Studio PC".to_string()))).is_ok());
        assert!(patch(&with(|p| p.display_name = Some(String::new()))).is_ok());
        assert!(patch(&with(|p| p.display_name = Some("   ".to_string()))).is_ok());
        assert!(patch(&with(|p| p.display_name = Some("a".repeat(64)))).is_ok());
        assert!(patch(&with(|p| p.display_name = Some("a".repeat(65)))).is_err());
        assert!(patch(&with(|p| p.display_name = Some("two\nlines".to_string()))).is_err());
        // Counts characters, not bytes.
        assert!(patch(&with(|p| p.display_name = Some("é".repeat(64)))).is_ok());
    }

    #[test]
    fn the_pinned_computer_may_be_empty_to_clear_the_pin() {
        assert!(patch(&with(|p| p.pinned_worker = Some(String::new()))).is_ok());
        assert!(patch(&with(|p| p.pinned_worker = Some("garage-rig".to_string()))).is_ok());
        assert!(patch(&with(|p| p.pinned_worker = Some("a".repeat(65)))).is_err());
        assert!(patch(&with(|p| p.pinned_worker = Some("a\tb".to_string()))).is_err());
    }

    /// the text rule counts the value as given: the settings model counts it that way too,
    /// so a value this check passes is never refused by the model afterwards.
    #[test]
    fn the_text_rule_does_not_trim_before_it_counts_or_looks_for_control_characters() {
        assert!(text("The name", &format!(" {}", "a".repeat(64)), false).is_err());
        assert!(text("The name", &format!("{}\n", "a".repeat(63)), false).is_err());
        assert!(text("The name", &"a".repeat(64), false).is_ok());
        assert!(text("The name", "  ", false).is_err());
        assert!(text("The pin", "  ", true).is_ok());
    }

    /// Revoke and Rename fingerprints are checked here too, with the one rule of this module.
    #[test]
    fn revoke_and_rename_need_a_real_fingerprint() {
        let revoke = |fp: String| AdminRequest::Revoke {
            req_id: 1,
            fingerprint: fp,
        };
        assert!(request(&revoke("ab".repeat(32))).is_ok());
        assert!(request(&revoke("AB".repeat(32))).is_ok());
        assert!(request(&revoke("+a".repeat(32))).is_err());
        assert!(request(&revoke("ab".repeat(31))).is_err());
        assert!(request(&revoke(String::new())).is_err());
        let rename = AdminRequest::Rename {
            req_id: 2,
            fingerprint: "+a".repeat(32),
            name: "Phone".to_string(),
        };
        assert!(request(&rename).is_err());
    }

    /// A render computer is addressed by a real certificate fingerprint, like any device.
    #[test]
    fn disconnect_worker_needs_a_real_fingerprint() {
        let disconnect = |fp: String| AdminRequest::DisconnectWorker {
            req_id: 1,
            fingerprint: fp,
        };
        assert!(request(&disconnect("ab".repeat(32))).is_ok());
        assert!(request(&disconnect("+a".repeat(32))).is_err());
        assert!(request(&disconnect("ab".repeat(31))).is_err());
        assert!(request(&disconnect(String::new())).is_err());
    }

    #[test]
    fn unconstrained_fields_always_pass() {
        let p = with(|p| {
            p.interactive_workers = Some(u32::MAX);
            p.allow_pairing = Some(false);
            p.discovery = Some(true);
            p.render_enabled = Some(true);
        });
        assert_eq!(patch(&p), Ok(()));
    }

    #[test]
    fn the_first_problem_is_reported() {
        let p = with(|p| {
            p.max_job_memory_mib = Some(1);
            p.jobs_per_device = Some(0);
        });
        assert!(patch(&p).unwrap_err().starts_with("Job memory"));
    }

    #[test]
    fn request_validation_covers_names_and_patches() {
        let issue = |n: &str| AdminRequest::IssueToken {
            req_id: 1,
            role: PeerRole::Viewer,
            name: n.to_string(),
        };
        assert!(request(&issue("Attic PC")).is_ok());
        assert!(request(&issue("")).is_err());
        assert!(request(&issue(&"x".repeat(65))).is_err());
        let rename = AdminRequest::Rename {
            req_id: 2,
            fingerprint: "ab".repeat(32),
            name: "bad\u{0}name".to_string(),
        };
        assert!(request(&rename).is_err());
        let apply = |p: SettingsPatch| AdminRequest::ApplySettings {
            req_id: 3,
            patch: p,
        };
        assert!(request(&apply(SettingsPatch::default())).is_ok());
        assert!(request(&apply(with(|p| p.job_retention_days = Some(0)))).is_err());
        assert!(request(&AdminRequest::Restart { req_id: 4 }).is_ok());
    }
}
