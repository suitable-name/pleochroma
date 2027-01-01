//! Tests of the command helpers every lane thread shares: how a command ends a lane
//! and what a gone router means.

use super::super::lane::{Ending, LaneCommand, Work, apply_command, try_command};
use std::sync::mpsc;

/// A `Release` waits for the cancels to be answered, a `Stop` does not.
#[test]
fn only_a_release_waits_for_the_cancels() {
    assert!(Ending::Release.waits_for_cancels());
    assert!(!Ending::Stop.waits_for_cancels());
}

/// Work goes to the runner in order, an ending is returned and nothing else is run.
#[test]
fn a_command_is_work_or_an_ending() {
    let mut seen = Vec::new();
    let mut run = |work: Work| -> Result<(), String> {
        seen.push(match work {
            Work::Send(_) => "send".to_owned(),
            Work::Cancel(id) => format!("cancel {id}"),
        });
        Ok(())
    };
    assert_eq!(apply_command(LaneCommand::Cancel(4), &mut run), Ok(None));
    assert_eq!(
        apply_command(LaneCommand::Release, &mut run),
        Ok(Some(Ending::Release))
    );
    assert_eq!(
        apply_command(LaneCommand::Stop, &mut run),
        Ok(Some(Ending::Stop))
    );
    assert_eq!(seen, ["cancel 4"]);
}

/// What the runner fails with comes back to the lane.
#[test]
fn a_failing_runner_fails_the_command() {
    let mut run = |_work: Work| -> Result<(), String> { Err("the link broke".to_owned()) };
    assert_eq!(
        apply_command(LaneCommand::Cancel(1), &mut run),
        Err("the link broke".to_owned())
    );
}

/// An empty channel is no ending, a gone router is a `Stop`, and commands sent before
/// the router went are still delivered first, in order.
#[test]
fn a_gone_router_is_a_stop_after_the_commands_it_sent() {
    let (tx, rx) = mpsc::channel();
    assert!(matches!(try_command(&rx), Err(None)));
    tx.send(LaneCommand::Cancel(1)).expect("the receiver lives");
    tx.send(LaneCommand::Cancel(2)).expect("the receiver lives");
    drop(tx);
    assert!(matches!(try_command(&rx), Ok(LaneCommand::Cancel(1))));
    assert!(matches!(try_command(&rx), Ok(LaneCommand::Cancel(2))));
    assert!(matches!(try_command(&rx), Err(Some(Ending::Stop))));
}
