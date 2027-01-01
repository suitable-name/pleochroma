//! Independent expectations for the four known ways an apparently green test can
//! certify the wrong result. Check the call, the deliberately different input and
//! the assertion in the same function, following the editor's test helpers too.

use std::{fs, path::Path};

use super::{
    ROOT, audit, inventory_text, records,
    source::{Sources, normalized},
};

const EDIT: &str = "src/raw_text/tests/cheater.rs";
const STEPS: &str = "src/cutting_mode/tests.rs";
const CHIPS: &str = "src/cutting_mode/tests/indices.rs";
const WHEEL: &str = "src/cutting_mode/tests/wheel.rs";
const ANCHORS: &str = "src/retarget/anchors/tests.rs";
const WALK: &str = "src/guide/perform_tests.rs";
const LESSONS: &str = "src/guide/perform_tests/tiers.rs";

const OFFSET: &str = "removing_an_index_keeps_the_detached_mark_and_turns_the_planes_once";
const NO_OFFSET: &str = "removing_an_index_with_zero_offset_keeps_the_detached_mark_and_directions";
const EMPTY: &str = "indexless_tiers_can_be_marked_done_and_reopened_without_a_tick";
const ALL_ACTIONS: &str = "every_tiers_lesson_performs_all_its_named_actions";

struct Review<'a> {
    sources: &'a mut Sources,
    evidence: &'a super::Review<'a>,
    links: &'a str,
}

