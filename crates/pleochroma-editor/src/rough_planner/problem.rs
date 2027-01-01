//! A typed text the planner cannot use, named by the field it stands in.

/// A typed text that cannot be used, and the field it stands in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldProblem {
    /// The id a window marks the field by.
    pub field: &'static str,
    /// Why the text cannot be used, as a sentence.
    pub message: String,
}

impl FieldProblem {
    /// What turns a parser's message into the problem of `field`.
    pub fn in_field(field: &'static str) -> impl FnOnce(String) -> Self {
        move |message| Self { field, message }
    }
}

impl From<FieldProblem> for String {
    fn from(problem: FieldProblem) -> Self {
        problem.message
    }
}
