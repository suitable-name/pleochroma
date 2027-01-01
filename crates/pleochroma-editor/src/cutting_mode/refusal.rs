//! Why a design has no cutting steps, and the sentence that says so.

/// Why a design has no cutting steps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanRefusal {
    /// The design has no flat and no concave tier.
    NoTiers,
    /// The solve belongs to another state of the design.
    SolveMismatch,
    /// More facet planes than the solver takes; the sentence with the numbers.
    TooManyPlanes(String),
    /// The names of the tiers without a usable depth, as the tier table shows them.
    Unsolved(Vec<String>),
}

impl PlanRefusal {
    /// The sentence the cutter reads.
    #[must_use]
    pub fn sentence(&self) -> String {
        match self {
            Self::NoTiers => "This design has no tiers to cut yet.".to_owned(),
            Self::SolveMismatch => {
                "The solved depths do not belong to this design. Solve it again.".to_owned()
            }
            Self::TooManyPlanes(text) => text.clone(),
            Self::Unsolved(names) => unsolved_sentence(names),
        }
    }

    /// [`Self::TooManyPlanes`] with `message`, or with a sentence without numbers when another
    /// error of the design comes first.
    pub(super) fn too_many_planes(message: Option<String>) -> Self {
        Self::TooManyPlanes(message.unwrap_or_else(|| {
            "This design has more facet planes than the solver supports. Reduce symmetry or \
             split the design."
                .to_owned()
        }))
    }
}

/// The sentence for tiers without a usable depth: up to three names, then how many more.
fn unsolved_sentence(names: &[String]) -> String {
    let subject = match names {
        [] => "A tier is".to_owned(),
        [one] => format!("Tier {one} is"),
        [first, second] => format!("Tiers {first} and {second} are"),
        [first, second, third] => format!("Tiers {first}, {second} and {third} are"),
        [first, second, third, rest @ ..] => {
            format!(
                "Tiers {first}, {second}, {third} and {} more are",
                rest.len()
            )
        }
    };
    format!("{subject} not solved yet. Fix the problem shown in the status bar first.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unsolved(names: &[&str]) -> String {
        PlanRefusal::Unsolved(names.iter().map(|&name| name.to_owned()).collect()).sentence()
    }

    #[test]
    fn a_refusal_reads_as_one_sentence() {
        assert_eq!(
            PlanRefusal::NoTiers.sentence(),
            "This design has no tiers to cut yet."
        );
        assert_eq!(
            PlanRefusal::SolveMismatch.sentence(),
            "The solved depths do not belong to this design. Solve it again."
        );
        assert_eq!(PlanRefusal::TooManyPlanes("x".into()).sentence(), "x");
        let rest = " not solved yet. Fix the problem shown in the status bar first.";
        for (names, subject) in [
            (&["C2"][..], "Tier C2 is"),
            (&["C2", "C3"], "Tiers C2 and C3 are"),
            (&["C2", "C3", "T"], "Tiers C2, C3 and T are"),
            (&["C2", "C3", "T", "P1"], "Tiers C2, C3, T and 1 more are"),
            (
                &["C2", "C3", "T", "P1", "P2", "P3", "G1"],
                "Tiers C2, C3, T and 4 more are",
            ),
        ] {
            assert_eq!(unsolved(names), format!("{subject}{rest}"));
        }
        assert_eq!(
            PlanRefusal::too_many_planes(Some("x".into())),
            PlanRefusal::TooManyPlanes("x".into())
        );
        assert_eq!(
            PlanRefusal::too_many_planes(None),
            PlanRefusal::TooManyPlanes(
                "This design has more facet planes than the solver supports. Reduce symmetry or \
                 split the design."
                    .into()
            )
        );
    }
}
