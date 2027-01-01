//! What the results say about each stone's crystal orientation: the stone rows of the selected
//! result and the Crystal Axis lines of the cut plan, shared by the desktop window and the
//! browser screen.
//!
//! A row shows the angle between the stone's Crystal Axis and its table normal, whether the stone
//! follows the plan's rule (a check mark), is off it ("15° off") or was overridden by the cutter
//! ("overridden (reason)"), and for a biaxial material the angle of the color direction to the
//! table. The orientation is the TRUE one, from the pose the stone really has (the cutter's
//! choice, the one Best Color stored, or the planner's), never the rule's target
//! (`stone_orientation_row`).

use crate::rough_planner::{
    hand_off::effective_layout,
    results::{design_name, group_order},
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    crystal_axis::{ColorPresetMemo, CrystalOrientation},
    rough_plan::{
        DesignPlacement, RoughLayout,
        orientation::{
            LOCKED_FIRST_NOTE, OrientationRow, PlanSettingsOverrides, ResolveContext, RuleStatus,
            StoneChoice, stone_orientation_row,
        },
    },
};
use std::collections::BTreeMap;

/// One stone row as plain data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoneRowData {
    /// The stone's place in its result.
    pub stone: usize,
    /// The stone's design row in the result card (the group order).
    pub group: usize,
    /// "Stone 2: Round Brilliant".
    pub title: String,
    /// "Axis 12° from the table normal".
    pub angle_text: String,
    /// The rule column: a check mark, "15° off", "overridden (reason)" or empty.
    pub status: String,
    /// `0` no rule, `1` followed, `2` off, `3` overridden.
    pub status_level: i32,
    /// The color direction's angle, for a biaxial material; empty otherwise.
    pub color_text: String,
    /// The stone is locked: a re-plan cuts the rest of the rough around it.
    pub locked: bool,
    /// The Reason the cutter gave for the stone.
    pub reason: String,
    /// The box pose the stone has, `0` the planner's own.
    pub pose: u8,
    /// The controls the row offers.
    pub offers: RowOffers,
}

/// The controls one stone row offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowOffers {
    /// The four box poses are offered.
    pub pose: bool,
    /// Re-fit This Piece is offered.
    pub refit: bool,
    /// Free Orientation is offered.
    pub free: bool,
}

/// What is known of where a design sits in its caliper frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum KnownPlacement {
    /// Read and solved.
    At(DesignPlacement),
    /// Its design is still being read.
    Reading,
    /// The design is gone, unreadable or has no solid.
    Unreadable,
}

/// What the rows of one result are made from.
pub struct RowInputs<'a> {
    /// The result's layout.
    pub layout: &'a RoughLayout,
    /// The result's place in the shown results.
    pub result: u32,
    /// The rough's orientation, rough frame.
    pub rough: &'a CrystalOrientation,
    /// The plan's material.
    pub material: &'a GemMaterial,
    /// The rules the plan was made with.
    pub rules: &'a PlanSettingsOverrides,
    /// The cutter's choices for the stones, as they are now.
    pub choices: &'a PlanSettingsOverrides,
    /// The poses the color wizard stored by (layout, stone); empty for results without a color.
    pub wizard: &'a BTreeMap<(u32, u32), u8>,
    /// The designs' titles by entry id.
    pub titles: &'a BTreeMap<i64, String>,
    /// What is known of the placement of a design, by the entry id the layout uses.
    pub placement_of: &'a dyn Fn(i64) -> KnownPlacement,
    /// The window's color-named presets: a color-named rule reads them from here.
    pub presets: &'a ColorPresetMemo,
}

/// The level of a rule status: `0` no rule, `1` followed, `2` off, `3` overridden.
#[must_use]
pub const fn status_level(status: &RuleStatus) -> i32 {
    match status {
        RuleStatus::NoRule => 0,
        RuleStatus::Followed => 1,
        RuleStatus::Off { .. } => 2,
        RuleStatus::Overridden { .. } => 3,
    }
}

