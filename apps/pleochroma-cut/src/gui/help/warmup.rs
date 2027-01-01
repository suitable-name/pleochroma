//! Building the manual and its search index off the UI thread.
//!
//! Nothing of the manual is built at startup. The first request for Help (the window, a
//! topic, the glossary dialog) asks ([`request`]) for the parsed chapters, the search texts
//! and the glossary, which one worker per main window builds. Both windows show the state of
//! that one build ([`BuildState`]) and are told when it ends ([`subscribe`]).

use super::{glossary, glossary_dialog, manual};
use crate::gui::latest_worker::LatestWorker;
use std::rc::Rc;

/// How far the manual is on its way from the program's text to the parsed chapters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum BuildState {
    /// Nobody asked for it yet.
    #[default]
    Unread,
    /// The worker is building it.
    Building,
    /// It is there.
    Ready,
    /// The build panicked, or the system refused the thread.
    Failed,
}

/// Told when a build ends.
type Listener = Rc<dyn Fn(BuildState)>;

/// The one build of a main window: its worker, how far it is and who waits for it.
#[derive(Default)]
struct ManualBuild {
    worker: Option<Rc<Warmup>>,
    state: BuildState,
    listeners: Vec<Listener>,
}

impl ManualBuild {
    /// Someone asks for the manual: `submit` is called when a build is to be started, and
    /// says whether the worker took it.
    fn asked(&mut self, ready: bool, submit: impl FnOnce() -> bool) -> BuildState {
        self.state = match self.state {
            _ if ready => BuildState::Ready,
            BuildState::Unread | BuildState::Failed => {
                if submit() {
                    BuildState::Building
                } else {
                    BuildState::Failed
                }
            }
            state @ (BuildState::Building | BuildState::Ready) => state,
        };
        self.state
    }

    /// The build ended; returns who is to be told.
    fn settled(&mut self, built: bool) -> Vec<Listener> {
        self.state = if built {
            BuildState::Ready
        } else {
            BuildState::Failed
        };
        self.listeners.clone()
    }
}

crate::gui::window_local::window_local! {
    /// The build of this window. The setup of a window put the listeners there.
    static MANUAL: ManualBuild, holds: |build| !build.listeners.is_empty();
}

/// Whether the manual and the glossary are built, so that using them cannot block.
pub(super) fn is_ready() -> bool {
    manual::is_built() && glossary::is_built() && glossary_dialog::rows_if_built().is_some()
}

/// How far the build is, without asking for one.
pub(super) fn state() -> BuildState {
    if is_ready() {
        BuildState::Ready
    } else {
        MANUAL.peek(|build| build.state)
    }
}

/// Asks for the manual: starts a build when none ran yet or the last one failed. Returns the
/// state after the call.
pub(super) fn request() -> BuildState {
    let worker = MANUAL.with_mut(|build| {
        Rc::clone(build.worker.get_or_insert_with(|| {
            Rc::new(Warmup::spawn(
                || {
                    let _ = slint::invoke_from_event_loop(|| landed(true));
                },
                || {
                    let _ = slint::invoke_from_event_loop(|| landed(false));
                },
            ))
        }))
    });
    MANUAL.with_mut(|build| build.asked(is_ready(), || worker.request()))
}

/// Calls `listener` on the window thread each time a build ends.
pub(super) fn subscribe(listener: impl Fn(BuildState) + 'static) {
    MANUAL.with_mut(|build| build.listeners.push(Rc::new(listener)));
}

/// The worker's answer on the window thread. Nothing is borrowed while the listeners run, so
/// one may ask again or subscribe.
fn landed(built: bool) {
    let listeners = MANUAL.with_mut(|build| build.settled(built));
    let state = if built {
        BuildState::Ready
    } else {
        BuildState::Failed
    };
    for listener in listeners {
        listener(state);
    }
}

/// Builds everything the help windows read. Runs on the worker.
fn build_all() {
    let _ = manual::chapters();
    let _ = glossary::entries();
    let _ = glossary_dialog::rows();
}

/// The worker that builds the manual.
struct Warmup {
    worker: LatestWorker<()>,
}

impl Warmup {
    /// Starts the worker; `done` runs on it after each finished build and `failed` after a
    /// build that panicked (the owner posts an error state to the UI from there, so a
    /// log line is not the only trace).
    fn spawn(
        done: impl Fn() + Send + Sync + 'static,
        failed: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self::spawn_with(build_all, done, failed)
    }

    /// [`Warmup::spawn`] with another builder (the tests').
    fn spawn_with(
        build: impl Fn() + Send + 'static,
        done: impl Fn() + Send + Sync + 'static,
        failed: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let worker = LatestWorker::new(
            "help-manual",
            |()| (),
            move |(), _| {
                build();
                done();
            },
            move |(), _| failed(),
        );
        Self { worker }
    }

    /// Asks for a build. `false` when the worker is gone.
    fn request(&self) -> bool {
        self.worker.submit(()).is_ok()
    }
}

#[cfg(test)]
mod tests;
