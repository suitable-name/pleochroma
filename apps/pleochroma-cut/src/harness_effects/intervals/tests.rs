//! Unit tests of [`super`]: the attribution of diagnostics to setups and rows.

use super::{Diagnostics, Incident, IntervalHost, Owner, run_intervals};

/// Where the script injects its diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum At {
    /// While the setup runs.
    Setup,
    /// While row `A` runs.
    DuringA,
    /// After row `A` settled and was drained, before row `B` starts.
    AfterA,
    /// After the last row.
    AfterB,
}

/// A group of two rows, `A` and `B`.
#[derive(Default)]
struct Script {
    inject: Vec<(At, Diagnostics)>,
    setup_error: Option<String>,
    queued: Diagnostics,
    ran: Vec<&'static str>,
    closed: Vec<(&'static str, bool)>,
    failed: Vec<Incident>,
}

impl Script {
    fn fire(&mut self, at: At) {
        for (when, found) in &self.inject {
            if *when == at {
                self.queued.panics += found.panics;
                self.queued.pickers += found.pickers;
            }
        }
    }
}

impl IntervalHost for Script {
    type Row = &'static str;

    fn setup_name(&self) -> String {
        "editor".to_owned()
    }

    fn key(&self, row: &Self::Row) -> String {
        (*row).to_owned()
    }

    fn fresh(&self, _row: &Self::Row) -> bool {
        false
    }

    fn prepare(&mut self) -> Result<(), String> {
        self.fire(At::Setup);
        self.setup_error.clone().map_or(Ok(()), Err)
    }

    fn drain(&mut self) -> Diagnostics {
        std::mem::take(&mut self.queued)
    }

    fn run(&mut self, row: &Self::Row) -> bool {
        self.ran.push(row);
        if *row == "A" {
            self.fire(At::DuringA);
        }
        true
    }

    fn close(&mut self, row: &Self::Row, passed: bool) {
        self.closed.push((row, passed));
    }

    fn usable(&mut self) -> bool {
        match self.ran.last() {
            Some(&"A") => self.fire(At::AfterA),
            _ => self.fire(At::AfterB),
        }
        true
    }

    fn fail(&mut self, incident: Incident) {
        self.failed.push(incident);
    }
}

const ONE_PANIC: Diagnostics = Diagnostics {
    panics: 1,
    pickers: 0,
};
const ONE_PICKER: Diagnostics = Diagnostics {
    panics: 0,
    pickers: 1,
};

fn run(script: &mut Script) -> usize {
    run_intervals(script, &["A", "B"])
}

fn owners(script: &Script) -> Vec<(Owner, &'static str)> {
    script
        .failed
        .iter()
        .map(|incident| (incident.owner.clone(), incident.check))
        .collect()
}

/// Fails when a successful setup's panic or dialog is drained into nothing.
#[test]
fn a_successful_setup_that_recorded_a_diagnostic_fails_the_group() {
    for (found, check) in [(ONE_PANIC, "panic"), (ONE_PICKER, "coverage-picker")] {
        let mut script = Script {
            inject: vec![(At::Setup, found)],
            ..Script::default()
        };
        assert_eq!(run(&mut script), 0, "no row may run on a failed setup");
        assert_eq!(
            owners(&script),
            [(Owner::Setup("editor".to_owned()), check)]
        );
    }
}

/// Fails when what row A queued is discarded before row B starts, or is
/// charged to B.
#[test]
fn a_late_diagnostic_between_two_rows_is_the_first_rows() {
    for (found, check) in [(ONE_PANIC, "panic"), (ONE_PICKER, "coverage-picker")] {
        for at in [At::DuringA, At::AfterA] {
            let mut script = Script {
                inject: vec![(at, found)],
                ..Script::default()
            };
            assert_eq!(run(&mut script), 2, "row B still runs");
            assert_eq!(owners(&script), [(Owner::Row("A".to_owned()), check)]);
            assert_eq!(script.closed.last(), Some(&("B", true)));
            assert_eq!(script.closed.first(), Some(&("A", at == At::AfterA)));
        }
    }
}

/// Fails when the last row's late diagnostics are never drained.
#[test]
fn the_last_rows_late_diagnostics_are_drained() {
    let mut script = Script {
        inject: vec![(At::AfterB, ONE_PANIC)],
        ..Script::default()
    };
    run(&mut script);
    assert_eq!(owners(&script), [(Owner::Row("B".to_owned()), "panic")]);
}

/// One finding and one failed outcome per marker, each with its own text.
#[test]
fn every_diagnostic_is_one_incident_and_a_clean_run_has_none() {
    let mut script = Script {
        inject: vec![(
            At::DuringA,
            Diagnostics {
                panics: 2,
                pickers: 1,
            },
        )],
        ..Script::default()
    };
    run(&mut script);
    let mut details: Vec<&str> = script
        .failed
        .iter()
        .map(|incident| incident.detail.as_str())
        .collect();
    details.sort_unstable();
    details.dedup();
    assert_eq!(details.len(), 3, "{details:?}");

    // Control: answered cancellations record nothing, so both rows pass.
    let mut clean = Script::default();
    assert_eq!(run(&mut clean), 2);
    assert_eq!(clean.failed, [] as [Incident; 0]);
    assert_eq!(clean.closed, [("A", true), ("B", true)]);
}

/// Fails when a setup's own error is not a failed outcome.
#[test]
fn a_setup_error_is_one_failure_and_no_row_runs() {
    let mut script = Script {
        setup_error: Some("no window".to_owned()),
        ..Script::default()
    };
    assert_eq!(run(&mut script), 0);
    assert_eq!(
        owners(&script),
        [(Owner::Setup("editor".to_owned()), "coverage")]
    );
}
