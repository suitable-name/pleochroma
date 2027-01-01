//! Hostile `.gcs` input: non-finite numbers, an entity flood, and converted designs
//! whose header values `.asc` would reject, and facets or vertices missing a required
//! attribute.

use super::{GCS_SPEC_EXAMPLE, gcs_octabar_x_excerpt};
use crate::{
    asc::{AscParseError, AscSchedule, parse_asc, to_asc_string},
    gcs::{
        GcsDesign, GcsFacet, GcsIndex, GcsParseError, GcsRender, GcsTier, gcs_to_asc_schedule,
        parse_gcs,
    },
};
use std::time::{Duration, Instant};

const TIER: &str = r#"angle="30" depth="0.5""#;
const FACET: &str = r#"nx="0" ny="-0.5" nz="0.8" index_angle="0""#;
const VERTEX: &str = r#"x="0.1" y="0.2" z="0.3""#;

/// A one-tier file whose tier, facet and vertex carry the given attribute text.
fn file_with(tier: &str, facet: &str, vertex: &str) -> String {
    format!(
        r#"<GemCutStudio version="1000"><index gear="96"/>
        <tier {tier}><facet {facet}><vertex {vertex}/></facet></tier></GemCutStudio>"#
    )
}

/// The `.asc` text of `schedule` read back through [`parse_asc`].
fn reparse(schedule: &AscSchedule) -> AscSchedule {
    let text = to_asc_string(schedule).expect("a converted schedule is writable");
    parse_asc(&text).unwrap_or_else(|e| panic!("the converted text must parse: {e}\n{text}"))
}

