//! Tests of the support itself.

mod evidence;
mod require_gpu_process;

use super::TempDir;
use crate::blocks::thread_start::spawn_named;
use std::{
    collections::HashSet,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Barrier},
};

/// The fixtures' `serve` arguments are those of a bare `serve` line, changed only where a test
/// needs it, so a default added or changed in the parser reaches every fixture.
///
/// Fails when a fixture states a default of its own that differs from the parser's.
#[test]
fn the_fixture_serve_args_are_the_parsed_defaults_with_the_test_choices() {
    let line = ["serve".to_owned()];
    let Ok(crate::cli::Command::Serve(mut expected)) = crate::cli::parse(&line) else {
        panic!("`serve` must parse to the serve command");
    };
    expected.bind = "127.0.0.1:0".to_owned();
    expected.threads = 2;
    expected.transport = crate::cli::Transport::InsecureNoTls;
    expected.compute_mode = crate::cli::ComputeMode::Hybrid;
    expected.library = crate::cli::Library::Db("a.sqlite".into());
    expected.max_connections = 16;
    expected.interactive_workers = 0;

    assert_eq!(super::args::insecure_args("a.sqlite".into()), *expected);
}

#[test]
fn the_guard_removes_its_folder_on_drop() {
    let guard = TempDir::new("drop");
    let path = guard.path().to_path_buf();
    let nested = guard.create_dir("a/b");
    std::fs::write(nested.join("key.pem"), b"secret").unwrap();
    assert!(path.is_dir());

    drop(guard);

    assert!(!path.exists(), "the folder and its contents are gone");
}

#[test]
fn the_guard_removes_its_folder_when_the_body_panics() {
    let guard = TempDir::new("panic");
    let path = guard.path().to_path_buf();
    std::fs::write(guard.join("file"), b"x").unwrap();

    let outcome = catch_unwind(AssertUnwindSafe(move || {
        let _guard = guard;
        panic!("the test body fails");
    }));

    assert!(outcome.is_err(), "the body did panic");
    assert!(!path.exists(), "unwinding dropped the guard");
}

#[test]
fn guards_made_at_the_same_instant_get_different_names() {
    const THREADS: usize = 16;
    let start = Arc::new(Barrier::new(THREADS));
    // Every thread is started before any is joined: they meet at the barrier, so joining one
    // before the next is started would wait forever.
    let mut workers = Vec::with_capacity(THREADS);
    for _ in 0..THREADS {
        let start = Arc::clone(&start);
        workers.push(
            spawn_named("temp-same-label", move || {
                start.wait();
                // The same label on purpose: only the sequence keeps the names apart.
                TempDir::new("same")
            })
            .expect("the thread starts"),
        );
    }
    let guards: Vec<TempDir> = workers.into_iter().map(|w| w.join().unwrap()).collect();

    let names: HashSet<_> = guards.iter().map(|g| g.path().to_path_buf()).collect();
    assert_eq!(names.len(), THREADS);
    assert!(guards.iter().all(|g| g.path().is_dir()));
}

/// Fails when a missing adapter stops failing a round that requires one (a GPU test would
/// then pass silently on a machine without a GPU), or stops being skipped otherwise.
#[test]
fn a_missing_adapter_skips_unless_the_round_requires_one() {
    use super::adapter::{Gate, gate};

    assert_eq!(gate(true, false), Gate::Run);
    assert_eq!(gate(true, true), Gate::Run);
    assert_eq!(gate(false, false), Gate::Skip);
    assert_eq!(gate(false, true), Gate::Fail);
}

#[test]
fn a_label_cannot_leave_the_temp_folder() {
    let guard = TempDir::new("../escape/\\here");
    assert_eq!(
        guard.path().parent(),
        Some(std::env::temp_dir().as_path()),
        "the folder sits directly in the temp folder"
    );
}

/// A window test has a fake backend and reads a page's number, text and the
/// rows of a text model. Fails when a helper returns something else than what is shown.
#[cfg(feature = "gui")]
mod window_helpers {
    use crate::{
        control::backend::{CoordinatorBackend, CoordinatorState},
        gui::app::{AppWindow, ShellState},
        test_support::gui::{FakeBackend, read, texts},
    };
    use slint::{
        ComponentHandle, ModelRc, SharedString, VecModel,
        platform::{
            Platform, WindowAdapter,
            software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
        },
    };
    use std::rc::Rc;

