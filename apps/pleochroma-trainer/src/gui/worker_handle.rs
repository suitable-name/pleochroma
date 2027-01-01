//! The training worker as the UI thread sees it: channels, stop signal and thread handle.
//!
//! The UI thread never joins a running worker: closing signals Shutdown, shows
//! "Stopping" and polls [`WorkerHandle::is_finished`] on the timer.

use std::{
    sync::{
        Arc,
        mpsc::{Receiver, Sender, TryRecvError, channel},
    },
    thread::JoinHandle,
};

use super::settings::SettingsStore;
use crate::{
    trainer_worker::{
        QueuedCommand, RunRequest, TrainerCommand, WorkerSignal, spawn_trainer_worker,
    },
    ui_state::WorkerEvent,
};

/// Channels and thread of one worker.
pub struct WorkerHandle {
    cmd_tx: Sender<QueuedCommand>,
    event_rx: Receiver<WorkerEvent>,
    signal: Arc<WorkerSignal>,
    join: Option<JoinHandle<()>>,
}

impl WorkerHandle {
    /// Starts a fresh worker thread (it loads the data set itself).
    pub fn spawn(settings: SettingsStore) -> Self {
        let startup_path = settings.snapshot().startup_path();
        let (cmd_tx, cmd_rx) = channel::<QueuedCommand>();
        let (event_tx, event_rx) = channel::<WorkerEvent>();
        let signal = Arc::new(WorkerSignal::with_settings(settings));
        let join = spawn_trainer_worker(cmd_rx, event_tx, Arc::clone(&signal), startup_path);
        Self {
            cmd_tx,
            event_rx,
            signal,
            join: Some(join),
        }
    }

    #[cfg(test)]
    pub(super) fn test_channels() -> (
        Self,
        Receiver<QueuedCommand>,
        Sender<WorkerEvent>,
        Sender<()>,
    ) {
        let (cmd_tx, commands) = channel();
        let (events, event_rx) = channel();
        let (live, until_drop) = channel();
        let join = std::thread::spawn(move || {
            let _ = until_drop.recv();
        });
        (
            Self {
                cmd_tx,
                event_rx,
                signal: Arc::default(),
                join: Some(join),
            },
            commands,
            events,
            live,
        )
    }

    /// Sends a command; false when the worker has ended.
    pub fn send(&self, command: TrainerCommand, serial: u64) -> bool {
        self.signal.enqueue(&self.cmd_tx, command, serial)
    }

    /// The next pending event, if any.
    pub fn try_event(&self) -> Result<WorkerEvent, TryRecvError> {
        self.event_rx.try_recv()
    }

    /// Asks the worker to stop: the rollout ends within one environment step, then the thread
    /// exits after the update in flight.
    pub fn begin_shutdown(&self) {
        let _ = self.send(TrainerCommand::Shutdown, 0);
    }

    /// Whether the thread has ended (or was already taken).
    pub fn is_finished(&self) -> bool {
        self.join.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Joins the thread when it has ended; a running thread is left to finish on its own.
    pub fn reap(mut self) {
        if let Some(handle) = self.join.take()
            && handle.is_finished()
        {
            // A panic was already reported through `WorkerEvent::Died`.
            let _ = handle.join();
        }
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        self.begin_shutdown();
    }
}

/// Where the window close sequence stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClosePhase {
    /// Nothing requested.
    Open,
    /// "Save and Close": the native file chooser is open.
    ChoosingFile(RunRequest),
    /// "Save and Close": a specific checkpoint request has been accepted.
    SavingFirst(RunRequest),
    /// The worker is shutting down; the window closes when its thread ends.
    Stopping,
}

/// What a close request leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseAction {
    /// Close the window now.
    Hide,
    /// Ask first (training or unsaved weights).
    Prompt,
    /// Stop the worker, then close.
    BeginStop,
    /// A save is in flight; keep the window.
    Wait,
}

/// Decides what a close request does.
pub const fn close_action(
    training: bool,
    dirty: bool,
    worker_finished: bool,
    phase: ClosePhase,
) -> CloseAction {
    match phase {
        // A second request while stopping is the user's "quit now".
        ClosePhase::Stopping => CloseAction::Hide,
        ClosePhase::ChoosingFile(_) | ClosePhase::SavingFirst(_) if !worker_finished => {
            CloseAction::Wait
        }
        ClosePhase::Open | ClosePhase::ChoosingFile(_) | ClosePhase::SavingFirst(_) => {
            if training || dirty {
                CloseAction::Prompt
            } else if worker_finished {
                CloseAction::Hide
            } else {
                CloseAction::BeginStop
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_idle_clean_window_stops_the_worker_then_closes() {
        assert_eq!(
            close_action(false, false, false, ClosePhase::Open),
            CloseAction::BeginStop
        );
    }

    #[test]
    fn training_or_unsaved_weights_ask_first() {
        assert_eq!(
            close_action(true, false, false, ClosePhase::Open),
            CloseAction::Prompt
        );
        assert_eq!(
            close_action(false, true, false, ClosePhase::Open),
            CloseAction::Prompt
        );
    }

    #[test]
    fn a_dead_worker_still_asks_before_discarding_dirty_weights() {
        assert_eq!(
            close_action(false, true, true, ClosePhase::Open),
            CloseAction::Prompt
        );
    }

    #[test]
    fn a_second_request_while_stopping_quits() {
        assert_eq!(
            close_action(false, false, false, ClosePhase::Stopping),
            CloseAction::Hide
        );
    }

    #[test]
    fn a_save_in_flight_keeps_the_window() {
        assert_eq!(
            close_action(
                true,
                true,
                false,
                ClosePhase::SavingFirst(RunRequest {
                    id: 1,
                    generation: Some(0)
                })
            ),
            CloseAction::Wait
        );
    }
}
