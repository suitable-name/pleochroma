//! The ordering and findings of a harness relaunch.

/// Whether the next launch gets fresh data or keeps the previous launch's data.
pub enum Data<S> {
    Fresh(S),
    Kept,
}

/// The operations supplied by the harness that owns the app.
pub trait Relaunch<S> {
    fn problems(&mut self) -> &mut Vec<String>;
    /// Retires the current app before any of its data can be changed.
    ///
    /// # Errors
    ///
    /// The app's workers did not finish in time.
    fn shut_down(&mut self) -> Result<(), String>;
    fn wipe(&mut self);
    fn seed(&mut self, seed: S);
    fn clear_answers(&mut self);
    /// Installs fixtures or runs a callback between instances.
    ///
    /// # Errors
    ///
    /// The preparation error, if any.
    fn prepare(&mut self) -> Result<(), String>;

    /// Starts a new app.
    ///
    /// # Errors
    ///
    /// The launch error, if any.
    fn launch(&mut self) -> Result<(), String>;
}

/// Restarts the app with the requested data and carries forward earlier shutdown findings.
///
/// # Errors
///
/// Returns the error of shutdown, preparation or launch, leaving the shutdown findings in the app.
pub fn relaunch<S>(data: Data<S>, app: &mut dyn Relaunch<S>) -> Result<(), String> {
    app.shut_down()?;
    if let Data::Fresh(seed) = data {
        app.wipe();
        app.seed(seed);
    }
    app.clear_answers();
    app.prepare()?;
    let problems = app.problems().clone();
    app.launch()?;
    *app.problems() = problems;
    Ok(())
}

/// Tags each shutdown problem with the step that found it.
#[must_use]
pub fn shutdown_details(label: &str, problems: &[String]) -> Vec<String> {
    problems
        .iter()
        .map(|problem| format!("{label}: {problem}"))
        .collect()
}

