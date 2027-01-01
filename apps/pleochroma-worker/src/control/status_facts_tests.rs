//! The typed facts of the status, each filled from its real source.

#[cfg(feature = "worker")]
use super::status::own_lane;
use super::{
    library_count,
    status::{ANY_CERTIFICATE_WARNING, NO_ENCRYPTION_WARNING, ServeInfo, library_status, warnings},
};
use std::path::PathBuf;

fn info_for(extra: &[&str]) -> ServeInfo {
    let mut words: Vec<String> = vec!["serve".to_owned()];
    words.extend(extra.iter().map(|word| (*word).to_owned()));
    let Ok(crate::cli::Command::Serve(args)) = crate::cli::parse(&words) else {
        panic!("the serve arguments parse");
    };
    ServeInfo::new(&args, PathBuf::from("status-facts.sqlite"), true, false)
}

#[test]
fn the_library_block_carries_the_counted_designs() {
    library_count::record_start(&PathBuf::from("status-facts.sqlite"), Some(12));
    let library = library_status(&info_for(&[]));
    assert_eq!(library.designs, Some(12));
    assert_eq!(library.problem, None);
    assert_eq!(library.path.as_deref(), Some("status-facts.sqlite"));
}

#[test]
fn a_library_that_did_not_open_names_its_problem_and_has_no_count() {
    let mut info = info_for(&[]);
    info.library = None;
    let info = info.with_library_problem(Some("the library file is damaged".to_owned()));
    let library = library_status(&info);
    assert_eq!(library.path, None);
    assert_eq!(library.designs, None);
    assert_eq!(
        library.problem.as_deref(),
        Some("the library file is damaged")
    );
}

/// The library block says why a library did not open and counts the designs
/// of the file, again after the file changed. Fails when the count is a fixed or first-seen
/// number, or the problem is dropped.
#[test]
fn the_library_block_counts_the_designs_again_after_a_change_and_names_a_problem() {
    use crate::test_support::TempDir;
    use pleochroma_vault::{db::sqlite::Database, model::entry::FacetingDiagramEntry};

    let dir = TempDir::new("status-library-recount");
    let path = dir.join("library.sqlite");
    let add = |n: u32| {
        let db = Database::new(path.to_str()).expect("the library opens");
        db.save_diagram_entry(
            &FacetingDiagramEntry {
                title: format!("Design {n}"),
                url: format!("https://example.test/diagram/{n}"),
                design_id: format!("D-{n}"),
            },
            "facetdiagrams.org",
        )
        .expect("a design is saved");
    };
    let mut info = info_for(&[]);
    info.library = Some(path.clone());
    add(1);
    assert_eq!(library_status(&info).designs, Some(1));
    add(2);
    assert_eq!(library_status(&info).designs, Some(2), "counted again");

    info.library = None;
    let damaged = info.with_library_problem(Some("the library file is damaged".to_owned()));
    let shown = library_status(&damaged);
    assert_eq!(shown.designs, None);
    assert_eq!(
        shown.problem.as_deref(),
        Some("the library file is damaged")
    );
}

#[cfg(feature = "worker")]
#[test]
fn the_own_lane_rate_keeps_every_bit_of_the_measurement() {
    let measured = 0.1_f64 + 0.2;
    let (row, _) = own_lane(&info_for(&[]), "Studio", None, false, Some(measured));
    assert_eq!(row.rate.map(f64::to_bits), Some(measured.to_bits()));
}

/// The own lane's row carries the name it is given (the status reads it when it is
/// built), not one stored at start.
#[cfg(feature = "worker")]
#[test]
fn the_own_lane_row_carries_the_name_it_is_given() {
    let (row, _) = own_lane(&info_for(&[]), "Garage", None, false, None);
    assert_eq!(row.name, "Garage");
}

#[test]
fn the_certificate_mode_is_a_fact_next_to_its_warning() {
    let any = info_for(&["--trust-any-client-cert", "--ca", "ca.pem"]);
    assert!(any.access.trust_any_certificate);
    assert_ne!(warnings(&any, Vec::new()), [] as [String; 0]);
    let normal = info_for(&[]);
    assert!(!normal.access.trust_any_certificate);
    assert_eq!(warnings(&normal, Vec::new()), [] as [String; 0]);
}

#[test]
fn the_running_configuration_is_taken_from_the_start_up_arguments() {
    let info = info_for(&["--no-workers", "--jobs-per-viewer", "3"]);
    assert!(!info.running.accept_render_computers);
    assert_eq!(info.running.jobs_per_viewer, 3);
}

