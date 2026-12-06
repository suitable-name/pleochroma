//! Shared real `.asc` fixtures for [`super`]'s topic modules, and
//! [`assert_round_trips`], the round-trip property checker.

use super::super::{parse_asc, to_asc_string};
use pleochroma_vault::test_designs::{self, TestDesign};

/// The lines of `design`'s library text that begin with `starts`, in that order (see
/// [`test_designs::pick_lines`]), or `None` (skip the test) when the library or a line is
/// missing.
fn excerpt(design: TestDesign, starts: &[&str]) -> Option<String> {
    let text = test_designs::asc(design)?;
    test_designs::pick_lines(&text, starts)
}

/// An excerpt of "For Fun" by Michiko Huyhn (`pleochroma_vault::test_designs`), RI 1.54, gear 96,
/// symmetry order 1 with mirror, with CRLF line ends. It keeps the `P2` tier that
/// [`asc_for_fun`] leaves out. `None` (skip the test) without the library.
pub(super) fn real_sample() -> Option<String> {
    let picked = excerpt(
        TestDesign::ForFun,
        &[
            "GemCad",
            "g 96",
            "y 1 y",
            "I 1.54",
            "H PC 46.019",
            "H by Michiko Huyhn",
            "H Gemology Online",
            "H Vindictive",
            "a -44.864054 0.53791082",
            "a -50.185680 0.48593919",
            "a -90.000000 0.78956831",
            "a 0.000000 0.44755829",
            "F Also USFG",
            "F This diagram",
            "F author.",
        ],
    )?;
    Some(picked.replace('\n', "\r\n"))
}

/// Real corpus tier line whose facet name is "G". The tier parser must treat a name
/// token right after an `n` marker as the name, not as the `G` notes marker;
/// otherwise every index after it is swallowed into `notes`. "G" is a common
/// girdle-tier name, so this case is frequent in real files.
pub(super) const ASC_GIRDLE_NAMED_G: &str = "GemCad 5.0\n\
g 96 0.0\n\
y 1 y\n\
I 1.54\n\
H Test\n\
a -90.000000 0.78956831 36 12 84 n G 60 n G G Set stone size.\n";

/// Same "G"-named-tier corpus quirk, but with no "G <notes>" tail at all -- every
/// index after the name token must still parse as an index, not get swallowed as
/// (empty) notes text.
pub(super) const ASC_GIRDLE_NAMED_G_NO_NOTES: &str = "GemCad 5.0\n\
g 96 0.0\n\
y 1 y\n\
I 1.54\n\
H Test\n\
a -90.000000 1.02 4 n G 12 20 28 36 44 52 60 68 76 84 92\n";

/// The whole of "PC 45.149 Round Trichecker-12" by Fred W. Van Sant, from the library
/// (`pleochroma_vault::test_designs`); `None` (skip the test) without it.
pub(super) fn asc_round_trichecker_12() -> Option<String> {
    test_designs::asc(TestDesign::RoundTrichecker12)
}

/// An excerpt of "PC 46.019 For Fun" by Michiko Huyhn (`pleochroma_vault::test_designs`). It
/// keeps the `C1` tier that [`real_sample`] leaves out. Exercises a positive zero-angle tier
/// ("U", the table: a zero angle with a positive distance is always the table), and several
/// tiers with repeated `n <name>` groups.
pub(super) fn asc_for_fun() -> Option<String> {
    excerpt(
        TestDesign::ForFun,
        &[
            "GemCad",
            "g 96",
            "y 1 y",
            "I 1.54",
            "H PC 46.019",
            "H by Michiko Huyhn",
            "a -44.864054 0.53791082",
            "a -90.000000 0.78956831",
            "a 54.575729 0.70935195",
            "a 0.000000 0.44755829",
            "F Also USFG",
        ],
    )
}

/// An excerpt of "PC 42.060 Large Texas Star" by Charles `McCoy`
/// (`pleochroma_vault::test_designs`). Gear=80 (not the far more common 96), symmetry order 5,
/// plus an explicit table tier at unsigned zero.
pub(super) fn asc_large_texas_star() -> Option<String> {
    excerpt(
        TestDesign::LargeTexasStar,
        &[
            "GemCad",
            "g 80",
            "y 5 y",
            "I 1.61",
            "H PC 42.060",
            "H by Charles McCoy",
            "a -40.000000 0.54589773",
            "a 40.000000 1.11585176",
            "a 0.000000 0.72641642",
            "F Leave #4",
        ],
    )
}

/// An excerpt of "PC 43.001A Shah (Replica)" (`pleochroma_vault::test_designs`). No facet names
/// anywhere (exercises the "no name at all" path), a culet written the way the `GemCAD` manual
/// documents it (zero angle, negative distance), and a fractional index (`1.7`).
pub(super) fn asc_shah_replica_no_names() -> Option<String> {
    excerpt(
        TestDesign::ShahReplica,
        &[
            "GemCad 4.51",
            "g 64 64.0",
            "y 1 n",
            "I 1.54",
            "H PC 43.001A",
            "a -90.00 1.00000 16",
            "a -90.00 0.44700 0 32",
            "a 0.00 -0.36800 0",
            "a 1.87 0.34210 49 47",
            "a 24.47 0.38860 1.7",
            "F Does not agree",
            "F has rounded",
        ],
    )
}

/// One tier whose two names (`c` and `d`) share an angle and a mast, each with its own index
/// group, and whose note is `Meet girdle`. Real pattern; the tier folds its names into `c/d`.
pub(super) const TWO_NAMES_TIER_LINE: &str =
    "a -40.00000 0.49897 92 n c 84 76 94 n d 90 86 G Meet girdle\n";

/// A whole file (header `y 1 n`, `I 1.72`, `H Test`) holding only [`TWO_NAMES_TIER_LINE`].
pub(super) const ASC_TWO_NAMES_ONE_TIER: &str = "GemCad 5.0\n\
g 96 0.0\n\
y 1 n\n\
I 1.72\n\
H Test\n\
a -40.00000 0.49897 92 n c 84 76 94 n d 90 86 G Meet girdle\n";

pub(super) fn assert_round_trips(content: &str) {
    let original = parse_asc(content).expect("real sample must parse");
    let serialized = to_asc_string(&original).expect("real fixtures carry safe names/notes");
    let reparsed = parse_asc(&serialized).unwrap_or_else(|e| {
        panic!("serialized output must itself parse: {e}\n--- serialized ---\n{serialized}")
    });
    assert_eq!(
        original, reparsed,
        "round trip must reproduce an equal AscSchedule\n--- serialized ---\n{serialized}"
    );
}
