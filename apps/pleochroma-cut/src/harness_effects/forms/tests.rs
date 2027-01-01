//! Unit tests of [`super`].

use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design, History, PreformSpec, ScheduleMeta};
use pleochroma_editor::{
    guide::{GuideCatalog, Perform, TierEntry},
    loading::{ConcaveTierFormFields, concave_tier_form_fields},
    session::EditorSession,
    view_model::row_format::{TierForm, tier_form_fields},
};

use super::{
    Aim, ConcaveStep, DIAMETER_FIELD, LastTouch, TABLE_ROW_HEIGHT, TypedAngle, aim_step,
    blank_tier_form, concave_steps, entry_left, form_moved, girdle_preset_form, last_touch,
    list_place, omitted_field_changed, reads_already, setting_mismatch, supplied_tier_mismatch,
    wheel_to_row,
};

#[test]
fn an_entry_is_found_as_the_list_spells_it() {
    let list = [
        "(none)",
        "Precious Opal (Black)",
        "Precious Opal (White)",
        "Quartz",
        "quartz",
    ];
    for (name, place) in [
        ("Quartz", Some(3)),
        (" quartz ", Some(3)),
        ("Precious Opal (White)", Some(2)),
        ("Precious Opal", None),
        ("", None),
    ] {
        assert_eq!(list_place(list, name), place, "{name:?}");
    }
    assert_eq!(list_place([], "Quartz"), None);
}

/// A form as the inspector shows it.
fn form(angle: &str, kind: i32, text: &str, name: &str, indices: &str) -> TierForm {
    TierForm {
        index: 0,
        angle: angle.to_owned(),
        constraint_kind: kind,
        constraint_text: text.to_owned(),
        name: name.to_owned(),
        indices: indices.to_owned(),
    }
}

/// The entries of one look at a form: role and label with the top edge.
fn look(rows: &[(&str, f32)]) -> Vec<(String, f32)> {
    rows.iter()
        .map(|&(name, top)| (name.to_owned(), top))
        .collect()
}

#[test]
fn a_form_at_its_end_does_not_move() {
    const ANGLE: &str = "TextInput Angle in Degrees";
    const ADD: &str = "Button Add This Tier";
    let both = [(ANGLE, 210.0), (ADD, 480.0)];
    for (before, after, moved) in [
        (&both[..], &both[..], false),
        (&both[..], &[(ANGLE, 132.0), (ADD, 402.0)][..], true),
        (&both[..], &[(ADD, 402.0)][..], true),
        (&both[..1], &[("Button Other", 210.0)][..], true),
        (
            &[("Text mm", 100.0), ("Text mm", 160.0), (ADD, 480.0)][..],
            &[("Text mm", 40.0), ("Text mm", 100.0), (ADD, 480.0)][..],
            false,
        ),
        (&both[..1], &[(ANGLE, 209.7)][..], false),
        (&both[..1], &[(ANGLE, 209.4)][..], true),
        (&[][..], &[][..], true),
    ] {
        assert_eq!(
            form_moved(&look(before), &look(after)),
            moved,
            "{before:?} {after:?}"
        );
    }
}

