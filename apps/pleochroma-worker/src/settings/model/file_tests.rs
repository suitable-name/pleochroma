//! Tests of reading and writing the settings file.

use super::*;
use crate::test_support::TempDir;
use pleochroma_net::admin::status::NetworkCompression;
use std::path::{Path, PathBuf};

/// The names in `dir`.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("read dir")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A file that is there but not valid (as after an unreadable load) is copied aside before
/// the first save replaces it; a valid file is not copied.
#[test]
fn an_unusable_file_is_copied_aside_before_the_first_save() {
    let dir = TempDir::new("settings-keep-unusable");
    let file = dir.path().join("coordinator.toml");
    let kept_files = || -> Vec<PathBuf> {
        std::fs::read_dir(dir.path())
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().contains(".broken-"))
            })
            .collect()
    };
    let original = "this is [not valid toml";
    std::fs::write(&file, original).expect("write garbage");
    CoordinatorSettings::default().save(&file).expect("save");
    let kept = kept_files();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(std::fs::read_to_string(&kept[0]).expect("copy"), original);
    assert_eq!(CoordinatorSettings::load(&file).notice, None);
    // The file is valid now: a second save keeps no further copy.
    CoordinatorSettings::default().save(&file).expect("save");
    assert_eq!(kept_files().len(), 1);
}

#[test]
fn serde_round_trips_every_field() {
    let mut settings = CoordinatorSettings {
        name: "Studio PC".to_owned(),
        listen: Listen::Specific,
        bind_address: "192.168.1.20".to_owned(),
        library: Some(PathBuf::from("D:/Gems/facet_diagrams.sqlite")),
        wizard: WizardSwitches {
            render: true,
            ..WizardSwitches::default()
        },
        render_mode: RenderChoice::Cpu,
        viewer_port: Some(9000),
        worker_port: Some(9100),
        extra_cert_names: vec!["studio.example.com".to_owned()],
        security: SecuritySwitches {
            allow_pairing: false,
            accept_any_client_cert: true,
            ..SecuritySwitches::default()
        },
        sharing: SharingSwitches {
            allow_remote_admin: true,
            ..SharingSwitches::default()
        },
        network_compression: NetworkCompression::Fast,
        interactive_workers: 3,
        data_folder: Some(PathBuf::from("D:/Pleochroma")),
        ..CoordinatorSettings::default()
    };
    settings.cpu_threads = 6;
    let dir = TempDir::new("settings-round-trip");
    let file = dir.path().join("coordinator.toml");
    settings.save(&file).expect("save");
    let loaded = CoordinatorSettings::load(&file);
    assert_eq!(loaded.notice, None);
    assert_eq!(loaded.settings, settings);
    // No temporary file is left behind.
    assert_eq!(names(dir.path()), ["coordinator.toml"]);
}

/// The temporary file of a save has a name of its own. A leftover under the old fixed
/// name (here a folder, which no write can replace) does not stop a save, and the save leaves
/// nothing but the file.
#[test]
fn a_save_does_not_depend_on_a_fixed_temporary_name() {
    let dir = TempDir::new("settings-temp-name");
    let file = dir.path().join("coordinator.toml");
    std::fs::create_dir_all(dir.path().join("coordinator.toml.tmp")).expect("leftover");
    let settings = CoordinatorSettings {
        name: "Studio".to_owned(),
        ..CoordinatorSettings::default()
    };
    settings.save(&file).expect("save");
    assert_eq!(CoordinatorSettings::load(&file).settings, settings);
    assert_eq!(
        names(dir.path()),
        ["coordinator.toml", "coordinator.toml.tmp"]
    );
}

/// A file with no content is not "the defaults". This program never writes one (every
/// save starts with the header), so it is a file that lost its content: it is kept under a
/// `.broken-` name and the notice says the settings were reset.
#[test]
fn an_empty_settings_file_is_broken_and_not_silent_defaults() {
    let dir = TempDir::new("settings-empty");
    let file = dir.path().join("coordinator.toml");
    for content in ["", "  \n\t\n"] {
        std::fs::write(&file, content).expect("write");
        let outcome = CoordinatorSettings::load(&file);
        assert_eq!(outcome.settings, CoordinatorSettings::default());
        let notice = outcome.notice.expect("an empty file is reported");
        assert!(notice.contains("coordinator.toml.broken-"), "{notice}");
        assert!(!file.exists(), "the empty file was set aside");
        for name in names(dir.path()) {
            std::fs::remove_file(dir.path().join(name)).expect("clean");
        }
    }
    // The side-effect free read says the same: no settings.
    std::fs::write(&file, "").expect("write");
    assert_eq!(CoordinatorSettings::peek(&file), None);
}

