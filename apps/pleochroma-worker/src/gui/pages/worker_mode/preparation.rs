//! Connect, Start and Stop of the Help another coordinator page: how a join is prepared, and
//! how the preparation is given up.
//!
//! A preparation runs through steps that answer later: the claim of a pasted link, reading the
//! saved choices behind the writes still queued, the look at the certificate folder, the save
//! of `run = "worker"` and the stop of this computer's coordinator. Each preparation has a
//! number. Stop, "Run a coordinator here" and a new preparation take the next one, and a step
//! that answers for an older number does not go on with the join: the newest choice wins. A
//! code that was redeemed meanwhile stays saved. A claim that is still on the network when
//! Connect is pressed again for the same link is waited for by the new preparation instead of
//! redeeming the code twice.

use super::{Ctx, PREPARING, Ticket, Waiting, with_ctx};
use crate::{
    blocks::thread_start::spawn_named,
    gui::{
        app::WorkerModeState,
        pages::{
            worker_join,
            worker_support::{LocalWish, Outcome, cert_dir_for, claim_and_commit, join_args},
        },
        util::work::{could_not_start, off_ui_thread},
    },
    settings::{self, CoordinatorSettings, RunMode},
};
use slint::{ComponentHandle, SharedString};
use std::{path::PathBuf, sync::Arc};
use zeroize::Zeroizing;

impl Ctx {
    /// Shows that a join is being prepared (the page is busy and offers Stop), or that none
    /// is any more.
    fn set_preparing(state: &WorkerModeState<'_>, on: bool) {
        state.set_preparing(on);
        state.set_busy(on);
        if on {
            state.set_status_text(PREPARING.into());
        }
    }

    /// Takes the number of a new preparation and shows it.
    fn new_preparation(&self, state: &WorkerModeState<'_>) -> u64 {
        self.inner.borrow_mut().stop_pressed = false;
        Self::set_preparing(state, true);
        self.preparation.take()
    }

    /// Gives up the preparation that runs, if any: its later steps do nothing, the join that
    /// waited for the coordinator to stop is dropped with the wish to stop it, and the page
    /// is free. Returns whether the coordinator had already been told to stop.
    pub(super) fn cancel_preparation(&self) -> bool {
        let _ = self.preparation.take();
        let stop_pressed = {
            let mut inner = self.inner.borrow_mut();
            inner.waiting = None;
            if inner.wish == LocalWish::Stop {
                inner.wish = LocalWish::None;
            }
            std::mem::take(&mut inner.stop_pressed)
        };
        if let Some(window) = self.window.upgrade() {
            let state = window.global::<WorkerModeState>();
            if state.get_preparing() {
                Self::set_preparing(&state, false);
                state.set_status_text(SharedString::new());
            }
        }
        stop_pressed
    }

    /// Makes preparation `number` wait for the claim of `token` that is on the network, if
    /// there is one that still wants to redeem or has redeemed.
    fn join_claim(&self, token: &str, number: u64) -> bool {
        self.inner
            .borrow()
            .claiming
            .iter()
            .any(|(held, ticket)| held.as_str() == token && ticket.join(number))
    }

    /// The claim of `ticket` for the link with `token` has ended.
    fn claim_answered(&self, ticket: &Ticket, token: &str, outcome: Outcome) {
        self.inner
            .borrow_mut()
            .claiming
            .retain(|(_, held)| !held.is(ticket));
        self.claimed(ticket.number(), Some(token), outcome);
    }

