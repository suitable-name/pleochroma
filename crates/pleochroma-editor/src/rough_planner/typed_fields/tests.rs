//! Which typed texts are applied, in which order, and what a refused one leaves behind.

use super::*;
use crate::rough_planner::axis::{
    panel::number,
    rules::{FIELD_CHOICE, FIELD_KIND, form_of},
};
use pleochroma_cut_core::{
    color_presets,
    crystal_axis::{CrystalOrientation, OrientationRule, RuleStrength},
    rough_plan::{
        RoughBase,
        orientation::{RuleChoice, RuleSetting},
    },
};

const DESIGN: i64 = 1;

struct Stone {
    material: GemMaterial,
    presets: Vec<ColorPreset>,
}

fn gem(name: &str) -> Stone {
    let material = GemMaterial::by_name(name).expect("a built-in material");
    let presets = color_presets(&material);
    Stone { material, presets }
}

/// A block with the axis at 10 / 0 and, for the plan and design 1, a rule of their own that
/// `field` and `text` of the rule editor made.
fn history_with(stone: &Stone, field: i32, text: &str) -> ModelHistory {
    let mut history = ModelHistory::default();
    history.model.base = RoughBase::Block {
        x_mm: 40.0,
        y_mm: 30.0,
        z_mm: 25.0,
    };
    history.model.orientation = Some(CrystalOrientation::from_angles(10.0, 0.0, None));
    history.commit();
    let own = apply_field(
        &RuleSetting::default(),
        field,
        text,
        &stone.presets,
        default_rule(&stone.material),
    )
    .expect("an own rule");
    history.edit_overrides(|rules| {
        rules.set_plan(own.clone());
        rules.set_design(DESIGN, own);
    });
    history
}

/// What the window shows of `history`, and the texts it wrote.
fn shown(history: &ModelHistory, stone: &Stone) -> (FieldTexts, FieldsNow) {
    let mut now = FieldsNow::default();
    if let Some(axis) = history.model.orientation {
        now.axis = [
            number(axis.axis.tilt_deg()),
            number(axis.axis.azimuth_deg()),
            axis.second_turn_deg.map_or_else(String::new, number),
        ];
    }
    let rules = &history.overrides;
    let form = |setting: &RuleSetting, base: Option<OrientationRule>| {
        let form = form_of(setting, &stone.presets, base);
        [
            form.tolerance,
            form.weight,
            form.tilt,
            form.azimuth,
            form.reason,
        ]
    };
    now.plan_rule = form(&rules.plan, default_rule(&stone.material));
    now.design_rule = form(
        &rules.designs.get(&DESIGN).cloned().unwrap_or_default(),
        rules.plan_rule(history.model.orientation.as_ref(), &stone.material),
    );
    let mut texts = FieldTexts {
        design: Some(DESIGN),
        ..FieldTexts::default()
    };
    let kept = texts
        .axis
        .iter_mut()
        .chain(&mut texts.plan_rule)
        .chain(&mut texts.design_rule);
    let written = now.axis.iter().chain(&now.plan_rule).chain(&now.design_rule);
    for (kept, value) in kept.zip(written) {
        let _ = kept.show("", value);
    }
    (texts, now)
}

fn settle(
    history: &mut ModelHistory,
    texts: &mut FieldTexts,
    now: &FieldsNow,
    stone: &Stone,
) -> Result<Settled, FieldRefusal> {
    settle_fields(
        history,
        texts,
        now,
        Some((&stone.material, stone.presets.as_slice())),
    )
}

/// The number of undo steps, found by undoing everything in a copy of the walk.
fn undo_steps(history: &mut ModelHistory) -> usize {
    let mut steps = 0;
    while history.undo_step() {
        steps += 1;
    }
    for _ in 0..steps {
        history.redo_step();
    }
    steps
}

fn rule_of(setting: &RuleSetting) -> OrientationRule {
    let RuleChoice::Set(rule) = setting.choice else {
        panic!("a rule of its own");
    };
    rule
}

fn weight_of(setting: &RuleSetting) -> f64 {
    let RuleStrength::Preferred { weight_per_deg } = rule_of(setting).strength else {
        panic!("a Preferred rule");
    };
    weight_per_deg
}

/// The values the typed texts of the first test change.
#[derive(Debug, Clone, PartialEq)]
struct Values {
    tilt: f64,
    turn: f64,
    second: Option<f64>,
    tolerance: f64,
    weight: f64,
    reason: String,
    design_tolerance: f64,
}