/// The texts of a row: the angle, the status, its level and the color direction. A stone whose
/// design cannot be placed has no orientation to show.
///
/// `reading`: the design is still being read.
#[must_use]
pub fn describe(row: Option<&OrientationRow>, reading: bool) -> (String, String, i32, String) {
    let Some(row) = row else {
        let angle = if reading {
            "The axis angle is being worked out."
        } else {
            "The axis angle is not available."
        };
        return (
            angle.to_string(),
            String::new(),
            0,
            String::new(),
        );
    };
    (
        format!(
            "Axis {:.0}\u{b0} from the table normal",
            row.axis_to_table_deg
        ),
        row.status.text(),
        status_level(&row.status),
        row.color_direction_deg.map_or_else(String::new, |degrees| {
            format!("Color direction {degrees:.0}\u{b0} from the table normal")
        }),
    )
}

/// The rows of one result, locked stones first, the others in the layout's order.
#[must_use]
pub fn stone_rows(inputs: &RowInputs<'_>) -> Vec<StoneRowData> {
    let order = group_order(inputs.layout);
    let placements = BTreeMap::new();
    let ctx = ResolveContext {
        rough: Some(*inputs.rough),
        material: inputs.material,
        placements: &placements,
    };
    let exact = inputs.layout.exact_fit;
    // The design row of each design and its placement are worked out once per design, not once
    // per stone.
    let group_of: BTreeMap<i64, usize> = order
        .iter()
        .enumerate()
        .map(|(group, &(entry_id, _))| (entry_id, group))
        .collect();
    let mut placement_cache: BTreeMap<i64, KnownPlacement> = BTreeMap::new();
    let effective = effective_layout(
        inputs.layout,
        inputs.result as usize,
        inputs.choices,
        inputs.wizard,
    );
    let mut rows: Vec<StoneRowData> = inputs
        .layout
        .stones
        .iter()
        .zip(&effective.stones)
        .enumerate()
        .map(|(index, (stone, posed))| {
            let stone_index = u32::try_from(index).ok();
            let choice = stone_index
                .and_then(|stone_index| inputs.choices.stone_choice(inputs.result, stone_index));
            let pose = posed.pose;
            let shown_pose = match choice {
                Some(choice) if choice.is_overridden() => choice.pose,
                _ => stone_index
                    .and_then(|stone_index| inputs.wizard.get(&(inputs.result, stone_index)))
                    .copied()
                    .unwrap_or(0),
            };
            let rule = inputs.rules.effective_rule(stone.entry_id, &ctx);
            let known = *placement_cache
                .entry(stone.entry_id)
                .or_insert_with(|| (inputs.placement_of)(stone.entry_id));
            let orientation = match known {
                KnownPlacement::At(placement) => stone_orientation_row(
                    inputs.rough,
                    &pose,
                    &placement,
                    inputs.material,
                    rule.as_ref(),
                    choice,
                    inputs.presets,
                ),
                KnownPlacement::Reading | KnownPlacement::Unreadable => None,
            };
            let (angle_text, status, level, color_text) = describe(
                orientation.as_ref(),
                matches!(known, KnownPlacement::Reading),
            );
            let locked = choice.is_some_and(|choice| choice.locked);
            StoneRowData {
                stone: index,
                group: group_of.get(&stone.entry_id).copied().unwrap_or(0),
                title: format!(
                    "Stone {}: {}",
                    index + 1,
                    design_name(inputs.titles, stone.entry_id)
                ),
                angle_text,
                status,
                status_level: level,
                color_text,
                locked,
                reason: choice
                    .map_or_else(String::new, |choice: &StoneChoice| choice.reason.clone()),
                pose: shown_pose,
                offers: RowOffers {
                    pose: !exact && !locked,
                    refit: !exact && !locked,
                    free: exact && index == 0 && !locked,
                },
            }
        })
        .collect();
    // Locked stones are cut first: they are listed first (a stable sort keeps the rest in order).
    rows.sort_by_key(|row| !row.locked);
    rows
}

/// The note under the rows: the locked stones are cut first, the slabs are for the rest.
#[must_use]
pub fn rows_note(rows: &[StoneRowData]) -> &'static str {
    if rows.iter().any(|row| row.locked) {
        LOCKED_FIRST_NOTE
    } else {
        ""
    }
}

/// The line of one stone in the cut plan: its title, the angle and the rule column.
#[must_use]
pub fn stone_line(row: &StoneRowData) -> String {
    let mut line = format!("  {}: {}", row.title, row.angle_text);
    if !row.status.is_empty() {
        line.push_str(", ");
        line.push_str(&row.status);
    }
    if !row.color_text.is_empty() {
        line.push_str(", ");
        line.push_str(&row.color_text);
    }
    // An overridden status (level 3) already reads "overridden (reason)": the Reason is
    // printed once, there. A locked stone's Reason has no other place.
    let status_names_reason = row.status_level == 3;
    if !row.reason.is_empty() && !status_names_reason {
        line.push_str(" (");
        line.push_str(&row.reason);
        line.push(')');
    }
    line
}

