//! The Center line of the figures card has one writer, `bridge::center_card::show`: a second one
//! brings its own "not rated" value and factor, and the card then says two things.

use crate::hits;
use pleochroma_cut_test_support::app_source::{production_sources, sources};

/// The one file that writes the figures of the Center line.
const WRITER: &str = "src/bridge/center_card.rs";

#[test]
fn the_center_line_has_one_writer() {
    let shipped = production_sources();
    for setter in [
        "set_center_reflection_pct(",
        "set_center_static_pct(",
        "set_center_light_mix(",
    ] {
        // The writer sets each figure once: a rated center and no center take one path.
        let found: Vec<String> = shipped
            .iter()
            .flat_map(|source| hits("CENTER_CARD", source, &[setter]))
            .map(|hit| hit.path)
            .collect();
        assert_eq!(found, [WRITER], "{setter}");
    }

    let mut all = sources("src", "rs");
    all.extend(sources("ui", "slint"));
    all.extend(sources("tests", "rs"));
    let left: Vec<String> = all
        .iter()
        .flat_map(|source| hits("CENTER_CARD", source, &["center_figures"]))
        .map(|hit| hit.path)
        .collect();
    assert_eq!(left, Vec::<String>::new());
}
