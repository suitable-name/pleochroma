//! Golden masts: today's solved meet masts, pinned bit for bit.
//!
//! Every built-in template and every `.asc` fixture the crate's own tests load is solved with
//! [`Design::solve`], and each tier's mast is recorded as the hexadecimal bit pattern of its
//! `f64`. The reader test solves the same designs again and compares the result against the
//! recorded file, so a change to the meet solver that alters any solve without a pick shows up as
//! a differing bit, not as a tolerance that happened to hold.
//!
//! The recorded file is `tests/data/meet_masts_golden_0_11_0.txt`. Each line holds
//! `name`, `tier` and `mast bits`, separated by tabs. A design whose solve fails writes one line
//! with `-` as the tier and the error text in place of the bits, so a design that stops solving
//! (or starts solving) differs from the record too.
//!
//! To record the file, run the writer once on a tree whose solver is the one to pin:
//!
//! ```text
//! cargo test -p pleochroma-cut-core --test meet_masts_golden -- --ignored write_meet_masts_golden
//! ```
//!
//! The reader test fails while the file is missing, unreadable or empty.
//!
//! Three of the fixtures, Cam's Portuguese, the `CrackOtto` step cut and RBC-445, are other
//! people's designs and come from the design library (`pleochroma_vault::test_designs`), not
//! from the repository. When one is missing the golden covers the rest: the reader compares
//! only the recorded lines of the designs it could solve, and the writer refuses to record an
//! incomplete file.
//!
//! What the file pins: the 98 template lines are the constructors' own numbers (every template
//! is a `ScaleReference` design), the `pinned:` lines are `parse_asc` reading each fixture's
//! masts, and only the `meet:` lines pass through the solver's search. The file is the code's
//! own output at 0.11.0, with no independent source: it says "unchanged", not "right". Many
//! `meet:` lines differ from the mast the fixture itself states (`rbc_445` tier 1, `iris` tier 1
//! and `crackotto_step` tier 5, for example), so a solver fix that moves them toward the files
//! needs the file recorded again.
//!
//! The record was made on Linux (x86-64), where every line must match bit for bit; on another
//! platform a mast may differ in the last bits of the platform's `sin`, `cos` and `tan` and is
//! compared to a relative `1e-9`.

use pleochroma_cut_core::{Design, PreformSpec, templates::TEMPLATES};
use pleochroma_vault::test_designs::{self, TestDesign};
use std::{collections::BTreeSet, fmt::Write as _, fs, path::PathBuf};

/// How many fixture designs the golden covers besides the templates: seven `pinned:` and five
/// `meet:`.
const FIXTURE_DESIGNS: usize = 12;

/// Pentalume, the published design.
const PENTALUME: &str = include_str!("../src/design/girdle_level/pentalume.asc");

/// Iris, the published design.
const IRIS: &str = include_str!("../src/design/girdle_level/iris.asc");

/// The five-tier round brilliant of `tests/surface.rs`.
const SURFACE_ROUND: &str = "GemCad 5.0\n\
     g 16 0.0\n\
     y 4 n\n\
     I 1.54\n\
     a 90.000000 1.00000000 0 4 8 12 G Set girdle thickness\n\
     a -42.000000 0.60000000 0 4 8 12 P1 Set stone size\n\
     a -38.000000 0.55000000 2 6 10 14 P2 Set stone size\n\
     a 32.000000 0.45000000 0 4 8 12 C1 Set stone size\n\
     a 40.000000 0.40000000 2 6 10 14 C2 Set stone size\n";

/// The five-tier round brilliant of `tests/edit_roundtrip.rs`.
const EDIT_ROUND: &str = "GemCad 5.0\n\
     g 16 0.0\n\
     y 4 n\n\
     I 1.54\n\
     a 90.000000 1.00000000 0 4 8 12 G Set girdle thickness\n\
     a -42.000000 0.60000000 0 4 8 12 G Set stone size\n\
     a -38.000000 0.55000000 2 6 10 14 G Set stone size\n\
     a 32.000000 0.45000000 0 4 8 12 G Set stone size\n\
     a 40.000000 0.40000000 2 6 10 14 G Set stone size\n";

/// The recorded file, `tests/data/meet_masts_golden_0_11_0.txt` under the crate root.
fn golden_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
        .join("meet_masts_golden_0_11_0.txt")
}

/// `text` as a design with every mast pinned as the file records it.
fn pinned_design(text: &str) -> Design {
    let schedule = pleochroma_formats::asc::parse_asc(text).expect("the fixture parses");
    Design::from_asc_schedule(PreformSpec::block(3.0, 1.0, 4.0), &schedule)
}

/// `text` as a design that keeps the file's own meet references, with one bootstrapped
/// `ScaleReference` for each crown, pavilion and girdle block that the file does not anchor.
fn meet_design(text: &str) -> Design {
    let schedule = pleochroma_formats::asc::parse_asc(text).expect("the fixture parses");
    Design::from_asc_schedule_with_meets(PreformSpec::block(2.0, 1.0, 2.0), &schedule)
}