#[test]
fn the_any_certificate_mode_warns_and_the_default_does_not() {
    let any = info_for(&["--trust-any-client-cert", "--ca", "ca.pem"]);
    assert_eq!(
        warnings(&any, Vec::new()),
        vec![ANY_CERTIFICATE_WARNING.to_owned()]
    );

    let normal = info_for(&["--ca", "ca.pem"]);
    assert_eq!(warnings(&normal, Vec::new()), [] as [String; 0]);

    let plain = info_for(&["--insecure-no-tls"]);
    assert!(!plain.access.encrypted);
    assert!(!plain.access.allow_pairing);
    assert_eq!(
        warnings(&plain, Vec::new()),
        vec![NO_ENCRYPTION_WARNING.to_owned()]
    );

    let both = warnings(
        &any,
        vec!["The firewall may block other devices.".to_owned()],
    );
    assert_eq!(both.len(), 2);
    assert_eq!(
        both[0], ANY_CERTIFICATE_WARNING,
        "the red banner text comes first"
    );
}

// Would fail if the status stopped warning about an authority that is about to end or has ended,
// or warned while it is far from its end.
#[test]
fn the_status_warns_when_the_certificate_authority_ends_soon_or_has_ended() {
    use crate::{certs::watch::RENEW_BEFORE, pki, test_support::TempDir};
    use time::Duration;

    let dir = TempDir::new("status-ca-end");
    pki::init(dir.path()).unwrap();
    let ca = dir.join(pki::CA_CERT_FILE);
    let chain = pleochroma_net::tls::load_certs(&ca).unwrap();
    let end = pki::role::certificate_not_after(chain[0].as_ref()).unwrap();

    let far =
        super::status::certificate_warnings(Some(&ca), end - RENEW_BEFORE - Duration::days(1));
    assert_eq!(far, [] as [String; 0]);
    let near = super::status::certificate_warnings(Some(&ca), end - Duration::days(10));
    assert_eq!(near.len(), 1, "{near:?}");
    assert!(
        near[0].starts_with("The coordinator's certificate authority ends on "),
        "{near:?}"
    );
    let past = super::status::certificate_warnings(Some(&ca), end + Duration::days(1));
    assert!(past[0].contains("ended on"), "{past:?}");
    assert_eq!(
        super::status::certificate_warnings(None, end),
        [] as [String; 0],
        "no TLS, no authority to warn about"
    );
}

// Would fail if the status stopped warning about a paired device whose certificate ends soon or
// has ended, warned while it is far from its end, or warned about a line with no recorded end.
#[test]
fn the_status_warns_when_a_paired_device_certificate_ends_soon_or_has_ended() {
    use crate::{
        certs::watch::RENEW_BEFORE,
        control::{devices::ListedDevice, status::client_certificate_warnings},
    };
    use pleochroma_net::messages::PeerRole;
    use time::{Duration, OffsetDateTime};

    let now = OffsetDateTime::from_unix_timestamp(1_900_000_000).unwrap();
    let device = |name: &str, end: Option<OffsetDateTime>| ListedDevice {
        fingerprint: [1; 32],
        name: name.to_owned(),
        role: PeerRole::Viewer,
        not_after: end.map(OffsetDateTime::unix_timestamp),
    };

    let far = device("Far", Some(now + RENEW_BEFORE + Duration::days(1)));
    let unknown = device("Old line", None);
    assert_eq!(
        client_certificate_warnings(&[far.clone(), unknown], now),
        [] as [String; 0],
        "far from its end, or no recorded end: nothing to say"
    );

    let near = device("Laptop", Some(now + Duration::days(10)));
    let warnings = client_certificate_warnings(&[far, near], now);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].starts_with("The certificate of Laptop ends on "),
        "{warnings:?}"
    );

    let gone = device("Phone", Some(now - Duration::days(1)));
    let warnings = client_certificate_warnings(&[gone], now);
    assert!(
        warnings[0].starts_with("The certificate of Phone ended"),
        "{warnings:?}"
    );

    let many: Vec<ListedDevice> = ["A", "B", "C", "D", "E"]
        .iter()
        .map(|name| device(name, Some(now + Duration::days(5))))
        .collect();
    let warnings = client_certificate_warnings(&many, now);
    assert_eq!(warnings.len(), 1, "one line for many devices: {warnings:?}");
    assert!(warnings[0].contains("A, B, C and 2 more"), "{warnings:?}");
}

