//! Tests for the coordinator window's start-up helpers. The shell's decisions (pill, banner,
//! tray, Run a coordinator here) are tested in `shell/tests.rs`.

use super::*;

#[test]
fn active_backend_switches_for_every_clone() {
    // `LocalBackend::new` registers the process-wide restart hook: hold its test lock.
    let _hook = crate::blocks::lock::lock(&crate::admin::restart::TEST_LOCK);
    let first: Arc<dyn CoordinatorBackend> = LocalBackend::new();
    let second: Arc<dyn CoordinatorBackend> = LocalBackend::new();
    let active = ActiveBackend::new(Arc::clone(&first));
    let clone = active.clone();
    assert!(Arc::ptr_eq(&clone.get(), &first));
    active.set(Arc::clone(&second));
    assert!(Arc::ptr_eq(&clone.get(), &second));
}

#[test]
fn options_come_from_the_global_flags() {
    let flags = GlobalFlags {
        headless: false,
        minimized: true,
        config: Some(PathBuf::from("c.toml")),
    };
    let options = GuiOptions::from(&flags);
    assert!(options.minimized);
    assert_eq!(options.config, Some(PathBuf::from("c.toml")));
}

/// A window platform without a screen or an event loop.
struct Headless;

impl slint::platform::Platform for Headless {
    fn create_window_adapter(
        &self,
    ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
        Ok(
            slint::platform::software_renderer::MinimalSoftwareWindow::new(
                slint::platform::software_renderer::RepaintBufferType::NewBuffer,
            ),
        )
    }
}

/// A headless window.
fn headless_window() -> AppWindow {
    slint::platform::set_platform(Box::new(Headless)).expect("a headless platform");
    AppWindow::new().expect("a headless window")
}

/// Arguments that cannot be built become the `Error` state, and the shell shows the
/// reason in the banner; nothing is launched. Fails when the failure is only logged.
#[test]
fn arguments_that_cannot_be_built_show_in_the_banner() {
    let _hook = crate::blocks::lock::lock(&crate::admin::restart::TEST_LOCK);
    let window = headless_window();
    let local = LocalBackend::new();
    let launched = std::cell::Cell::new(false);

    launch_prepared(&local, Err("the port is not valid".to_owned()), |_| {
        launched.set(true);
    });

    assert!(!launched.get(), "nothing may be launched");
    assert_eq!(
        local.state(),
        CoordinatorState::Error("the port is not valid".to_owned())
    );
    let env = ShellEnv {
        local: Arc::clone(&local),
        backend: ActiveBackend::new(local.clone()),
    };
    let status = local.status();
    shell::refresh(&window, &env, &status, &mut ShellTracker::default());
    let shown = window.global::<ShellState>();
    assert_eq!(
        shown.get_banner_text(),
        "The coordinator could not start: the port is not valid"
    );
    assert_eq!(shown.get_banner_tone(), 2);
}

/// Records the raise steps in the order they are asked.
#[derive(Default)]
struct StepLog(RefCell<Vec<&'static str>>);

impl Raise for StepLog {
    fn show_window(&self) {
        self.0.borrow_mut().push("show");
    }
    fn unminimize(&self) {
        self.0.borrow_mut().push("unminimize");
    }
    fn focus(&self) {
        self.0.borrow_mut().push("focus");
    }
}

/// A second start (or the tray) shows the window, takes it out of minimized and asks
/// for the focus, in that order; the focus step is what raises a window another one covers.
#[test]
fn a_second_start_raises_and_focuses_the_open_window() {
    let log = StepLog::default();
    raise(&log);
    assert_eq!(*log.0.borrow(), ["show", "unminimize", "focus"]);
}