impl Review<'_> {
    fn test(&mut self, path: &str, name: &str, required: &[&str]) -> Result<(), String> {
        let location = format!("{path}::{name}");
        let (category, count) = match path {
            EDIT => ("offsets", 1),
            STEPS | CHIPS | WHEEL => ("indices", 2),
            ANCHORS => ("anchors", 1),
            LESSONS => ("lessons", 2),
            _ => return Err(format!("unclassified control {path}")),
        };
        let Some(rows) = self.evidence.reviewed.get(location.as_str()) else {
            return Err(format!("missing reviewed evidence for {location}"));
        };
        let mut group = self.links.lines().filter_map(|line| {
            let (key, values) = line.split_once('\t')?;
            (key == category).then_some(values)
        });
        let Some((reports, ids)) = group.next().and_then(|row| row.split_once('\t')) else {
            return Err(format!("missing independent links for {category}"));
        };
        if group.next().is_some() || ids.contains('\t') {
            return Err(format!("ambiguous independent links for {category}"));
        }
        let reports: Vec<_> = reports.split_whitespace().collect();
        let ids: Vec<_> = ids.split_whitespace().collect();
        if reports.len() != count || ids.len() != count {
            return Err(format!("expected {count} independent links for {category}"));
        }
        for (i, (&id, &report)) in ids.iter().zip(&reports).enumerate() {
            if ids[..i].contains(&id) || reports[..i].contains(&report) {
                return Err(format!("duplicate independent link for {category}"));
            }
            let linked = rows.iter().any(|&(key, label)| {
                key == id
                    && label
                        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                        .any(|token| token == report)
            });
            if !linked {
                return Err(format!(
                    "missing reviewed evidence for {location}: {report} {id}"
                ));
            }
        }
        self.function(path, name, required)
    }

    fn function(&mut self, path: &str, name: &str, required: &[&str]) -> Result<(), String> {
        let body = normalized(self.sources.body(path, name)?);
        if body
            .windows(2)
            .any(|pair| matches!(pair, ["if", "false"] | ["#", "["]))
        {
            return Err(format!("conditional evidence in {path}::{name}"));
        }
        if name == "walk" {
            if body.iter().filter(|&&token| token == "return").count() != 1
                || !body.ends_with(&normalized("walk_from(guide, &mut sim)"))
            {
                return Err(format!("early success in {path}::{name}"));
            }
        } else if name == "walk_from" {
            // Legitimate refusals and the explicit hand move have their own exits.
            if body.windows(2).any(|pair| pair == ["return", "Ok"]) {
                return Err(format!("early success in {path}::{name}"));
            }
        } else if body
            .iter()
            .any(|token| matches!(*token, "return" | "break" | "continue"))
        {
            return Err(format!("premature exit in {path}::{name}"));
        }
        let mut rest = body.as_slice();
        for check in required {
            let expected = normalized(check);
            let Some(i) = rest.windows(expected.len()).position(|w| w == expected) else {
                return Err(format!("{path}::{name} is missing {check}"));
            };
            rest = &rest[i + expected.len()..];
        }
        Ok(())
    }

    fn offsets(&mut self) -> Result<(), String> {
        self.test(EDIT, OFFSET, &["remove_last_pavilion_index(1.5);"])?;
        self.test(EDIT, NO_OFFSET, &["remove_last_pavilion_index(0.0);"])?;
        self.function(
            EDIT,
            "pavilion",
            &[
                "assert_eq!(design.meta.gear_teeth, 96);",
                "assert_eq!(design.tiers[P1].indices, [0.0, 24.0, 48.0, 72.0]);",
                "design.tiers[P1].detached = vec![0.0];",
                "design.cheater_offsets_deg.insert(P1, offset_deg);",
            ],
        )?;
        self.function(
            EDIT,
            "remove_last_pavilion_index",
            &[
                "let before = pavilion(offset_deg);",
                "let base = text_of(&before);",
                "let parsed = parse_text(&base)",
                r#"assert_eq!(tier.indices, [0.0, 24.0, 48.0, 72.0], "{base}");"#,
                r#"let edited = base.replacen("n P1 24 48 72", "n P1 24 48", 1);"#,
                "assert_ne!(edited, base);",
                "let plan = plan_apply(&before, &base, &edited, &[])",
                r#"assert!(apply_plan(&mut session, plan).expect("applies").is_some());"#,
                "let design = &session.design;",
                "assert_eq!(design.tiers[P1].indices, [0.0, 24.0, 48.0]);",
                "assert_eq!(design.cheater_offset_deg(P1), Some(offset_deg));",
                "assert_eq!(design.tiers[P1].detached, [0.0]);",
                "assert_pavilion_normals(design, offset_deg);",
                r#"assert!(session.undo().expect("undo works").is_some());"#,
                "assert_eq!(session.design, before);",
            ],
        )?;
        self.function(
            EDIT,
            "assert_pavilion_normals",
            &[
                "design.planes_from_aligned(&masts)",
                "assert_eq!(pavilion.len(), 3);",
                "41.0_f64.to_radians().sin_cos()",
                "pavilion.iter().zip([0.0, 90.0, 180.0])",
                "let azimuth = base_deg + offset_deg;",
                "let expected = DVec3::new(radial * cos, -down, radial * sin);",
                "assert!(normal.distance(expected) < 1e-6,",
            ],
        )
    }

    fn empty_indices(&mut self) -> Result<(), String> {
        self.function(
            "src/cutting_mode/tests_support.rs",
            "plan_of",
            &[
                "let solved = design.solve()",
                "build_plan(design, &solved, &[])",
            ],
        )?;
        self.function(
            STEPS,
            "round_brilliant_with_indexless_star",
            &["design.tiers[1].indices.clear();"],
        )?;
        self.test(
            STEPS,
            EMPTY,
            &[
                "plan_of(&round_brilliant_with_indexless_star())",
                r#"for name in ["Table", "Culet", "Star"]"#,
                "let step = step_named(&plan, name);",
                r#"assert!(step.indices.is_empty(), "{name}");"#,
                "progress.toggle_done(step)",
                "assert_eq!(progress.state(step), StepState::Done);",
                r#"assert!(!progress.chip_ticked(step, 0), "{name}");"#,
                "assert_eq!(progress.state(step), StepState::NotDone);",
            ],
        )?;
        self.test(
            WHEEL,
            "the_wheel_for_an_indexless_step_has_no_spokes_or_marks",
            &[
                r#"for name in ["Table", "Culet", "Star"]"#,
                "for _ in 0..2",
                "let wheel = IndexWheel::new(plan.gear_teeth, step, &progress);",
                r#"assert!(wheel.spokes.is_empty(), "{name}");"#,
                r#"assert!(wheel.marks.is_empty(), "{name}");"#,
            ],
        )?;
        self.test(
            CHIPS,
            "a_chip_reads_like_the_sheets_index_column",
            &[
                "let design = round_brilliant_with_indexless_star();",
                "StepPage::new(&plan.steps, position, &progress)",
                r#""Table" | "Culet" | "Star" =>"#,
                r#"let index_cell = if step.name == "Table" { "Table" } else { "-" };"#,
                r#"assert!(chips.is_empty(), "{}", step.name);"#,
                r#"assert_eq!(page.index_cell, index_cell, "{}", step.name);"#,
            ],
        )?;
        self.test(
            CHIPS,
            "explicitly_listing_zero_gives_one_chip_and_one_index_tick",
            &[
                "design.tiers[1].indices.push(0.0);",
                "let plan = plan_of(&design);",
                "assert_ne!(empty.indices, step.indices);",
                "assert_eq!(page.chips.len(), 1);",
                r#"assert_eq!(page.chips[0].text, "96");"#,
                "progress.toggle_chip(step, 0)",
                "assert!(progress.chip_ticked(step, 0));",
                "assert_eq!(wheel.spokes.matches('M').count(), 1);",
            ],
        )
    }

    fn anchors(&mut self) -> Result<(), String> {
        self.function(
            ANCHORS,
            "pinned_bits",
            &[
                "let tier = &design.tiers[index];",
                "let MeetConstraint::ScaleReference(mast) = &tier.constraint else",
                "(tier.angle_deg.to_bits(), mast.to_bits())",
            ],
        )?;
        self.test(
            ANCHORS,
            "unchanged_angles_leave_the_design_intact_and_emit_no_anchors",
            &[
                "assert_eq!(plan.moving_angles(), [] as [(usize, f64); 0]);",
                ".map(|(index, tier)| (index, tier.angle_deg))",
                "anchored_candidate(&design, &plan, &original).unwrap()",
                "anchored_candidate_for(&design, &unchanged, &original).unwrap()",
                concat!(r#"assert!(anchors.is_empty(), "{"#, r#"anchors:?}");"#),
                "assert_eq!(candidate, design);",
                "assert_eq!(pinned_bits(&candidate, index), pinned_bits(&design, index));",
            ],
        )?;
        self.test(
            ANCHORS,
            "shifting_to_quartz_keeps_the_fixed_crown_bitwise_through_check_and_apply",
            &[
                "build_shift_plan(&design, &quartz(), CrownShift::fixed(), &[])",
                "let check = check_retarget(",
                "let edit = check.validated_edit(&design)",
                "History::new().apply(&mut applied, edit)",
                "for stone in [checked, &applied]",
                "assert!(stone.tiers[main].angle_deg < design.tiers[main].angle_deg - 1.0);",
                "for name in CROWN",
                r#"assert_eq!(pinned_bits(stone, i), pinned_bits(&design, i), "{name}");"#,
                r#"assert!(check.anchors.iter().all(|a| a.tier_index != i), "{name}");"#,
            ],
        )?;
        self.test(
            ANCHORS,
            "an_unchanged_pavilion_main_tracks_the_pivot_moved_by_its_break_facet",
            &[
                "let turn = (lower, design.tiers[lower].angle_deg - 1.0);",
                "anchored_candidate_for(&design, &[turn], &original)",
                "assert_eq!(after_angle, before_angle);",
                "assert_ne!(after_mast, before_mast);",
                "assert_eq!(anchor.new_mast.to_bits(), after_mast);",
                "assert!((height(main) - height(lower)).abs() <= resolution);",
            ],
        )
    }

    fn lessons(&mut self) -> Result<(), String> {
        self.test(
            LESSONS,
            ALL_ACTIONS,
            &[
                "let guides = static_guides();",
                "assert_eq!(ids, required);",
                "for (id, titles) in REQUIRED",
                "assert_eq!(open.title, OPEN);",
                "assert_eq!(open.perform, None);",
                r#"assert_eq!(names, titles, "{id}");"#,
                "let walked = walk(guide)",
                r#"assert_eq!(walked.stopped, None, "{id}");"#,
                r#"assert_eq!(walked.verified, titles.len(), "{id}");"#,
                "total += walked.verified;",
                "assert_eq!(total, 66);",
            ],
        )?;
        self.test(
            LESSONS,
            "losing_any_one_tiers_recipe_fails_the_walk_at_that_action",
            &[
                "for (id, titles) in REQUIRED",
                "for &title in titles",
                "let recipe = guide.steps[index].perform.take().expect(title);",
                "let Err(message) = walk(guide) else",
                r#"panic!("{id} accepted a missing recipe for {title}");"#,
                r#"message.contains(title) && message.contains("no recipe")"#,
                "guide.steps[index].perform = Some(recipe);",
                "removed += 1;",
                "assert_eq!(removed, 66);",
            ],
        )?;
        self.function(WALK, "walk", &[
            "let Some(mut sim) = Sim::start(&guide.starting_state) else",
            r#"return Ok(Walked { verified: 0, stopped: Some("it cannot create its starting design".to_owned()) });"#,
        ])?;
        self.function(
            WALK,
            "walk_from",
            &[
                "for step in &guide.steps",
                "if sim.met(&step.goal)",
                "let Some(perform) = &step.perform else",
                r#"if !guide.id.starts_with("tiers-")"#,
                concat!(
                    r#""{}, {"#,
                    r#":?}: the step has no recipe and is not listed as skip only""#
                ),
                "match sim.play(perform)",
                "if !sim.met(&step.goal)",
                "verified += 1;",
                "Ok(Walked { verified, stopped: None })",
            ],
        )
    }
}