    /// Connect: claims the link on a helper thread, then starts the join. A link whose claim
    /// is still on the network is not claimed again: the preparation waits for that claim,
    /// so its code is redeemed once.
    pub(super) fn connect(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<WorkerModeState>();
        let (link, redeem) = {
            let inner = self.inner.borrow();
            if inner.handle.is_some() || state.get_busy() {
                return;
            }
            (inner.link.clone(), Arc::clone(&inner.claimer))
        };
        let Some(link) = link else {
            return;
        };
        state.set_page_error(SharedString::new());
        let number = self.new_preparation(&state);
        if self.join_claim(link.token(), number) {
            return;
        }
        // Refused only once the quit has begun.
        let Some(pending) = self.claims.begin() else {
            Self::set_preparing(&state, false);
            return;
        };
        // The folder check and the network claim happen on a helper thread, the writes of the
        // connection and the certificate then on the write queue; this handler returns first.
        let (weak, writes) = (self.window.clone(), self.writes.clone());
        let newest_saved = Arc::clone(&self.newest_saved);
        let ticket = Ticket::new(number, self.preparation.clone(), newest_saved);
        let token = Zeroizing::new(link.token().to_owned());
        let claiming = (token.clone(), ticket.clone());
        self.inner.borrow_mut().claiming.push(claiming);
        let started = spawn_named("worker-claim", {
            let ticket = ticket.clone();
            move || {
                let answered = ticket.clone();
                claim_and_commit(&link, &redeem, pending, &ticket, &writes, move |outcome| {
                    let _ = weak.upgrade_in_event_loop(move |_window| {
                        with_ctx(|ctx| ctx.claim_answered(&answered, &token, outcome));
                    });
                });
            }
        });
        if let Err(e) = started {
            self.inner
                .borrow_mut()
                .claiming
                .retain(|(_, held)| !held.is(&ticket));
            Self::set_preparing(&state, false);
            state.set_page_error(could_not_start(&e).into());
        }
    }

