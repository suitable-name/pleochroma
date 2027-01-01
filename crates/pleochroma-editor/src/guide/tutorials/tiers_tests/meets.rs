//! Walks of the lessons in `tiers/meets.rs`.

mod targets;

use super::{Sim, act, guide_named, read, walk};
use crate::{
    guide::{
        Goal, Guide, GuideCatalog, Perform, StartingState, TierEntry, WebLibrary,
        goal::tier_has_meet_pick,
    },
    view_model::solid_status::status_text_and_is_problem,
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolvedTier};
use pleochroma_cut_core::{
    DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, Edit, EditRefusal, ManufacturabilityWarning, TierTarget,
    check_manufacturability, exceeds_preform,
};

/// Makes `name` meet the facets called `target`, as the tier form's Named facet(s) does.
fn meet_by_name(sim: &mut Sim, name: &str, target: &str) {
    sim.edit_tier(name, |form| {
        form.kind = 1;
        form.text = target.to_owned();
    });
}

/// Leaves `name` to the solver, as the tier form's Unspecified vertex does.
fn meet_unspecified(sim: &mut Sim, name: &str) {
    sim.edit_tier(name, |form| {
        form.kind = 0;
        form.text.clear();
    });
}

/// The first corner `name` can be cut to that has a name for every tier at it, as the list of
/// corners the viewport rings offer.
fn first_pickable_corner(sim: &Sim, name: &str) -> pleochroma_cut_core::PickCorner {
    let design = &sim.session.design;
    let solved = design.solve().expect("the stone solves");
    design
        .pick_corners(&solved, sim.row(name))
        .expect("the solved stone closes")
        .into_iter()
        .find(|corner| corner.unnamed_tier.is_none())
        .unwrap_or_else(|| panic!("{name} has no corner to pick"))
}

/// Clicking a ring of the viewport: cuts `name` to the first pickable corner.
fn pick_first_corner(sim: &mut Sim, name: &str) {
    let corner = first_pickable_corner(sim, name);
    let row = sim.row(name);
    sim.session
        .pick_meet_corner(row, &corner)
        .expect("the pick applies")
        .expect("first pick changes the design");
}

/// The solve of the editor as it is now, which has to be a closed stone with every facet on its
/// surface and inside the blank. `when` says which moment of a lesson it is.
fn good_stone(sim: &Sim, when: &str) -> Vec<SolvedTier> {
    let design = &sim.session.design;
    let solved = design
        .solve()
        .unwrap_or_else(|error| panic!("{when}: the design does not solve: {error}"));
    let (status, is_problem) = status_text_and_is_problem(design);
    assert!(
        !is_problem && status.starts_with("Closed solid"),
        "{when}: {status}"
    );
    let vanishing: Vec<String> =
        check_manufacturability(design, &solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2)
            .into_iter()
            .filter_map(|warning| match warning {
                ManufacturabilityWarning::VanishingFacet { tier_name, .. } => Some(tier_name),
                _ => None,
            })
            .collect();
    assert!(
        vanishing.is_empty(),
        "{when}: facets that never appear: {vanishing:?}"
    );
    assert!(
        exceeds_preform(design, &solved).is_none(),
        "{when}: the stone is bigger than the blank"
    );
    solved
}

#[test]
fn named_facets_unspecified_vertices_and_renames() {
    let sim = walk(
        "tiers-meets-named-facets",
        vec![
            read(),
            act(|sim| meet_by_name(sim, "Upper Girdle", "Lower Girdle")),
            act(|sim| {
                sim.edit_tier("Table", |form| {
                    form.kind = 0;
                    form.text.clear();
                });
            }),
            act(|sim| sim.edit_tier("Lower Girdle", |form| form.name = "LG1".to_owned())),
            read(),
        ],
    );
    let upper = &sim.session.design.tiers[sim.row("Upper Girdle")];
    assert_eq!(
        upper.constraint,
        MeetConstraint::MeetNamed(vec!["LG1".to_owned()]),
        "the rename followed the tier that meets the lower girdle"
    );
}

