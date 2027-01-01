//! Exercise the public editor boundaries with a local, unpublished design.

use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    design::{ConcaveTier, ConcaveTool, ToolMotion},
};
use pleochroma_editor::guide::{
    EIGHT_FOLD_INDICES, Guide, GuideCatalog, GuideStep, Platform, StepField, WEB_LESSONS,
    WebLibrary, build_this_design_guide, is_offered_on_web, web_lesson, web_text_problems,
};
use std::ops::Range;

const KEY: &str = "fa609b47-bc99-4930-a366-cb8729e6449d";
const TITLE: &str = "Étoile [[Click Bogus]] ]] 雪 [[";
const RIM: &str = "Rim [[Complete Orbit]] ]] 海 [[";
const GEM: &str = "Béryl [[Stone tab]] ]] 青 [[";

// The standard round brilliant as the generator's unit tests use it: the plain brilliant,
// the brilliant as an `.asc` import leaves it and the brilliant with a concave tier. They
// exercise the Meets segments and value fields a lesson names.
const ROUND_KEY: &str = "0f7d9a3e-4b8c-4e0d-8a71-6d2b5c9e4a10";
const ROUND_TITLE: &str = "Round Brilliant";
const IMPORTED_KEY: &str = "7c2e4b1a-9d3f-4a6c-b0e8-5f1a3c7d9e20";
const IMPORTED_TITLE: &str = "Imported Round Brilliant";
const GROOVE_KEY: &str = "3a6c8e0f-2b4d-4f7a-9c1e-8d5b7a2f4c30";
const GROOVE_TITLE: &str = "Round Brilliant with a Groove";

