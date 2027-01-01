use super::*;
use std::{
    fs,
    sync::{
        Barrier,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

const DRIVER_KEYS: [&str; 3] = [
    ACO_DEBUG_ENV,
    SHADER_CACHE_DIR_ENV,
    SHADER_CACHE_DISABLE_ENV,
];
const EXPECTED_KEYS: [&str; 3] = [
    "PLEOCHROMA_TEST_EXPECTED_ACO_DEBUG",
    "PLEOCHROMA_TEST_EXPECTED_CACHE_DIR",
    "PLEOCHROMA_TEST_EXPECTED_CACHE_DISABLE",
];
const PROBE: &str = "PLEOCHROMA_TEST_DRIVER_ENV_PROBE";
const PROBE_TEST: &str = "renderer::gpu_driver::env_tests::child_env_probe";

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "pleochroma-driver-env-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("cannot create test directory {} ({error})", path.display()),
            }
        }
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn values(environment: &DriverEnvironment) -> [Option<&OsStr>; 3] {
    [
        environment.aco_debug.as_deref(),
        environment.cache_dir.as_deref(),
        environment.cache_disable.as_deref(),
    ]
}

fn set_values(command: &mut Command, keys: [&str; 3], environment: &DriverEnvironment) {
    for (key, value) in keys.into_iter().zip(values(environment)) {
        if let Some(value) = value {
            command.env(key, value);
        } else {
            command.env_remove(key);
        }
    }
}

fn probe_command(environment: &DriverEnvironment) -> Command {
    let mut command = Command::new(std::env::current_exe().expect("locate the test binary"));
    command.args(["--exact", PROBE_TEST, "--nocapture"]);
    command.env(PROBE, "1");
    set_values(&mut command, DRIVER_KEYS, environment);
    command
}

