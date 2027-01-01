//! The cutting schedules the `solver` and `brep` stages train on: three made-up or published
//! schedules ([`schedules`]) and the real designs ([`real_designs`]).

use pleochroma_vault::test_designs;

/// The made-up training schedules "Train B" and "Train C"; "Train A" (published) comes from
/// the design library, see [`schedules`].
const SCHEDULES: [&str; 2] = [
    "GemCad 5.0\ng 96 0.0\ny 8 y\nI 1.54\nH Train B\n\
     a -43.000000 0.70000000 96 n P1 12 24 36 48 60 72 84\n\
     a -41.000000 0.68000000 6 n P2 18 30 42 54 66 78 90\n\
     a -90.000000 1.00000000 96 n G 12 24 36 48 60 72 84\n\
     a -90.000000 1.00000000 6 n G2 18 30 42 54 66 78 90\n\
     a 42.000000 0.72000000 96 n C1 12 24 36 48 60 72 84\n\
     a 27.000000 0.62000000 6 n C2 18 30 42 54 66 78 90\n\
     a 0.000000 0.40000000 n T\n",
    "GemCad 5.0\ng 96 0.0\ny 4 y\nI 1.62\nH Train C\n\
     a -45.000000 0.75000000 96 n 1 24 48 72\n\
     a -40.000000 0.70000000 12 n 2 36 60 84\n\
     a -90.000000 1.05000000 96 n G 24 48 72\n\
     a -90.000000 1.05000000 12 n G2 36 60 84\n\
     a 35.000000 0.70000000 96 n 3 24 48 72\n\
     a 20.000000 0.58000000 12 n 4 36 60 84\n\
     a 0.000000 0.42000000 n T\n",
];

/// The owner's own designs, compiled in: the training set when the design library has none of
/// [`LIBRARY_DESIGNS`] (release builds on GitHub's machines have no library).
const OWN_DESIGNS: [(&str, &str); 2] = [
    (
        "Pentalume Sapphire",
        include_str!("../../tests/fixtures/asc/pentalume.asc"),
    ),
    (
        "Iris Sapphire",
        include_str!("../../tests/fixtures/asc/iris.asc"),
    ),
];

/// Published designs trained alongside [`SCHEDULES`], read from the design library
/// (`pleochroma_vault::test_designs`): the CrackOtto-Step cost probe (205 facet-plane
/// instances, the heaviest design here) and the four designs that
/// `tests/optics_geometry_tests/asc_designs.rs` also uses.
const LIBRARY_DESIGNS: [(&str, test_designs::TestDesign); 5] = [
    ("CrackOtto-Step", test_designs::TestDesign::CrackOttoStep),
    (
        "Round Trichecker-12",
        test_designs::TestDesign::RoundTrichecker12,
    ),
    ("For Fun", test_designs::TestDesign::ForFun),
    ("Large Texas Star", test_designs::TestDesign::LargeTexasStar),
    (
        "Shah Replica (no names)",
        test_designs::TestDesign::ShahReplica,
    ),
];

/// The real designs to train on, and a line naming the set: the library designs that are
/// present, or the owner's own designs when the library has none of them.
pub fn real_designs() -> (&'static str, Vec<(&'static str, String)>) {
    let from_library: Vec<(&'static str, String)> = LIBRARY_DESIGNS
        .iter()
        .filter_map(|&(name, design)| test_designs::asc(design).map(|text| (name, text)))
        .collect();
    if from_library.is_empty() {
        let own = OWN_DESIGNS
            .iter()
            .map(|&(name, text)| (name, text.to_owned()))
            .collect();
        ("the owner's own designs (no library designs found)", own)
    } else {
        ("designs from the design library", from_library)
    }
}

/// The training schedules: "Train A" (when the design library has it, see [`train_a`]) followed
/// by the made-up [`SCHEDULES`].
pub fn schedules() -> Vec<String> {
    train_a()
        .into_iter()
        .chain(SCHEDULES.iter().copied().map(String::from))
        .collect()
}

/// The "Train A" design: the five tiers of PC 45.149 Round Trichecker-12 (Fred W. Van Sant,
/// facetdiagrams.org), read from the design library, under its own header and with a table
/// tier added. `None` without the library (see `pleochroma_vault::test_designs`).
fn train_a() -> Option<String> {
    let text = test_designs::asc(test_designs::TestDesign::RoundTrichecker12)?;
    let tiers = test_designs::pick_lines(
        &text,
        &[
            "a -41.000000",
            "a -90.000000",
            "a 29.730000",
            "a 25.000000",
            "a 10.000000",
        ],
    )?;
    Some(format!(
        "GemCad 5.0\ng 96 0.0\ny 6 y\nI 1.72\nH Train A\n{tiers}a 0.000000 0.44000000 n T\n"
    ))
}