#[test]
fn a_field_that_reads_the_value_is_not_typed() {
    for (shown, wanted, same) in [
        ("0.0", "0", true),
        ("0.0", "-0", false),
        ("-0", "-0", true),
        ("41", "41.0", true),
        ("41", "-41", false),
        (" G1 ", "G1", true),
        ("", "", true),
        ("", "0", false),
        ("7%", "7", false),
        ("34.8", "34.5+0.3", false),
        ("=Step1+2", "=Step1+2", true),
    ] {
        assert_eq!(reads_already(shown, wanted), same, "{shown:?} {wanted:?}");
    }

    let row = form("0", 2, "0.46", "Table", "");
    let table = TierEntry::of("Table").angle("0").meets(0, "");
    assert_eq!(
        entry_left(&table, &row),
        TierEntry::of("Table").meets(0, "")
    );
    assert_eq!(
        entry_left(&table, &form("0", 0, "", "Table", "")),
        TierEntry::of("Table")
    );

    let culet = TierEntry::add("-0", 2, "0.88", "Culet", "");
    assert_eq!(
        entry_left(&culet, &blank_tier_form()),
        TierEntry {
            edit: None,
            angle: Some("-0".to_owned()),
            meets: Some((2, "0.88".to_owned())),
            name: Some("Culet".to_owned()),
            indices: None,
        }
    );

    let meets = TierEntry::of("X").meets(1, "Lower Girdle, star");
    for (shown, kept) in [
        ("lower girdle,Star", false),
        ("Lower Girdle", true),
        ("Star, Lower Girdle", true),
    ] {
        let left = entry_left(&meets, &form("0", 1, shown, "X", ""));
        assert_eq!(left.meets.is_some(), kept, "{shown:?}");
        assert_eq!(left.edit.as_deref(), Some("X"));
    }
    for (kind, wanted, shown_kind, shown, kept) in [
        (4, "7", 4, "7%", true),
        (4, "0.30", 4, "0.3", false),
        (5, "0.3", 4, "0.3", true),
    ] {
        let entry = TierEntry::of("X").meets(kind, wanted);
        let left = entry_left(&entry, &form("0", shown_kind, shown, "X", ""));
        assert_eq!(left.meets.is_some(), kept, "{kind} {wanted:?} {shown:?}");
    }

    let shown = form("0", 0, "", "P1", "0, 12, 24");
    let ring = TierEntry::of("X").indices("0:12:96");
    assert_eq!(entry_left(&ring, &shown).indices.as_deref(), Some("0:12:96"));
    let listed = TierEntry::of("X").indices("0, 12, 24");
    assert_eq!(entry_left(&listed, &shown).indices, None);
    assert_eq!(
        entry_left(&TierEntry::of("X").rename(" P1 "), &shown).name,
        None
    );
    assert_eq!(
        entry_left(&TierEntry::of("X").rename("P2"), &shown)
            .name
            .as_deref(),
        Some("P2")
    );
}

#[test]
fn the_girdle_preset_leaves_name_and_indices() {
    let catalog = GuideCatalog::new();
    for (id, indices) in [
        ("tiers-add-a-tier", "0, 12, 24, 36, 48, 60, 72, 84"),
        ("tiers-index-shorthands", "0:12:96"),
    ] {
        let guide = catalog.get(id).expect("the lesson");
        let Some(Perform::Tier(entry)) = &guide.steps[1].perform else {
            panic!("{id}: step 1 adds no tier");
        };
        assert_eq!(
            entry_left(entry, &girdle_preset_form()),
            TierEntry {
                edit: None,
                angle: None,
                meets: None,
                name: Some("G1".to_owned()),
                indices: Some(indices.to_owned()),
            },
            "{id}"
        );
    }
    assert_eq!(girdle_preset_form(), TierForm {
        index: -1,
        ..form("90", 2, "1", "", "")
    });
    assert_eq!(blank_tier_form(), TierForm {
        index: -1,
        ..form("0.0", 0, "", "", "")
    });
}

/// The form fields of the concave tier that the step `title` of the lesson `id` adds.
fn added(id: &str, title: &str) -> ConcaveTierFormFields {
    let catalog = GuideCatalog::new();
    let guide = catalog.get(id).expect("the lesson");
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .expect("the step");
    let Some(Perform::AddConcaveTier(tier)) = &step.perform else {
        panic!("{title} adds no concave tier");
    };
    concave_tier_form_fields(tier)
}

fn field(label: &'static str, text: &str) -> ConcaveStep {
    ConcaveStep::Field {
        label,
        text: text.to_owned(),
    }
}