/// The standard round brilliant: every tier pinned to its depth, under its own name.
fn standard_round_brilliant() -> Design {
    Design::new(
        PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// The brilliant as an `.asc` import leaves it: every tier pinned, the file's notes kept aside.
fn imported_round_brilliant() -> Design {
    let mut design = standard_round_brilliant();
    for tier in &mut design.tiers {
        tier.imported_meet = match tier.name.as_str() {
            "Lower Girdle" => Some(MeetConstraint::MeetNamed(vec!["Pavilion Main".to_owned()])),
            "Culet" => Some(MeetConstraint::MeetExisting),
            "Crown Main" => Some(MeetConstraint::MeetNamed(vec!["Star".to_owned()])),
            "Upper Girdle" => Some(MeetConstraint::MeetNamed(vec!["Crown Main".to_owned()])),
            _ => None,
        };
    }
    design
}

/// The brilliant with one concave pavilion tier.
fn round_brilliant_with_groove() -> Design {
    let mut design = standard_round_brilliant();
    design.concave_tiers.push(ConcaveTier {
        name: "Groove".to_owned(),
        angle_deg: -42.0,
        indices: vec![0.0, 12.0],
        instructions: String::new(),
        tool: ConcaveTool::Cylinder,
        tool_azimuth_deg: 0.0,
        displacement: [0.0, 0.15, 0.03],
        diameter_ratio: 0.25,
        tool_angle_deg: None,
        motion: ToolMotion::Reciprocating,
    });
    design
}

pub fn registered() -> GuideCatalog {
    let tiers = [(RIM, 90.0), ("Lower slope", -43.0), ("Top slope", 32.0)]
        .into_iter()
        .map(|(name, angle_deg)| ConstraintTier {
            name: name.to_owned(),
            angle_deg,
            indices: EIGHT_FOLD_INDICES.to_vec(),
            constraint: MeetConstraint::ScaleReference(1.0),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        })
        .collect();
    let mut stone = Design::new(
        PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        ScheduleMeta::standard_round_brilliant(),
        tiers,
    );
    stone.material.name = Some(GEM.to_owned());
    // A gear index offset and a cheater offset, so the generated lesson carries the index
    // offset and cheater offset steps the guard checks as Advanced controls.
    stone.meta.gear_index_offset = 2.5;
    stone.cheater_offsets_deg.insert(1, 1.5);
    let mut catalog = GuideCatalog::new();
    assert_eq!(catalog.all().len(), WEB_LESSONS.len());
    for (design, title, key) in [
        (&stone, TITLE, KEY),
        (&standard_round_brilliant(), ROUND_TITLE, ROUND_KEY),
        (&imported_round_brilliant(), IMPORTED_TITLE, IMPORTED_KEY),
        (&round_brilliant_with_groove(), GROOVE_TITLE, GROOVE_KEY),
    ] {
        let lesson = build_this_design_guide(design, None, title, key).expect("local design");
        assert_eq!(lesson.problem(), None);
        assert_eq!(lesson.id, format!("build:{key}"));
        catalog
            .add_generated(lesson)
            .expect("register local design");
        assert!(catalog.is_generated(&format!("build:{key}")));
    }
    catalog
}

pub fn offered(catalog: &GuideCatalog, library: WebLibrary) -> Vec<Guide> {
    let web = catalog.web_guides(library);
    let generated: Vec<String> = catalog
        .all()
        .iter()
        .filter(|guide| catalog.is_generated(&guide.id))
        .map(|guide| guide.id.clone())
        .collect();
    assert_eq!(generated.len(), 4);
    let mut expected: Vec<&str> = WEB_LESSONS
        .iter()
        .filter(|lesson| is_offered_on_web(lesson.id, library))
        .map(|lesson| lesson.id)
        .collect();
    let mut actual: Vec<_> = web
        .iter()
        .filter(|g| !catalog.is_generated(&g.id))
        .map(|g| g.id.as_str())
        .collect();
    let offered = generated
        .iter()
        .filter(|id| catalog.is_offered_on_web(id.as_str(), library))
        .count();
    assert_eq!(web.len(), actual.len() + offered);
    for id in &generated {
        let available = catalog.is_offered_on_web(id.as_str(), library);
        assert_eq!(
            web.iter().filter(|g| g.id == *id).count(),
            usize::from(available)
        );
        assert_eq!(catalog.web_guide(id.as_str(), library).is_some(), available);
    }
    assert_eq!(
        catalog.is_offered_on_web(&format!("build:{KEY}"), library),
        library == WebLibrary::Available
    );
    actual.sort_unstable();
    expected.sort_unstable();
    assert_eq!(actual, expected);
    web
}

// A delimiter formed across the boundary of a literal and a single prose
// bracket is harmless. Check each authored run on its own, without joining.
fn no_marks(text: &str, data: impl Iterator<Item = Range<usize>>, at: &str) {
    let mut start = 0;
    for literal in data.chain(std::iter::once(text.len()..text.len())) {
        let run = &text[start..literal.start];
        assert!(!run.contains("[[") && !run.contains("]]"), "{at}: {text:?}");
        start = literal.end;
    }
}

pub fn panel_step(id: &str, index: usize, step: &GuideStep) {
    let screen = step.for_screen();
    assert_eq!(screen.actions.len(), step.actions.len());
    assert_eq!(screen.allow, step.allow);
    assert_eq!(screen.highlight_target, step.highlight_target);
    assert_eq!(screen.perform, step.perform);
    assert_eq!(screen.completion_key(index), step.completion_key(index));
    assert_eq!(format!("{:?}", screen.goal), format!("{:?}", step.goal));
    assert_eq!(step.fields().count(), 4 + step.actions.len());
    for field in std::iter::once(StepField::Title).chain(step.fields()) {
        let at = format!("{id} / {:?} / {field:?}", step.title);
        assert_eq!(screen.text(field), step.text(field), "{at}");
        assert!(
            screen.literal_ranges(field).eq(step.literal_ranges(field)),
            "{at}"
        );
        assert!(
            screen.control_ranges(field).eq(step.control_ranges(field)),
            "{at}"
        );
        for span in screen.control_ranges(field) {
            assert!(!screen.has_literal(field, span), "{at}");
        }
        no_marks(screen.text(field), screen.literal_ranges(field), &at);
    }
}

/// The source title and the design names the generated lesson `id` keeps as literal data.
fn generated_expectation(id: &str) -> (&'static str, Vec<&'static str>) {
    const NAMES: [&str; 8] = [
        "Girdle",
        "Pavilion Main",
        "Lower Girdle",
        "Culet",
        "Star",
        "Crown Main",
        "Upper Girdle",
        "Table",
    ];
    let key = id.strip_prefix("build:").unwrap_or("");
    if key == KEY {
        (TITLE, vec![TITLE, RIM, GEM])
    } else if key == ROUND_KEY {
        (
            ROUND_TITLE,
            std::iter::once(ROUND_TITLE).chain(NAMES).collect(),
        )
    } else if key == IMPORTED_KEY {
        (
            IMPORTED_TITLE,
            std::iter::once(IMPORTED_TITLE).chain(NAMES).collect(),
        )
    } else if key == GROOVE_KEY {
        (
            GROOVE_TITLE,
            std::iter::once(GROOVE_TITLE)
                .chain(NAMES)
                .chain(["Groove"])
                .collect(),
        )
    } else {
        panic!("unexpected generated lesson {id}");
    }
}

fn generated_text(guide: &Guide, original: &Guide, title: &str, expected: &[&str]) {
    assert_eq!(guide.title, format!("Build {title}"));
    assert!(
        guide
            .title_literal_ranges()
            .map(|r| &guide.title[r])
            .eq([title])
    );
    assert!(
        guide
            .summary_literal_ranges()
            .map(|r| &guide.summary[r])
            .eq([title])
    );
    assert_eq!(guide.steps.len(), original.steps.len());
    let mut literals = Vec::new();
    for (i, step) in guide.steps.iter().enumerate() {
        assert_eq!(step.completion_key(i), original.steps[i].completion_key(i));
        assert_eq!(step.perform, original.steps[i].perform);
        for field in std::iter::once(StepField::Title).chain(step.fields()) {
            for span in step.literal_ranges(field) {
                literals.push(&step.text(field)[span]);
            }
        }
        for name in step.control_names() {
            assert!(!["Click Bogus", "Complete Orbit", "Stone tab"].contains(&name));
        }
    }
    for value in expected {
        assert!(literals.contains(value), "missing literal {value:?}");
    }
}

pub fn panel(catalog: &GuideCatalog, guides: &[Guide], platform: Platform) {
    assert!(!guides.is_empty());
    for guide in guides {
        assert_eq!(guide.problem_on(platform), None, "{}", guide.id);
        no_marks(&guide.title, guide.title_literal_ranges(), &guide.id);
        no_marks(&guide.summary, guide.summary_literal_ranges(), &guide.id);
        assert!(!guide.steps.is_empty(), "{}", guide.id);
        for (index, step) in guide.steps.iter().enumerate() {
            panel_step(&guide.id, index, step);
        }
        let generated = catalog.is_generated(&guide.id);
        if generated {
            let original = catalog.get(&guide.id).expect("registered lesson");
            let (title, expected) = generated_expectation(&guide.id);
            generated_text(guide, original, title, &expected);
        }
        if platform == Platform::Web {
            let library =
                generated || web_lesson(&guide.id).is_some_and(|lesson| lesson.needs_library);
            let problems = web_text_problems(guide, library);
            assert!(problems.is_empty(), "{problems:#?}");
        }
    }
}