/// Lists the shutdown findings first, then the reason the next start failed.
#[must_use]
pub fn relaunch_findings(
    label: &str,
    problems: &[String],
    end: &Result<(), String>,
) -> Vec<(&'static str, String)> {
    let shutdown = shutdown_details(label, problems)
        .into_iter()
        .map(|detail| ("shutdown", detail));
    let launch = end
        .as_ref()
        .err()
        .map(|why| ("launch", format!("{label}: cannot start: {why}")));
    shutdown.chain(launch).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    struct Fake {
        steps: Vec<String>,
        problems: Vec<String>,
        found: Vec<String>,
        prepare: Result<(), String>,
        launch: Result<(), String>,
        shutdown: Result<(), String>,
        panic_in_prepare: bool,
        panic_in_launch: bool,
    }

    impl Fake {
        fn new(problems: &[&str], found: &[&str]) -> Self {
            Self {
                steps: Vec::new(),
                problems: problems.iter().map(|text| (*text).to_owned()).collect(),
                found: found.iter().map(|text| (*text).to_owned()).collect(),
                prepare: Ok(()),
                launch: Ok(()),
                shutdown: Ok(()),
                panic_in_prepare: false,
                panic_in_launch: false,
            }
        }
    }

    impl Relaunch<&'static str> for Fake {
        fn problems(&mut self) -> &mut Vec<String> {
            &mut self.problems
        }

        fn shut_down(&mut self) -> Result<(), String> {
            self.steps.push("shut_down".into());
            self.problems.append(&mut self.found);
            self.shutdown.clone()
        }

        fn wipe(&mut self) {
            self.steps.push("wipe".into());
        }

        fn seed(&mut self, seed: &'static str) {
            self.steps.push(format!("seed {seed}"));
        }

        fn clear_answers(&mut self) {
            self.steps.push("clear_answers".into());
        }

        fn prepare(&mut self) -> Result<(), String> {
            self.steps.push("prepare".into());
            assert!(!self.panic_in_prepare, "prepare panicked");
            self.prepare.clone()
        }

        fn launch(&mut self) -> Result<(), String> {
            self.steps.push("launch".into());
            assert!(!self.panic_in_launch, "launch panicked");
            self.launch.clone()?;
            self.problems.clear();
            Ok(())
        }
    }

    #[test]
    fn a_relaunch_runs_its_steps_in_order_with_the_given_seed() {
        let fresh_a = &["shut_down", "wipe", "seed A", "clear_answers", "prepare", "launch"][..];
        let fresh_b = &["shut_down", "wipe", "seed B", "clear_answers", "prepare", "launch"][..];
        let kept = &["shut_down", "clear_answers", "prepare", "launch"][..];
        let cases = [
            (Data::Fresh("A"), &[][..], &["left open"][..], fresh_a, &["left open"][..]),
            (Data::Kept, &[][..], &["left open"][..], kept, &["left open"][..]),
            (Data::Fresh("B"), &["earlier"][..], &["left open"][..], fresh_b, &["earlier", "left open"][..]),
            (Data::Kept, &[][..], &[][..], kept, &[][..]),
        ];
        for (data, problems, found, steps, carried) in cases {
            let mut app = Fake::new(problems, found);
            assert_eq!(relaunch(data, &mut app), Ok(()));
            assert_eq!(app.steps, steps);
            assert_eq!(app.problems, carried);
        }
    }

    #[test]
    fn a_worker_drain_timeout_prevents_wiping_or_restarting() {
        for data in [Data::Fresh("A"), Data::Kept] {
            let mut app = Fake::new(&[], &["render is still running"]);
            app.shutdown = Err("view workers did not stop".into());
            assert_eq!(relaunch(data, &mut app), Err("view workers did not stop".into()));
            assert_eq!(app.steps, ["shut_down"]);
            assert_eq!(app.problems, ["render is still running"]);
        }
    }

    #[test]
    fn a_refused_start_stops_there_and_keeps_the_problems() {
        for (data, prepare, launch, last, error) in [
            (Data::Fresh("A"), Err("no install"), Ok(()), "prepare", "no install"),
            (Data::Kept, Err("no"), Ok(()), "prepare", "no"),
            (Data::Fresh("A"), Ok(()), Err("no window"), "launch", "no window"),
            (Data::Kept, Ok(()), Err("no window"), "launch", "no window"),
        ] {
            let mut app = Fake::new(&[], &["left open"]);
            app.prepare = prepare.map_err(str::to_owned);
            app.launch = launch.map_err(str::to_owned);
            assert_eq!(relaunch(data, &mut app), Err(error.to_owned()));
            assert_eq!(app.steps.last().map(String::as_str), Some(last));
            assert_eq!(app.problems, ["left open"]);
        }

        for (prepare, last, expected) in [(true, "prepare", "prepare panicked"), (false, "launch", "launch panicked")] {
            let mut app = Fake::new(&["earlier"], &["left open"]);
            app.panic_in_prepare = prepare;
            app.panic_in_launch = !prepare;
            let panic = catch_unwind(AssertUnwindSafe(|| relaunch(Data::Kept, &mut app))).err();
            assert_eq!(panic.as_deref().and_then(|payload| payload.downcast_ref::<&str>()), Some(&expected));
            assert_eq!(app.steps.last().map(String::as_str), Some(last));
            assert_eq!(app.problems, ["earlier", "left open"]);
        }
    }

    #[test]
    fn a_refused_start_is_reported_after_the_shutdown_problems() {
        let cases = [
            (&[][..], Ok(()), &[][..]),
            (&["a", "b"][..], Ok(()), &[("shutdown", "seeded: a"), ("shutdown", "seeded: b")][..]),
            (&[][..], Err("no window"), &[("launch", "seeded: cannot start: no window")][..]),
            (&["a"][..], Err("no window"), &[("shutdown", "seeded: a"), ("launch", "seeded: cannot start: no window")][..]),
        ];
        for (problems, end, expected) in cases {
            let problems: Vec<_> = problems.iter().map(|text| (*text).to_owned()).collect();
            let findings = relaunch_findings("seeded", &problems, &end.map_err(str::to_owned));
            let actual: Vec<_> = findings.iter().map(|(check, detail)| (*check, detail.as_str())).collect();
            assert_eq!(actual, expected);
        }
        assert_eq!(shutdown_details("x", &[]), [] as [String; 0]);
    }
}
