//! Tests of the caption bar's two lines.

use super::series_captions::{Cue, changes_the_stone, cue, first_crown};
use pleochroma_cut_core::{FreshDesignSpec, MaterialSelection, PreformSpec};
use pleochroma_editor::guide::{GuideStep, Perform, TierEntry};

fn tier_step(title: &str, entry: TierEntry) -> GuideStep {
    GuideStep::new(title, "").perform(Perform::Tier(entry))
}

#[test]
fn a_tier_is_captioned_by_its_name_its_angle_and_its_depth() {
    let step = tier_step(
        "Add P1 P1_Five_broad_mains (pavilion main)",
        TierEntry::add("44.6", 2, "0.7321", "P1_Five_broad_mains", "8 x5"),
    );
    assert_eq!(
        cue(&step),
        Cue {
            title: "P1 Five broad mains".to_owned(),
            detail: "44.6\u{b0} \u{b7} depth 0.7321".to_owned(),
            crown: false,
            tiers: true,
        }
    );
    assert!(changes_the_stone(&step));
}

#[test]
fn the_facets_a_tier_meets_are_shown_by_their_codes() {
    let step = tier_step(
        "Add C3 C3_Ten_stars (star)",
        TierEntry::add(
            "29.9",
            1,
            "G1_Five_long_sides, G2_Five_clipping_flats, C1_Five_broad_bezels",
            "C3_Ten_stars",
            "4 x5",
        ),
    );
    let made = cue(&step);
    assert_eq!(made.title, "C3 Ten stars");
    assert_eq!(made.detail, "29.9\u{b0} \u{b7} meets G1, G2, C1");
    assert!(made.crown, "a crown tier starts the second part");
    // Names that are not told apart by their first word stay as they are.
    let same = tier_step(
        "Add C2 Crown (crown main)",
        TierEntry::add("34", 1, "Main_A, Main_B", "Crown", "0"),
    );
    assert_eq!(cue(&same).detail, "34\u{b0} \u{b7} meets Main_A, Main_B");
}

#[test]
fn a_name_of_one_word_gets_the_tiers_role_beside_it() {
    let step = tier_step(
        "Add P1 (pavilion main)",
        TierEntry::add("41", 0, "", "P1", "0:12:96"),
    );
    let made = cue(&step);
    assert_eq!(made.title, "P1 \u{b7} pavilion main");
    assert_eq!(made.detail, "41\u{b0}");
    assert!(!made.crown);
    let table = tier_step("Add T (table)", TierEntry::add("0", 1, "C1, C2", "T", ""));
    assert_eq!(cue(&table).title, "T \u{b7} table");
    assert!(cue(&table).crown);
    // The culet is cut with the pavilion.
    let culet = tier_step(
        "Add Culet (culet)",
        TierEntry::add("0", 2, "0.5", "Culet", ""),
    );
    assert!(!cue(&culet).crown);
}

#[test]
fn the_new_design_step_says_the_gear_and_the_symmetry() {
    let spec = FreshDesignSpec {
        gear_teeth: 80,
        symmetry_order: 5,
        mirror: true,
        material: MaterialSelection::default(),
        preform: PreformSpec::cylinder(80, 1.5, 1.0, 1.5),
    };
    let step = GuideStep::new("Start a new design", "").perform(Perform::NewDesign {
        template_index: 0,
        spec: Box::new(spec),
    });
    assert_eq!(
        cue(&step),
        Cue {
            title: "Start a new design".to_owned(),
            detail: "80 gear \u{b7} 5-fold mirror".to_owned(),
            crown: false,
            tiers: false,
        }
    );
    assert!(changes_the_stone(&step));
}

#[test]
fn a_step_without_a_form_is_captioned_by_its_title_and_long_lines_are_cut() {
    let solve = GuideStep::new("Solve and check", "").perform(Perform::solve());
    assert_eq!(cue(&solve).title, "Solve and check");
    assert_eq!(cue(&solve).detail, "");
    assert!(!changes_the_stone(&solve));
    let long = tier_step(
        "Add P9 x (pavilion)",
        TierEntry::add(
            "40",
            1,
            "Alpha one, Beta two, Gamma three, Delta four, Epsilon five, Zeta six",
            "A very long name for one tier of a design",
            "0",
        ),
    );
    let made = cue(&long);
    // The cut falls on a space, and that space goes before the ellipsis is put on.
    assert_eq!(made.title, "A very long name for one tier of\u{2026}");
    assert!(made.title.chars().count() <= 34);
    assert!(made.detail.chars().count() <= 46);
    assert!(made.detail.ends_with('\u{2026}'), "{}", made.detail);
}

#[test]
fn a_video_in_parts_is_cut_where_the_crown_begins() {
    let cue_of = |crown: bool| Cue {
        title: "x".to_owned(),
        detail: String::new(),
        crown,
        tiers: true,
    };
    let lesson = [cue_of(false), cue_of(false), cue_of(true), cue_of(true)];
    assert_eq!(first_crown(&lesson), Some(2));
    // A lesson that starts on the crown, or has none, is one part.
    assert_eq!(first_crown(&[cue_of(true), cue_of(false)]), None);
    assert_eq!(first_crown(&[cue_of(false)]), None);
    assert_eq!(first_crown(&[]), None);
}