/// The cut plan text of a result with what the crystal axis says about its stones.
///
/// The locked stones first, with the note that they are cut before the slabs below (the slabs
/// are for the rest of the rough), then the saw plan as it was, then one line per stone. A
/// result without rows (no axis) keeps its text exactly.
#[must_use]
pub fn decorate_cut_plan(base: &str, rows: &[StoneRowData], note: &str) -> String {
    if rows.is_empty() {
        return base.to_string();
    }
    let mut text = String::new();
    let locked: Vec<&StoneRowData> = rows.iter().filter(|row| row.locked).collect();
    if !locked.is_empty() {
        text.push_str("Locked stones, cut first\n");
        for row in &locked {
            text.push_str(&stone_line(row));
            text.push('\n');
        }
        text.push_str(note);
        text.push_str("\n\n");
    }
    text.push_str(base);
    text.push_str("\n\nCrystal Axis of the stones\n");
    let lines: Vec<String> = rows.iter().map(stone_line).collect();
    text.push_str(&lines.join("\n"));
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::{
        OrientationRule, OrientationRuleKind, RuleStrength,
        rough_plan::{
            Axis, CutOrder, CutPlan, PlacedStone,
            fit::StonePose,
            orientation::{RuleChoice, RuleSetting},
            pose_variant,
        },
    };

    fn stone(entry_id: i64) -> PlacedStone {
        PlacedStone {
            entry_id,
            piece_origin_mm: [0.0; 3],
            piece_size_mm: [1.0; 3],
            stone_size_mm: [1.0; 3],
            table_axis: Axis::Y,
            carat: 0.1,
            volume_mm3: 1.0,
            pose: StonePose {
                center_mm: [0.5; 3],
                axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                mm_per_unit: 1.0,
            },
        }
    }

    fn layout(stones: Vec<PlacedStone>, exact_fit: bool) -> RoughLayout {
        RoughLayout {
            cut_order: CutOrder::Xyz,
            stones,
            cut_plan: CutPlan { slabs: Vec::new() },
            total_carat: 0.1,
            total_volume_mm3: 1.0,
            yield_fraction: 0.1,
            exact_fit,
        }
    }

    fn rows_for(
        rough_tilt_deg: f64,
        layout: &RoughLayout,
        choices: &PlanSettingsOverrides,
        wizard: &BTreeMap<(u32, u32), u8>,
    ) -> Vec<StoneRowData> {
        let material = GemMaterial::by_name("Sapphire").expect("a built-in material");
        let rough = CrystalOrientation::from_angles(rough_tilt_deg, 0.0, None);
        let titles = BTreeMap::from([(4, "Oval".to_string())]);
        let placement_of = |_: i64| KnownPlacement::At(DesignPlacement::IDENTITY);
        stone_rows(&RowInputs {
            layout,
            result: 0,
            rough: &rough,
            material: &material,
            rules: &PlanSettingsOverrides::default(),
            choices,
            wizard,
            titles: &titles,
            placement_of: &placement_of,
            presets: &ColorPresetMemo::default(),
        })
    }

    #[test]
    fn a_row_shows_the_pose_the_stone_has() {
        let planned = stone(4).pose;
        let turned = BTreeMap::from([((0, 0), 2)]);
        let other = BTreeMap::from([((1, 0), 2)]);
        let none = BTreeMap::new();
        let posed = StoneChoice {
            pose: 1,
            ..StoneChoice::default()
        };
        let locked = StoneChoice {
            locked: true,
            ..StoneChoice::default()
        };
        let kept = StoneChoice {
            free_pose: Some(planned),
            ..StoneChoice::default()
        };
        for (wizard, choice, pose) in [
            (&turned, None, 2),
            (&turned, Some(posed), 1),
            (&turned, Some(locked), 2),
            (&turned, Some(kept.clone()), 0),
            (&other, None, 0),
            (&none, None, 0),
        ] {
            let mut choices = PlanSettingsOverrides::default();
            if let Some(choice) = choice.clone() {
                choices.set_stone_choice(0, 0, choice);
            }
            let rows = rows_for(0.0, &layout(vec![stone(4)], false), &choices, wizard);
            assert_eq!(rows[0].pose, pose, "{wizard:?} {choice:?}");
            if choice.as_ref() == Some(&kept) {
                assert_eq!(rows[0].status, "overridden");
                assert_eq!(rows[0].status_level, 3);
            }
        }
    }

    #[test]
    fn the_rule_column_judges_the_effective_pose() {
        let material = GemMaterial::by_name("Sapphire").expect("a built-in material");
        let rough = CrystalOrientation::from_angles(35.0, 20.0, None);
        let mut rules = PlanSettingsOverrides::default();
        rules.set_plan(RuleSetting {
            choice: RuleChoice::Set(OrientationRule {
                kind: OrientationRuleKind::CustomAngle {
                    tilt_deg: 35.0,
                    azimuth_deg: Some(40.0),
                },
                tolerance_deg: 2.0,
                strength: RuleStrength::Required,
            }),
            reason: String::new(),
            remembered_weight: None,
        });
        let placement_of = |_: i64| KnownPlacement::At(DesignPlacement::IDENTITY);
        let judged = |stone: PlacedStone, wizard: &BTreeMap<(u32, u32), u8>| {
            let rows = stone_rows(&RowInputs {
                layout: &layout(vec![stone], false),
                result: 0,
                rough: &rough,
                material: &material,
                rules: &rules,
                choices: &PlanSettingsOverrides::default(),
                wizard,
                titles: &BTreeMap::new(),
                placement_of: &placement_of,
                presets: &ColorPresetMemo::default(),
            });
            (
                rows[0].status.clone(),
                rows[0].status_level,
                rows[0].angle_text.clone(),
            )
        };
        let planned = judged(stone(4), &BTreeMap::new());
        let mut differs = false;
        for k in 1..=3_u8 {
            let mut baked = stone(4);
            baked.pose = pose_variant(&baked.pose, k).expect("a box pose");
            let by_wizard = judged(stone(4), &BTreeMap::from([((0, 0), k)]));
            assert_eq!(by_wizard, judged(baked, &BTreeMap::new()), "pose {k}");
            differs |= by_wizard.0 != planned.0;
        }
        assert!(differs, "some pose is judged differently from the planned one");
    }

    /// A design's placement is fetched once per design, not once per stone, and the design
    /// rows still match the group order.
    #[test]
    fn a_designs_placement_is_fetched_once_however_many_stones_it_has() {
        let layout = layout(vec![stone(4), stone(4), stone(4), stone(9)], false);
        let material = GemMaterial::by_name("Sapphire").expect("a built-in material");
        let rough = CrystalOrientation::from_angles(0.0, 0.0, None);
        let fetched = std::cell::Cell::new(0_u32);
        let placement_of = |_: i64| {
            fetched.set(fetched.get() + 1);
            KnownPlacement::At(DesignPlacement::IDENTITY)
        };
        let rows = stone_rows(&RowInputs {
            layout: &layout,
            result: 0,
            rough: &rough,
            material: &material,
            rules: &PlanSettingsOverrides::default(),
            choices: &PlanSettingsOverrides::default(),
            wizard: &BTreeMap::new(),
            titles: &BTreeMap::new(),
            placement_of: &placement_of,
            presets: &ColorPresetMemo::default(),
        });
        assert_eq!(rows.len(), 4);
        assert_eq!(fetched.get(), 2, "one fetch per design");
        assert_eq!(rows[0].group, rows[2].group);
        assert_ne!(rows[0].group, rows[3].group);
    }

    #[test]
    fn a_stone_along_the_axis_follows_the_materials_rule() {
        let rows = rows_for(
            0.0,
            &layout(vec![stone(4)], false),
            &PlanSettingsOverrides::default(),
            &BTreeMap::new(),
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Stone 1: Oval");
        assert_eq!(rows[0].angle_text, "Axis 0\u{b0} from the table normal");
        assert_eq!(rows[0].status, "\u{2713}");
        assert_eq!(rows[0].status_level, 1);
        assert!(rows[0].color_text.is_empty(), "sapphire is uniaxial");
    }

    #[test]
    fn a_stone_across_the_axis_is_off_by_the_angle() {
        let rows = rows_for(
            90.0,
            &layout(vec![stone(4)], false),
            &PlanSettingsOverrides::default(),
            &BTreeMap::new(),
        );
        assert_eq!(rows[0].status, "90\u{b0} off");
        assert_eq!(rows[0].status_level, 2);
    }

    #[test]
    fn a_turned_stone_says_overridden_with_its_reason() {
        let mut choices = PlanSettingsOverrides::default();
        choices.set_stone_choice(
            0,
            0,
            StoneChoice {
                pose: 1,
                reason: "flaw".to_string(),
                ..StoneChoice::default()
            },
        );
        let rows = rows_for(0.0, &layout(vec![stone(4)], false), &choices, &BTreeMap::new());
        assert_eq!(rows[0].status, "overridden (flaw)");
        assert_eq!(rows[0].status_level, 3);
        assert_eq!((rows[0].pose, rows[0].reason.as_str()), (1, "flaw"));
    }

    /// The cut plan prints an overridden stone's Reason once; a locked stone keeps its Reason
    /// after the rule column, and a reasonless row prints none.
    #[test]
    fn the_cut_plan_names_a_reason_once() {
        let mut choices = PlanSettingsOverrides::default();
        choices.set_stone_choice(
            0,
            0,
            StoneChoice {
                pose: 1,
                reason: "flaw".to_string(),
                ..StoneChoice::default()
            },
        );
        let rows = rows_for(0.0, &layout(vec![stone(4)], false), &choices, &BTreeMap::new());
        let text = decorate_cut_plan("saw plan", &rows, "");
        assert_eq!(text.matches("flaw").count(), 1, "{text}");
        assert!(text.contains("overridden (flaw)"), "{text}");

        let mut locked = PlanSettingsOverrides::default();
        locked.set_stone_choice(
            0,
            0,
            StoneChoice {
                locked: true,
                reason: "keeper".to_string(),
                ..StoneChoice::default()
            },
        );
        let rows = rows_for(0.0, &layout(vec![stone(4)], false), &locked, &BTreeMap::new());
        assert_eq!(stone_line(&rows[0]).matches("keeper").count(), 1);

        let rows = rows_for(
            0.0,
            &layout(vec![stone(4)], false),
            &PlanSettingsOverrides::default(),
            &BTreeMap::new(),
        );
        assert!(
            !stone_line(&rows[0]).contains(" ("),
            "{}",
            stone_line(&rows[0])
        );
    }

    #[test]
    fn the_menu_offers_what_each_stone_can_do() {
        let planned = rows_for(
            0.0,
            &layout(vec![stone(4)], false),
            &PlanSettingsOverrides::default(),
            &BTreeMap::new(),
        );
        assert!(planned[0].offers.pose && planned[0].offers.refit && !planned[0].offers.free);

        let exact = rows_for(
            0.0,
            &layout(vec![stone(4)], true),
            &PlanSettingsOverrides::default(),
            &BTreeMap::new(),
        );
        assert!(!exact[0].offers.pose && !exact[0].offers.refit && exact[0].offers.free);

        let mut choices = PlanSettingsOverrides::default();
        choices.set_stone_choice(
            0,
            0,
            StoneChoice {
                locked: true,
                ..StoneChoice::default()
            },
        );
        let locked = rows_for(0.0, &layout(vec![stone(4)], false), &choices, &BTreeMap::new());
        assert!(locked[0].locked);
        assert!(!locked[0].offers.pose && !locked[0].offers.refit && !locked[0].offers.free);
    }

    #[test]
    fn locked_stones_are_listed_first_and_the_note_says_why() {
        let mut choices = PlanSettingsOverrides::default();
        choices.set_stone_choice(
            0,
            1,
            StoneChoice {
                locked: true,
                ..StoneChoice::default()
            },
        );
        let rows = rows_for(0.0, &layout(vec![stone(4), stone(4)], false), &choices, &BTreeMap::new());
        assert_eq!(rows.iter().map(|row| row.stone).collect::<Vec<_>>(), [1, 0]);
        assert_eq!(rows_note(&rows), LOCKED_FIRST_NOTE);
        let plain = rows_for(
            0.0,
            &layout(vec![stone(4)], false),
            &PlanSettingsOverrides::default(),
            &BTreeMap::new(),
        );
        assert_eq!(rows_note(&plain), "");
    }

    #[test]
    fn the_cut_plan_gets_one_line_per_stone_and_keeps_its_own_text() {
        let rows = rows_for(
            90.0,
            &layout(vec![stone(4)], false),
            &PlanSettingsOverrides::default(),
            &BTreeMap::new(),
        );
        let text = decorate_cut_plan("Slab 1: 3.0 mm", &rows, "");
        assert!(
            text.starts_with("Slab 1: 3.0 mm\n\nCrystal Axis of the stones\n"),
            "{text}"
        );
        assert!(
            text.contains("Stone 1: Oval: Axis 90\u{b0} from the table normal, 90\u{b0} off"),
            "{text}"
        );
        assert_eq!(
            decorate_cut_plan("Slab 1: 3.0 mm", &[], ""),
            "Slab 1: 3.0 mm"
        );
    }

    #[test]
    fn a_locked_stone_is_listed_before_the_slabs_with_the_note() {
        let mut choices = PlanSettingsOverrides::default();
        choices.set_stone_choice(
            0,
            1,
            StoneChoice {
                locked: true,
                reason: "keep".to_string(),
                ..StoneChoice::default()
            },
        );
        let rows = rows_for(0.0, &layout(vec![stone(4), stone(4)], false), &choices, &BTreeMap::new());
        let text = decorate_cut_plan("Slab 1", &rows, LOCKED_FIRST_NOTE);
        assert!(
            text.starts_with("Locked stones, cut first\n  Stone 2: Oval"),
            "{text}"
        );
        assert!(text.contains("(keep)"), "{text}");
        let note_at = text.find(LOCKED_FIRST_NOTE).expect("the note");
        let slab_at = text.find("Slab 1").expect("the saw plan");
        assert!(note_at < slab_at, "the note comes before the slabs");
    }

    #[test]
    fn ignoring_the_axis_leaves_no_rule_to_follow() {
        let material = GemMaterial::by_name("Sapphire").expect("a built-in material");
        let rough = CrystalOrientation::from_angles(90.0, 0.0, None);
        let mut rules = PlanSettingsOverrides::default();
        rules.set_plan(RuleSetting {
            choice: RuleChoice::Ignore,
            reason: String::new(),
            remembered_weight: None,
        });
        let placement_of = |_: i64| KnownPlacement::At(DesignPlacement::IDENTITY);
        let rows = stone_rows(&RowInputs {
            layout: &layout(vec![stone(4)], false),
            result: 0,
            rough: &rough,
            material: &material,
            rules: &rules,
            choices: &PlanSettingsOverrides::default(),
            wizard: &BTreeMap::new(),
            titles: &BTreeMap::new(),
            placement_of: &placement_of,
            presets: &ColorPresetMemo::default(),
        });
        assert_eq!(rows[0].status, "");
        assert_eq!(rows[0].status_level, 0);
        assert_eq!(rows[0].title, "Stone 1: Design #4");
    }

    #[test]
    fn a_design_that_cannot_be_placed_has_no_angle() {
        let (angle, status, level, color) = describe(None, false);
        assert!(angle.contains("not available"));
        assert_eq!((status.as_str(), level, color.as_str()), ("", 0, ""));
    }

    /// A row tells "being read" from "not available", and both have no status.
    #[test]
    fn a_design_that_is_still_read_says_so() {
        let material = GemMaterial::by_name("Sapphire").expect("a built-in material");
        let rough = CrystalOrientation::from_angles(0.0, 0.0, None);
        let placement_of = |entry_id: i64| match entry_id {
            4 => KnownPlacement::Reading,
            5 => KnownPlacement::Unreadable,
            _ => KnownPlacement::At(DesignPlacement::IDENTITY),
        };
        let rows = stone_rows(&RowInputs {
            layout: &layout(vec![stone(4), stone(5), stone(6)], false),
            result: 0,
            rough: &rough,
            material: &material,
            rules: &PlanSettingsOverrides::default(),
            choices: &PlanSettingsOverrides::default(),
            wizard: &BTreeMap::new(),
            titles: &BTreeMap::new(),
            placement_of: &placement_of,
            presets: &ColorPresetMemo::default(),
        });
        let texts: Vec<(&str, &str, i32, &str)> = rows
            .iter()
            .map(|row| {
                (
                    row.angle_text.as_str(),
                    row.status.as_str(),
                    row.status_level,
                    row.color_text.as_str(),
                )
            })
            .collect();
        assert_eq!(
            texts,
            [
                ("The axis angle is being worked out.", "", 0, ""),
                ("The axis angle is not available.", "", 0, ""),
                ("Axis 0\u{b0} from the table normal", "\u{2713}", 1, ""),
            ]
        );
    }
}