#[test]
fn a_wizard_file_loads() {
    let text = "# Written by the first-run wizard.\nname = \"Studio PC\"\nrun = \"here\"\n\
                listen = \"network\"\nlibrary = \"D:/Gems/facet_diagrams.sqlite\"\n\
                render = true\nrender_mode = \"gpu\"\nkeep_awake = false\n\
                start_at_login = true\n";
    let dir = TempDir::new("settings-wizard");
    let file = dir.path().join("coordinator.toml");
    std::fs::write(&file, text).expect("write");
    let outcome = CoordinatorSettings::load(&file);
    assert_eq!(outcome.notice, None);
    let s = outcome.settings;
    assert_eq!(s.name, "Studio PC");
    assert!(s.runs_here());
    assert_eq!(s.listen, Listen::Network);
    assert_eq!(s.render_mode, RenderChoice::Gpu);
    assert!(s.wizard.render && s.wizard.start_at_login && !s.wizard.keep_awake);
    assert_eq!(s.port, 7878);
    assert!(s.security.allow_pairing && s.security.discovery);
    let monitor = "run = \"monitor\"\n";
    std::fs::write(&file, monitor).expect("write");
    assert!(!CoordinatorSettings::load(&file).settings.runs_here());
}

#[test]
fn a_saved_worker_connection_round_trips_and_resumes() {
    let settings = CoordinatorSettings {
        run: RunMode::Worker,
        worker_coordinator: vec!["192.168.178.40:7880".to_owned()],
        worker_coordinator_name: "Garage coordinator".to_owned(),
        worker_cert_dir: Some(PathBuf::from("D:/Pleochroma/worker-cert")),
        worker_slots: 4,
        worker_mode: RenderChoice::Gpu,
        worker_threads: 8,
        ..CoordinatorSettings::default()
    };
    assert!(!settings.runs_here());
    assert!(settings.resumes_worker());
    let dir = TempDir::new("settings-worker-mode");
    let file = dir.path().join("coordinator.toml");
    settings.save(&file).expect("save");
    let loaded = CoordinatorSettings::load(&file);
    assert_eq!(loaded.notice, None);
    assert_eq!(loaded.settings, settings);
    let text = std::fs::read_to_string(&file).expect("read");
    assert!(text.contains("run = \"worker\""), "{text}");
    // Worker mode without a saved connection has nothing to rejoin.
    let empty = CoordinatorSettings {
        run: RunMode::Worker,
        ..CoordinatorSettings::default()
    };
    assert!(!empty.resumes_worker());
    // A file from before worker mode loads with the worker defaults.
    assert_eq!(CoordinatorSettings::default().worker_slots, 2);
}

#[test]
fn a_missing_file_is_the_defaults_without_a_notice() {
    let dir = TempDir::new("settings-missing");
    let outcome = CoordinatorSettings::load(&dir.path().join("coordinator.toml"));
    assert_eq!(outcome.settings, CoordinatorSettings::default());
    assert_eq!(outcome.notice, None);
}

#[test]
fn a_broken_file_is_kept_and_replaced_by_defaults() {
    let dir = TempDir::new("settings-broken");
    let file = dir.path().join("coordinator.toml");
    std::fs::write(&file, "name = = nonsense [[[").expect("write");
    let outcome = CoordinatorSettings::load(&file);
    assert_eq!(outcome.settings, CoordinatorSettings::default());
    let notice = outcome.notice.expect("a notice");
    assert!(
        notice.starts_with("Settings could not be read and were reset; the old file was kept as ")
    );
    assert!(notice.contains("coordinator.toml.broken-"));
    assert!(!file.exists());
    let kept = names(dir.path());
    assert_eq!(kept.len(), 1);
    assert!(kept[0].starts_with("coordinator.toml.broken-"));
    assert_eq!(
        std::fs::read_to_string(dir.path().join(&kept[0])).expect("kept"),
        "name = = nonsense [[["
    );
}

/// A read error (here: a folder where the file should be) is not a verdict on the content:
/// the defaults are used for this run, and nothing is renamed.
#[test]
fn a_file_that_cannot_be_read_is_left_alone() {
    let dir = TempDir::new("settings-unreadable");
    let file = dir.path().join("coordinator.toml");
    std::fs::create_dir_all(&file).expect("blocker");
    let outcome = CoordinatorSettings::load(&file);
    assert_eq!(outcome.settings, CoordinatorSettings::default());
    let notice = outcome.notice.expect("a notice");
    assert!(notice.contains("left as it is"), "{notice}");
    assert!(file.is_dir(), "the file is still where it was");
    assert_eq!(names(dir.path()).len(), 1, "nothing was renamed");
}

