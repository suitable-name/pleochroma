//! A browser and its pages for the page tests (`tests/page`), feature `ui-harness`.
//!
//! A [`Browser`] keeps what outlives a page: the small storage, the database, the downloads,
//! the clipboard and the clock. [`Browser::page`] runs one page load on a fresh thread, with
//! the real app on Slint's software window and the native half of `platform` in place of the
//! browser. A [`Page`] is driven like a person drives the app: pointer and keys go through
//! the window at the element's place, so a covered or disabled control does not react.
//!
//! Nothing runs by itself. Every action of a [`Page`] ends in [`Page::settle`]; time moves
//! with [`Page::wait_ms`]; a Worker computes when the test asks it to ([`Page::workers`]).
//!
//! Elements are found by their accessible label or their id, which needs the UI compiled
//! with debug info (the feature does that, see `build.rs`). [`Page::save_picture`] draws the
//! software window into a PNG file for a person to look at.

pub mod database;
mod doubles;
mod editor;
mod input;
mod pictures;
mod popups;
mod query;
mod surfaces;
mod views;

use std::{
    cell::{Cell, Ref, RefCell},
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    rc::Rc,
    time::Duration,
};

use pleochroma_cut_core::Design;
use pleochroma_web_core::host::native::{clock, tasks};
use slint::{
    ComponentHandle, PhysicalSize, PlatformError,
    platform::{
        Platform, WindowAdapter, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};

use crate::{
    AppModel, AppWindow,
    app::Ctx,
    platform::native::{self, Profile, db, page},
};
pub use crate::{
    app::state::WebApp,
    platform::{
        FileRequest,
        native::{out::Download, page::refuse_listener},
    },
};
pub use doubles::{Storage, Workers};

/// The before side of the open comparison: its design, and whether it holds solved masts.
/// `None` without an open comparison.
#[must_use]
pub fn compare_before_side() -> Option<(Design, bool)> {
    crate::editor::compare::with_session(|session| {
        let before = &session.sides[0];
        (before.design().clone(), before.has_masts())
    })
}

/// The stack of a page's thread: building the window takes much of it in a debug build.
const PAGE_STACK_BYTES: usize = 32 * 1024 * 1024;

/// The longest the clock moves in one step while a test waits.
const FRAME_MS: u64 = 16;

/// How often a wait builds what is newly shown, in milliseconds of the page's clock.
const BUILD_MS: u64 = 96;

/// How many rounds [`Page::settle`] takes before it calls the page stuck.
const SETTLE_ROUNDS: usize = 20_000;

/// A browser: what stays when a page is reloaded.
#[derive(Default)]
pub struct Browser {
    profile: Profile,
    /// What the next page load does before the app starts.
    setup: Option<Box<dyn FnOnce() + Send>>,
}

impl Browser {
    /// A browser that has never seen the app.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs `setup` on the next page's thread before the app starts, so that what the app
    /// does while it loads can be held back or made to fail ([`database`]).
    pub fn before_next_load(&mut self, setup: impl FnOnce() + Send + 'static) {
        self.setup = Some(Box::new(setup));
    }

    /// Loads the app in a page, runs `visit` on it and unloads the page. A second call is a
    /// reload of the same tab.
    ///
    /// # Panics
    ///
    /// With the panic of `visit` or of the app, and when no thread can be started.
    pub fn page<R: Send>(&mut self, visit: impl FnOnce(&Page) -> R + Send) -> R {
        let profile = std::mem::take(&mut self.profile);
        let setup = self.setup.take();
        let outcome = std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name("page".to_owned())
                .stack_size(PAGE_STACK_BYTES)
                .spawn_scoped(scope, move || run_page(profile, setup, visit))
                .expect("a page's thread starts")
                .join()
        });
        match outcome {
            Ok((profile, result)) => {
                self.profile = profile;
                result.unwrap_or_else(|panic| resume_unwind(panic))
            }
            Err(panic) => resume_unwind(panic),
        }
    }

    /// Closes the tab: the next page is a new one, with an empty `sessionStorage`.
    pub fn close_tab(&mut self) {
        self.profile.small.session.clear();
    }
}

fn run_page<R>(
    profile: Profile,
    setup: Option<Box<dyn FnOnce() + Send>>,
    visit: impl FnOnce(&Page) -> R,
) -> (Profile, std::thread::Result<R>) {
    native::install(profile);
    let result = catch_unwind(AssertUnwindSafe(|| {
        if let Some(setup) = setup {
            setup();
        }
        let page = Page::load();
        visit(&page)
    }));
    (native::take(), result)
}