fn assert_probe(mut command: Command, expected: &DriverEnvironment) {
    set_values(&mut command, EXPECTED_KEYS, expected);
    let output = command.output().expect("run the environment probe");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.lines().any(|line| line == PROBE),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn child_env_probe() {
    if std::env::var_os(PROBE).is_none() {
        return;
    }
    let actual = DRIVER_KEYS.map(std::env::var_os);
    let expected = EXPECTED_KEYS.map(std::env::var_os);
    assert_eq!(actual, expected);
    println!("\n{PROBE}");
}

fn assert_restart(
    prepared: &PreparedWorkaround,
    configured: &DriverEnvironment,
    original: &DriverEnvironment,
) {
    let mut command = probe_command(configured);
    for (key, value) in prepared.restart_env_edits() {
        if let Some(value) = value {
            command.env(key, value);
        } else {
            command.env_remove(key);
        }
    }
    assert_probe(command, original);
}

#[test]
fn child_workaround_uses_isolated_cache_and_restart_restores_empty_or_missing_values() {
    let directory = TestDirectory::new();
    let isolated = directory.0.join(shader_cache_folder());
    for aco_debug in [None, Some(OsString::new())] {
        let original = DriverEnvironment {
            aco_debug,
            cache_dir: Some(OsString::from("user-cache")),
            cache_disable: Some(OsString::from("true")),
        };
        let planned = plan_environment(true, true, &original, Some(&directory.0));
        if original.aco_debug.is_none() {
            assert!(!isolated.exists(), "planning must not create the cache");
        }
        let prepared = planned.prepare();
        assert!(isolated.is_dir());
        let configured = DriverEnvironment {
            aco_debug: Some(OsString::from(RADV_ACO_DEBUG)),
            cache_dir: Some(isolated.clone().into_os_string()),
            ..original.clone()
        };
        assert_eq!(
            prepared.env_edits(),
            [
                (ACO_DEBUG_ENV, OsString::from(RADV_ACO_DEBUG)),
                (SHADER_CACHE_DIR_ENV, isolated.clone().into_os_string()),
            ]
        );
        let mut command = probe_command(&original);
        // Configure the full intended Mesa environment even if the command had a different one.
        command.env(SHADER_CACHE_DISABLE_ENV, "false");
        prepared.configure_child(&mut command);
        assert_probe(command, &configured);
        assert_restart(&prepared, &configured, &original);
    }
}

#[test]
fn child_preserves_user_aco_debug_and_isolates_cache_only_for_nosched() {
    let directory = TestDirectory::new();
    let isolated = directory.0.join(shader_cache_folder());
    for (user, active) in [("noopt", false), ("validateir,nosched", true)] {
        let original = DriverEnvironment {
            aco_debug: Some(OsString::from(user)),
            ..DriverEnvironment::default()
        };
        let prepared = plan_environment(true, true, &original, Some(&directory.0)).prepare();
        assert_eq!(isolated.is_dir(), active);
        assert_eq!(prepared.env_edits().is_empty(), !active);
        let configured = DriverEnvironment {
            cache_dir: active.then(|| isolated.clone().into_os_string()),
            ..original.clone()
        };
        let mut command = probe_command(&original);
        prepared.configure_child(&mut command);
        assert_probe(command, &configured);
        assert_restart(&prepared, &configured, &original);
    }
}

#[cfg(unix)]
#[test]
fn child_and_restart_preserve_non_utf8_user_values() {
    use std::os::unix::ffi::OsStringExt as _;

    let directory = TestDirectory::new();
    let original = DriverEnvironment {
        aco_debug: Some(OsString::from_vec(b"nosched,\xff".to_vec())),
        cache_dir: Some(OsString::from_vec(b"user-cache-\xff".to_vec())),
        cache_disable: None,
    };
    let prepared = plan_environment(true, true, &original, Some(&directory.0)).prepare();
    let configured = DriverEnvironment {
        cache_dir: Some(directory.0.join(shader_cache_folder()).into_os_string()),
        ..original.clone()
    };
    let mut command = probe_command(&original);
    prepared.configure_child(&mut command);
    assert_probe(command, &configured);
    assert_restart(&prepared, &configured, &original);
}

#[test]
fn failed_cache_creation_disables_child_cache_and_restart_restores_the_original_flag() {
    let directory = TestDirectory::new();
    let blocked = directory.0.join("file");
    fs::write(&blocked, "the cache root is a regular file").expect("create blocking file");
    let original = DriverEnvironment {
        aco_debug: None,
        cache_dir: Some(OsString::from("unisolated-cache")),
        cache_disable: Some(OsString::from("false")),
    };
    let configured = DriverEnvironment {
        aco_debug: Some(OsString::from(RADV_ACO_DEBUG)),
        cache_disable: Some(OsString::from("true")),
        ..original.clone()
    };
    for root in [Some(blocked.as_path()), None] {
        let prepared = plan_environment(true, true, &original, root).prepare();
        assert_eq!(
            prepared.status(),
            &WorkaroundStatus::Applied(ShaderCache::Disabled)
        );
        let mut command = probe_command(&original);
        prepared.configure_child(&mut command);
        assert_probe(command, &configured);
        assert_restart(&prepared, &configured, &original);
    }
}

#[test]
fn disabled_and_non_linux_plans_leave_child_environment_alone() {
    let directory = TestDirectory::new();
    let original = DriverEnvironment {
        aco_debug: Some(OsString::from(RADV_ACO_DEBUG)),
        cache_dir: Some(OsString::from("user-cache")),
        cache_disable: Some(OsString::from("false")),
    };
    for (requested, linux) in [(false, true), (true, false)] {
        let prepared = plan_environment(requested, linux, &original, Some(&directory.0)).prepare();
        assert_eq!(prepared.env_edits().len(), 0);
        assert_eq!(prepared.restart_env_edits().len(), 0);
        let mut command = probe_command(&original);
        prepared.configure_child(&mut command);
        assert_probe(command, &original);
    }
    assert!(!directory.0.join(shader_cache_folder()).exists());
}

#[test]
fn concurrent_repeated_child_plans_and_preparation_preserve_parent_environment() {
    let parent = DriverEnvironment::inherited();
    let directory = TestDirectory::new();
    let original = DriverEnvironment::default();
    let barrier = Barrier::new(8);
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                barrier.wait();
                for _ in 0..8 {
                    let plan = plan_environment(true, true, &original, Some(&directory.0));
                    let prepared = plan.prepare();
                    let mut command = Command::new("renderer");
                    prepared.configure_child(&mut command);
                    assert_eq!(prepared.env_edits().len(), 2);
                    assert_eq!(DriverEnvironment::inherited(), parent);
                }
            });
        }
    });
    let configured = DriverEnvironment {
        aco_debug: Some(OsString::from(RADV_ACO_DEBUG)),
        cache_dir: Some(directory.0.join(shader_cache_folder()).into_os_string()),
        cache_disable: None,
    };
    let prepared = plan_environment(true, true, &original, Some(&directory.0)).prepare();
    let mut command = probe_command(&original);
    prepared.configure_child(&mut command);
    assert_probe(command, &configured);
    assert_eq!(DriverEnvironment::inherited(), parent);
}

