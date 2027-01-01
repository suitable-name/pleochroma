//! Tests of the settings model: the arguments, the ports, the patch and the activity line.

use super::*;
use crate::{cli::ComputeMode, pki};
use pleochroma_net::{
    admin::status::{NetworkCompression, RenderMode, SettingsPatch},
    messages::adaptive::PayloadChoice,
};
use std::path::{Path, PathBuf};

#[test]
fn serve_args_default_is_this_computer_only() {
    let settings = CoordinatorSettings::default();
    let args = settings.serve_args(Path::new("/data")).expect("args");
    assert_eq!(args.bind, cli::DEFAULT_BIND);
    assert!(!args.allow_remote);
    assert!(!args.render && !args.no_enroll() && !args.no_workers());
    // No library chosen: "rendering only", never the working directory's file.
    assert_eq!(args.library, cli::Library::None);
    assert!(!args.trust_any_client_cert());
    assert!(
        !args.allow_remote_admin,
        "remote administration is off by default"
    );
    assert_eq!(args.max_connections, 64);
    assert_eq!(
        args.ca,
        Some(PathBuf::from("/data").join("pki").join(pki::CA_CERT_FILE))
    );
    assert_eq!(
        args.key,
        Some(
            PathBuf::from("/data")
                .join("pki")
                .join(pki::SERVER_KEY_FILE)
        )
    );
    assert_eq!(args.payload_encoding, PayloadChoice::Auto);
}

#[test]
fn remote_administration_is_off_by_default_maps_to_serve_and_survives_a_file_without_it() {
    assert!(!CoordinatorSettings::default().sharing.allow_remote_admin);
    let on = CoordinatorSettings {
        sharing: SharingSwitches {
            allow_remote_admin: true,
            ..SharingSwitches::default()
        },
        ..CoordinatorSettings::default()
    };
    assert!(
        on.serve_args(Path::new("/data"))
            .expect("args")
            .allow_remote_admin
    );
    // It is a security change, so the activity line says so.
    assert!(
        CoordinatorSettings::default()
            .summary_of_change(&on)
            .contains("security")
    );
    // A settings file from an older version has no such key and loads with it off.
    let older: CoordinatorSettings = toml::from_str("name = \"Studio\"\n").expect("loads");
    assert!(!older.sharing.allow_remote_admin);
    // The patch other computers send cannot carry it: applying one leaves it as it is.
    let patched = on
        .with_patch(&SettingsPatch {
            job_retention_days: Some(30),
            ..SettingsPatch::default()
        })
        .expect("valid");
    assert!(patched.sharing.allow_remote_admin);
}

#[test]
fn serve_args_maps_every_setting() {
    let settings = CoordinatorSettings {
        listen: Listen::Network,
        port: 9000,
        worker_port: Some(9500),
        library: Some(PathBuf::from("/lib.sqlite")),
        wizard: WizardSwitches {
            render: true,
            ..WizardSwitches::default()
        },
        render_mode: RenderChoice::Cpu,
        cpu_threads: 4,
        security: SecuritySwitches {
            allow_pairing: false,
            accept_any_client_cert: true,
            ..SecuritySwitches::default()
        },
        sharing: SharingSwitches {
            accept_render_computers: false,
            ..SharingSwitches::default()
        },
        max_connections: 10,
        max_per_address: 2,
        interactive_workers: 1,
        pinned_worker: "garage".to_owned(),
        max_job_memory_mib: 512,
        whole_image_seconds: 5,
        jobs_per_device: 3,
        network_compression: NetworkCompression::Off,
        data_folder: Some(PathBuf::from("/other")),
        ..CoordinatorSettings::default()
    };
    let args = settings.serve_args(Path::new("/data")).expect("args");
    assert_eq!(args.bind, "0.0.0.0:9000");
    assert!(args.allow_remote);
    assert_eq!(args.worker_bind(), Some("0.0.0.0:9500"));
    assert_eq!(args.enroll_bind(), None);
    assert_eq!(args.library, cli::Library::Db(PathBuf::from("/lib.sqlite")));
    assert!(args.render);
    assert_eq!(args.compute_mode, ComputeMode::OnlyCpu);
    assert_eq!(args.threads, 4);
    assert!(args.no_enroll() && args.no_workers() && args.trust_any_client_cert());
    assert_eq!((args.max_connections, args.max_preauth_per_ip), (10, 2));
    assert_eq!(args.interactive_workers, 1);
    assert_eq!(args.pin_interactive_worker.as_deref(), Some("garage"));
    assert_eq!(args.max_job_memory_mib, 512);
    assert!((args.whole_image_secs - 5.0).abs() < f64::EPSILON);
    assert_eq!(args.jobs_per_viewer, 3);
    assert_eq!(
        args.payload_encoding,
        "raw".parse::<PayloadChoice>().expect("raw parses")
    );
    assert_eq!(
        args.ca,
        Some(PathBuf::from("/other").join("pki").join(pki::CA_CERT_FILE))
    );
}

