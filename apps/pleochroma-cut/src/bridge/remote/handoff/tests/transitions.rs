//! The table of every state and event pair.

use super::super::{HandoffAction, HandoffEvent, HandoffMachine, HandoffState, ImageSource};

const NONE: &[HandoffAction] = &[];
const CANCEL: &[HandoffAction] = &[
    HandoffAction::SendCancelToWorker,
    HandoffAction::DiscardRemotePartial,
];
const START: &[HandoffAction] = &[
    HandoffAction::DiscardLocalPreview,
    HandoffAction::SendRenderRequestToWorker,
];
/// The states in the order of the columns of [`TABLE`].
const STATES: [HandoffState; 5] = [
    HandoffState::Idle,
    HandoffState::Previewing,
    HandoffState::Settling,
    HandoffState::RemoteRendering,
    HandoffState::Cancelled,
];
/// One event and, for every state, the next state and the actions.
type Row = (
    HandoffEvent,
    [(HandoffState, &'static [HandoffAction]); 5],
);
const TABLE: [Row; 9] = {
    use HandoffState::{Cancelled, Idle, Previewing, RemoteRendering, Settling};
    [
        (
            HandoffEvent::OrientationChanged,
            [
                (Previewing, NONE),
                (Previewing, NONE),
                (Cancelled, CANCEL),
                (Cancelled, CANCEL),
                (Previewing, NONE),
            ],
        ),
        (
            HandoffEvent::SettleElapsed {
                worker_available: true,
            },
            [
                (Idle, NONE),
                (Settling, START),
                (Settling, NONE),
                (RemoteRendering, NONE),
                (Settling, START),
            ],
        ),
        (
            HandoffEvent::SettleElapsed {
                worker_available: false,
            },
            [
                (Idle, NONE),
                (Idle, NONE),
                (Settling, NONE),
                (RemoteRendering, NONE),
                (Idle, NONE),
            ],
        ),
        (
            HandoffEvent::RemoteStreamStarted,
            [
                (Idle, NONE),
                (Previewing, NONE),
                (RemoteRendering, NONE),
                (RemoteRendering, NONE),
                (Cancelled, NONE),
            ],
        ),
        (
            HandoffEvent::RemoteDone,
            [
                (Idle, NONE),
                (Previewing, NONE),
                (Settling, NONE),
                (Idle, NONE),
                (Cancelled, NONE),
            ],
        ),
        (
            HandoffEvent::RemoteFailed,
            [
                (Idle, NONE),
                (Previewing, NONE),
                (Idle, NONE),
                (Idle, NONE),
                (Cancelled, NONE),
            ],
        ),
        (
            HandoffEvent::SceneInvalidated,
            [
                (Idle, NONE),
                (Previewing, NONE),
                (Settling, NONE),
                (RemoteRendering, NONE),
                (Cancelled, NONE),
            ],
        ),
        (
            HandoffEvent::Redispatch,
            [
                (Settling, START),
                (Previewing, NONE),
                (Settling, NONE),
                (RemoteRendering, NONE),
                (Cancelled, NONE),
            ],
        ),
        (
            HandoffEvent::RemoteResumed,
            [
                (RemoteRendering, NONE),
                (Previewing, NONE),
                (Settling, NONE),
                (RemoteRendering, NONE),
                (Cancelled, NONE),
            ],
        ),
    ]
};

/// All forty-five transitions with their actions, and the source of the image for both values
/// it can start with.
#[test]
fn every_state_and_event_pair_has_its_transition() {
    for (event, row) in TABLE {
        for (state, (next, expected)) in STATES.into_iter().zip(row) {
            for start in [ImageSource::Local, ImageSource::Remote] {
                let mut machine = HandoffMachine {
                    state,
                    served_by: start,
                };
                let actions = machine.handle(event);
                assert_eq!(
                    (machine.state(), actions.as_slice()),
                    (next, expected),
                    "{state:?} {event:?}"
                );
                let local = event == HandoffEvent::SceneInvalidated
                    || (event == HandoffEvent::OrientationChanged
                        && next == HandoffState::Previewing);
                let remote =
                    event == HandoffEvent::RemoteDone && state == HandoffState::RemoteRendering;
                let source = if local {
                    ImageSource::Local
                } else if remote {
                    ImageSource::Remote
                } else {
                    start
                };
                assert_eq!(machine.served_by(), source, "{state:?} {event:?} {start:?}");
            }
        }
    }
}