/// Slint's platform for one test thread: a software window and the page's clock.
struct Headless {
    /// Zero, so that two clicks of a test are two clicks, except within a double click.
    click_interval: Rc<Cell<Duration>>,
}

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }

    fn duration_since_start(&self) -> Duration {
        native::monotonic()
    }

    fn click_interval(&self) -> Duration {
        self.click_interval.get()
    }

    fn cursor_flash_cycle(&self) -> Duration {
        Duration::ZERO
    }
}

/// A message the app showed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    /// "info", "success", "warning" or "error".
    pub kind: String,
    /// The text.
    pub message: String,
}

/// One load of the app.
pub struct Page {
    ui: AppWindow,
    ctx: Ctx,
    click_interval: Rc<Cell<Duration>>,
    toasts: RefCell<Vec<Toast>>,
}

impl Page {
    fn load() -> Self {
        let click_interval = Rc::new(Cell::new(Duration::ZERO));
        slint::platform::set_platform(Box::new(Headless {
            click_interval: Rc::clone(&click_interval),
        }))
        .expect("a page's thread has no platform yet");
        let ui = AppWindow::new().expect("the window builds");
        ui.window()
            .dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
        let (width, height) = page::DEFAULT_SIZE;
        ui.window().set_size(PhysicalSize::new(width, height));
        let ctx = crate::app::start(&ui);
        ui.show().expect("the window shows");
        ui.window()
            .dispatch_event(WindowEvent::WindowActiveChanged(true));
        let loaded = Self {
            ui,
            ctx,
            click_interval,
            toasts: RefCell::default(),
        };
        loaded.settle();
        loaded
    }

    /// Runs everything that is due now: tasks, timers, change handlers and database
    /// requests that are not held.
    ///
    /// # Panics
    ///
    /// When the page never comes to rest.
    pub fn settle(&self) {
        self.run_due(true);
    }

    /// [`Self::settle`], building what is newly shown only when `build`.
    fn run_due(&self, build: bool) {
        let mut idle = 0;
        let mut walked = !build;
        for _ in 0..SETTLE_ROUNDS {
            let polls = tasks::run_until_stalled();
            slint::platform::update_timers_and_animations();
            self.record_toast();
            let worked = db::step();
            if polls == 0 && !worked {
                idle += 1;
                if idle == 2 {
                    if walked {
                        return;
                    }
                    // What that builds reports itself in the rounds that follow.
                    self.build_shown();
                    walked = true;
                    idle = 0;
                }
            } else {
                idle = 0;
                walked = !build;
            }
        }
        panic!("the page never came to rest");
    }

    /// Builds what the window's conditions and repeaters show, as drawing a frame does: a
    /// view that was just switched on then reports its size and follows its changes. Nothing
    /// draws the software window by itself.
    fn build_shown(&self) {
        // Walking the whole tree builds it; no element has this id.
        let view = self.view();
        let none = view
            .root
            .query_descendants()
            .match_id("Harness::nothing")
            .find_first();
        debug_assert!(none.is_none());
    }

    /// Lets `ms` milliseconds pass, firing each timer at its time.
    pub fn wait_ms(&self, ms: u64) {
        self.settle();
        let mut left = ms;
        let mut unbuilt = 0;
        while left > 0 {
            let until_timer = slint::platform::duration_until_next_timer_update()
                .map_or(FRAME_MS, |wait| {
                    u64::try_from(wait.as_millis()).unwrap_or(FRAME_MS)
                });
            let slice = until_timer.clamp(1, FRAME_MS).min(left);
            clock::advance(slice);
            left -= slice;
            // Walking the tree at every step would slow long waits down.
            unbuilt += slice;
            let build = unbuilt >= BUILD_MS || left == 0;
            if build {
                unbuilt = 0;
            }
            self.run_due(build);
        }
    }

    fn record_toast(&self) {
        let model = self.ui.global::<AppModel>();
        if !model.get_toast_visible() {
            return;
        }
        let toast = Toast {
            kind: model.get_message_kind().to_string(),
            message: model.get_message().to_string(),
        };
        let mut toasts = self.toasts.borrow_mut();
        if toasts.last() != Some(&toast) {
            toasts.push(toast);
        }
    }

    /// The app's state.
    #[must_use]
    pub fn app(&self) -> Ref<'_, WebApp> {
        self.ctx.state.borrow()
    }

    /// The window, for reading its models.
    #[must_use]
    pub const fn ui(&self) -> &AppWindow {
        &self.ui
    }

    /// Every message shown on this page so far, oldest first.
    #[must_use]
    pub fn toasts(&self) -> Vec<Toast> {
        self.toasts.borrow().clone()
    }
}
