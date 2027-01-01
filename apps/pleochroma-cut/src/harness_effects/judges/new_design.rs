//! What counts as a new design in the editor.

/// What the editor shows after Create was pressed.
#[derive(Clone, Copy, Debug)]
pub struct NewDesignShown {
    /// Whether the app asks about unsaved changes.
    pub question: bool,
    /// Whether the New Design dialog is open.
    pub dialog: bool,
    /// Whether the editor holds a design.
    pub has_design: bool,
    /// Rows of the tier table.
    pub tiers: usize,
}

impl NewDesignShown {
    /// Why this is not a new design in the editor; `None` when it is one.
    #[must_use]
    pub const fn problem(self) -> Option<&'static str> {
        if self.question {
            Some("the app asks about unsaved changes")
        } else if self.dialog {
            Some("the New Design dialog is still open")
        } else if !self.has_design {
            Some("the editor holds no design")
        } else if self.tiers == 0 {
            Some("the new design has no tier")
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::NewDesignShown;

    #[test]
    fn a_new_design_that_did_not_come_says_why() {
        let shown = |question, dialog, has_design, tiers| NewDesignShown {
            question,
            dialog,
            has_design,
            tiers,
        };
        assert_eq!(shown(false, false, true, 9).problem(), None);
        assert_eq!(
            shown(true, true, true, 9).problem(),
            Some("the app asks about unsaved changes")
        );
        assert_eq!(
            shown(false, true, true, 9).problem(),
            Some("the New Design dialog is still open")
        );
        assert_eq!(
            shown(false, false, false, 0).problem(),
            Some("the editor holds no design")
        );
        assert_eq!(
            shown(false, false, true, 0).problem(),
            Some("the new design has no tier")
        );
    }
}