pub fn inspect(sources: &mut Sources, evidence: &super::Review<'_>) -> Result<(), String> {
    let links = fs::read_to_string(Path::new(ROOT).join("tests/closure_evidence/links.tsv"))
        .map_err(|error| error.to_string())?;
    let mut review = Review {
        sources,
        evidence,
        links: &links,
    };
    review.offsets()?;
    review.empty_indices()?;
    review.anchors()?;
    review.lessons()
}

fn changed_source(path: &str, from: &str, to: &str) -> (String, String) {
    let source = fs::read_to_string(Path::new(ROOT).join(path)).expect("editor source");
    assert_eq!(
        source.matches(from).count(),
        1,
        "mutation site {path}: {from}"
    );
    let altered = source.replace(from, to);
    (source, altered)
}

#[test]
fn the_audit_rejects_reversed_results_no_op_inputs_and_premature_success() {
    let ids = inventory_text();
    let rows = records();
    let mut sources = Sources::default();
    audit(&ids, &rows, &mut sources).expect("unchanged editor sources");

    for (path, from, to, failure) in [
        (
            EDIT,
            "remove_last_pavilion_index(1.5)",
            "remove_last_pavilion_index(0.0)",
            OFFSET,
        ),
        (
            EDIT,
            "assert_eq!(design.tiers[P1].indices, [0.0, 24.0, 48.0]);",
            "assert_eq!(design.tiers[P1].indices, [0.4, 24.4, 48.4]);",
            "remove_last_pavilion_index",
        ),
        (
            STEPS,
            "design.tiers[1].indices.clear();",
            "design.tiers[1].indices = vec![0.0];",
            "round_brilliant_with_indexless_star",
        ),
        (
            STEPS,
            r#"assert!(step.indices.is_empty(), "{name}");"#,
            r#"assert!(!step.indices.is_empty(), "{name}");"#,
            EMPTY,
        ),
        (
            ANCHORS,
            "(tier.angle_deg.to_bits(), mast.to_bits())",
            "(0, 0)",
            "pinned_bits",
        ),
        (
            ANCHORS,
            concat!(r#"assert!(anchors.is_empty(), "{"#, r#"anchors:?}");"#),
            concat!(r#"assert!(!anchors.is_empty(), "{"#, r#"anchors:?}");"#),
            "unchanged_angles_leave_the_design_intact_and_emit_no_anchors",
        ),
        (
            ANCHORS,
            "assert_ne!(after_mast, before_mast);",
            "assert_eq!(after_mast, before_mast);",
            "an_unchanged_pavilion_main_tracks_the_pivot_moved_by_its_break_facet",
        ),
        (
            LESSONS,
            r#"assert_eq!(walked.stopped, None, "{id}");"#,
            "if walked.stopped.is_some() { return; }",
            "premature exit",
        ),
        (
            WALK,
            "match sim.play(perform) {",
            "return Ok(Walked { verified, stopped: None }); match sim.play(perform) {",
            "early success",
        ),
        (
            LESSONS,
            "guide.steps[index].perform.take().expect(title)",
            "guide.steps[index].perform.clone().expect(title)",
            "losing_any_one_tiers_recipe_fails_the_walk_at_that_action",
        ),
    ] {
        let (original, altered) = changed_source(path, from, to);
        sources.replace(path, &altered);
        let reason = audit(&ids, &rows, &mut sources).unwrap_err();
        assert!(reason.contains(failure), "{path} {to}: {reason}");
        sources.replace(path, &original);
    }
}

#[test]
fn commented_module_missing_or_ignored_test_and_quoted_assertion_cannot_count() {
    let ids = inventory_text();
    let rows = records();
    let mut sources = Sources::default();
    audit(&ids, &rows, &mut sources).expect("real test registration");
    let (parent, disconnected) = changed_source(WALK, "mod tiers;", "/* mod tiers; */");
    sources.replace(WALK, &disconnected);
    let reason = audit(&ids, &rows, &mut sources).unwrap_err();
    assert!(
        reason.contains(LESSONS) && reason.contains("not registered"),
        "{reason}"
    );
    sources.replace(WALK, &parent);

    let declaration = format!("fn {OFFSET}()");
    for replacement in [
        format!("fn /* {declaration} */ missing()"),
        format!("#[ignore]\n{declaration}"),
        format!("#[cfg(any())]\n{declaration}"),
    ] {
        let (_, altered) = changed_source(EDIT, &declaration, &replacement);
        sources.replace(EDIT, &altered);
        let reason = audit(&ids, &rows, &mut sources).unwrap_err();
        assert!(
            reason.contains(OFFSET) && reason.contains("missing or disabled"),
            "{reason}"
        );
    }
    let (_, quoted) = changed_source(
        EDIT,
        "assert_ne!(edited, base);",
        r#"let _ = "assert_ne!(edited, base);";"#,
    );
    sources.replace(EDIT, &quoted);
    let reason = audit(&ids, &rows, &mut sources).unwrap_err();
    assert!(
        reason.contains("is missing assert_ne!(edited, base)"),
        "{reason}"
    );
}

#[test]
fn each_control_requires_every_report_paired_with_its_own_finding() {
    let location = format!("{LESSONS}::{ALL_ACTIONS}");
    let mut sources = Sources::default();
    let mut check = |links: &str, rows: Vec<(&str, &str)>| {
        let mut evidence = super::Review::default();
        evidence.reviewed.insert(&location, rows);
        Review {
            sources: &mut sources,
            evidence: &evidence,
            links,
        }
        .test(LESSONS, ALL_ACTIONS, &[])
    };

    let links = "lessons\tR-1 R-2\tfirst second";
    let valid = [("first", "R-1"), ("second", "R-2")];
    check(links, valid.to_vec()).expect("both pairs reviewed");
    for rows in [
        vec![valid[0]],
        vec![valid[0], ("second", "R-1")],
        vec![valid[0], ("other", "R-2")],
        vec![("first", "R-2"), ("second", "R-1")],
    ] {
        let reason = check(links, rows).unwrap_err();
        assert!(
            reason.contains("missing reviewed evidence") && reason.contains(ALL_ACTIONS),
            "{reason}"
        );
    }

    for malformed in [
        "lessons\t\t",
        "lessons\tR-1\tfirst",
        "lessons\tR-1 R-2\tfirst",
        "lessons\tR-1\tfirst second",
        "lessons\tR-1 R-1\tfirst first",
    ] {
        assert!(check(malformed, valid.to_vec()).is_err(), "{malformed}");
    }
}

#[test]
fn unrelated_or_pending_records_cannot_substitute_for_reviewed_test_evidence() {
    let ids = inventory_text();
    let rows = records();
    let mut sources = Sources::default();
    audit(&ids, &rows, &mut sources).expect("reviewed control");
    let location = format!("{LESSONS}::{ALL_ACTIONS}");
    let other = format!("{EDIT}::{OFFSET}");
    let unrelated = rows
        .lines()
        .find(|row| row.split('\t').nth(3) == Some(other.as_str()))
        .expect("an unrelated finding");
    let (other_id, rest) = unrelated.split_once('\t').expect("finding key");
    let other_report = rest.split_once('\t').expect("report").0;
    for (field, value) in [
        (0, other_id),
        (1, other_report),
        (7, "fixture"),
        (7, "external"),
        (7, "gap"),
        (7, "history"),
    ] {
        let pending: Vec<_> = rows
            .lines()
            .map(|line| {
                let mut fields: Vec<_> = line.split('\t').collect();
                if fields[3] == location {
                    if field == 0 {
                        fields[7] = "gap";
                        let retained = fields.join("\t");
                        fields[7] = "reviewed";
                        fields[0] = other_id;
                        return format!("{retained}\n{}", fields.join("\t"));
                    }
                    fields[field] = value;
                }
                fields.join("\t")
            })
            .collect();
        let reason = audit(&ids, &pending.join("\n"), &mut sources).unwrap_err();
        assert!(
            reason.contains("missing reviewed evidence") && reason.contains(ALL_ACTIONS),
            "{reason}"
        );
    }
}
