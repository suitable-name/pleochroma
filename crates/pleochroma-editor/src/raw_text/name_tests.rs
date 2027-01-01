//! Name-token regressions through the Edit as Text planner.

use super::{apply_plan, generate_text, parse_text, plan_apply};
use crate::{
    session::EditorSession,
    test_support::{LOWER_GIRDLE, PAVILION_MAIN, brilliant_session, named},
};
use pleochroma_cut_core::{
    Design, Edit, History,
    design::{ConcaveTier, ConcaveTool, ToolMotion},
};

#[test]
fn removing_a_padded_alias_is_reported_as_a_lost_meet() {
    let mut design = brilliant_session().design;
    let legacy = " Pavilion Main / Main Alias // ";
    design.tiers[PAVILION_MAIN].name = legacy.to_owned();
    design.tiers[LOWER_GIRDLE].constraint = named(&["MAIN ALIAS"]);
    let solved = design
        .solve()
        .expect("the design with the named meet solves");

    let base = generate_text(&design, &solved, &[]).expect("the design writes");
    let unchanged = plan_apply(&design, &base, &base, &[]).expect("the text can stay as written");
    assert_eq!(unchanged.state.tiers[PAVILION_MAIN].name, legacy);

    let parsed = parse_text(&base).expect("the generated text parses");
    let start = parsed.tier_line(PAVILION_MAIN).expect("the main's line") - 1;
    let end = parsed
        .tier_line(PAVILION_MAIN + 1)
        .expect("the next tier's line")
        - 1;
    let mut lines: Vec<_> = base.lines().collect();
    drop(lines.drain(start..end));
    let edited = lines.join("\n");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("the alias can be removed");
    assert!(
        plan.report
            .lost
            .iter()
            .any(|line| line.contains("Lower Girdle (needs MAIN ALIAS)")),
        "{:?}",
        plan.report.lost
    );
    assert_eq!(design.tiers[PAVILION_MAIN].name, legacy);
}

fn with_concave(label: &str) -> Design {
    let mut design = brilliant_session().design;
    design
        .apply_edit(Edit::AddConcaveTier {
            index: 0,
            tier: ConcaveTier {
                name: "Groove".to_owned(),
                angle_deg: -40.0,
                indices: vec![0.0, 24.0],
                instructions: String::new(),
                tool: ConcaveTool::Cylinder,
                tool_azimuth_deg: 0.0,
                displacement: [0.0, 0.0, 0.1],
                diameter_ratio: 0.5,
                tool_angle_deg: None,
                motion: ToolMotion::Reciprocating,
            },
        })
        .expect("the concave tier adds");
    design.concave_tiers[0].name = label.to_owned();
    design
}

fn text_of(design: &Design) -> String {
    let solved = design.solve().expect("the flat tiers solve");
    generate_text(design, &solved, &[]).expect("the design writes")
}

fn assert_groove_conflict(design: &Design, base: &str, edited: &str) {
    let row = edited
        .lines()
        .position(|line| line.contains("n Other/"))
        .expect("the edited flat tier is present");
    let err = plan_apply(design, base, edited, &[]).expect_err("Groove belongs to a concave tier");
    assert_eq!(err.line, Some(row + 1));
    assert_eq!(
        err.message,
        "The name Groove belongs to a concave tier. Pick another name."
    );
}

#[test]
fn renamed_flat_alias_conflicts_with_a_trimmed_concave_name_in_either_case() {
    let design = with_concave("  Groove  ");
    let base = text_of(&design);
    for name in ["Other/Groove//", "Other/groove//"] {
        let edited = base.replace("n Table", &format!("n {name}"));
        assert_groove_conflict(&design, &base, &edited);
    }
    assert_eq!(design.concave_tiers[0].name, "  Groove  ");
}

#[test]
fn added_flat_alias_conflicts_with_a_trimmed_concave_name() {
    let design = with_concave("  Groove  ");
    let base = text_of(&design);
    let edited = format!("{base}\na 45 0.5 6 n Other/groove//\n");
    assert_groove_conflict(&design, &base, &edited);
}

fn save_table_alias(design: Design, base: &str, name: &str) -> EditorSession {
    let table = design
        .tiers
        .iter()
        .position(|tier| tier.name == "Table")
        .expect("the table is present");
    let edited = base.replace("n Table", &format!("n {name}"));
    let plan = plan_apply(&design, base, &edited, &[]).expect("the alias is free");
    let mut session = EditorSession::with_history(design, History::new());
    apply_plan(&mut session, plan)
        .expect("the session accepts the rename")
        .expect("the table changed");
    assert_eq!(session.design.tiers[table].name, name);
    session
}

#[test]
fn unrelated_alias_saves_and_a_concave_slash_label_stays_whole() {
    for (label, name) in [
        ("  Groove  ", "Other/Ridge"),
        ("  Groove/Dimple  ", "Other/Groove"),
    ] {
        let design = with_concave(label);
        let base = text_of(&design);
        let session = save_table_alias(design, &base, name);
        assert_eq!(session.design.concave_tiers[0].name, label);
    }
}

#[test]
fn an_unchanged_legacy_alias_can_still_overlap_a_concave_name() {
    let mut design = with_concave("  Groove  ");
    let legacy = " Pavilion Main/groove// ";
    design.tiers[PAVILION_MAIN].name = legacy.to_owned();
    let base = text_of(&design);
    let parsed = parse_text(&base).expect("the generated text parses");
    let main = parsed.schedule.tiers[PAVILION_MAIN].name();
    assert!(main.split('/').any(|alias| alias == "groove"), "{main}");

    let session = save_table_alias(design, &base, "Other/Ridge");
    assert_eq!(session.design.tiers[PAVILION_MAIN].name, legacy);
    assert_eq!(session.design.concave_tiers[0].name, "  Groove  ");
}