    struct Headless;

    impl Platform for Headless {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
        }
    }

    #[test]
    fn the_window_helpers_read_the_state_a_page_shows() {
        slint::platform::set_platform(Box::new(Headless)).expect("a headless platform");
        let window = AppWindow::new().expect("a headless window");
        let shell = window.global::<ShellState>();
        shell.set_page(3);
        shell.set_banner_text("Paused".into());
        let model: ModelRc<SharedString> =
            ModelRc::new(VecModel::from(vec!["a".into(), "b".into()]));
        let backend = FakeBackend::new(CoordinatorState::Stopped);

        assert_eq!(read(&window, |w| w.global::<ShellState>().get_page()), 3);
        assert_eq!(
            read(&window, |w| w
                .global::<ShellState>()
                .get_banner_text()
                .to_string()),
            "Paused"
        );
        assert_eq!(texts(&model), ["a", "b"]);
        assert_eq!(backend.status().state, CoordinatorState::Stopped);
    }
}

#[cfg(feature = "worker")]
mod worker {
    use crate::test_support::{ServerFixture, hdr_scene, tiny_scene, unique_hdr};
    use std::{collections::HashSet, net::TcpListener};

    #[test]
    fn unique_hdr_never_repeats() {
        // More than one lap of a base-250 digit, so a wrapping tag would show.
        let maps: HashSet<Vec<u8>> = (0..600).map(|_| unique_hdr(8, 4)).collect();
        assert_eq!(maps.len(), 600);
    }

    #[test]
    fn unique_hdr_decodes_and_names_its_scene() {
        let bytes = unique_hdr(32, 16);
        let scene = hdr_scene(&bytes, (32, 16), (4, 4));
        assert_eq!(scene.width, tiny_scene().width);
        let decoded = image::codecs::hdr::HdrDecoder::new(std::io::Cursor::new(&bytes)).unwrap();
        let meta = decoded.metadata();
        assert_eq!((meta.width, meta.height), (32, 16));
    }

    /// Fails when `connect_client` hands out a socket without timeouts (a stalled server would
    /// then hang the test round instead of failing it).
    #[test]
    fn connect_client_sets_read_and_write_timeouts() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = crate::test_support::connect_client(listener.local_addr().unwrap());
        assert!(client.read_timeout().unwrap().is_some());
        assert!(client.write_timeout().unwrap().is_some());
    }

    /// Both fixtures start their server with the asset cache inside their
    /// temp folder. Fails when a fixture leaves the cache to the environment or a default.
    #[test]
    fn the_fixtures_keep_the_asset_cache_inside_their_folder() {
        let mut plain = None;
        let server = ServerFixture::insecure_with("cache-pin", |args| {
            plain.clone_from(&args.asset_cache_dir);
        });
        let plain = plain.expect("the fixture names a cache folder");
        assert!(plain.starts_with(server.dir().path()), "{plain:?}");

        let mut coordinator = None;
        let server = ServerFixture::coordinator_with(
            "cache-pin-tls",
            crate::test_support::FAST_LIVENESS,
            |args| {
                coordinator.clone_from(&args.asset_cache_dir);
            },
        );
        let coordinator = coordinator.expect("the fixture names a cache folder");
        assert!(
            coordinator.starts_with(server.dir().path()),
            "{coordinator:?}"
        );
    }

    #[test]
    fn a_dropped_serve_handle_has_released_its_port() {
        let explicit = ServerFixture::insecure("report");
        let report = explicit.shutdown(std::time::Duration::from_secs(10));
        assert!(
            report.is_clean(),
            "an explicit shutdown answers: {report:?}"
        );
        drop(explicit);

        let server = ServerFixture::insecure("port");
        let addr = server.viewer_addr;
        let folder = server.dir().path().to_path_buf();
        assert!(folder.is_dir());

        drop(server);

        TcpListener::bind(addr).expect("the port is free again after the drop");
        assert!(!folder.exists(), "the fixture folder went with the server");
    }
}
