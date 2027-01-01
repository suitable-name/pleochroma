//! Every combination of the independent `serve` switches, pinned: which parse and what they
//! mean, and which are refused. The result is read through [`summary`], the one place that
//! knows how `ServeArgs` stores the switches.

use crate::cli::{Command, ServeArgs, parse};

/// The switches, as typed. `--db` carries its value; `--only-cpu` implies `--render`.
const SWITCHES: [&[&str]; 14] = [
    &["--allow-remote"],
    &["--allow-remote-admin"],
    &["--trust-any-client-cert"],
    &["--insecure-no-tls"],
    &["--no-enroll"],
    &["--no-workers"],
    &["--no-library"],
    &["--db", "lib.sqlite"],
    &["--render"],
    &["--only-cpu"],
    &["--enroll-bind", "127.0.0.1:7879"],
    &["--worker-bind", "0.0.0.0:9880"],
    &["--worker-enroll-bind", "0.0.0.0:9881"],
    &["--worker-allowlist", "workers.txt"],
];

const ALLOW_REMOTE: usize = 0;
const ALLOW_REMOTE_ADMIN: usize = 1;
const TRUST_ANY: usize = 2;
const INSECURE: usize = 3;
const NO_ENROLL: usize = 4;
const NO_WORKERS: usize = 5;
const NO_LIBRARY: usize = 6;
const DB: usize = 7;
const RENDER: usize = 8;
const ONLY_CPU: usize = 9;
const ENROLL_BIND: usize = 10;
const WORKER_BIND: usize = 11;
const WORKER_ENROLL_BIND: usize = 12;
const WORKER_ALLOWLIST: usize = 13;

/// Who may connect, as a parsed `serve` line means it.
#[derive(Debug, PartialEq, Eq)]
struct Access {
    allow_remote: bool,
    allow_remote_admin: bool,
    /// Trusting any client certificate; never with plain TCP, where there is no certificate.
    trust_any: bool,
}

/// Which parts of the coordinator start closed, as a parsed `serve` line means it.
#[derive(Debug, PartialEq, Eq)]
struct Closed {
    insecure: bool,
    /// The pairing listeners start closed: `--no-enroll`, or plain TCP (it has none).
    enroll_off: bool,
    /// The worker port starts closed: `--no-workers`, or plain TCP (it has none).
    workers_off: bool,
}

/// What a parsed `serve` line means, whatever the struct looks like.
#[derive(Debug, PartialEq, Eq)]
struct Summary {
    access: Access,
    closed: Closed,
    no_library: bool,
    db: Option<String>,
    render: bool,
    /// The four addresses and the allowlist are kept with `--no-enroll` / `--no-workers` (the
    /// switch can open the listener later at that address) and dropped with plain TCP.
    enroll_bind: Option<String>,
    worker_bind: Option<String>,
    worker_enroll_bind: Option<String>,
    worker_allowlist: Option<String>,
}

fn summary(args: &ServeArgs) -> Summary {
    Summary {
        access: Access {
            allow_remote: args.allow_remote,
            allow_remote_admin: args.allow_remote_admin,
            trust_any: args.trust_any_client_cert(),
        },
        closed: Closed {
            insecure: args.insecure_no_tls(),
            enroll_off: args.no_enroll(),
            workers_off: args.no_workers(),
        },
        no_library: args.no_library(),
        db: args.db().map(|p| p.display().to_string()),
        render: args.render,
        enroll_bind: args.enroll_bind().map(str::to_owned),
        worker_bind: args.worker_bind().map(str::to_owned),
        worker_enroll_bind: args.worker_enroll_bind().map(str::to_owned),
        worker_allowlist: args
            .worker_allowlist()
            .map(|path| path.display().to_string()),
    }
}

fn line_for(mask: usize) -> Vec<String> {
    let mut line = vec!["serve".to_owned()];
    for (bit, words) in SWITCHES.iter().enumerate() {
        if mask & (1 << bit) != 0 {
            line.extend(words.iter().map(ToString::to_string));
        }
    }
    line
}

