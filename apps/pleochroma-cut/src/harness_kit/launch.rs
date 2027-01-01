//! The start of one scenario: wipe, reseed, launch, then the scenario itself.
//!
//! The UI harness runner (`tests/ui_harness/main.rs`) and the harness's own check
//! (`scenarios/harness_infra/launch.rs`) run this one sequence with their own operations.

use super::said;
use crate::{harness_effects::panic_text, harness_privacy};
use std::{
    panic::{self, AssertUnwindSafe},
    path::Path,
};
use uiprobe::report::Finding;

/// What [`run_isolated`] runs.
pub trait ScenarioSteps {
    /// Shuts the previous app down and wipes what it persisted.
    ///
    /// # Errors
    ///
    /// The profile could not be wiped.
    fn wipe(&mut self) -> Result<(), String>;

    /// Writes what the next launch starts from.
    ///
    /// # Errors
    ///
    /// A fixture or settings file could not be installed.
    fn reseed(&mut self) -> Result<(), String>;

    /// Starts the app.
    ///
    /// # Errors
    ///
    /// The app did not start.
    fn launch(&mut self) -> Result<(), String>;

    /// Tears down what a failed start left behind. Must be safe when nothing started.
    fn abandon(&mut self);

    /// The scenario; runs only on a successful start.
    fn scenario(&mut self);
}

/// The steps before the scenario.
#[derive(Clone, Copy)]
enum Phase {
    Wipe,
    Reseed,
    Launch,
}

impl Phase {
    /// The finding check of a returned error, and what the step was doing.
    const fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Wipe => ("wipe", "wipe the profile"),
            Self::Reseed => ("reseed", "reseed"),
            Self::Launch => ("launch", "start"),
        }
    }
}

/// Runs `steps` for the scenario `name`.
///
/// A panic (also a recorded panic of another thread) or an error of a step ends the start: the
/// steps are abandoned, the scenario does not run and the finding names the scenario and the
/// step. `private_root` is replaced by `<profile>` in the finding.
///
/// # Errors
///
/// The finding of the step that failed.
pub fn run_isolated(
    name: &str,
    private_root: &Path,
    steps: &mut impl ScenarioSteps,
) -> Result<(), Finding> {
    for phase in [Phase::Wipe, Phase::Reseed, Phase::Launch] {
        let outcome = panic::catch_unwind(AssertUnwindSafe(|| match phase {
            Phase::Wipe => steps.wipe(),
            Phase::Reseed => steps.reseed(),
            Phase::Launch => steps.launch(),
        }));
        // Drained after every step, so each panic belongs to exactly one start.
        let mut panics: Vec<String> = said::panics(&mut |_| false)
            .iter()
            .map(|panic| panic.without(private_root))
            .collect();
        let error = match outcome {
            Ok(result) => result.err(),
            Err(payload) => {
                if panics.is_empty() {
                    panics.push(panic_text(payload.as_ref()));
                }
                None
            }
        };
        let (check, doing) = phase.words();
        let failure = if panics.is_empty() {
            error.map(|error| (check, format!("{name}: cannot {doing}: {error}")))
        } else {
            let joined = panics.join(" | ");
            Some((
                "launch-panic",
                format!("{name}: panicked while starting ({check}): {joined}"),
            ))
        };
        if let Some((check, detail)) = failure {
            steps.abandon();
            return Err(Finding::simple(check, redacted(&detail, private_root)));
        }
    }
    steps.scenario();
    Ok(())
}

/// `text` without the profile folder, which holds the user's name on some systems.
fn redacted(text: &str, private_root: &Path) -> String {
    harness_privacy::without_folder(text, private_root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Steps whose launch fails with the debug form of a path.
    struct Steps {
        path: PathBuf,
        abandoned: bool,
        ran: bool,
    }

    impl ScenarioSteps for Steps {
        fn wipe(&mut self) -> Result<(), String> {
            Ok(())
        }

        fn reseed(&mut self) -> Result<(), String> {
            Ok(())
        }

        fn launch(&mut self) -> Result<(), String> {
            Err(format!("cannot open {:?}", self.path))
        }

        fn abandon(&mut self) {
            self.abandoned = true;
        }

        fn scenario(&mut self) {
            self.ran = true;
        }
    }

    #[test]
    fn a_failed_start_names_the_profile_and_not_its_path() {
        let path = r"C:\Users\Name\AppData\Local\Temp\run-1\a.sqlite";
        let root = r"C:\Users\Name\AppData\Local\Temp\run-1";
        for private_root in [root, ""] {
            let mut steps = Steps {
                path: PathBuf::from(path),
                abandoned: false,
                ran: false,
            };
            let finding = run_isolated("one", Path::new(private_root), &mut steps)
                .expect_err("the launch fails");
            assert_eq!(finding.check, "launch");
            let detail = finding.detail;
            assert!(
                detail.starts_with("one: cannot start: cannot open"),
                "{detail}"
            );
            if private_root.is_empty() {
                assert!(detail.contains("Name"), "{detail}");
            } else {
                assert!(
                    detail.contains("<profile>") && !detail.contains("Name"),
                    "{detail}"
                );
            }
            assert!(steps.abandoned && !steps.ran);
        }
    }
}