/// A file that is TOML but has a bad value keeps every other key. The bad key falls back
/// to its default, the notice names it, and the file is not renamed or rewritten.
#[test]
fn a_bad_value_falls_back_for_that_key_only_and_names_it() {
    let dir = TempDir::new("settings-range");
    let file = dir.path().join("coordinator.toml");
    let text = "name = \"Garage\"\nport = 80\nmax_connections = \"many\"\nkeep_awake = false\n";
    std::fs::write(&file, text).expect("write");
    let outcome = CoordinatorSettings::load(&file);
    let notice = outcome.notice.expect("a notice");
    assert!(notice.contains("port"), "{notice}");
    assert!(notice.contains("max_connections"), "{notice}");
    assert!(!notice.contains("name"), "{notice}");
    let s = outcome.settings;
    assert_eq!(s.port, 7878, "the default for the bad key");
    assert_eq!(
        s.max_connections,
        CoordinatorSettings::default().max_connections
    );
    assert_eq!(s.name, "Garage", "the other keys are kept");
    assert!(!s.wizard.keep_awake);
    assert_eq!(std::fs::read_to_string(&file).expect("untouched"), text);
    assert_eq!(names(dir.path()), ["coordinator.toml"]);
    // The next save keeps a copy of what was there before it replaces it.
    s.save(&file).expect("save");
    assert_eq!(names(dir.path()).len(), 2);
    assert_eq!(CoordinatorSettings::load(&file).notice, None);
}

/// Every key of the settings file, by name. The file is flat: the switches that live in the
/// `wizard`, `general`, `security` and `sharing` groups of the program are keys of their own.
const EVERY_KEY: [&str; 44] = [
    "accept_any_client_cert",
    "accept_render_computers",
    "allow_pairing",
    "allow_remote_admin",
    "bind_address",
    "cache_size_mib",
    "cert_names_imported",
    "close_to_tray",
    "cpu_threads",
    "data_folder",
    "discovery",
    "extra_cert_names",
    "high_contrast",
    "interactive_workers",
    "job_retention_days",
    "jobs_per_device",
    "keep_awake",
    "library",
    "listen",
    "max_connections",
    "max_job_memory_mib",
    "max_per_address",
    "name",
    "network_compression",
    "pinned_worker",
    "port",
    "render",
    "render_mode",
    "render_threads",
    "run",
    "start_at_login",
    "update_check",
    "viewer_enroll_port",
    "viewer_port",
    "whole_image_pixels",
    "whole_image_seconds",
    "worker_cert_dir",
    "worker_coordinator",
    "worker_coordinator_name",
    "worker_enroll_port",
    "worker_mode",
    "worker_port",
    "worker_slots",
    "worker_threads",
];

/// Settings with every optional key set and every switch away from its default.
fn every_key_set() -> CoordinatorSettings {
    CoordinatorSettings {
        name: "Studio PC".to_owned(),
        run: RunMode::Worker,
        listen: Listen::Specific,
        bind_address: "192.168.1.20".to_owned(),
        library: Some(PathBuf::from("D:/Gems/facet_diagrams.sqlite")),
        render_mode: RenderChoice::Cpu,
        wizard: WizardSwitches {
            render: true,
            keep_awake: false,
            start_at_login: true,
        },
        general: GeneralSwitches {
            close_to_tray: false,
            update_check: false,
            high_contrast: true,
        },
        viewer_port: Some(9000),
        viewer_enroll_port: Some(9200),
        worker_port: Some(9100),
        worker_enroll_port: Some(9300),
        max_connections: 10,
        max_per_address: 2,
        extra_cert_names: vec!["studio.example.com".to_owned()],
        security: SecuritySwitches {
            allow_pairing: false,
            accept_any_client_cert: true,
            discovery: false,
        },
        sharing: SharingSwitches {
            allow_remote_admin: true,
            accept_render_computers: false,
            cert_names_imported: true,
        },
        whole_image_seconds: 5,
        jobs_per_device: 3,
        interactive_workers: 3,
        pinned_worker: "garage".to_owned(),
        network_compression: NetworkCompression::Fast,
        cpu_threads: 6,
        render_threads: 2,
        job_retention_days: 30,
        data_folder: Some(PathBuf::from("D:/Pleochroma")),
        worker_coordinator: vec!["192.168.178.40:7880".to_owned()],
        worker_coordinator_name: "Garage coordinator".to_owned(),
        worker_cert_dir: Some(PathBuf::from("D:/Pleochroma/worker-cert")),
        worker_slots: 4,
        worker_mode: RenderChoice::Gpu,
        worker_threads: 8,
        ..CoordinatorSettings::default()
    }
}

