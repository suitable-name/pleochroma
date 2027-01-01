//! The text guard of a recording: a scan of the screen whose first finding is kept.
//!
//! It knows no window: it gets the scan as a function.

use std::{cell::RefCell, rc::Rc};

/// What the recorder looks for. It stands for any private text; the real words never leave the
/// scan.
pub const PRIVATE_ON_SCREEN: &str = "private text on screen";

/// Asks a scan of the screen and keeps its first finding.
#[derive(Clone)]
pub struct ScreenGuard {
    scan: Rc<dyn Fn() -> Result<(), String>>,
    finding: Rc<RefCell<Option<String>>>,
}

impl ScreenGuard {
    /// A guard that asks `scan`.
    #[must_use]
    pub fn new(scan: impl Fn() -> Result<(), String> + 'static) -> Self {
        Self {
            scan: Rc::new(scan),
            finding: Rc::new(RefCell::new(None)),
        }
    }

    /// The kept finding, else what the scan says now; a new finding is kept.
    ///
    /// A text that was on screen for one frame fails every later call too.
    ///
    /// # Errors
    ///
    /// The finding.
    pub fn check(&self) -> Result<(), String> {
        let kept = self.finding.borrow().clone();
        if let Some(finding) = kept {
            return Err(finding);
        }
        (self.scan)().inspect_err(|finding| {
            *self.finding.borrow_mut() = Some(finding.clone());
        })
    }

    /// The visible texts as the recorder reads them: none when the screen is clean, else
    /// [`PRIVATE_ON_SCREEN`].
    #[must_use]
    pub fn texts(&self) -> Vec<String> {
        self.check().map_or_else(
            |_| vec![PRIVATE_ON_SCREEN.to_owned()],
            |()| Vec::new(),
        )
    }

    /// The kept finding, else `error`.
    #[must_use]
    pub fn explain(&self, error: String) -> String {
        self.finding.borrow().clone().unwrap_or(error)
    }

    /// Checks, runs `run`, checks again. `run` is not run when the first check fails.
    ///
    /// # Errors
    ///
    /// The finding, or the error of `run` (without a second check).
    pub fn around<T>(&self, run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        self.check()?;
        let value = run()?;
        self.check()?;
        Ok(value)
    }
}
