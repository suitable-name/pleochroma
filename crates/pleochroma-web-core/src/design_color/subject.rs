//! The stone the Custom editor's rows belong to.

use pleochroma_editor::lch_color::ColorSubject;

use super::AxisEditor;

impl AxisEditor {
    /// Binds the rows to the stone they are solved for.
    #[must_use]
    pub fn bound_to(mut self, subject: ColorSubject) -> Self {
        self.subject = Some(subject);
        self
    }

    /// Why the rows cannot be stored on the stone `now`; `None` for the same stone and for
    /// unbound rows.
    #[must_use]
    pub fn refusal(&self, now: &ColorSubject) -> Option<&'static str> {
        self.subject.as_ref()?.refusal(now)
    }
}