/// Every design the golden covers, as `(name, design)` in a fixed order: the built-in templates
/// in table order, then the fixtures. A fixture from the design library that is missing is left
/// out.
fn golden_designs() -> Vec<(String, Design)> {
    let cams_portuguese = test_designs::asc(TestDesign::CamsPortuguese);
    let crackotto_step = test_designs::asc(TestDesign::CrackOttoStep);
    // "RBC-445", 12 tiers with named meet references.
    let rbc_445 = test_designs::asc(TestDesign::Rbc445);
    let mut designs: Vec<(String, Design)> = TEMPLATES
        .iter()
        .map(|spec| {
            (
                format!("template: {}", spec.name),
                Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers()),
            )
        })
        .collect();
    for (name, text) in [
        ("pinned: pentalume", Some(PENTALUME)),
        ("pinned: cams_portuguese", cams_portuguese.as_deref()),
        ("pinned: iris", Some(IRIS)),
        ("pinned: crackotto_step", crackotto_step.as_deref()),
        ("pinned: rbc_445", rbc_445.as_deref()),
        ("pinned: surface_round", Some(SURFACE_ROUND)),
        ("pinned: edit_round", Some(EDIT_ROUND)),
    ] {
        if let Some(text) = text {
            designs.push((name.to_string(), pinned_design(text)));
        }
    }
    for (name, text) in [
        ("meet: pentalume", Some(PENTALUME)),
        ("meet: cams_portuguese", cams_portuguese.as_deref()),
        ("meet: iris", Some(IRIS)),
        ("meet: crackotto_step", crackotto_step.as_deref()),
        ("meet: rbc_445", rbc_445.as_deref()),
    ] {
        if let Some(text) = text {
            designs.push((name.to_string(), meet_design(text)));
        }
    }
    designs
}

/// The golden text of `designs` for the current solver: one `name`, `tier`, `mast bits` line per
/// solved tier.
fn golden_text(designs: Vec<(String, Design)>) -> String {
    let mut text = String::new();
    for (name, design) in designs {
        match design.solve() {
            Ok(solved) => {
                for (tier, solved_tier) in solved.iter().enumerate() {
                    writeln!(text, "{name}\t{tier}\t{:016x}", solved_tier.mast.to_bits())
                        .expect("writing to a String cannot fail");
                }
            }
            Err(error) => {
                writeln!(text, "{name}\t-\tsolve error: {error}")
                    .expect("writing to a String cannot fail");
            }
        }
    }
    text
}

/// Writes the golden file from the current solver. Run it once on the tree whose masts are to be
/// pinned; the reader test then guards every later change.
#[test]
#[ignore = "writes tests/data/meet_masts_golden_0_11_0.txt; run it once on the unchanged solver"]
fn write_meet_masts_golden() {
    let path = golden_path();
    let dir = path.parent().expect("the golden path has a directory");
    fs::create_dir_all(dir).expect("the data directory can be created");
    let designs = golden_designs();
    assert_eq!(
        designs.len(),
        TEMPLATES.len() + FIXTURE_DESIGNS,
        "the golden file needs every design: put the library designs in reach \
         (`pleochroma_vault::test_designs`) before recording it"
    );
    let text = golden_text(designs);
    assert!(!text.is_empty(), "no design was solved");
    fs::write(&path, text).expect("the golden file can be written");
}

/// The `f64` of a golden line's third column when it is a 16-digit hexadecimal bit pattern.
fn mast_of(line: &str) -> Option<f64> {
    let bits = line.split('\t').nth(2)?;
    if bits.len() != 16 {
        return None;
    }
    u64::from_str_radix(bits, 16).ok().map(f64::from_bits)
}

/// Whether the solved line `got` agrees with the recorded line `want`.
///
/// The record was made on Linux (x86-64). The template constructors and the solver call the
/// platform's `sin`, `cos` and `tan`, so another platform can differ in the last bits: there the
/// same line holds when both are masts within a relative `1e-9`, and every other column still
/// has to be equal. On the recording platform the bits must be equal.
fn line_matches(want: &str, got: &str) -> bool {
    if want == got {
        return true;
    }
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return false;
    }
    let (Some(a), Some(b)) = (mast_of(want), mast_of(got)) else {
        return false;
    };
    let name_and_tier = |line: &str| line.rsplit_once('\t').map(|(head, _)| head.to_owned());
    name_and_tier(want) == name_and_tier(got)
        && (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
}

/// Every golden design solves to the recorded masts, bit for bit on the platform that recorded
/// them.
///
/// The file is a record of the solver's own output, not an independent source: it can say
/// "unchanged", not "right". Where a fixture states its own mast (the `pinned:` lines show it), a
/// `meet:` line can differ from it, because that line solves the file's meet references instead
/// of reading its masts. A solver change that moves such a line toward the file's masts is a
/// reason to record the file again, not a failure of the change.
#[test]
fn solved_masts_match_the_golden_bit_for_bit() {
    let recorded = fs::read_to_string(golden_path()).unwrap_or_else(|error| {
        panic!(
            "the golden file {} cannot be read ({error}); run the ignored test \
             `write_meet_masts_golden` once on the unchanged solver to record it",
            golden_path().display()
        )
    });
    assert!(
        !recorded.trim().is_empty(),
        "the golden file {} is empty",
        golden_path().display()
    );
    let current = golden_text(golden_designs());
    let current_lines: Vec<&str> = current.lines().collect();
    // A design from the design library that is missing writes no line: compare the designs that
    // are present and skip the recorded lines of the others.
    let present: BTreeSet<&str> = current_lines
        .iter()
        .filter_map(|line| line.split('\t').next())
        .collect();
    let recorded_lines: Vec<&str> = recorded
        .lines()
        .filter(|line| {
            line.split('\t')
                .next()
                .is_some_and(|name| present.contains(name))
        })
        .collect();
    let mut differences = Vec::new();
    for line in 0..recorded_lines.len().max(current_lines.len()) {
        let want = recorded_lines.get(line).copied().unwrap_or("<missing>");
        let got = current_lines.get(line).copied().unwrap_or("<missing>");
        if !line_matches(want, got) {
            differences.push(format!(
                "line {}: recorded `{want}`, solved `{got}`",
                line + 1
            ));
        }
    }
    assert!(
        differences.is_empty(),
        "{} of {} golden lines differ:\n{}",
        differences.len(),
        recorded_lines.len(),
        differences
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