/// All 16384 subsets of the fourteen switches. A subset parses unless it names
/// both `--db` and `--no-library`, or asks for rendering on a build without the `worker` feature;
/// a parsed line means exactly the switches it names. `--worker-bind`, `--worker-enroll-bind`,
/// `--worker-allowlist` and `--enroll-bind` are ACCEPTED together with `--no-workers` and
/// `--no-enroll` (the switch can open the listener later, at that address) and IGNORED together
/// with `--insecure-no-tls` (plain TCP has no such listener).
#[test]
fn every_combination_of_the_serve_switches_parses_to_what_it_names_or_is_refused() {
    for mask in 0..(1_usize << SWITCHES.len()) {
        let has = |bit: usize| mask & (1 << bit) != 0;
        let line = line_for(mask);
        let renders = has(RENDER) || has(ONLY_CPU);
        let parsed = parse(&line);
        if has(DB) && has(NO_LIBRARY) {
            let err = parsed.unwrap_err();
            assert!(err.contains("--no-library and --db"), "{line:?}: {err}");
            continue;
        }
        if renders && !cfg!(feature = "worker") {
            assert!(parsed.is_err(), "{line:?}");
            continue;
        }
        let Ok(Command::Serve(args)) = &parsed else {
            panic!("{line:?} must parse: {parsed:?}");
        };
        let expected = Summary {
            access: Access {
                allow_remote: has(ALLOW_REMOTE),
                allow_remote_admin: has(ALLOW_REMOTE_ADMIN),
                trust_any: has(TRUST_ANY) && !has(INSECURE),
            },
            closed: Closed {
                insecure: has(INSECURE),
                enroll_off: has(NO_ENROLL) || has(INSECURE),
                workers_off: has(NO_WORKERS) || has(INSECURE),
            },
            no_library: has(NO_LIBRARY),
            db: has(DB).then(|| "lib.sqlite".to_owned()),
            render: renders,
            enroll_bind: (has(ENROLL_BIND) && !has(INSECURE)).then(|| "127.0.0.1:7879".to_owned()),
            worker_bind: (has(WORKER_BIND) && !has(INSECURE)).then(|| "0.0.0.0:9880".to_owned()),
            worker_enroll_bind: (has(WORKER_ENROLL_BIND) && !has(INSECURE))
                .then(|| "0.0.0.0:9881".to_owned()),
            worker_allowlist: (has(WORKER_ALLOWLIST) && !has(INSECURE))
                .then(|| "workers.txt".to_owned()),
        };
        assert_eq!(summary(args), expected, "{line:?}");
    }
}

/// The order of the switches on the line does not matter.
#[test]
fn the_order_of_the_serve_switches_does_not_matter() {
    let forward = parse(&[
        "serve".to_owned(),
        "--trust-any-client-cert".to_owned(),
        "--insecure-no-tls".to_owned(),
        "--no-enroll".to_owned(),
    ]);
    let backward = parse(&[
        "serve".to_owned(),
        "--no-enroll".to_owned(),
        "--insecure-no-tls".to_owned(),
        "--trust-any-client-cert".to_owned(),
    ]);
    assert_eq!(forward, backward);
    // The worker port flags are dropped by plain TCP wherever they stand.
    let words = |parts: &[&str]| -> Vec<String> { parts.iter().map(ToString::to_string).collect() };
    let before = parse(&words(&[
        "serve",
        "--worker-bind",
        "0.0.0.0:9880",
        "--insecure-no-tls",
    ]));
    let after = parse(&words(&[
        "serve",
        "--insecure-no-tls",
        "--worker-bind",
        "0.0.0.0:9880",
    ]));
    assert_eq!(before, after);
    assert_eq!(before, parse(&words(&["serve", "--insecure-no-tls"])));
}
