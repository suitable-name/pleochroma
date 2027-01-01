//! Which interval of a direct-invoke group produced each panic and unexpected dialog.
//!
//! Plain data with no window: the harness implements [`IntervalHost`] over the app, the unit
//! tests over a script. Only counts travel through here, never a panic payload or a dialog
//! title, so no report can carry one (the texts stay on the run's stderr).

/// What the diagnostic sources held at one boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Diagnostics {
    /// Panics recorded since the last drain.
    pub panics: usize,
    /// File dialogs opened with no queued answer since the last drain.
    pub pickers: usize,
}

impl Diagnostics {
    /// Whether nothing was recorded.
    #[must_use]
    pub const fn is_clean(self) -> bool {
        self.panics == 0 && self.pickers == 0
    }
}

/// Who produced a diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Owner {
    /// The setup of a group (its launch, and the shutdown of the app before it).
    Setup(String),
    /// A row, by its table key, including what it queued and left behind.
    Row(String),
}

impl Owner {
    /// The label a finding and the ledger name the owner by.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Setup(name) => format!("setup:{name}"),
            Self::Row(key) => key.clone(),
        }
    }
}

/// One failed outcome: a diagnostic charged to its owner, or a setup that did not work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Incident {
    /// Who produced it.
    pub owner: Owner,
    /// The check name of the finding.
    pub check: &'static str,
    /// The finding text.
    pub detail: String,
}

/// The incidents of one drain, one per diagnostic, each with its own text.
#[must_use]
pub fn incidents(owner: &Owner, found: Diagnostics) -> Vec<Incident> {
    let label = owner.label();
    let panics = (1..=found.panics).map(|number| Incident {
        owner: owner.clone(),
        check: "panic",
        detail: format!(
            "{label}: panic {number} of {} (its text is on the run's stderr)",
            found.panics
        ),
    });
    let pickers = (1..=found.pickers).map(|number| Incident {
        owner: owner.clone(),
        check: "coverage-picker",
        detail: format!(
            "{label}: unanswered file dialog {number} of {}",
            found.pickers
        ),
    });
    panics.chain(pickers).collect()
}

/// What [`run_intervals`] drives.
pub trait IntervalHost {
    /// One row of the group.
    type Row;

    /// The name of the group's setup.
    fn setup_name(&self) -> String;
    /// The table key of `row`.
    fn key(&self, row: &Self::Row) -> String;
    /// Whether `row` needs a new setup whatever the state is.
    fn fresh(&self, row: &Self::Row) -> bool;
    /// Brings the group's state up; the error says why it could not.
    ///
    /// # Errors
    ///
    /// The step of the setup that did not work.
    fn prepare(&mut self) -> Result<(), String>;
    /// Removes and counts what was recorded since the last drain.
    fn drain(&mut self) -> Diagnostics;
    /// Invokes `row`; `false` when its own effect check did not hold or it did not run.
    fn run(&mut self, row: &Self::Row) -> bool;
    /// Closes the attempt of the row just run: `passed` only if it held and recorded nothing.
    fn close(&mut self, row: &Self::Row, passed: bool);
    /// Whether the state still serves the next row.
    fn usable(&mut self) -> bool;
    /// Records one report finding and one failed outcome.
    fn fail(&mut self, incident: Incident);
}

/// Drains the sources and charges what they held to `owner`; `true` when they held nothing.
fn charge<H: IntervalHost>(host: &mut H, owner: &Owner) -> bool {
    let found = host.drain();
    for incident in incidents(owner, found) {
        host.fail(incident);
    }
    found.is_clean()
}

/// Sets the group up. A setup that returns `Ok` but recorded a diagnostic has failed too.
fn set_up<H: IntervalHost>(host: &mut H) -> bool {
    let owner = Owner::Setup(host.setup_name());
    let result = host.prepare();
    let clean = charge(host, &owner);
    match result {
        Ok(()) => clean,
        Err(message) => {
            let detail = format!(
                "direct-invoke setup `{}` failed: {message}",
                host.setup_name()
            );
            host.fail(Incident {
                owner,
                check: "coverage",
                detail,
            });
            false
        }
    }
}

/// Runs the rows of one group and returns how many were invoked.
///
/// Every diagnostic is charged before the owner changes: what a row queued and delivered after
/// it settled is that row's, what a setup recorded is the setup's, and the last row's late ones
/// are drained before returning. A failed setup ends the group.
pub fn run_intervals<H: IntervalHost>(host: &mut H, rows: &[H::Row]) -> usize {
    let mut previous: Option<Owner> = None;
    let mut ready = false;
    let mut invoked = 0;
    for row in rows {
        // Whatever is queued now was produced before this row or its setup.
        let before = previous
            .clone()
            .unwrap_or_else(|| Owner::Setup(host.setup_name()));
        charge(host, &before);
        if (host.fresh(row) || !ready) && !set_up(host) {
            return invoked;
        }
        let owner = Owner::Row(host.key(row));
        invoked += 1;
        let held = host.run(row);
        let clean = charge(host, &owner);
        host.close(row, held && clean);
        ready = host.usable();
        previous = Some(owner);
    }
    if let Some(last) = previous {
        charge(host, &last);
    }
    invoked
}

#[cfg(test)]
mod tests;