#[cfg(feature = "worker")]
mod own_lane_facts {
    use super::{info_for, library_status, own_lane};
    use crate::{
        cli::ComputeMode,
        control::status::{capacity, picture_size},
    };
    use pleochroma_net::admin::status::{CapacitySummary, RenderHardware, RenderMode, WorkerId};

    #[test]
    fn the_access_facts_are_grouped_and_follow_the_arguments() {
        let info = info_for(&["--no-enroll"]);
        assert!(!info.access.allow_pairing);
        assert!(info_for(&[]).access.allow_pairing);
        assert!(info_for(&[]).access.encrypted);
        assert!(
            !info_for(&[]).remote_admin,
            "remote administration is off by default"
        );
        assert!(info_for(&["--allow-remote-admin", "--ca", "ca.pem"]).remote_admin);
    }

    // `--render` is only parsed on `worker` builds.
    #[test]
    fn the_flags_follow_the_arguments() {
        let info = info_for(&["--no-enroll", "--render", "--only-cpu", "--threads", "6"]);
        assert!(!info.access.allow_pairing);
        assert!(info.render);
        assert_eq!(info.compute_mode, ComputeMode::OnlyCpu);
        assert_eq!(info.threads, 6);
        let library = library_status(&info);
        assert_eq!(library.path.as_deref(), Some("status-facts.sqlite"));
        assert!(library.read_only);
        let mut missing = info;
        missing.library = None;
        assert!(library_status(&missing).is_none());
    }

    #[test]
    fn the_own_lane_follows_the_compute_mode() {
        let mut info = info_for(&["--render", "--threads", "8"]);
        let (row, own) = own_lane(&info, "Studio", Some("Radeon 780M"), true, Some(12.5));
        assert!(row.own_lane);
        assert_eq!(row.id, WorkerId(0));
        assert_eq!(row.hardware, RenderHardware::GpuAndCpu);
        assert_eq!(row.hardware_name, "Radeon 780M");
        assert_eq!((row.threads, row.slots, row.busy), (8, 1, 1));
        assert_eq!(row.rate, Some(12.5));
        assert_eq!(row.activity, "Rendering");
        assert_eq!(own.mode, RenderMode::GpuAndCpu);
        assert_eq!(own.hardware, "Radeon 780M \u{b7} 8 threads");
        assert_eq!(own.threads, Some(8));
        assert!(own.enabled && own.busy);

        let (without_card, _) = own_lane(&info, "Studio", None, false, None);
        assert_eq!(without_card.hardware, RenderHardware::Cpu);
        assert_eq!(without_card.activity, "");

        info.compute_mode = ComputeMode::OnlyGpu;
        let (gpu_row, gpu_own) = own_lane(&info, "Studio", Some("RTX"), false, None);
        assert_eq!(gpu_row.hardware, RenderHardware::Gpu);
        assert_eq!(gpu_row.threads, 0);
        assert_eq!(gpu_own.mode, RenderMode::GpuOnly);
        assert_eq!(gpu_own.hardware, "RTX");

        info.compute_mode = ComputeMode::OnlyCpu;
        let (cpu_row, cpu_own) = own_lane(&info, "Studio", Some("RTX"), false, None);
        assert_eq!(cpu_row.hardware, RenderHardware::Cpu);
        assert!(
            cpu_row.hardware_name.is_empty(),
            "a card the lane does not use is not named"
        );
        assert_eq!(cpu_own.mode, RenderMode::CpuOnly);
        assert_eq!(cpu_own.hardware, "8 threads");
    }

    #[test]
    fn capacity_adds_the_own_lane_to_what_joined() {
        let info = info_for(&["--render", "--threads", "4"]);
        let (row, _) = own_lane(&info, "Studio", Some("Radeon 780M"), false, None);
        let total = capacity(Some(&row), 2, 16, 7680 * 4320);
        assert_eq!((total.gpus, total.threads), (3, 20));
        assert_eq!((total.max_width, total.max_height), (7680, 4320));
        let none = capacity(None, 0, 0, 0);
        assert_eq!(none, CapacitySummary::default());
        assert_eq!(picture_size(0), (0, 0));
    }

    /// The height follows the width exactly, not the width rounded down to 16.
    #[test]
    fn the_picture_height_is_nine_sixteenths_of_the_width() {
        let (width, height) = picture_size(1_000_000);
        assert_eq!((width, height), (1333, 749));
        assert!(u64::from(width) * u64::from(height) <= 1_000_000);
    }
}