#[test]
fn a_specific_address_binds_there() {
    let settings = CoordinatorSettings {
        listen: Listen::Specific,
        bind_address: "192.168.1.20".to_owned(),
        ..CoordinatorSettings::default()
    };
    let args = settings.serve_args(Path::new("/d")).expect("args");
    assert_eq!(args.bind, "192.168.1.20:7878");
    assert!(args.allow_remote);
    let bad = CoordinatorSettings {
        listen: Listen::Specific,
        bind_address: "not an address".to_owned(),
        ..CoordinatorSettings::default()
    };
    assert!(bad.serve_args(Path::new("/d")).is_err());
    let loopback = CoordinatorSettings {
        listen: Listen::Specific,
        bind_address: "127.0.0.1".to_owned(),
        ..CoordinatorSettings::default()
    };
    assert!(
        !loopback
            .serve_args(Path::new("/d"))
            .expect("args")
            .allow_remote
    );
}

#[test]
fn effective_ports_follow_the_viewer_port() {
    let settings = CoordinatorSettings {
        port: 9000,
        worker_enroll_port: Some(9990),
        ..CoordinatorSettings::default()
    };
    let ports = settings.effective_ports().expect("ports");
    assert_eq!(ports.all(), [9000, 9001, 9002, 9990]);
    let clash = CoordinatorSettings {
        viewer_enroll_port: Some(7880),
        ..CoordinatorSettings::default()
    };
    assert!(clash.validate().is_err());
}

#[test]
fn worker_addresses_are_checked() {
    let mut bad = CoordinatorSettings::default();
    for address in ["nonsense", "host:99999", ":7880", "a b:7880", "a,b:7880"] {
        bad.worker_coordinator = vec![address.to_owned()];
        assert!(bad.validate().is_err(), "{address}");
    }
    bad.worker_coordinator = vec!["10.0.0.5:7880".to_owned(); 4];
    assert!(bad.validate().is_err());
    bad.worker_coordinator = vec!["10.0.0.5:7880".to_owned()];
    bad.worker_slots = 0;
    assert!(bad.validate().is_err());
    bad.worker_slots = 2;
    assert!(bad.validate().is_ok());
}