/// The lesson leaves a closed stone after every step, and the table does what its step says: the
/// solver puts it on a vertex close to where it was, not on the girdle.
#[test]
fn the_named_facets_lesson_keeps_a_good_stone_at_every_step() {
    let mut sim = Sim::start(&guide_named("tiers-meets-named-facets").starting_state);
    let start = good_stone(&sim, "at the start");
    let table_before = start[sim.row("Table")].mast;
    let upper_before = start[sim.row("Upper Girdle")].mast;

    // Step 2: the upper girdle meets the lower girdle.
    meet_by_name(&mut sim, "Upper Girdle", "Lower Girdle");
    let named = good_stone(&sim, "after Upper Girdle meets Lower Girdle");
    let upper = named[sim.row("Upper Girdle")].mast;
    assert!(
        (upper - upper_before).abs() < 0.05,
        "the solver put Upper Girdle at {upper}, far from its {upper_before}"
    );

    // Step 3: the table is left to the solver.
    sim.edit_tier("Table", |form| {
        form.kind = 0;
        form.text.clear();
    });
    let unspecified = good_stone(&sim, "after the table is left to the solver");
    let table = unspecified[sim.row("Table")].mast;
    assert!(
        (table - table_before).abs() < 0.05,
        "the table landed at {table}, far from its {table_before}"
    );

    // Step 4: the rename changes no depth.
    sim.edit_tier("Lower Girdle", |form| form.name = "LG1".to_owned());
    let renamed = good_stone(&sim, "after the rename");
    for (before, after) in unspecified.iter().zip(&renamed) {
        assert!(
            (before.mast - after.mast).abs() < 1e-9,
            "a rename moved a depth"
        );
    }
}

/// Why the lessons start from the Standard Round Brilliant: on the Rich Teaching Design, naming
/// a facet for its only pavilion tier leaves the pavilion without an exact scale value, and an
/// unspecified table sinks to the girdle, far below its 0.30.
#[test]
fn the_rich_teaching_design_does_not_suit_the_solver_lessons() {
    let mut sim = Sim::start(&StartingState::Template(5));
    meet_by_name(&mut sim, "Pavilion Main", "Girdle");
    let error = sim
        .session
        .design
        .solve()
        .expect_err("the pavilion has no exact scale value left");
    assert!(
        error.to_string().contains("Pavilion has no anchor"),
        "{error}"
    );

    let mut sim = Sim::start(&StartingState::Template(5));
    sim.edit_tier("Table", |form| {
        form.kind = 0;
        form.text.clear();
    });
    let solved = sim
        .session
        .design
        .solve()
        .expect("the crown keeps Crown Main");
    let table = solved[sim.row("Table")].mast;
    assert!(table < 0.15, "the table landed at {table}");
}

fn millimetre_lessons() -> [Guide; 3] {
    let id = "tiers-meets-mm-targets";
    let catalog = GuideCatalog::new();
    let desktop = catalog.get(id).expect("registered lesson").clone();
    let web = |library| {
        catalog
            .web_guides(library)
            .into_iter()
            .find(|guide| guide.id == id)
            .expect("lesson offered on the web")
    };
    [
        desktop,
        web(WebLibrary::Available),
        web(WebLibrary::Unavailable),
    ]
}

#[test]
fn millimetre_sizing_requires_the_current_prescribed_girdle_width() {
    for guide in millimetre_lessons() {
        let step = &guide.steps[0];
        assert_eq!(step.title, "Give the stone a size");
        assert_eq!(step.waiting, "a girdle width of 6.5 mm");
        assert_eq!(
            step.perform,
            Some(Perform::Yield {
                girdle_diameter_mm: 6.5,
            })
        );

        let mut sim = Sim::start(&guide.starting_state);
        assert_eq!(sim.session.design.girdle_diameter_mm, None);
        assert!(!sim.met(&step.goal));
        for width in [Some(6.4), Some(6.5), Some(6.5001), None] {
            sim.apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: width,
            });
            assert_eq!(sim.met(&step.goal), width == Some(6.5), "{width:?}");
            assert_eq!(sim.met(&Goal::YieldApplied), width.is_some(), "{width:?}");
        }
    }
}

