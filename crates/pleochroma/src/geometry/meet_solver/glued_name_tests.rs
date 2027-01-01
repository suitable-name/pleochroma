//! The tier a meet note with a facet name glued to its verb points at.

use super::{MeetConstraint, MeetNameResolver, meet_tier_inputs_from_asc};
use pleochroma_formats::asc::parse_asc;

/// `MeetS1` points at the tier named `S1`, not at the tier named `1`.
/// Fails when the leading word `meets` is taken as the verb, which leaves the name `1`.
#[test]
fn a_glued_s1_reference_resolves_to_s1_and_not_to_1() {
    for (note, expected) in [
        ("MeetS1", 1),
        ("Meets S1", 1),
        ("meets1", 1),
        ("Meet1", 0),
        ("Meets 1", 0),
    ] {
        let text = format!(
            "GemCad 5.0\ng 96 0\ny 1 n\nI 1.54\n\
             a -41 0.6 3 n 1\n\
             a -43 0.6 9 n S1\n\
             a 35 0.5 3 n C1 G {note}\n"
        );
        let inputs = meet_tier_inputs_from_asc(&parse_asc(&text).expect("parses"));
        let MeetConstraint::MeetNamed(names) = &inputs[2].constraint else {
            panic!(
                "{note:?} must read as a named meet: {:?}",
                inputs[2].constraint
            );
        };
        let resolved = MeetNameResolver::new(&inputs).resolve_names(names);
        assert_eq!(resolved.refs, [expected], "{note}");
        assert!(resolved.fully, "{note}");
    }
}