#[test]
fn a_patch_is_validated_and_changes_nothing_on_error() {
    let base = CoordinatorSettings::default();
    let good = SettingsPatch {
        max_job_memory_mib: Some(4096),
        display_name: Some("  Garage  ".to_owned()),
        render_mode: Some(RenderMode::GpuOnly),
        allow_pairing: Some(false),
        ..SettingsPatch::default()
    };
    let next = base.with_patch(&good).expect("valid");
    assert_eq!(next.max_job_memory_mib, 4096);
    assert_eq!(next.name, "Garage");
    assert_eq!(next.render_mode, RenderChoice::Gpu);
    assert!(!next.security.allow_pairing);

    for bad in [
        SettingsPatch {
            display_name: Some("two\nlines".to_owned()),
            ..SettingsPatch::default()
        },
        SettingsPatch {
            max_job_memory_mib: Some(1),
            ..SettingsPatch::default()
        },
        SettingsPatch {
            jobs_per_device: Some(0),
            ..SettingsPatch::default()
        },
        SettingsPatch {
            job_retention_days: Some(100_000),
            ..SettingsPatch::default()
        },
        SettingsPatch {
            cpu_threads: Some(5000),
            ..SettingsPatch::default()
        },
        SettingsPatch {
            pinned_worker: Some("a\nb".to_owned()),
            ..SettingsPatch::default()
        },
        SettingsPatch {
            whole_image_pixels: Some(u64::MAX),
            ..SettingsPatch::default()
        },
    ] {
        assert!(base.with_patch(&bad).is_err(), "{bad:?}");
    }
    assert!(base.with_patch(&SettingsPatch::default()).is_ok());
}

/// A blank name in a patch (from the window or a remote administrator) means "use the
/// computer's own name": the saved name is cleared and the shown name is the computer's. Fails
/// if a blank name is refused again or is saved as spaces.
#[test]
fn a_blank_name_in_a_patch_goes_back_to_the_computers_name() {
    let named = CoordinatorSettings {
        name: "Garage".to_owned(),
        ..CoordinatorSettings::default()
    };
    for blank in ["", "   "] {
        let patch = SettingsPatch {
            display_name: Some(blank.to_owned()),
            ..SettingsPatch::default()
        };
        let next = named.with_patch(&patch).expect("a blank name is accepted");
        assert_eq!(next.name, "", "{blank:?}");
        assert_eq!(
            next.display_name(),
            CoordinatorSettings::default().display_name(),
            "the computer's own name is shown"
        );
    }
}

/// What the running program applies is the saved value of each field the patch set, not
/// the patch's own value, and a field the patch did not set stays unset.
#[test]
fn the_live_patch_carries_the_saved_values_of_the_fields_the_patch_set() {
    let saved = CoordinatorSettings {
        whole_image_seconds: 20,
        jobs_per_device: 3,
        name: "Garage".to_owned(),
        render_mode: RenderChoice::Cpu,
        ..CoordinatorSettings::default()
    };
    // The patch asked for 10 seconds; an earlier change left 20 in the file.
    let asked = SettingsPatch {
        whole_image_seconds: Some(10),
        display_name: Some("  Garage ".to_owned()),
        render_mode: Some(RenderMode::GpuOnly),
        ..SettingsPatch::default()
    };
    let live = saved.committed_patch(&asked);
    assert_eq!(live.whole_image_seconds, Some(20));
    assert_eq!(live.display_name.as_deref(), Some("Garage"));
    assert_eq!(live.render_mode, Some(RenderMode::CpuOnly));
    assert_eq!(
        live.jobs_per_device, None,
        "not set by the patch, not set live"
    );
    assert!(saved.committed_patch(&SettingsPatch::default()).is_empty());
}

#[test]
fn cert_names_are_split_checked_and_deduplicated() {
    assert_eq!(
        parse_cert_names("studio.example.com, 10.0.0.5;studio.example.com").expect("names"),
        vec!["studio.example.com".to_owned(), "10.0.0.5".to_owned()]
    );
    assert!(parse_cert_names("bad name!").is_err());
    assert_eq!(parse_cert_names("").expect("empty"), [] as [String; 0]);
}

