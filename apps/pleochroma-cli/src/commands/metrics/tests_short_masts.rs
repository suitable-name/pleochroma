//! A mast list one entry short of the design's tiers is a [`CliError`] in every `metrics` report
//! builder, never a panic.

use super::*;
use crate::{args::MaterialArg, testing};

#[test]
fn a_short_mast_list_is_a_design_error_in_every_report() {
    let design = testing::template();
    let scoring = resolve_scoring(&design, &Catalogue::default(), Some(&MaterialArg::Ri(1.76)))
        .expect("scoring");
    let analysis = analyze(&design);
    let solved = analysis.require_stone(&design).expect("a usable stone");
    let short = &solved[..solved.len() - 1];

    assert!(
        measure_within(&design, &analysis, short, &scoring, None, false).is_err(),
        "the figures of a short mast list"
    );
    assert!(
        ri_report::trace(&design, short, &scoring).is_err(),
        "the range of a short mast list"
    );
    assert!(
        stone::ScoredStone::of(&design, short, &scoring).is_err(),
        "the stone of the pattern and precision reports of a short mast list"
    );
}