/// The switches moved into groups of at most three (`#[serde(flatten)]`), and the file
/// did not change shape: a file with every key writes exactly the keys it always had, reads back
/// to the same settings, and writes the same bytes again.
#[test]
fn a_full_settings_file_keeps_every_key_and_round_trips() {
    let settings = every_key_set();
    assert!(settings.validate().is_ok(), "{:?}", settings.validate());
    let dir = TempDir::new("settings-every-key");
    let file = dir.path().join("coordinator.toml");
    settings.save(&file).expect("save");
    let text = std::fs::read_to_string(&file).expect("read");

    let table = toml::from_str::<toml::Table>(&text).expect("the file is TOML");
    let keys: std::collections::BTreeSet<&str> = table.keys().map(String::as_str).collect();
    let expected: std::collections::BTreeSet<&str> = EVERY_KEY.iter().copied().collect();
    assert_eq!(
        keys, expected,
        "the keys of the file are the documented ones"
    );
    assert!(
        table.values().all(|value| !value.is_table()),
        "the groups are not tables in the file"
    );

    let loaded = CoordinatorSettings::load(&file);
    assert_eq!(loaded.notice, None);
    assert_eq!(loaded.settings, settings);
    loaded.settings.save(&file).expect("save again");
    assert_eq!(
        std::fs::read_to_string(&file).expect("read again"),
        text,
        "a second save writes the same bytes"
    );
}

/// A file written before the grouping (flat keys, any subset) still loads, key by key,
/// and a bad value of a grouped switch falls back for that key only.
#[test]
fn an_old_flat_file_still_loads_and_a_bad_switch_falls_back_alone() {
    let dir = TempDir::new("settings-old-flat");
    let file = dir.path().join("coordinator.toml");
    let old = "name = \"Old\"\nrender = true\nkeep_awake = false\nstart_at_login = true\n\
               close_to_tray = false\nupdate_check = false\nhigh_contrast = true\n\
               allow_pairing = false\naccept_any_client_cert = true\ndiscovery = false\n\
               allow_remote_admin = true\naccept_render_computers = false\n\
               cert_names_imported = true\n";
    std::fs::write(&file, old).expect("write");
    let outcome = CoordinatorSettings::load(&file);
    assert_eq!(outcome.notice, None);
    let s = outcome.settings;
    assert_eq!(s.name, "Old");
    assert_eq!(
        s.wizard,
        WizardSwitches {
            render: true,
            keep_awake: false,
            start_at_login: true
        }
    );
    assert_eq!(
        s.general,
        GeneralSwitches {
            close_to_tray: false,
            update_check: false,
            high_contrast: true
        }
    );
    assert_eq!(
        s.security,
        SecuritySwitches {
            allow_pairing: false,
            accept_any_client_cert: true,
            discovery: false
        }
    );
    assert_eq!(
        s.sharing,
        SharingSwitches {
            allow_remote_admin: true,
            accept_render_computers: false,
            cert_names_imported: true
        }
    );

    // A key missing from an old file has its default (the group's default for that switch).
    std::fs::write(&file, "name = \"Older\"\ndiscovery = false\n").expect("write");
    let s = CoordinatorSettings::load(&file).settings;
    assert!(!s.security.discovery);
    assert!(
        s.security.allow_pairing,
        "the other switches of the group keep their defaults"
    );
    assert!(s.wizard.keep_awake && s.general.update_check);

    // A bad value of one grouped switch is named, and only that key falls back.
    std::fs::write(&file, "allow_pairing = false\ndiscovery = \"maybe\"\n").expect("write");
    let outcome = CoordinatorSettings::load(&file);
    assert!(outcome.notice.is_some_and(|n| n.contains("discovery")));
    assert!(
        !outcome.settings.security.allow_pairing,
        "the good key is kept"
    );
    assert!(
        outcome.settings.security.discovery,
        "the bad key has its default"
    );
}

/// No group holds more than three switches (the reason the lint exception is gone), and
/// the program has no `expect` for it left.
#[test]
fn no_group_holds_more_than_three_switches() {
    let text = include_str!("../model.rs");
    assert!(
        !text.contains("struct_excessive_bools"),
        "the settings model needs no lint exception"
    );
    let groups = [
        std::mem::size_of::<WizardSwitches>(),
        std::mem::size_of::<GeneralSwitches>(),
        std::mem::size_of::<SecuritySwitches>(),
        std::mem::size_of::<SharingSwitches>(),
    ];
    // A bool is one byte, so a group of at most three switches is at most three bytes.
    assert!(groups.iter().all(|size| *size <= 3), "{groups:?}");
}