fn values(history: &ModelHistory) -> Values {
    let axis = history.model.orientation.expect("the axis is set");
    let plan = &history.overrides.plan;
    Values {
        tilt: axis.axis.tilt_deg().round(),
        turn: axis.axis.azimuth_deg().round(),
        second: axis.second_turn_deg,
        tolerance: rule_of(plan).tolerance_deg,
        weight: weight_of(plan),
        reason: plan.reason.clone(),
        design_tolerance: rule_of(&history.overrides.designs[&DESIGN]).tolerance_deg,
    }
}

/// Puts one value of `before` back into `expected`.
type TakeBack = fn(&mut Values, &Values);

#[test]
fn every_typed_text_is_applied_as_one_undo_step_in_order() {
    let stone = gem("Tanzanite");
    let mut history = history_with(&stone, FIELD_CHOICE, "2");
    let (mut texts, mut now) = shown(&history, &stone);
    let before = values(&history);
    let steps = undo_steps(&mut history);
    now.axis = ["25", "120", "45"].map(str::to_owned);
    now.plan_rule[0] = "5".to_owned();
    now.plan_rule[1] = "2".to_owned();
    now.plan_rule[4] = "cut for color".to_owned();
    now.design_rule[0] = "7".to_owned();

    let first = settle(&mut history, &mut texts, &now, &stone);
    assert_eq!(
        first,
        Ok(Settled {
            axis: true,
            rules: true
        })
    );
    let second = settle(&mut history, &mut texts, &now, &stone);
    assert_eq!(second, Ok(Settled::default()));
    let done = Values {
        tilt: 25.0,
        turn: 120.0,
        second: Some(45.0),
        tolerance: 5.0,
        weight: 2.0,
        reason: "cut for color".to_owned(),
        design_tolerance: 7.0,
    };
    assert_eq!(values(&history), done);
    assert_eq!(undo_steps(&mut history), steps + 7);

    let mut expected = done;
    let taken_back: [TakeBack; 7] = [
        |v, b| v.design_tolerance = b.design_tolerance,
        |v, b| v.reason.clone_from(&b.reason),
        |v, b| v.weight = b.weight,
        |v, b| v.tolerance = b.tolerance,
        |v, b| v.second = b.second,
        |v, b| v.turn = b.turn,
        |v, b| v.tilt = b.tilt,
    ];
    for (step, take_back) in taken_back.iter().enumerate() {
        assert!(history.undo_step());
        take_back(&mut expected, &before);
        assert_eq!(values(&history), expected, "undo {step}");
    }
}

/// One refused text: where it stands, what is typed, the id and, where given, the sentence.
struct Refused {
    group: usize,
    slot: usize,
    text: &'static str,
    id: &'static str,
    sentence: Option<&'static str>,
}

const fn refused(
    group: usize,
    slot: usize,
    text: &'static str,
    id: &'static str,
    sentence: Option<&'static str>,
) -> Refused {
    Refused {
        group,
        slot,
        text,
        id,
        sentence,
    }
}

#[test]
fn a_text_that_cannot_be_read_stops_there_and_keeps_what_was_applied() {
    let stone = gem("Tanzanite");
    let rows = [
        refused(
            0,
            0,
            "abc",
            "axis-tilt",
            Some("Tilt must be a number in degrees."),
        ),
        refused(
            0,
            0,
            "90.5",
            "axis-tilt",
            Some("Tilt must be between 0 and 90 degrees."),
        ),
        refused(0, 1, "361", "axis-turn", None),
        refused(0, 2, "181", "axis-second", None),
        refused(
            1,
            0,
            "abc",
            "plan-tolerance",
            Some("Tolerance must be a number in degrees."),
        ),
        refused(
            1,
            1,
            "101",
            "plan-weight",
            Some("Weight must be between 0 and 100 percent per degree."),
        ),
        refused(1, 2, "91", "plan-tilt", None),
        refused(1, 3, "x", "plan-turn", None),
        refused(2, 0, "-1", "design-tolerance", None),
        refused(2, 1, "101", "design-weight", None),
        refused(2, 2, "91", "design-tilt", None),
        refused(2, 3, "x", "design-turn", None),
    ];
    for row in rows {
        let mut history = history_with(&stone, FIELD_KIND, "2");
        let (mut texts, mut now) = shown(&history, &stone);
        now.plan_rule[4] = "later".to_owned();
        match row.group {
            0 => now.axis[row.slot] = row.text.to_owned(),
            1 => now.plan_rule[row.slot] = row.text.to_owned(),
            _ => now.design_rule[row.slot] = row.text.to_owned(),
        }
        let error = settle(&mut history, &mut texts, &now, &stone).expect_err(row.id);
        assert_eq!(error.problem.field, row.id);
        if let Some(sentence) = row.sentence {
            assert_eq!(error.problem.message, sentence);
        }
        let stored = history.overrides.plan.reason.as_str();
        let expected = if row.group == 2 { "later" } else { "" };
        assert_eq!(stored, expected, "{}", row.id);
        let kept = match row.group {
            0 => &texts.axis[row.slot],
            1 => &texts.plan_rule[row.slot],
            _ => &texts.design_rule[row.slot],
        };
        assert_eq!(kept.typed(row.text), Some(row.text), "{}", row.id);
    }

    let mut history = history_with(&stone, FIELD_KIND, "2");
    let (mut texts, mut now) = shown(&history, &stone);
    now.axis[0] = "25".to_owned();
    now.axis[1] = "x".to_owned();
    let error = settle(&mut history, &mut texts, &now, &stone).expect_err("the turn");
    assert_eq!(error.problem.field, "axis-turn");
    assert_eq!(
        error.settled,
        Settled {
            axis: true,
            rules: false
        }
    );
    let axis = history.model.orientation.expect("set");
    assert!((axis.axis.tilt_deg() - 25.0).abs() < 1e-9);
}