#[test]
fn a_concave_tier_is_typed_in_the_lessons_order() {
    let lesson = "tiers-concave-cylinder-cone";
    let cone = added(lesson, "Add a cone");
    let head = [
        field("Facet Name", "Bevel"),
        field("Angle in Degrees", "-44"),
        field("Index Positions", "6, 30, 54, 78"),
    ];
    let tool = [
        ConcaveStep::Tool("CON".to_owned()),
        field("Tool Angle, Included Angle in Degrees", "60"),
        field(DIAMETER_FIELD, "0.3"),
    ];
    assert_eq!(concave_steps(&cone), [&head[..], &tool[..]].concat());

    let moved = ConcaveTierFormFields {
        tool_azimuth_deg: "15".to_owned(),
        x: "-0".to_owned(),
        y: "0.12".to_owned(),
        instructions: "slow".to_owned(),
        reciprocating: true,
        ..cone
    };
    let note = [field("Note, Cutting Instructions", "slow")];
    let tail = [
        field("Turn, Tool Azimuth in Degrees", "15"),
        field("Position Y, Tool Displacement", "0.12"),
        ConcaveStep::Reciprocating,
    ];
    assert_eq!(
        concave_steps(&moved),
        [&head[..], &note[..], &tool[..], &tail[..]].concat()
    );

    let cylinder = concave_steps(&added(lesson, "Add a cylinder groove"));
    assert!(cylinder.contains(&ConcaveStep::Tool("CYL".to_owned())));
    assert!(!cylinder.iter().any(|step| matches!(
        step,
        ConcaveStep::Field { label, .. } if *label == "Tool Angle, Included Angle in Degrees"
    )));
    assert_eq!(cylinder.last(), Some(&ConcaveStep::Reciprocating));
}

fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