    /// The claim of preparation `number` finished (and the connection and certificate are
    /// saved, or nothing changed): start the join, or show why not. A preparation that was
    /// given up only takes over what the claim saved.
    pub(super) fn claimed(&self, number: u64, token: Option<&str>, outcome: Outcome) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<WorkerModeState>();
        // The code is spent: forget it, unless another link was pasted meanwhile.
        let another = token.is_some_and(|token| {
            let inner = self.inner.borrow();
            inner
                .link
                .as_ref()
                .is_some_and(|link| link.token() != token)
        });
        if outcome.spent && !another {
            self.forget_link();
        }
        self.load_choices();
        if !self.preparation.is_latest(number) {
            if let Err(problem) = outcome.result
                && outcome.spent
                && !state.get_preparing()
            {
                state.set_page_error(problem.into());
            }
            return;
        }
        Self::set_preparing(&state, false);
        match outcome.result {
            Ok(()) => self.begin_join(),
            Err(problem) => state.set_page_error(problem.into()),
        }
    }

    /// Starts the join with the saved connection and the saved choices, and remembers that this
    /// computer helps (so the next start rejoins). The coordinator of this computer is stopped.
    ///
    /// The settings are read behind the writes queued before, so a choice made just before
    /// counts.
    pub(super) fn begin_join(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<WorkerModeState>();
        if self.inner.borrow().handle.is_some() || state.get_busy() {
            return;
        }
        let number = self.new_preparation(&state);
        let started = self
            .writes
            .run(&self.window, settings::current, move |_window, saved| {
                with_ctx(|ctx| ctx.settings_read(number, saved));
            });
        if let Err(e) = started {
            Self::set_preparing(&state, false);
            state.set_page_error(could_not_start(&e).into());
        }
    }

    /// The settings of preparation `number` are read: look at the certificate folder.
    fn settings_read(&self, number: u64, saved: CoordinatorSettings) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if !self.preparation.is_latest(number) {
            return;
        }
        let state = window.global::<WorkerModeState>();
        if saved.worker_coordinator.is_empty() {
            Self::set_preparing(&state, false);
            state.set_page_error(
                "No coordinator is saved yet. Paste a link from \"Add a render computer\" first."
                    .into(),
            );
            return;
        }
        // The certificate folder is read off the UI thread; the page is busy meanwhile.
        let folder = cert_dir_for(&saved);
        let check = Arc::clone(&self.inner.borrow().folder_check);
        let started = off_ui_thread(
            &self.window,
            "worker-join-check",
            move || (check(&folder), saved, folder),
            move |_window, (problem, saved, folder)| {
                with_ctx(|ctx| ctx.join_checked(number, problem, &saved, folder));
            },
        );
        if let Err(e) = started {
            Self::set_preparing(&state, false);
            state.set_page_error(could_not_start(&e).into());
        }
    }

    /// The certificate folder was looked at: show the problem, or make this computer ready for
    /// the join. The setting goes first (a refused save starts nothing), then the coordinator
    /// of this computer stops, and the join starts when it has ([`Self::start_waiting_join`]).
    pub(super) fn join_checked(
        &self,
        number: u64,
        problem: Option<String>,
        saved: &CoordinatorSettings,
        folder: PathBuf,
    ) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if !self.preparation.is_latest(number) {
            return;
        }
        let state = window.global::<WorkerModeState>();
        if let Some(problem) = problem {
            Self::set_preparing(&state, false);
            state.set_page_error(problem.into());
            return;
        }
        state.set_page_error(SharedString::new());
        Self::set_preparing(&state, true);
        let waiting = Waiting {
            saved: saved.clone(),
            folder,
        };
        let preparation = self.preparation.clone();
        self.save_then_or(
            move |s| {
                // Given up while it was queued: the mode stays.
                if preparation.is_latest(number) {
                    s.run = RunMode::Worker;
                }
            },
            move |ctx| {
                if !ctx.preparation.is_latest(number) {
                    ctx.load_choices();
                    return;
                }
                {
                    let mut inner = ctx.inner.borrow_mut();
                    inner.waiting = Some(waiting);
                    inner.wish = LocalWish::Stop;
                }
                ctx.load_choices();
                ctx.tick();
            },
            move |ctx| {
                if ctx.preparation.is_latest(number)
                    && let Some(window) = ctx.window.upgrade()
                {
                    let state = window.global::<WorkerModeState>();
                    Self::set_preparing(&state, false);
                    state.set_status_text(SharedString::new());
                }
            },
        );
    }

    /// The coordinator of this computer has stopped: the waiting join starts.
    pub(super) fn start_waiting_join(&self, state: &WorkerModeState<'_>) {
        let Some(waiting) = self.inner.borrow_mut().waiting.take() else {
            return;
        };
        Self::set_preparing(state, false);
        state.set_page_error(SharedString::new());
        let handle = worker_join::start(&join_args(&waiting.saved, waiting.folder));
        let mut inner = self.inner.borrow_mut();
        inner.stop_pressed = false;
        inner.handle = Some(handle);
    }

    /// Stop: ends the join and goes back to running a coordinator on this computer, which is
    /// started again. The saved connection stays, so Start rejoins without a new link. While a
    /// join is only being prepared, the preparation is given up.
    ///
    /// The page keeps the join until it has really ended (its slots give up their connections
    /// within moments, at most ten seconds) and shows "Stopping…" meanwhile, so a quick Start
    /// never runs a second join beside the old one. The coordinator of this computer starts
    /// once the join has ended and the setting is saved.
    pub(super) fn stop(&self) {
        {
            let mut inner = self.inner.borrow_mut();
            let Some(handle) = inner.handle.as_ref() else {
                drop(inner);
                self.run_here();
                return;
            };
            handle.stop();
            inner.stopping = true;
        }
        self.tick();
    }

    /// "Run a coordinator on this computer again": the setting goes back to `here`, and only
    /// when that is saved the coordinator starts (the shell's Start does nothing while `run` is
    /// still `worker`). A refused save shows its problem and starts nothing.
    pub(super) fn run_here(&self) {
        let wish = if self.cancel_preparation() {
            LocalWish::StartWhenStopped
        } else {
            LocalWish::Start
        };
        let number = self.preparation.take();
        self.save_then(
            |s| {
                if s.run == RunMode::Worker {
                    s.run = RunMode::Here;
                }
            },
            move |ctx| {
                // A join asked for since is newer than this.
                if ctx.preparation.is_latest(number) {
                    ctx.inner.borrow_mut().wish = wish;
                }
                ctx.show_page_error(SharedString::new());
                ctx.load_choices();
                ctx.tick();
            },
        );
    }
}