fn enter_target(sim: &mut Sim, name: &str, kind: i32, value: &str) {
    sim.edit_tier(name, |form| {
        form.kind = kind;
        value.clone_into(&mut form.text);
    });
    let mm = value.parse().expect("a plain millimetre value");
    assert_eq!(
        sim.session.design.tier_target(sim.row(name)),
        Some(targets::mm_target(kind, mm)),
        "{name}: saved {value}"
    );
}

#[test]
fn millimetre_steps_require_the_current_target_on_the_named_tier() {
    for guide in millimetre_lessons() {
        for (step, name, kind, value, other_kind, waiting) in [
            (
                &guide.steps[1],
                "Pavilion Main",
                3,
                "2.2",
                5,
                "a depth of 2.2 mm on Pavilion Main",
            ),
            (
                &guide.steps[2],
                "Table",
                5,
                "3.2",
                3,
                "a width of 3.2 mm on Table",
            ),
            (
                &guide.steps[3],
                "Girdle",
                4,
                "0.3",
                3,
                "a thickness of 0.3 mm on Girdle",
            ),
        ] {
            assert_eq!(step.waiting, waiting);
            assert_eq!(
                step.perform,
                Some(Perform::Tier(TierEntry::of(name).meets(kind, value)))
            );

            let mut sim = Sim::start(&guide.starting_state);
            sim.apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(6.5),
            });
            assert_eq!(sim.session.design.tier_target(sim.row(name)), None);
            assert!(!sim.met(&step.goal), "{name}: missing target");
            enter_target(&mut sim, "Crown Main", kind, value);
            assert!(!sim.met(&step.goal), "{name}: wrong tier");
            sim.undo();
            enter_target(&mut sim, name, other_kind, value);
            assert!(!sim.met(&step.goal), "{name}: wrong kind");
            enter_target(&mut sim, name, kind, "1.1");
            assert!(!sim.met(&step.goal), "{name}: wrong value");
            enter_target(&mut sim, name, kind, value);
            assert!(sim.met(&step.goal), "{name}: prescribed target");
            enter_target(&mut sim, name, kind, &format!("{value}001"));
            assert!(!sim.met(&step.goal), "{name}: edited value");
        }
    }
}

/// Even if a stale form saves the old scale value under the new Meets kind,
/// that alone must not finish the step.
#[test]
fn a_millimetre_step_waits_for_the_value_it_names() {
    let guide = guide_named("tiers-meets-mm-targets");
    let mut sim = Sim::start(&guide.starting_state);
    sim.apply(Edit::SetGirdleDiameterMm {
        girdle_diameter_mm: Some(6.5),
    });
    for (step, name, kind, kept, asked) in [
        (&guide.steps[1], "Pavilion Main", 3, "0.7", "2.2"),
        (&guide.steps[2], "Table", 5, "0.3", "3.2"),
        (&guide.steps[3], "Girdle", 4, "1", "0.3"),
    ] {
        sim.edit_tier(name, |form| {
            assert_eq!(form.kind, 2);
            assert_eq!(form.text, kept);
            form.kind = kind;
        });
        let old = kept.parse().expect("old scale value");
        assert_eq!(
            sim.session.design.tier_target(sim.row(name)),
            Some(targets::mm_target(kind, old))
        );
        assert!(
            !sim.met(&step.goal),
            "{name}: the old scale number {kept} saved as millimeters does not finish {:?}",
            step.title
        );
        enter_target(&mut sim, name, kind, asked);
        assert!(
            sim.met(&step.goal),
            "{name}: {asked} is the value the step names"
        );
    }
}