#[test]
fn every_supplied_field_must_read_back() {
    let design = brilliant();
    let crown = || TierEntry::of("Crown Main");
    let name_star = r#"name typed "Star", row shows "Crown Main""#;
    let other_set = r#"indices typed "0:12:48", row shows "0, 12, 24, 36, 48, 60, 72, 84""#;
    let unread = r#"indices typed "abc" cannot be read: Index 'abc' is not a number."#;
    for (entry, expected) in [
        (crown(), None),
        (crown().rename(" Crown Main "), None),
        (crown().rename(""), None),
        (crown().rename("Star"), Some(name_star)),
        (crown().indices("0:12:96"), None),
        (crown().indices("12 x8"), None),
        (crown().indices(""), None),
        (crown().indices("0:12:48"), Some(other_set)),
        (crown().indices("abc"), Some(unread)),
        (crown().meets(2, "0.5+0.09"), None),
        (crown().meets(2, "0.590"), None),
        (
            crown().meets(2, "0.36"),
            Some(r#"Meets value typed "0.36", row shows "0.59""#),
        ),
        (
            crown().meets(2, "abc"),
            Some(r#"Meets value typed "abc", row shows "0.59""#),
        ),
        (crown().meets(0, ""), Some("Meets kind typed 0, row shows 2")),
        (crown().rename("Star").indices("abc"), Some(name_star)),
    ] {
        let found = supplied_tier_mismatch(&entry, &design, 2);
        assert_eq!(found.as_deref(), expected, "{entry:?}");
    }

    let mut named = brilliant();
    named.tiers[2].constraint = MeetConstraint::MeetNamed(vec!["Star".into(), "Table".into()]);
    assert_eq!(
        supplied_tier_mismatch(&crown().meets(1, "star, Table"), &named, 2),
        None
    );
    assert_eq!(
        supplied_tier_mismatch(&crown().meets(1, "Star"), &named, 2).as_deref(),
        Some(r#"Meets value typed "Star", row shows "Star, Table""#)
    );

    let mut existing = brilliant();
    existing.tiers[2].constraint = MeetConstraint::MeetExisting;
    assert_eq!(
        supplied_tier_mismatch(&crown().meets(0, ""), &existing, 2),
        None
    );

    assert_eq!(
        supplied_tier_mismatch(&crown(), &design, 8).as_deref(),
        Some("row 9 is no flat tier of the design")
    );
}

#[test]
fn a_field_the_entry_leaves_out_must_not_change() {
    let before = form("34.5", 2, "0.59", "Crown Main", "0, 12, 24");
    let empty = TierEntry::of("X");
    for (after, supplying, expected) in [
        (
            form("34.5", 2, "0.59", "C1", "0, 12, 24"),
            TierEntry::of("X").rename("C1"),
            r#"the name changed from "Crown Main" to "C1", but the step does not type it"#,
        ),
        (
            form("35", 2, "0.59", "Crown Main", "0, 12, 24"),
            TierEntry::of("X").angle("35"),
            r#"the angle changed from "34.5" to "35", but the step does not type it"#,
        ),
        (
            form("34.5", 2, "0.59", "Crown Main", "0, 12"),
            TierEntry::of("X").indices("0, 12"),
            r#"the indices changed from "0, 12, 24" to "0, 12", but the step does not type it"#,
        ),
        (
            form("34.5", 0, "", "Crown Main", "0, 12, 24"),
            TierEntry::of("X").meets(0, ""),
            r#"the Meets changed from 2 "0.59" to 0 "", but the step does not type it"#,
        ),
        (
            form("34.5", 2, "0.6", "Crown Main", "0, 12, 24"),
            TierEntry::of("X").meets(2, "0.6"),
            r#"the Meets changed from 2 "0.59" to 2 "0.6", but the step does not type it"#,
        ),
    ] {
        let found = omitted_field_changed(&empty, &before, &after);
        assert_eq!(found.as_deref(), Some(expected));
        assert_eq!(omitted_field_changed(&supplying, &before, &after), None);
    }
    assert_eq!(omitted_field_changed(&empty, &before, &before), None);
}

#[test]
fn a_typed_angle_is_compared_by_its_value() {
    let design = brilliant();
    for (text, expected) in [
        ("41", Some(41.0)),
        ("34.5+0.3", Some(34.8)),
        ("-40", Some(-40.0)),
        ("=[Crown Main]+6.5", Some(41.0)),
        ("=[Nobody]+1", None),
        ("abc", None),
        ("", None),
        ("120", None),
    ] {
        let read = TypedAngle::read(&design, text);
        assert_eq!(read.text, text);
        let close = match (read.degrees, expected) {
            (Some(found), Some(wanted)) => (found - wanted).abs() < 1e-9,
            (found, wanted) => found.is_none() && wanted.is_none(),
        };
        assert!(close, "{text:?}: {:?}, expected {expected:?}", read.degrees);
    }

    let angle = |text: &str| TierEntry::of("Pavilion Main").angle(text);
    for (text, expected) in [
        ("41", None),
        ("-41", None),
        ("40.5+0.5", None),
        ("42", Some(r#"angle typed "42", row shows "41""#)),
        (
            "abc",
            Some(r#"angle typed "abc" is no angle the Tier form reads"#),
        ),
    ] {
        let found = supplied_tier_mismatch(&angle(text), &design, 5);
        assert_eq!(found.as_deref(), expected, "{text:?}");
    }

    let mut session = EditorSession::with_history(brilliant(), History::new());
    session
        .set_tier_relation(5, "[Crown Main]+6.5")
        .expect("the relation");
    let driven = |text: &str| supplied_tier_mismatch(&angle(text), &session.design, 5);
    assert_eq!(driven("=[Crown Main]+6.5"), None);
    for (text, start) in [
        (
            "=[Crown Main]+7.5",
            r#"angle typed "=[Crown Main]+7.5", row shows "="#,
        ),
        ("41", r#"angle typed "41", row shows "="#),
    ] {
        let found = driven(text).expect("a mismatch");
        assert!(found.starts_with(start), "{found}");
    }

    // The right number, but no relation was kept.
    assert_eq!(
        supplied_tier_mismatch(&angle("=[Crown Main]+6.5"), &design, 5).as_deref(),
        Some(r#"angle typed "=[Crown Main]+6.5", row shows "41""#)
    );
}

#[test]
fn whitespace_in_a_typed_relation_survives_the_tier_round_trip() {
    const TYPED: &str = " =[Crown Main]+6.5";
    let mut session = EditorSession::with_history(brilliant(), History::new());
    let read = TypedAngle::read(&session.design, TYPED);
    assert_eq!(read.text, TYPED);
    let degrees = read.degrees.expect("the Tier form reads the relation");
    assert!((degrees - 41.0).abs() < 1e-9);
    session.set_tier_relation(5, "[Crown Main]+6.5").expect("store the relation");

    let shown = tier_form_fields(&session.design, 5).expect("the stored flat tier");
    assert!(shown.angle.starts_with('='));
    let submitted = TierEntry::of("Pavilion Main").angle(TYPED);
    assert_eq!(supplied_tier_mismatch(&submitted, &session.design, 5), None);
}

#[test]
fn a_bad_live_tier_angle_is_rejected_after_its_name_is_checked() {
    let live_angle = TierEntry::of("Pavilion Main").angle("41");
    let mut design = brilliant();
    assert_eq!(supplied_tier_mismatch(&live_angle, &design, 5), None);
    for angle in [120.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        design.tiers[5].angle_deg = angle;
        let shown = tier_form_fields(&design, 5).expect("the stored flat tier");
        let expected = format!("angle typed \"41\", row shows {:?}", shown.angle);
        assert_eq!(supplied_tier_mismatch(&live_angle, &design, 5), Some(expected));
    }

    let wrong_name = TierEntry::of("Pavilion Main").rename("Star").angle("abc");
    assert_eq!(
        supplied_tier_mismatch(&wrong_name, &design, 5).as_deref(),
        Some(r#"name typed "Star", row shows "Pavilion Main""#)
    );
}

#[test]
fn a_row_is_reached_by_the_shortest_turn() {
    let first_page: &[i32] = &[0, 1, 2, 3, 4, 5, 6];
    for (on_view, wanted, expected) in [
        (first_page, 3, Some(0.0)),
        (first_page, 9, Some(-312.0)),
        (&[10, 11, 12, 13, 14, 15, 16], 4, Some(468.0)),
        (&[3, 1, 2], 2, Some(0.0)),
        (&[4, 5], 4, Some(26.0)),
        (&[7], 7, Some(0.0)),
        (&[], 4, None),
    ] {
        assert_eq!(wheel_to_row(on_view, wanted), expected, "{on_view:?} {wanted}");
    }
    assert_eq!(TABLE_ROW_HEIGHT.to_bits(), 52.0_f32.to_bits());
}

#[test]
fn the_aim_follows_a_control_that_moves() {
    let aimed = (100.0, 200.0);
    for (now, glides, expected) in [
        (Some((100.0, 200.0)), 1, Aim::Press),
        (Some((101.0, 200.0)), 1, Aim::Press),
        (Some((100.0, 202.0)), 1, Aim::Press),
        (Some((100.0, 202.5)), 1, Aim::Follow((100.0, 202.5))),
        (Some((100.0, 252.0)), 1, Aim::Follow((100.0, 252.0))),
        (Some((100.0, 252.0)), 2, Aim::Follow((100.0, 252.0))),
        (Some((100.0, 252.0)), 3, Aim::Restless),
        (Some((101.0, 200.0)), 3, Aim::Press),
        (None, 1, Aim::Lost),
        (None, 3, Aim::Lost),
    ] {
        assert_eq!(aim_step(aimed, now, glides), expected, "{now:?} {glides}");
    }
}

#[test]
fn a_refused_setting_is_told_with_both_values() {
    let offset = "Index offset (teeth)";
    let width = "Girdle Width (mm)";
    for (label, typed, held, expected) in [
        (offset, "3", Some(3.0), None),
        (width, "6.5+0.25", Some(6.75), None),
        (width, " 8 ", Some(8.0 + 1e-10), None),
        (
            width,
            "6.5",
            Some(8.0),
            Some(r#"Girdle Width (mm): typed "6.5", the design holds 8"#),
        ),
        (
            width,
            "6.5",
            None,
            Some(r#"Girdle Width (mm): typed "6.5", the design holds nothing"#),
        ),
        (
            offset,
            "abc",
            Some(0.0),
            Some(r#"Index offset (teeth): typed "abc", the design holds 0"#),
        ),
        (
            offset,
            "3",
            Some(3.0 + 1e-6),
            Some(r#"Index offset (teeth): typed "3", the design holds 3.000001"#),
        ),
    ] {
        let found = setting_mismatch(label, typed, held);
        assert_eq!(found.as_deref(), expected, "{typed:?} {held:?}");
    }
}

#[test]
fn return_is_pressed_only_after_a_typed_field() {
    let edit = || TierEntry::of("X");
    for (left, last) in [
        (edit(), LastTouch::Nothing),
        (edit().angle("41"), LastTouch::Field),
        (edit().meets(0, ""), LastTouch::Choice),
        (edit().meets(6, ""), LastTouch::Choice),
        (edit().meets(2, "0.3"), LastTouch::Field),
        (edit().angle("41").meets(0, ""), LastTouch::Choice),
        (edit().meets(0, "").rename("P1"), LastTouch::Field),
        (edit().meets(0, "").indices("0"), LastTouch::Field),
    ] {
        assert_eq!(last_touch(&left), last, "{left:?}");
    }
}