/// `nan` and the infinities parse as `f64` but would poison every angle, depth,
/// normal and vertex they reach: each is reported as a garbled number.
#[test]
fn non_finite_numbers_are_rejected_with_a_typed_error() {
    parse_gcs(&file_with(TIER, FACET, VERTEX)).expect("the baseline file parses");
    for bad in ["nan", "NaN", "inf", "-inf", "infinity"] {
        let tier = format!(r#"angle="{bad}" depth="0.5""#);
        assert!(
            matches!(
                parse_gcs(&file_with(&tier, FACET, VERTEX)),
                Err(GcsParseError::TierAttributeNotNumeric { attr: "angle", .. })
            ),
            "tier angle {bad}"
        );
        let tier = format!(r#"angle="30" depth="{bad}""#);
        assert!(
            matches!(
                parse_gcs(&file_with(&tier, FACET, VERTEX)),
                Err(GcsParseError::TierAttributeNotNumeric { attr: "depth", .. })
            ),
            "tier depth {bad}"
        );
        let facet = format!(r#"nx="{bad}" ny="-0.5" nz="0.8" index_angle="0""#);
        assert!(
            matches!(
                parse_gcs(&file_with(TIER, &facet, VERTEX)),
                Err(GcsParseError::FacetAttributeNotNumeric { attr: "nx", .. })
            ),
            "facet normal {bad}"
        );
        let facet = format!(r#"nx="0" ny="-0.5" nz="0.8" index_angle="{bad}""#);
        assert!(
            matches!(
                parse_gcs(&file_with(TIER, &facet, VERTEX)),
                Err(GcsParseError::FacetAttributeNotNumeric {
                    attr: "index_angle",
                    ..
                })
            ),
            "facet index angle {bad}"
        );
        let vertex = format!(r#"x="0.1" y="{bad}" z="0.3""#);
        assert!(
            matches!(
                parse_gcs(&file_with(TIER, FACET, &vertex)),
                Err(GcsParseError::VertexAttributeNotNumeric { attr: "y", .. })
            ),
            "vertex y {bad}"
        );
    }
}

/// A finite but huge number could overflow the first product it meets (an `n·v` sum), so
/// every numeric attribute is bounded: `MAX_MAGNITUDE` (1e6, in `limits.rs`) rejects `2e6`
/// like `nan`. A stored `index_angle` is the exception in kind only: `GcsFacet::index`
/// reduces it mod 360 first, so `index_angle * 96` would not overflow (see the next test),
/// but the bound still applies at parse.
#[test]
fn huge_finite_numbers_are_rejected_with_a_typed_error() {
    for huge in ["1e307", "-1e307", "2e6"] {
        let tier = format!(r#"angle="30" depth="{huge}""#);
        assert!(
            matches!(
                parse_gcs(&file_with(&tier, FACET, VERTEX)),
                Err(GcsParseError::TierAttributeNotNumeric { attr: "depth", .. })
            ),
            "tier depth {huge}"
        );
        // A flat facet reads its stored index angle; the bound rejects it here.
        let facet = format!(r#"nx="0" ny="0" nz="1" index_angle="{huge}""#);
        assert!(
            matches!(
                parse_gcs(&file_with(TIER, &facet, VERTEX)),
                Err(GcsParseError::FacetAttributeNotNumeric {
                    attr: "index_angle",
                    ..
                })
            ),
            "facet index angle {huge}"
        );
        let vertex = format!(r#"x="{huge}" y="0.2" z="0.3""#);
        assert!(
            matches!(
                parse_gcs(&file_with(TIER, FACET, &vertex)),
                Err(GcsParseError::VertexAttributeNotNumeric { attr: "x", .. })
            ),
            "vertex x {huge}"
        );
    }
    // A tier without `depth` derives it from `n·v`: with unbounded vertices that sum
    // overflowed to infinity.
    let tier = r#"angle="30""#;
    let vertex = r#"x="1e300" y="1e300" z="1e300""#;
    assert!(parse_gcs(&file_with(tier, FACET, vertex)).is_err());
    // The limit itself is accepted.
    let tier = r#"angle="30" depth="1e6""#;
    parse_gcs(&file_with(tier, FACET, VERTEX)).expect("a magnitude of 1e6 is within bounds");
}

/// A hand-built facet with a huge stored `index_angle` still reads a finite tooth.
#[test]
fn a_huge_stored_index_angle_reduces_before_it_is_scaled() {
    let facet = GcsFacet {
        normal: [0.0, 0.0, 1.0],
        index_angle_deg: 1e307,
        ..GcsFacet::default()
    };
    let tooth = facet.index(96);
    assert!(tooth.is_finite(), "{tooth}");
    assert!((0.0..=96.0).contains(&tooth), "{tooth}");
}

/// A hand-built design with non-finite numbers converts to a schedule that writes and
/// parses back, with one warning per substituted field.
#[test]
fn a_design_with_non_finite_numbers_converts_to_a_writable_schedule() {
    let design = GcsDesign {
        index: GcsIndex {
            gear: 96,
            symmetry: 1,
            ..GcsIndex::default()
        },
        tiers: vec![GcsTier {
            angle_deg: 30.0,
            depth: f64::NAN,
            name: "C1".to_string(),
            visible: true,
            facets: vec![GcsFacet {
                normal: [f64::NAN, f64::NAN, f64::NAN],
                index_angle_deg: f64::NAN,
                ..GcsFacet::default()
            }],
            ..GcsTier::default()
        }],
        render: Some(GcsRender {
            refractive_index: 1.5,
            ..GcsRender::default()
        }),
        ..GcsDesign::default()
    };
    let schedule = gcs_to_asc_schedule(&design);
    assert_eq!(schedule.tiers[0].mast, 0.0);
    assert!(schedule.tiers[0].indices.iter().all(|i| i.is_finite()));
    for field in ["mast", "index"] {
        assert!(
            schedule.warnings.iter().any(|w| w.contains(field)),
            "{field}: {:?}",
            schedule.warnings
        );
    }
    let reparsed = reparse(&schedule);
    assert_eq!(reparsed.tiers.len(), 1);
}

/// A tier angle outside `0..=180` is an error; `f32` residue just past either end is
/// read as that end.
#[test]
fn a_tier_angle_outside_zero_to_one_eighty_is_rejected() {
    // 180.0015 and -0.0015 lie beyond `ANGLE_TOLERANCE` (1e-3, `parse.rs`).
    for bad in ["181", "-1", "360", "-90", "180.0015", "-0.0015"] {
        let tier = format!(r#"angle="{bad}" depth="0.5""#);
        assert!(
            matches!(
                parse_gcs(&file_with(&tier, FACET, VERTEX)),
                Err(GcsParseError::TierAngleOutOfRange { tier_index: 0, .. })
            ),
            "tier angle {bad}"
        );
    }
    for (text, expected) in [
        ("180", 180.0),
        ("0", 0.0),
        ("180.00000000000003", 180.0),
        ("-0.00000000000001", 0.0),
        ("180.0005", 180.0),
        ("-0.0005", 0.0),
    ] {
        let tier = format!(r#"angle="{text}" depth="0.5""#);
        let design = parse_gcs(&file_with(&tier, FACET, VERTEX)).expect("an end of the range");
        assert_eq!(design.tiers[0].angle_deg, expected, "tier angle {text}");
    }
    let culet = parse_gcs(&file_with(
        r#"angle="180.00000000000003" depth="0.5""#,
        FACET,
        VERTEX,
    ))
    .expect("residue past 180");
    assert!(culet.tiers[0].to_signed_asc_angle().is_sign_negative());
}

/// A symmetry order `.asc` would reject (zero, or above the shared bound) is replaced
/// with a warning, so the text parses and no consumer walks billions of orbit steps.
#[test]
fn a_hostile_symmetry_order_is_defaulted_with_a_warning() {
    let tier =
        r#"<tier angle="40" depth="0.9" name="C1"><facet nx="0" ny="-0.64" nz="0.77"/></tier>"#;
    let bound = AscParseError::MAX_GEAR_TEETH;
    for (symmetry, expected) in [
        (0, 1),
        (bound + 1, 1),
        (4_000_000_000, 1),
        (bound, bound),
        (8, 8),
    ] {
        let content = format!(
            r#"<GemCutStudio version="1000"><index gear="96" symmetry="{symmetry}"/>{tier}</GemCutStudio>"#
        );
        let schedule = gcs_to_asc_schedule(&parse_gcs(&content).expect("the file parses"));
        assert_eq!(schedule.symmetry_order, expected, "symmetry {symmetry}");
        let warned = schedule
            .warnings
            .iter()
            .any(|w| w.contains("symmetry order"));
        assert_eq!(warned, symmetry != expected, "symmetry {symmetry}");
        assert_eq!(reparse(&schedule).symmetry_order, expected);
    }
}

/// An unclosed `<facet>`, `<tier>` or `<render>` is an error, not a block that swallows
/// the elements after it.
#[test]
fn mis_nested_markup_is_an_error() {
    let unclosed_facet = format!(
        r#"<GemCutStudio version="1000"><index gear="96"/>
        <tier {TIER}><facet {FACET}><vertex {VERTEX}/></tier>
        <tier {TIER}><facet {FACET}/></tier></GemCutStudio>"#
    );
    assert_eq!(
        parse_gcs(&unclosed_facet).map(|_| ()),
        Err(GcsParseError::UnterminatedElement {
            name: "facet",
            line: 2
        })
    );
    let unclosed_tier = format!(
        r#"<GemCutStudio version="1000"><index gear="96"/>
        <tier {TIER}><facet {FACET}/>
        <tier {TIER}><facet {FACET}/></tier></GemCutStudio>"#
    );
    assert_eq!(
        parse_gcs(&unclosed_tier).map(|_| ()),
        Err(GcsParseError::UnterminatedElement {
            name: "tier",
            line: 2
        })
    );
    let unclosed_render = r#"<GemCutStudio version="1000"><index gear="96"/>
        <render refractive_index="1.5"><color r="1"/></GemCutStudio>"#;
    assert_eq!(
        parse_gcs(unclosed_render).map(|_| ()),
        Err(GcsParseError::UnterminatedElement {
            name: "render",
            line: 2
        })
    );
}

/// The tag of an unknown wrapper is skipped with one warning; the tier inside it is still
/// read.
#[test]
fn the_content_of_an_unknown_wrapper_is_read_in_its_place() {
    let wrapped = format!(
        r#"<GemCutStudio version="1000"><index gear="96"/>
        <wrapper><tier {TIER}><facet {FACET}/></tier></wrapper></GemCutStudio>"#
    );
    let design = parse_gcs(&wrapped).expect("an unknown wrapper is tolerated");
    assert_eq!(design.tiers.len(), 1);
    assert_eq!(design.tiers[0].facets.len(), 1);
    assert_eq!(design.warnings.len(), 1, "{:?}", design.warnings);
    assert!(
        design.warnings[0].contains("unknown element <wrapper>"),
        "{:?}",
        design.warnings
    );
}

/// An attribute without a quoted value is malformed and does not take the next
/// attribute's value.
#[test]
fn an_attribute_without_a_quoted_value_is_malformed() {
    for (tier, bad_key) in [
        (r#"angle=30 depth="0.5""#, "angle"),
        (r#"angle depth="0.5""#, "angle"),
        (r#"angle="30" depth"#, "depth"),
    ] {
        let result = parse_gcs(&file_with(tier, FACET, VERTEX));
        // The tier sits on line 2 of `file_with`.
        assert!(
            matches!(
                result,
                Err(GcsParseError::MalformedAttribute { line: 2, ref key }) if key == bad_key
            ),
            "{tier}: {:?}",
            result.map(|_| ())
        );
    }
}

/// `visible` and `guide` read in any letter case, `0` and `1` included.
#[test]
fn visible_and_guide_flags_ignore_letter_case() {
    for (value, visible, guide) in [
        ("False", false, false),
        ("FALSE", false, false),
        ("0", false, false),
        ("True", true, true),
        ("1", true, true),
        ("true", true, true),
    ] {
        let tier = format!(r#"angle="30" depth="0.5" visible="{value}" guide="{value}""#);
        let design = parse_gcs(&file_with(&tier, FACET, VERTEX)).expect("parses");
        assert_eq!(design.tiers[0].visible, visible, "visible {value}");
        assert_eq!(design.tiers[0].guide, guide, "guide {value}");
    }
}

/// A `visible` or `guide` value that is neither true nor false reads as the
/// default and says so; the accepted spellings and an absent attribute stay silent.
#[test]
fn a_flag_that_is_neither_true_nor_false_warns_and_takes_the_default() {
    let read = |attrs: &str| {
        let tier = format!(r#"angle="30" depth="0.5" {attrs}"#);
        parse_gcs(&file_with(&tier, FACET, VERTEX)).expect("parses")
    };
    let design = read(r#"visible="maybe""#);
    assert!(design.tiers[0].visible);
    assert_eq!(design.warnings.len(), 1, "{:?}", design.warnings);
    for needle in ["visible", "maybe", "line 2"] {
        assert!(design.warnings[0].contains(needle), "{needle}");
    }
    let design = read(r#"guide="yes""#);
    assert!(!design.tiers[0].guide);
    assert_eq!(design.warnings.len(), 1, "{:?}", design.warnings);
    assert!(design.warnings[0].contains("guide") && design.warnings[0].contains("yes"));
    let design = read(r#"visible="""#);
    assert!(design.tiers[0].visible);
    assert_eq!(design.warnings.len(), 1, "{:?}", design.warnings);
    let design = read(r#"visible="maybe" guide="yes""#);
    assert_eq!(design.warnings.len(), 2, "{:?}", design.warnings);
    for attrs in [
        "",
        r#"visible="true" guide="TRUE""#,
        r#"visible=" 1 " guide="1""#,
        r#"visible="false" guide="0""#,
    ] {
        let design = read(attrs);
        assert!(design.warnings.is_empty(), "{attrs}: {:?}", design.warnings);
    }
}

#[test]
fn non_finite_index_and_render_attributes_are_rejected() {
    let index = r#"<GemCutStudio version="1000"><index gear="nan"/></GemCutStudio>"#;
    assert!(matches!(
        parse_gcs(index),
        Err(GcsParseError::IndexAttributeNotNumeric { attr: "gear", .. })
    ));
    for key in ["refractive_index", "dispersion", "clarity", "density"] {
        let render = format!(
            r#"<GemCutStudio version="1000"><index gear="96"/>
        <render {key}="inf"/></GemCutStudio>"#
        );
        assert!(
            matches!(
                parse_gcs(&render),
                Err(GcsParseError::RenderAttributeNotNumeric { attr, .. }) if attr == key
            ),
            "render {key}"
        );
    }
    for key in ["r", "g", "b"] {
        let render = format!(
            r#"<GemCutStudio version="1000"><index gear="96"/>
        <render refractive_index="1.5"><color {key}="nan"/></render></GemCutStudio>"#
        );
        assert!(
            matches!(
                parse_gcs(&render),
                Err(GcsParseError::ColorAttributeNotNumeric { attr, .. }) if attr == key
            ),
            "color {key}"
        );
    }
}

/// A second `<index>`, `<render>`, `<info>` or `<color>` replaces the first: the last
/// wins, and each override is warned about once.
#[test]
fn duplicate_elements_override_with_a_warning() {
    let two_colors = r#"<GemCutStudio version="1000"><index gear="96"/>
        <render refractive_index="1.5"><color r="0.1" g="0.1" b="0.1"/><color r="0.9" g="0.8" b="0.7"/></render></GemCutStudio>"#;
    let design = parse_gcs(two_colors).expect("two colors parse");
    let color = design.render.expect("the render").color;
    assert_eq!((color.r, color.g, color.b), (0.9, 0.8, 0.7));
    assert_eq!(design.warnings.len(), 1, "{:?}", design.warnings);
    assert!(design.warnings[0].contains("duplicate <color>"));

    let two_indexes =
        r#"<GemCutStudio version="1000"><index gear="64"/><index gear="96"/></GemCutStudio>"#;
    let design = parse_gcs(two_indexes).expect("two indexes parse");
    assert_eq!(design.index.gear, 96);
    assert_eq!(design.warnings.len(), 1, "{:?}", design.warnings);
    assert!(design.warnings[0].contains("duplicate <index>"));

    let two_renders = r#"<GemCutStudio version="1000"><index gear="96"/>
        <render refractive_index="1.5"/><render refractive_index="1.7"/></GemCutStudio>"#;
    let design = parse_gcs(two_renders).expect("two renders parse");
    assert_eq!(design.render.expect("the render").refractive_index, 1.7);
    assert_eq!(design.warnings.len(), 1, "{:?}", design.warnings);

    let two_infos = r#"<GemCutStudio version="1000"><index gear="96"/>
        <info title="first"/><info title="second"/></GemCutStudio>"#;
    let design = parse_gcs(two_infos).expect("two infos parse");
    assert_eq!(
        design.info.expect("the info").title.as_deref(),
        Some("second")
    );
    assert_eq!(design.warnings.len(), 1, "{:?}", design.warnings);
}

/// Tags after the closing `</GemCutStudio>` are not read; one warning says so.
#[test]
fn tags_after_the_root_close_are_ignored_with_a_warning() {
    let content = format!(
        r#"{}<tier angle="1" depth="1"/>"#,
        file_with(TIER, FACET, VERTEX)
    );
    let design = parse_gcs(&content).expect("trailing tags are tolerated");
    assert_eq!(design.tiers.len(), 1, "the trailing tier must not be read");
    assert_eq!(design.warnings.len(), 1, "{:?}", design.warnings);
    assert!(design.warnings[0].contains("1 tag(s) after </GemCutStudio> ignored"));
}

/// A fractional `<index>` integer is read as the nearest whole number, with a warning
/// (it is never rejected: existing files keep opening).
#[test]
fn a_fractional_index_integer_is_rounded_with_a_warning() {
    let content = r#"<GemCutStudio version="1000"><index gear="64.5"/></GemCutStudio>"#;
    let design = parse_gcs(content).expect("a fractional gear still parses");
    assert_eq!(design.index.gear, 65);
    assert_eq!(design.warnings.len(), 1, "{:?}", design.warnings);
    assert!(design.warnings[0].contains("not a whole number"));

    let whole = r#"<GemCutStudio version="1000"><index gear="64.0"/></GemCutStudio>"#;
    assert_eq!(
        parse_gcs(whole).expect("parses").warnings,
        Vec::<String>::new()
    );
}

/// A lone carriage return (a classic Mac line ending, which the decoder leaves alone)
/// counts as a line break in the line numbers.
#[test]
fn a_lone_carriage_return_counts_as_a_line_break() {
    let content = "<GemCutStudio version=\"1000\">\r<index gear=\"96\"/>\r<tier angle=\"30\"";
    assert_eq!(
        parse_gcs(content).map(|_| ()),
        Err(GcsParseError::UnterminatedTag { line: 3 })
    );
    // A CRLF pair is one break.
    let crlf = "<GemCutStudio version=\"1000\">\r\n<index gear=\"96\"/>\r\n<tier angle=\"30\"";
    assert_eq!(
        parse_gcs(crlf).map(|_| ()),
        Err(GcsParseError::UnterminatedTag { line: 3 })
    );
}

/// Attributes need not be separated by whitespace; tolerated on purpose.
#[test]
fn attributes_without_separating_whitespace_read_as_two() {
    let design = parse_gcs(&file_with(r#"angle="30"depth="0.5""#, FACET, VERTEX))
        .expect("glued attributes are tolerated");
    assert_eq!(design.tiers[0].angle_deg, 30.0);
    assert_eq!(design.tiers[0].depth, 0.5);
}

/// A negative `depth` is stored as its magnitude in the `.asc` schedule, with a warning.
#[test]
fn a_negative_depth_converts_to_a_positive_mast_with_a_warning() {
    let design = parse_gcs(&file_with(r#"angle="30" depth="-0.5""#, FACET, VERTEX))
        .expect("a negative depth parses");
    assert_eq!(design.tiers[0].depth, -0.5);
    let schedule = gcs_to_asc_schedule(&design);
    assert_eq!(schedule.tiers[0].mast, 0.5);
    let warned = schedule
        .warnings
        .iter()
        .filter(|w| w.contains("negative depth"))
        .count();
    assert_eq!(warned, 1, "{:?}", schedule.warnings);
}

/// A `.gcs` title, footer and tier instructions holding CR or LF convert to one-line
/// `.asc` fields, so the schedule writes and parses back.
#[test]
fn line_breaks_in_gcs_strings_do_not_break_the_converted_text() {
    let mut design = parse_gcs(&file_with(TIER, FACET, VERTEX)).expect("parses");
    design.tiers[0].instructions = "meet\r\r\nP1\nP2".to_string();
    design.info = Some(crate::gcs::GcsInfo {
        title: Some("Title\r\r\n".to_string()),
        footer1: Some("note\none\rtwo".to_string()),
        ..crate::gcs::GcsInfo::default()
    });
    let schedule = gcs_to_asc_schedule(&design);
    assert_eq!(schedule.headers, ["Title"]);
    assert_eq!(schedule.footnotes, ["note one two"]);
    assert_eq!(schedule.tiers[0].notes, "meet P1 P2");
    assert_eq!(reparse(&schedule).tiers.len(), 1);
}

/// A `.gcs` design with no tiers converts to a schedule with no tiers, and says so.
#[test]
fn a_gcs_design_without_tiers_warns_that_it_cannot_be_read_back() {
    let mut design = parse_gcs(&file_with(TIER, FACET, VERTEX)).expect("parses");
    design.tiers.clear();
    let schedule = gcs_to_asc_schedule(&design);
    assert_eq!(schedule.tiers.len(), 0);
    assert!(schedule.warnings.iter().any(|w| w.contains("no tiers")));
}

/// `shape`, `size_min` and `size_max` have no `.asc` home: one warning names those present.
#[test]
fn info_attributes_without_an_asc_home_are_named_in_one_warning() {
    let content = r#"<GemCutStudio version="1000"><index gear="96"/>
        <tier angle="40" depth="0.9" name="C1"><facet nx="0" ny="-0.64" nz="0.77"/></tier>
        <render refractive_index="1.5"/>
        <info shape="Octagon" size_min="5" ri_min="1.7"/></GemCutStudio>"#;
    let schedule = gcs_to_asc_schedule(&parse_gcs(content).expect("parses"));
    let notes: Vec<&String> = schedule
        .warnings
        .iter()
        .filter(|w| w.contains("not carried into .asc"))
        .collect();
    assert_eq!(notes.len(), 1, "{:?}", schedule.warnings);
    assert!(notes[0].contains("shape, size_min"), "{}", notes[0]);
    assert!(!notes[0].contains("size_max"), "{}", notes[0]);
}

/// The search for the `;` ending an entity is bounded, so a run of ampersands decodes
/// in linear time.
#[test]
fn a_hundred_thousand_ampersands_decode_in_linear_time() {
    let amps = "&".repeat(100_000);
    for tail in ["", ";"] {
        let content = format!(
            r#"<GemCutStudio version="1000"><index gear="96"/><info title="{amps}{tail}"/></GemCutStudio>"#
        );
        let start = Instant::now();
        let design = parse_gcs(&content).expect("an ampersand flood still parses");
        let elapsed = start.elapsed();
        // Linear time is a millisecond or two; a quadratic scan of 100 000 ampersands would
        // take minutes, so a generous bound still separates the two on a loaded machine.
        assert!(elapsed < Duration::from_secs(5), "took {elapsed:?}");
        let title = design.info.and_then(|info| info.title).expect("the title");
        assert_eq!(title, format!("{amps}{tail}"));
    }
}

/// Entities still decode up to the longest real one (`&#x10FFFF;`), and a `;` beyond
/// the search window leaves the `&` verbatim.
#[test]
fn entities_decode_within_the_search_window_only() {
    let far = format!("&{};", "x".repeat(40));
    let content = format!(
        r#"<GemCutStudio version="1000"><index gear="96"/>
        <info title="&#x10FFFF;&amp;{far}"/></GemCutStudio>"#
    );
    let design = parse_gcs(&content).expect("must parse");
    let title = design.info.and_then(|info| info.title).expect("the title");
    assert_eq!(title, format!("\u{10FFFF}&{far}"));
}

#[test]
fn converted_fixtures_reparse_as_asc() {
    let octabar = gcs_octabar_x_excerpt();
    let mut fixtures = vec![("spec example", GCS_SPEC_EXAMPLE)];
    if let Some(text) = &octabar {
        fixtures.insert(0, ("octabar excerpt", text.as_str()));
    }
    for (name, text) in fixtures {
        let schedule = gcs_to_asc_schedule(&parse_gcs(text).expect(name));
        let reparsed = reparse(&schedule);
        assert_eq!(reparsed.tiers.len(), schedule.tiers.len(), "{name}");
        assert_eq!(reparsed.gear_teeth, schedule.gear_teeth, "{name}");
        assert_eq!(reparsed.symmetry_order, schedule.symmetry_order, "{name}");
        assert_eq!(
            reparsed.refractive_index, schedule.refractive_index,
            "{name}"
        );
    }
}

/// A file with no `<render>`, a zero symmetry order, or a gear `.asc` cannot hold
/// converts with defaults and warnings, and its text still parses.
#[test]
fn a_missing_refractive_index_and_a_hostile_index_element_are_defaulted() {
    let tier =
        r#"<tier angle="40" depth="0.9" name="C1"><facet nx="0" ny="-0.64" nz="0.77"/></tier>"#;
    for (index, gear) in [
        (r#"<index gear="96" symmetry="0"/>"#, 96),
        (r#"<index gear="0"/>"#, 96),
        (r#"<index gear="721"/>"#, 96),
        (r#"<index gear="4000000000"/>"#, 96),
        (r#"<index gear="720"/>"#, 720),
    ] {
        let content = format!(r#"<GemCutStudio version="1000">{index}{tier}</GemCutStudio>"#);
        let schedule = gcs_to_asc_schedule(&parse_gcs(&content).expect("the file parses"));
        assert_eq!(schedule.gear_teeth, gear, "{index}");
        assert_eq!(schedule.refractive_index, 1.54, "{index}");
        assert!(schedule.symmetry_order >= 1, "{index}");
        assert!(
            schedule
                .warnings
                .iter()
                .any(|w| w.contains("refractive index")),
            "{index}: {:?}",
            schedule.warnings
        );
        let reparsed = reparse(&schedule);
        assert_eq!(reparsed.gear_teeth, gear, "{index}");
        assert_eq!(reparsed.tiers.len(), 1, "{index}");
    }
}

#[test]
fn a_refractive_index_not_above_one_is_defaulted_with_one_warning() {
    let tier =
        r#"<tier angle="40" depth="0.9" name="C1"><facet nx="0" ny="-0.64" nz="0.77"/></tier>"#;
    for render in [
        "",
        r#"<render refractive_index="0"/>"#,
        r#"<render refractive_index="0.5"/>"#,
        r#"<render refractive_index="1"/>"#,
    ] {
        let content = format!(
            r#"<GemCutStudio version="1000"><index gear="96"/>{tier}{render}</GemCutStudio>"#
        );
        let schedule = gcs_to_asc_schedule(&parse_gcs(&content).expect("the file parses"));
        assert_eq!(schedule.refractive_index, 1.54, "{render}");
        assert_eq!(
            schedule.warnings.len(),
            1,
            "{render}: {:?}",
            schedule.warnings
        );
        assert_eq!(reparse(&schedule).refractive_index, 1.54, "{render}");
    }
}

/// A `<facet>` missing a required attribute is an error, not defaulted to `0.0`, as the
/// `# Errors` section of [`parse_gcs`] states.
#[test]
fn rejects_a_facet_missing_a_required_attribute() {
    let content = r#"<GemCutStudio version="1000">
    <index gear="64" base="0" symmetry="4" mirror="0"/>
    <tier angle="90" depth="1.0" name="T" instructions="" visible="true" guide="false">
        <facet ny="0" nz="-1" index_angle="0">
            <vertex x="0" y="0" z="0"/>
        </facet>
    </tier>
</GemCutStudio>"#;
    let err = parse_gcs(content).expect_err("a facet missing 'nx' must be rejected");
    assert!(
        matches!(err, GcsParseError::FacetAttributeMissing { attr: "nx", .. }),
        "{err:?}"
    );
}

/// A `<vertex>` element missing a required attribute must likewise be rejected.
#[test]
fn rejects_a_vertex_missing_a_required_attribute() {
    let content = r#"<GemCutStudio version="1000">
    <index gear="64" base="0" symmetry="4" mirror="0"/>
    <tier angle="90" depth="1.0" name="T" instructions="" visible="true" guide="false">
        <facet nx="0" ny="0" nz="-1" index_angle="0">
            <vertex y="0" z="0"/>
        </facet>
    </tier>
</GemCutStudio>"#;
    let err = parse_gcs(content).expect_err("a vertex missing 'x' must be rejected");
    assert!(
        matches!(err, GcsParseError::VertexAttributeMissing { attr: "x", .. }),
        "{err:?}"
    );
}