/// On a record of its own, the first of two adapters is kept
/// exactly. Fails when a second observation overwrites the first, or when an observation on one
/// record reaches the process-wide one.
#[test]
fn the_recorded_adapter_is_the_first_one() {
    let record = AdapterRecord::new();
    assert_eq!(record.first(), None);
    record.record("Test record first (RADV X)", "radv", "Mesa 1.0");
    record.record("Test record second", "other", "2.0");
    assert_eq!(
        record.first(),
        Some(&GpuDriverIdentity {
            name: "Test record first (RADV X)".to_owned(),
            driver: "radv".to_owned(),
            driver_info: "Mesa 1.0".to_owned(),
        })
    );
    // A test of this process may have recorded the real GPU; never one of these names.
    assert!(recorded_adapter().is_none_or(|adapter| !adapter.name.starts_with("Test record")));
}

/// A supplied `ACO_DEBUG` with unrelated tokens reaches the
/// child as it is, through the real preparation and startup application, with and without a
/// cache folder, and the parent environment stays as it was. Fails when preparation or
/// installation replaces the supplied value.
#[test]
fn preparation_keeps_a_supplied_aco_debug_and_the_parent_environment() {
    let parent = DriverEnvironment::inherited();
    let directory = TestDirectory::new();
    let isolated = directory.0.join(shader_cache_folder()).into_os_string();
    let folder = (SHADER_CACHE_DIR_ENV, isolated);
    let disabled = (SHADER_CACHE_DISABLE_ENV, OsString::from("true"));
    for (user, root, expected) in [
        ("validateir,nosched", Some(&directory.0), Some(&folder)),
        ("validateir,nosched", None, Some(&disabled)),
        ("noopt,validateir", Some(&directory.0), None),
        ("noopt,validateir", None, None),
    ] {
        let original = DriverEnvironment {
            aco_debug: Some(OsString::from(user)),
            ..DriverEnvironment::default()
        };
        let prepare =
            || plan_environment(true, true, &original, root.map(PathBuf::as_path)).prepare();
        let prepared = prepare();
        let edits: Vec<_> = expected.into_iter().cloned().collect();
        assert_eq!(prepared.env_edits(), edits, "{user} {root:?}");
        let mut command = Command::new("renderer");
        prepared.configure_child(&mut command);
        let child_value = command
            .get_envs()
            .find(|(key, _)| *key == ACO_DEBUG_ENV)
            .and_then(|(_, value)| value);
        assert_eq!(child_value, Some(OsStr::new(user)), "{root:?}");
        // The in-process application, on a startup record of its own.
        let mut writes = Vec::new();
        let _status = StartupApplication::default()
            .install(prepare(), |key, value| writes.push((key, value.to_owned())));
        assert_eq!(writes, edits, "{user} {root:?}");
        assert_eq!(DriverEnvironment::inherited(), parent);
    }
}

#[test]
fn startup_claim_precedes_writes_and_completed_application_is_reused() {
    let startup = StartupApplication::default();
    let original = DriverEnvironment::default();
    let prepare = |requested| plan_environment(requested, true, &original, None).prepare();
    let mut changes = Vec::new();
    assert_eq!(
        startup.install(prepare(false), |_, _| panic!(
            "disabled startup wrote a variable"
        )),
        WorkaroundStatus::NotRequested
    );
    let status = startup.install(prepare(true), |key, value| {
        assert!(
            startup.restoration.get().is_some(),
            "unclaimed startup write"
        );
        changes.push((key, value.to_owned()));
    });
    assert_eq!(status, WorkaroundStatus::Applied(ShaderCache::Disabled));
    assert_eq!(
        changes,
        [
            (ACO_DEBUG_ENV, OsString::from(RADV_ACO_DEBUG)),
            (SHADER_CACHE_DISABLE_ENV, OsString::from("true")),
        ]
    );
    assert_eq!(
        startup.install(prepare(false), |_, _| panic!(
            "repeated startup wrote a variable"
        )),
        status
    );
}

#[test]
fn interrupted_startup_keeps_the_claim_and_previous_environment() {
    let startup = StartupApplication::default();
    let original = DriverEnvironment::default();
    let prepare = || plan_environment(true, true, &original, None).prepare();
    let mut writes = 0;
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            startup.install(prepare(), |_, _| {
                writes += 1;
                assert_ne!(writes, 2, "simulated interruption after the first write");
            });
        }))
        .is_err()
    );
    assert_eq!(writes, 2);
    assert_eq!(
        startup.restoration.get().map(Vec::as_slice),
        Some(&[(ACO_DEBUG_ENV, None), (SHADER_CACHE_DISABLE_ENV, None)][..])
    );
    assert!(startup.status.get().is_none());
    let mut retry_writes = 0;
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            startup.install(prepare(), |_, _| retry_writes += 1);
        }))
        .is_err()
    );
    assert_eq!(retry_writes, 0);
}