/// All three targets are stored and solve together with a finite mast for every tier.
#[test]
fn millimetre_targets_need_a_girdle_diameter() {
    let sim = walk(
        "tiers-meets-mm-targets",
        vec![
            act(|sim| {
                sim.apply(Edit::SetGirdleDiameterMm {
                    girdle_diameter_mm: Some(6.5),
                });
            }),
            act(|sim| targets::pick_and_type(sim, 1, "Pavilion Main", 3, "2.2")),
            act(|sim| targets::pick_and_type(sim, 2, "Table", 5, "3.2")),
            act(|sim| targets::pick_and_type(sim, 3, "Girdle", 4, "0.3")),
            read(),
        ],
    );
    let design = &sim.session.design;
    assert_eq!(
        design.tier_target(sim.row("Pavilion Main")),
        Some(TierTarget::DepthMm(2.2))
    );
    assert_eq!(
        design.tier_target(sim.row("Table")),
        Some(TierTarget::TableWidthMm(3.2))
    );
    assert_eq!(
        design.tier_target(sim.row("Girdle")),
        Some(TierTarget::GirdleThicknessMm(0.3))
    );
    // The three targets are settled together: the design solves, and every depth it found is a
    // number, so the lesson does not leave a stone that cannot be cut.
    let solved = design
        .solve()
        .unwrap_or_else(|error| panic!("the three targets do not solve: {error}"));
    assert!(
        solved.iter().all(|tier| tier.mast.is_finite()),
        "a depth the solver found is not a number"
    );
}

/// Makes `sim` the imported design of the adopt lesson's walk, as the perform walk's hand move
/// does (`crate::guide::tutorials::lesson_fixtures`): a Star tier added to the Rich Teaching
/// Design, and Crown Main, Star and Pavilion Main carrying the meet their file stated.
fn make_imported(sim: &mut Sim) {
    crate::guide::tutorials::lesson_fixtures::make_imported(&mut sim.session);
}

/// Adopt All needs two tiers to switch, and one adoption by hand is not the rest: a design
/// where Adopt All would switch one tier, and one where a single adopted tier leaves Adopt All
/// nothing to do, do not finish the adopt steps.
#[test]
fn a_single_adoption_does_not_finish_adopt_all() {
    let guide = guide_named("tiers-adopt-imported-meets");
    let mut sim = Sim::start(&guide.starting_state);
    make_imported(&mut sim);
    let star = sim.row("Star");
    // Star already follows the meet its file stated: Adopt All would switch only Crown Main.
    sim.session.design.tiers[star].constraint =
        MeetConstraint::MeetNamed(vec!["Girdle".to_owned()]);
    assert!(
        !sim.met(&guide.steps[0].goal),
        "Adopt All would switch one tier, so the design is not enough for the lesson"
    );
    // Both unadopted: Adopt All has two tiers to switch.
    sim.session.design.tiers[star].constraint = MeetConstraint::ScaleReference(0.6);
    assert!(
        sim.met(&guide.steps[0].goal),
        "Adopt All would switch Crown Main and Star"
    );
    // One tier adopted by hand: Adopt All still has work left.
    let crown = sim.row("Crown Main");
    assert!(
        sim.session
            .adopt_imported_meet(crown)
            .expect("the meet adopts")
    );
    assert!(
        !sim.met(&guide.steps[2].goal),
        "one adopted tier is not every imported meet"
    );
    assert_eq!(
        sim.session
            .adopt_all_imported_meets()
            .expect("the meets adopt"),
        1,
        "the Star was left to adopt"
    );
    assert!(
        sim.met(&guide.steps[2].goal),
        "Adopt All finishes the lesson"
    );

    // A design whose only imported meet is one tier: adopting it by hand leaves nothing for
    // Adopt All, and one adopted tier is still not every imported meet of the lesson.
    let mut single = Sim::start(&guide.starting_state);
    make_imported(&mut single);
    for name in ["Star", "Pavilion Main"] {
        let row = single.row(name);
        single.session.design.tiers[row].imported_meet = None;
    }
    let crown = single.row("Crown Main");
    assert!(
        single
            .session
            .adopt_imported_meet(crown)
            .expect("the meet adopts")
    );
    assert!(
        !single.met(&guide.steps[2].goal),
        "one adopted tier does not finish the last adopt step"
    );
}

/// The adopt lesson sends the learner to the guide's close button, not to Back, and says what
/// design it needs.
#[test]
fn the_adopt_lesson_says_how_to_leave_it() {
    let guide = guide_named("tiers-adopt-imported-meets");
    let why = &guide.steps[0].why;
    assert!(why.contains("close the guide"), "{why}");
    assert!(
        why.contains("at least two tiers that offer Adopt"),
        "the step says what design it needs: {why}"
    );
    assert!(!why.contains("Use Back"), "{why}");
}

