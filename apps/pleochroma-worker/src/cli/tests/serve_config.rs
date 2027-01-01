//! `serve --config <file>`: the start values come from the settings file and the flags of the line
//! win over it. Nothing opens a port: the arguments are read, never run.

use crate::{
    cli::{
        ComputeMode, Library, ServeFlag, parse, parse_serve_flags, serve_start, serve_start_from,
    },
    settings::{CoordinatorSettings, Listen, SecuritySwitches},
    test_support::TempDir,
};
use pleochroma_net::messages::adaptive::PayloadChoice;
use std::path::PathBuf;

/// Settings that differ from the defaults in what `serve` starts with, saved to a file in `dir`.
fn saved_settings(dir: &TempDir) -> (PathBuf, CoordinatorSettings) {
    let file = dir.join("coordinator.toml");
    let settings = CoordinatorSettings {
        name: "Studio".to_owned(),
        listen: Listen::Network,
        port: 9000,
        worker_port: Some(9500),
        security: SecuritySwitches {
            allow_pairing: false,
            accept_any_client_cert: true,
            ..SecuritySwitches::default()
        },
        max_connections: 10,
        library: Some(dir.join("lib.sqlite")),
        ..CoordinatorSettings::default()
    };
    settings.save(&file).expect("the settings file is written");
    (file, settings)
}

fn words(parts: &[&str]) -> Vec<String> {
    parts.iter().map(ToString::to_string).collect()
}

/// A serve with `--config` takes its ports, switches and library from the file.
#[test]
fn a_serve_with_a_settings_file_takes_its_values_from_the_file() {
    let dir = TempDir::new("serve-config-file");
    let (file, _) = saved_settings(&dir);
    let outcome = CoordinatorSettings::load(&file);
    let start = serve_start_from(&outcome, &file, dir.path(), &[]).unwrap();
    assert_eq!(start.notice, None);
    let args = start.args;
    assert_eq!(args.bind, "0.0.0.0:9000");
    assert_eq!(args.worker_bind(), Some("0.0.0.0:9500"));
    assert!(args.no_enroll());
    assert!(args.trust_any_client_cert());
    assert_eq!(args.max_connections, 10);
    assert_eq!(args.library, Library::Db(dir.join("lib.sqlite")));
}

/// A flag on the line wins over the file; what the line does not name stays the file's.
#[test]
fn an_explicit_flag_wins_over_the_settings_file() {
    let dir = TempDir::new("serve-config-flags");
    let (file, _) = saved_settings(&dir);
    let flags = parse_serve_flags(&words(&[
        "--bind",
        "127.0.0.1:0",
        "--max-connections",
        "3",
        "--no-library",
        "--no-workers",
    ]))
    .unwrap();
    let start =
        serve_start_from(&CoordinatorSettings::load(&file), &file, dir.path(), &flags).unwrap();
    let args = start.args;
    assert_eq!(args.bind, "127.0.0.1:0");
    assert_eq!(args.max_connections, 3);
    assert_eq!(args.library, Library::None);
    assert!(args.no_workers());
    // Not named on the line: the file's.
    assert_eq!(args.worker_bind(), Some("0.0.0.0:9500"));
    assert!(args.trust_any_client_cert());
}

/// A missing file gives the defaults of the settings and a notice saying so.
#[test]
fn a_missing_settings_file_gives_a_notice_and_the_defaults() {
    let dir = TempDir::new("serve-config-missing");
    let file = dir.join("absent.toml");
    let start =
        serve_start_from(&CoordinatorSettings::load(&file), &file, dir.path(), &[]).unwrap();
    let notice = start.notice.expect("a missing file is reported");
    assert!(notice.contains("does not exist"), "{notice}");
    let defaults = CoordinatorSettings::default()
        .serve_args(dir.path())
        .unwrap();
    assert_eq!(start.args, defaults);
}

/// A file that is no settings gives the loader's notice and the defaults.
#[test]
fn an_invalid_settings_file_gives_a_notice_and_the_defaults() {
    let dir = TempDir::new("serve-config-invalid");
    let file = dir.join("coordinator.toml");
    std::fs::write(&file, "").unwrap();
    let start =
        serve_start_from(&CoordinatorSettings::load(&file), &file, dir.path(), &[]).unwrap();
    let notice = start.notice.expect("an empty file is reported");
    assert!(notice.contains("coordinator.toml.broken-"), "{notice}");
    let defaults = CoordinatorSettings::default()
        .serve_args(dir.path())
        .unwrap();
    assert_eq!(start.args, defaults);
}