/// A certificate name is an address or DNS labels; the mistakes that used to pass
/// (`..`, `-`, `:::`, `host:7878`) are refused when they are typed, not when the certificate is made.
// Names taken from a certificate or `cert issue-server` are added only when they are valid,
// new and within the limit; the import flag is part of the file and never remote.
#[test]
fn added_certificate_names_are_checked_deduplicated_and_limited() {
    let mut settings = CoordinatorSettings {
        extra_cert_names: vec!["Studio.example".to_owned()],
        ..CoordinatorSettings::default()
    };
    let left_out = settings.add_cert_names(&[
        "studio.EXAMPLE".to_owned(),
        "vpn.example".to_owned(),
        "not valid!".to_owned(),
        "100.64.0.9".to_owned(),
    ]);
    assert_eq!(left_out, 1, "only the invalid name is left out");
    assert_eq!(
        settings.extra_cert_names,
        ["Studio.example", "vpn.example", "100.64.0.9"]
    );

    let many: Vec<String> = (0..30).map(|n| format!("n{n}.example")).collect();
    let left_out = settings.add_cert_names(&many);
    assert_eq!(settings.extra_cert_names.len(), 16, "the limit holds");
    assert_eq!(left_out, 30 - 13, "what did not fit is counted");
    assert!(settings.validate().is_ok());

    assert!(!CoordinatorSettings::default().sharing.cert_names_imported);
    let text = toml::to_string(&CoordinatorSettings {
        sharing: SharingSwitches {
            cert_names_imported: true,
            ..SharingSwitches::default()
        },
        ..CoordinatorSettings::default()
    })
    .unwrap();
    let back: CoordinatorSettings = toml::from_str(&text).unwrap();
    assert!(
        back.sharing.cert_names_imported,
        "the flag is saved in the file"
    );
}

#[test]
fn a_certificate_name_is_an_address_or_dns_labels() {
    for good in [
        "studio.example.com",
        "studio",
        "a-b.example",
        "10.0.0.5",
        "::1",
        "fe80::1",
        "Studio-1.Example.COM",
    ] {
        assert!(parse_cert_names(good).is_ok(), "{good} is a name");
    }
    let long = "a".repeat(64);
    let long_in_a_name = format!("{long}.com");
    for bad in [
        "..",
        "-",
        ":::",
        "host:7878",
        "a..b",
        "-a.example",
        "a-.example",
        "studio.example.com.",
        long.as_str(),
        long_in_a_name.as_str(),
    ] {
        assert!(parse_cert_names(bad).is_err(), "{bad} is no name");
    }
    assert!(
        parse_cert_names(&"a".repeat(63)).is_ok(),
        "63 characters is the longest label"
    );
}

/// The folders the settings name are written out in full, whichever system the
/// file was written on; an empty or relative one is refused.
#[test]
fn the_folders_of_the_settings_must_be_written_out_in_full() {
    for good in [
        "D:/Pleochroma",
        "D:\\Pleochroma",
        "/srv/pleochroma",
        "\\\\server\\share",
    ] {
        let settings = CoordinatorSettings {
            data_folder: Some(PathBuf::from(good)),
            library: Some(PathBuf::from(good)),
            worker_cert_dir: Some(PathBuf::from(good)),
            ..CoordinatorSettings::default()
        };
        assert!(settings.validate().is_ok(), "{good}");
    }
    for bad in ["", "pleochroma", "./pleochroma", "..\\up", "D:relative"] {
        for field in 0..3 {
            let path = Some(PathBuf::from(bad));
            let mut settings = CoordinatorSettings::default();
            match field {
                0 => settings.data_folder = path,
                1 => settings.library = path,
                _ => settings.worker_cert_dir = path,
            }
            let error = settings.validate().expect_err(bad);
            assert!(error.contains("written out in full"), "{error}");
        }
    }
}

#[test]
fn the_change_summary_names_the_groups() {
    let a = CoordinatorSettings::default();
    let b = a
        .with_patch(&SettingsPatch {
            cache_size_mib: Some(4096),
            max_job_memory_mib: Some(4096),
            ..SettingsPatch::default()
        })
        .expect("valid");
    assert_eq!(a.summary_of_change(&b), "performance, storage");
    assert_eq!(a.summary_of_change(&a), "settings");
}
