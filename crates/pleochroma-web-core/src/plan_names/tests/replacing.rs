//! Which plan a save under a taken name replaces, and what goes with it.

use super::*;
use crate::planner_save::{ranked_for_save, serialize_saved_plan};
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    zoning::{ZoneAbsorption, ZonedAbsorption},
};
use pleochroma_cut_core::rough_plan::{
    orientation::{PlanSettingsOverrides, StoneChoice},
    saved::{
        convert::CandidateSource,
        dto::PoseChoiceDto,
        fixtures::{LIBRARY_STAMP, plain_block, sample_designs, sample_layout, settings},
        format::{CarriedSections, SerializeInput, parse_and_validate_plan},
    },
    zoned_plan::{ZONING_FORMAT_VERSION, encode_zoned},
};

/// One save asked: the name, the opened plan and the answer's number and namesakes.
struct Asked {
    name: &'static str,
    source: Option<u32>,
    answer: Option<(u32, usize)>,
}

#[test]
fn a_save_replaces_the_source_else_the_newest_plan_of_the_name() {
    let plans = stored(&[
        (1, "Aqua", 10),
        (2, "Aqua", 30),
        (3, "Aqua", 20),
        (4, "Pebble", 40),
        (5, "Twin", 5),
        (6, "Twin", 5),
    ]);
    let asked = |name, source, answer| Asked {
        name,
        source,
        answer,
    };
    for Asked {
        name,
        source,
        answer,
    } in [
        asked("New", None, None),
        asked("Pebble", None, Some((4, 0))),
        asked("Aqua", None, Some((2, 2))),
        asked("Aqua", Some(1), Some((1, 2))),
        asked("Aqua", Some(4), Some((2, 2))),
        asked("Aqua", Some(99), Some((2, 2))),
        asked("Twin", None, Some((6, 1))),
    ] {
        let expected = answer.map(|(id, namesakes)| Replaced {
            id,
            created_at: plans
                .iter()
                .find(|plan| plan.id == id)
                .map_or_default(|plan| plan.created_at),
            namesakes,
        });
        assert_eq!(
            replaced_by(&plans, name, source),
            expected,
            "{name} {source:?}"
        );
    }
}

fn color(created: i64) -> RoughColourDto {
    RoughColourDto {
        version: ZONING_FORMAT_VERSION,
        zoned_json: encode_zoned(&ZonedAbsorption::new(ZoneAbsorption::per_mm(
            AbsorptionTensor::isotropic(vec![AbsorptionBand::new(480.0, 40.0, 0.05)]),
        )))
        .expect("the zones are valid"),
        fit_json: "{\"fit\":true}".to_string(),
        created,
    }
}

/// A saved plan with the stone choices `overrides` and the carried sections `carried`.
fn plan(overrides: &PlanSettingsOverrides, carried: &CarriedSections) -> LoadedPlan {
    let model = plain_block();
    let layouts = [sample_layout()];
    let ranked = ranked_for_save(&layouts, &[false], false);
    let designs = sample_designs();
    let plan_settings = settings();
    let text = serialize_saved_plan(
        &SerializeInput {
            name: "Aqua",
            created_at: 1_790_000_000,
            library_id: Some(LIBRARY_STAMP),
            model: &model,
            material_name: "Aquamarine",
            weighed_ct: None,
            settings: &plan_settings,
            candidate_source: CandidateSource::Library,
            designs: &designs,
            layouts: &ranked,
        },
        overrides,
        None,
        None,
        carried,
    )
    .expect("the plan saves");
    parse_and_validate_plan(&text).expect("the plan opens")
}

/// One save over `old`: the color written, whether `old` is the source, and what is lost.
struct SaveOver<'a> {
    old: &'a LoadedPlan,
    new_color: Option<&'a RoughColourDto>,
    from_source: bool,
    lost: (bool, bool),
}

#[test]
fn the_question_names_what_is_really_lost() {
    let none = PlanSettingsOverrides::default();
    let mut with_lock = PlanSettingsOverrides::default();
    with_lock.set_stone_choice(
        0,
        0,
        StoneChoice {
            locked: true,
            ..StoneChoice::default()
        },
    );
    let (held, other) = (color(1_700_000_123), color(1_700_000_456));
    let plain = plan(&none, &CarriedSections::default());
    let colored = plan(
        &none,
        &CarriedSections {
            colour: Some(held.clone()),
            ..CarriedSections::default()
        },
    );
    let locked = plan(&with_lock, &CarriedSections::default());
    let posed = plan(
        &none,
        &CarriedSections {
            wizard_pose_choices: vec![PoseChoiceDto {
                layout: 0,
                stone: 0,
                pose: 1,
            }],
            ..CarriedSections::default()
        },
    );
    let save = |old, new_color, from_source, lost| SaveOver {
        old,
        new_color,
        from_source,
        lost,
    };
    for (row, case) in [
        save(&plain, None, false, (false, false)),
        save(&colored, None, false, (true, false)),
        save(&colored, Some(&held), true, (false, false)),
        save(&colored, Some(&other), false, (true, false)),
        save(&locked, None, false, (false, true)),
        save(&locked, None, true, (false, false)),
        save(&posed, None, false, (false, true)),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            lost_sections(case.old, case.new_color, case.from_source),
            case.lost,
            "row {row}"
        );
    }
}