/// Runs `settle_fields` on texts that have no place and checks that nothing happened.
fn assert_nothing(
    history: &mut ModelHistory,
    texts: &mut FieldTexts,
    now: &FieldsNow,
    stone: &Stone,
) {
    let steps = undo_steps(history);
    assert_eq!(
        settle(history, texts, now, stone),
        Ok(Settled::default())
    );
    assert_eq!(undo_steps(history), steps);
}

#[test]
fn texts_without_a_place_change_nothing() {
    let tanzanite = gem("Tanzanite");
    let fresh = || history_with(&tanzanite, FIELD_CHOICE, "2");

    let mut history = fresh();
    history.model.orientation = None;
    history.commit();
    let (mut texts, mut now) = shown(&history, &tanzanite);
    now.axis[0] = "25".to_owned();
    assert_nothing(&mut history, &mut texts, &now, &tanzanite);

    let mut history = fresh();
    let (mut texts, mut now) = shown(&history, &tanzanite);
    now.axis[0] = "25".to_owned();
    now.plan_rule[0] = "5".to_owned();
    now.design_rule[0] = "7".to_owned();
    let steps = undo_steps(&mut history);
    assert_eq!(
        settle_fields(&mut history, &mut texts, &now, None),
        Ok(Settled::default())
    );
    assert_eq!(undo_steps(&mut history), steps);

    let sapphire = gem("Sapphire");
    let mut history = history_with(&sapphire, FIELD_CHOICE, "2");
    let (mut texts, mut now) = shown(&history, &sapphire);
    now.axis[2] = "45".to_owned();
    assert_nothing(&mut history, &mut texts, &now, &sapphire);

    let mut history = fresh();
    let (mut texts, mut now) = shown(&history, &tanzanite);
    texts.design = None;
    now.design_rule[0] = "7".to_owned();
    assert_nothing(&mut history, &mut texts, &now, &tanzanite);

    let mut history = fresh();
    let (mut texts, mut now) = shown(&history, &tanzanite);
    now.axis[0] = "10".to_owned();
    assert_nothing(&mut history, &mut texts, &now, &tanzanite);
    now.axis[0] = "10.0".to_owned();
    assert_nothing(&mut history, &mut texts, &now, &tanzanite);
    assert_eq!(texts.axis[0].show("10.0", "10"), Some("10".to_owned()));
}

#[test]
fn a_draft_is_shown_until_it_is_taken() {
    let key = |result, stone| StoneKey { result, stone };
    let (a, b, c) = (key(0, 0), key(0, 2), key(1, 0));
    let mut drafts = ReasonDrafts::default();
    drafts.type_into(b, "x");
    drafts.type_into(a, "avoids");
    drafts.type_into(a, "avoids the crack");
    drafts.type_into(c, "");
    assert_eq!(drafts.shown(a, "old"), "avoids the crack");
    assert_eq!(drafts.shown(b, "old"), "x");
    assert_eq!(drafts.shown(c, "old"), "");
    assert_eq!(drafts.shown(key(3, 3), "old"), "old");
    assert_eq!(
        drafts.take(),
        [
            (a, "avoids the crack".to_owned()),
            (b, "x".to_owned()),
            (c, String::new()),
        ]
    );
    assert_eq!(drafts.take(), [] as [(StoneKey, String); 0]);
    drafts.type_into(a, "y");
    drafts.clear();
    assert_eq!(drafts.shown(a, "old"), "old");
}