#[test]
fn adopting_the_meets_an_imported_file_stated() {
    let sim = walk(
        "tiers-adopt-imported-meets",
        vec![
            // Opening a .asc file: every tier is pinned, and the file's own meet is kept aside.
            // The crown gets a third tier, so that it keeps a pinned depth (the Table) when the
            // two with a meet are adopted.
            act(|sim| {
                let mut star = sim.session.design.tiers[sim.row("Crown Main")].clone();
                star.name = "Star".to_owned();
                star.angle_deg = 27.0;
                let index = sim.session.design.tiers.len();
                sim.apply(Edit::AddTier { index, tier: star });
                for name in ["Crown Main", "Star", "Pavilion Main"] {
                    let row = sim.row(name);
                    sim.session.design.tiers[row].imported_meet =
                        Some(MeetConstraint::MeetNamed(vec!["Girdle".to_owned()]));
                }
            }),
            act(|sim| {
                // The pavilion has one tier: it is the pavilion's fixed depth, and its row
                // offers no Adopt.
                let pavilion = sim.row("Pavilion Main");
                let refused = sim
                    .session
                    .adopt_imported_meet(pavilion)
                    .expect_err("the pavilion's only depth stays pinned");
                assert_eq!(refused.reason, EditRefusal::LastFixedDepth);
                let row = sim.row("Crown Main");
                let adopted = sim
                    .session
                    .adopt_imported_meet(row)
                    .expect("the meet adopts");
                assert!(adopted, "Crown Main had a meet to adopt");
            }),
            act(|sim| {
                let adopted = sim
                    .session
                    .adopt_all_imported_meets()
                    .expect("the meets adopt");
                assert_eq!(adopted, 1, "the Star was left to adopt");
            }),
            read(),
        ],
    );
    // Every block still has a tier pinned to a depth: the pavilion its only tier, the crown the
    // Table, which had no meet to adopt.
    let design = &sim.session.design;
    for (name, stays_pinned) in [
        ("Pavilion Main", true),
        ("Table", true),
        ("Girdle", true),
        ("Crown Main", false),
        ("Star", false),
    ] {
        assert_eq!(
            matches!(
                design.tiers[sim.row(name)].constraint,
                MeetConstraint::ScaleReference(_)
            ),
            stays_pinned,
            "{name}"
        );
    }
}

#[test]
fn pinning_the_depth_the_solver_found() {
    let sim = walk(
        "tiers-pin-to-mast",
        vec![
            act(|sim| meet_by_name(sim, "Upper Girdle", "Lower Girdle")),
            act(|sim| {
                let row = sim.row("Upper Girdle");
                // The status strip says the stone is solved before Pin is offered, and Pin
                // freezes the depth that solve found.
                let before = good_stone(sim, "before the pin");
                let now = sim.tick();
                let pinned = sim
                    .session
                    .pin_tier_mast(row, before[row].mast, now)
                    .expect("the pin applies")
                    .expect("the tier was not pinned yet");
                assert!(
                    matches!(
                        pinned.replaced,
                        Some(crate::session::DepthRule::Meet(MeetConstraint::MeetNamed(
                            _
                        )))
                    ),
                    "the pin replaced the meet"
                );
                let after = good_stone(sim, "after the pin");
                for (was, is) in before.iter().zip(&after) {
                    assert!((was.mast - is.mast).abs() < 1e-9, "the pin moved a depth");
                }
            }),
            read(),
        ],
    );
    let upper = &sim.session.design.tiers[sim.row("Upper Girdle")];
    assert!(
        matches!(upper.constraint, MeetConstraint::ScaleReference(_)),
        "the tier is pinned: {:?}",
        upper.constraint
    );
}