/// Without `--config` nothing is read: the flags lay over the command-line defaults, as `parse`.
#[test]
fn without_a_settings_file_nothing_changes() {
    let line = words(&["--max-connections", "5", "--no-workers"]);
    let start = serve_start(&line, None).unwrap();
    assert_eq!(start.notice, None);
    let mut whole = vec!["serve".to_owned()];
    whole.extend(line);
    let Ok(crate::cli::Command::Serve(parsed)) = parse(&whole) else {
        panic!("the line must parse as serve");
    };
    assert_eq!(start.args, *parsed);
    assert!(serve_start(&words(&["--bogus"]), None).is_err());
}

/// With a file the process runs with its settings: the name and the extra certificate names are
/// the file's, as in the window, in every build (a build without the window read neither).
#[test]
fn a_serve_with_a_settings_file_makes_its_settings_the_live_ones() {
    let dir = TempDir::new("serve-config-live");
    let file = dir.join("coordinator.toml");
    CoordinatorSettings {
        extra_cert_names: vec!["studio.example.com".to_owned()],
        ..saved_settings(&dir).1
    }
    .save(&file)
    .expect("the settings file is written");
    let _store = crate::settings::empty_for_test();
    let start = serve_start(&[], Some(&file)).unwrap();
    assert_eq!(start.args.bind, "0.0.0.0:9000");
    assert_eq!(crate::control::status::configured_display_name(), "Studio");
    assert_eq!(
        crate::control::status::extra_certificate_names(),
        ["studio.example.com"]
    );
}

/// Without a file the name is this computer's and the certificate lists no extra name.
#[test]
fn a_serve_without_a_settings_file_goes_by_the_computers_name() {
    let _store = crate::settings::empty_for_test();
    assert_eq!(
        crate::control::status::configured_display_name(),
        crate::control::status::default_display_name()
    );
    assert_eq!(
        crate::control::status::extra_certificate_names(),
        Vec::<String>::new()
    );
}

/// Every flag, written as the words the Tools page prints, reads back as itself.
#[test]
fn every_serve_flag_written_as_words_reads_back_as_itself() {
    let flags = vec![
        ServeFlag::Bind("127.0.0.1:7878".to_owned()),
        ServeFlag::Threads(3),
        ServeFlag::AllowRemote,
        ServeFlag::AllowRemoteAdmin,
        ServeFlag::Ca(PathBuf::from("ca.pem")),
        ServeFlag::Cert(PathBuf::from("server.pem")),
        ServeFlag::Key(PathBuf::from("server.key")),
        ServeFlag::Allowlist(PathBuf::from("viewers.txt")),
        ServeFlag::TrustAnyClientCert,
        ServeFlag::InsecureNoTls,
        ServeFlag::EnrollBind("127.0.0.1:7879".to_owned()),
        ServeFlag::NoEnroll,
        ServeFlag::WorkerBind("0.0.0.0:9880".to_owned()),
        ServeFlag::WorkerEnrollBind("0.0.0.0:9881".to_owned()),
        ServeFlag::NoWorkers,
        ServeFlag::WorkerAllowlist(PathBuf::from("workers.txt")),
        ServeFlag::Db(PathBuf::from("lib.sqlite")),
        ServeFlag::MaxConnections(10),
        ServeFlag::MaxPreauthPerIp(2),
        ServeFlag::InteractiveWorkers(2),
        ServeFlag::PinInteractiveWorker("garage".to_owned()),
        ServeFlag::MaxJobMemoryMib(512),
        ServeFlag::WholeImageSecs(5.0),
        ServeFlag::WholeImagePixelSamples(1000),
        ServeFlag::JobsPerViewer(3),
        ServeFlag::PayloadEncoding(PayloadChoice::Auto),
        ServeFlag::Render,
        ServeFlag::Compute(ComputeMode::OnlyCpu),
    ];
    let line: Vec<String> = flags.iter().flat_map(ServeFlag::words).collect();
    assert_eq!(parse_serve_flags(&line).unwrap(), flags);
    // `all` is the way a count of "every worker" is written.
    let all = ServeFlag::InteractiveWorkers(crate::cli::ALL_INTERACTIVE_WORKERS);
    assert_eq!(all.words(), words(&["--interactive-workers", "all"]));
    assert_eq!(parse_serve_flags(&all.words()).unwrap(), vec![all]);
}
