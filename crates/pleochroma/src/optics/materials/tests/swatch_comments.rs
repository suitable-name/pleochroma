//! The `Swatch L* C* h` numbers in the entry comments of the built-in garnets against the swatch
//! the material gives now (unpolarised, D65, one model unit of path).
//!
//! A comment is a fact about the code, so it is compared with the code; a failure prints the
//! swatch to write into the comment.

use crate::{
    color::{
        Illuminant,
        body_color::{body_colors, lab_to_lch},
    },
    optics::materials::GemMaterial,
};

const SPESSARTINE_SOURCE: &str = include_str!("../garnets_pyrope_through_spessartine.rs");
const GROSSULAR_ANDRADITE_SOURCE: &str = include_str!("../garnets_grossular_and_andradite.rs");

/// The calibration records, read at run time: a literal include would make a doc outside the
/// crate a source hash input.
fn calibration_records() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/chromophores/calibration-records.md");
    std::fs::read_to_string(path).expect("the calibration records")
}

/// A number read from a comment, with the half unit of its last written digit.
struct Written {
    value: f64,
    half_unit: f64,
}

/// The number that starts `text` (digits and one dot).
fn number(text: &str) -> Written {
    let text = text.trim_start();
    let end = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    let digits = text[..end].trim_end_matches('.');
    let decimals = digits.split_once('.').map_or(0, |(_, tail)| tail.len());
    Written {
        value: digits.parse().expect("a number in the comment"),
        half_unit: 0.5 * 10_f64.powi(-i32::try_from(decimals).expect("a few digits")),
    }
}

/// `[L*, C*, h]` of the first `<word> ... L*a C*b h c` text after `anchor` in `source`.
fn written_swatch(source: &str, anchor: &str, word: &str) -> [Written; 3] {
    let from = source
        .find(anchor)
        .expect("the anchor text is in the source")
        + anchor.len();
    let rest = &source[from..];
    let rest = &rest[rest.find(word).expect("a swatch text after the anchor")..];
    let after =
        |marker: &str, text: &str| text.find(marker).expect("a swatch field") + marker.len();
    let l = after("L*", rest);
    let c = l + after("C*", &rest[l..]);
    let h = c + after("h ", &rest[c..]);
    [number(&rest[l..]), number(&rest[c..]), number(&rest[h..])]
}

fn assert_comment_matches(name: &str, source: &str, anchor: &str) {
    assert_text_matches(name, source, (anchor, "Swatch"));
}

/// The numbers after `word`, after `anchor` in `source`, are the swatch of `name`.
fn assert_text_matches(name: &str, source: &str, (anchor, word): (&str, &str)) {
    let material = GemMaterial::by_name(name).expect("a built-in material");
    let colors = body_colors(&material.absorption, 1.0, Illuminant::D65);
    let [l, c, h] = lab_to_lch(colors.unpolarised.lab);
    let written = written_swatch(source, anchor, word);
    for (label, now, comment) in [
        ("L*", l, &written[0]),
        ("C*", c, &written[1]),
        ("h", h, &written[2]),
    ] {
        // The comment rounds to its last digit; a small margin covers the f32 body colors.
        assert!(
            (now - comment.value).abs() <= comment.half_unit + 0.05,
            "{name}: the swatch comment says {label} {} but the material gives L* {l:.1} C* {c:.1} \
             h {h:.1}; write the printed numbers into the comment",
            comment.value
        );
    }
}

/// The Spessartine swatch comment names the swatch of the material.
#[test]
fn the_spessartine_swatch_comment_is_the_swatch_of_the_material() {
    assert_comment_matches(
        "Spessartine Garnet",
        SPESSARTINE_SOURCE,
        "The sample is a near end-member, so it is Fe-poor.",
    );
}

/// The Tsavorite swatch comment names the swatch of the material.
#[test]
fn the_tsavorite_swatch_comment_is_the_swatch_of_the_material() {
    assert_comment_matches(
        "Grossular Garnet (Tsavorite)",
        GROSSULAR_ANDRADITE_SOURCE,
        "applies on top: 0.175 x the sample's",
    );
}

/// The Spessartine and Tsavorite sections of
/// `docs/chromophores/calibration-records.md` quote the swatch of the material as it is now; so
/// do the Demantoid and Peridot sections.
#[test]
fn the_calibration_records_quote_the_swatch_of_the_garnets_and_peridot() {
    let records = calibration_records();
    for (name, section) in [
        ("Spessartine Garnet", "## Spessartine"),
        ("Grossular Garnet (Tsavorite)", "## Tsavorite"),
        ("Andradite Garnet (Demantoid)", "## Demantoid"),
        ("Peridot", "## Peridot"),
    ] {
        assert_text_matches(name, &records, (section, "Computed swatch"));
    }
}

/// The Demantoid record states the strengths of the current entry (0.19 x slab, 0.15 x
/// Topazolite, the tuned 613 nm band) as the code comment does, and no row says "None applied"
/// for it.
#[test]
fn the_demantoid_record_states_the_strengths_of_the_current_entry() {
    let records = calibration_records();
    let at = records.find("## Demantoid").expect("the Demantoid section");
    let section = &records[at..];
    let section = &section[..section[3..]
        .find("\n## ")
        .map_or(section.len(), |end| end + 3)];
    assert!(
        !section.contains("| None applied"),
        "a row still says nothing is applied"
    );
    for needle in [
        "0.19 times the slab",
        "0.15 times the Topazolite",
        "613 nm",
        "tuned, not measured",
    ] {
        assert!(
            section.contains(needle),
            "the Demantoid record lacks `{needle}`"
        );
    }
    let code = GROSSULAR_ANDRADITE_SOURCE;
    for needle in [
        "at 0.19 x",
        "variant (Fe3+ andradite GRR 48, Fe3+ only) at 0.15 x",
        "613 nm",
    ] {
        assert!(code.contains(needle), "the code comment lost `{needle}`");
    }
}

/// The Tsavorite comment does not give the render saturations of the
/// saturation round as its own, and the record says the present entry was not measured.
#[test]
fn the_tsavorite_comment_gives_no_render_saturation_as_its_own() {
    assert!(
        !GROSSULAR_ANDRADITE_SOURCE.contains("s_uv 0.88 against 1.11"),
        "the comment still gives the two render figures as the entry's own"
    );
    assert!(
        GROSSULAR_ANDRADITE_SOURCE.contains("predate the 9.905 / 8.8"),
        "the comment does not say the figures predate the path factor"
    );
    let records = calibration_records();
    let at = records.find("## Tsavorite").expect("the Tsavorite section");
    let section = &records[at..];
    let section = &section[..section[3..]
        .find("\n## ")
        .map_or(section.len(), |end| end + 3)];
    assert!(
        section.contains("has not been measured against the photos"),
        "the Tsavorite record does not say the entry is unmeasured"
    );
}

/// The saturation round says its figures predate the path factor.
#[test]
fn the_saturation_round_says_its_figures_predate_the_path_factor() {
    assert!(
        calibration_records()
            .contains("The s_uv and swatch figures of this table are those of the round"),
        "the saturation round does not say its figures are those of the round"
    );
}

/// The Demantoid comment of the same file, whose numbers the calibration record pins, is held to
/// the same rule.
#[test]
fn the_demantoid_swatch_comment_is_the_swatch_of_the_material() {
    assert_comment_matches(
        "Andradite Garnet (Demantoid)",
        GROSSULAR_ANDRADITE_SOURCE,
        "solved together for L*, a*, b*.",
    );
}