/// The pin step needs a pin: the exact scale value the starting template gives Upper Girdle,
/// there at the start and back after undoing the meet, does not count as a pin.
#[test]
fn undoing_the_named_meet_does_not_count_as_a_pin() {
    let guide = guide_named("tiers-pin-to-mast");
    let step = &guide.steps[1];
    assert_eq!(step.title, "Pin the solved depth");
    let mut sim = Sim::start(&guide.starting_state);
    let upper = &sim.session.design.tiers[sim.row("Upper Girdle")];
    assert!(
        matches!(upper.constraint, MeetConstraint::ScaleReference(_)),
        "the template starts Upper Girdle on an exact scale value: {:?}",
        upper.constraint
    );
    assert!(
        !sim.met(&step.goal),
        "the template's own scale value is not a pin"
    );
    meet_by_name(&mut sim, "Upper Girdle", "Lower Girdle");
    assert!(sim.met(&guide.steps[0].goal), "the meet step is done");
    assert!(!sim.met(&step.goal), "a meet is not a pin");
    sim.undo();
    assert!(
        !sim.met(&step.goal),
        "undoing the meet leaves the template's scale value, not a pin"
    );
    assert!(!sim.met(&guide.steps[0].goal));
}

#[test]
fn picking_a_corner_cuts_the_table_to_it() {
    let sim = walk(
        "tiers-meets-pick-corner",
        vec![
            act(|sim| meet_unspecified(sim, "Table")),
            read(),
            act(|sim| pick_first_corner(sim, "Table")),
            read(),
        ],
    );
    let table = &sim.session.design.tiers[sim.row("Table")];
    assert!(
        matches!(table.constraint, MeetConstraint::MeetNamed(_)),
        "the pick names the facets of the corner: {:?}",
        table.constraint
    );
}

/// The lesson's Table has corners to choose from: something is cut before it, it is neither the
/// sizing tier nor the only anchor of its block, and a corner with a name for every tier at it
/// puts it at a positive depth.
#[test]
fn the_table_has_corners_to_pick_from() {
    let mut sim = Sim::start(&guide_named("tiers-meets-pick-corner").starting_state);
    meet_unspecified(&mut sim, "Table");
    let row = sim.row("Table");
    assert_eq!(sim.session.design.meet_pick_blocked(row), None);
    let corner = first_pickable_corner(&sim, "Table");
    assert!(
        corner.mast > 0.0,
        "the table is cut at a depth: {}",
        corner.mast
    );
}

/// A pick is one Undo step that brings back the way the tier met before it.
#[test]
fn a_pick_is_one_undo_step() {
    let mut sim = Sim::start(&guide_named("tiers-meets-pick-corner").starting_state);
    meet_unspecified(&mut sim, "Table");
    pick_first_corner(&mut sim, "Table");
    assert!(tier_has_meet_pick(&sim.session.design, "Table"));
    sim.undo();
    assert!(!tier_has_meet_pick(&sim.session.design, "Table"));
    let table = &sim.session.design.tiers[sim.row("Table")];
    assert_eq!(table.constraint, MeetConstraint::MeetExisting);
}

/// The goal is met for the tier that holds the pick and no other, and Clear takes it away while
/// the tier keeps its named facets.
#[test]
fn the_pick_goal_follows_the_picked_tier() {
    let mut sim = Sim::start(&guide_named("tiers-meets-pick-corner").starting_state);
    assert!(!tier_has_meet_pick(&sim.session.design, "Table"));
    meet_unspecified(&mut sim, "Table");
    pick_first_corner(&mut sim, "Table");
    let design = &sim.session.design;
    assert!(
        tier_has_meet_pick(design, " table "),
        "case and spaces do not matter"
    );
    assert!(!tier_has_meet_pick(design, "Star"));
    assert!(!tier_has_meet_pick(design, "No Such Tier"));

    let row = sim.row("Table");
    sim.session
        .clear_meet_pick(row)
        .expect("the clear applies")
        .expect("there was a pick to clear");
    assert!(!tier_has_meet_pick(&sim.session.design, "Table"));
    let table = &sim.session.design.tiers[sim.row("Table")];
    assert!(
        matches!(table.constraint, MeetConstraint::MeetNamed(_)),
        "Clear keeps the named facets: {:?}",
        table.constraint
    );
}
