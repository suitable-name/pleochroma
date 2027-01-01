//! Meet picks through the real input handlers of the Solid view and the Tier form, and the
//! lesson's automatic pick.

use pleochroma_cut_core::{
    ConstraintTier, Design, PickCorner, PickedFacet, PreformSpec, ScheduleMeta, TierMeetPick,
    edit::Edit,
};
use pleochroma_editor::manipulate::{ScreenSize, project, target::camera_for_pose};
use pleochroma_solid::preview::{CameraPose, view::SOLID_MIN_ASPECT};
use pleochroma_web::{
    AppModel, GuideModel, InspectorModel, ManipulateModel, SolidModel, TierTableModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{design_text, file_text, open},
    drags::solid_tab,
};

/// Flat tier positions of the standard round brilliant.
const TABLE: usize = 0;
/// The girdle is cut first (pavilion and girdle before the crown, the table last).
const GIRDLE: usize = 4;
const UPPER_GIRDLE: usize = 3;
const LOWER_GIRDLE: usize = 6;

/// How far a ring may lie from the independently projected corner, in logical pixels.
const RING_TOLERANCE: f32 = 1.5;

/// The standard round brilliant, every tier pinned.
fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// The corners `tier` of `design` can be cut to.
fn corners(design: &Design, tier: usize) -> Vec<PickCorner> {
    let solved = design.solve().expect("the design solves");
    design
        .pick_corners(&solved, tier)
        .expect("the stone closes")
        .into_iter()
        .filter(|corner| corner.unnamed_tier.is_none())
        .collect()
}

/// Cuts `tier` of `design` to the first corner it can take.
fn pick(design: &mut Design, tier: usize) {
    let corner = corners(design, tier).remove(0);
    let edit = design.meet_pick_edit(tier, &corner).expect("a corner");
    design.apply_edit(edit).expect("the pick applies");
}

/// The brilliant with a met pick on the lower girdle and a lost one on the upper girdle (it
/// names an index-wheel position its tiers do not have).
fn two_picks() -> String {
    let mut design = brilliant();
    pick(&mut design, LOWER_GIRDLE);
    pick(&mut design, UPPER_GIRDLE);
    let facet = |index| PickedFacet {
        tier: design.tier_ids[TABLE + 2],
        index,
    };
    let broken = TierMeetPick {
        facets: [facet(1.0), facet(2.0), facet(3.0)],
    };
    design
        .apply_edit(Edit::SetTierMeetPick {
            index: UPPER_GIRDLE,
            pick: Some(broken),
        })
        .expect("a pick can keep a broken reference");
    file_text(&design)
}

fn select(page: &Page, tier: usize) {
    page.ui()
        .global::<TierTableModel>()
        .invoke_select_tier(i32::try_from(tier).expect("a small table"));
    page.wait_ms(300);
}

/// The stored pick of `tier`.
fn stored(page: &Page, tier: usize) -> Option<TierMeetPick> {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.design.tier_meet_pick(tier).copied()
}

/// Where the point of a corner lands in the Solid view, from the app's camera and the view's
/// size alone.
fn projected(page: &Page, corner: &PickCorner) -> Option<(f32, f32)> {
    let (_, _, width, height) = page.rect_of_id("SolidView::touch");
    let pose = {
        let app = page.app();
        CameraPose {
            yaw: app.view.yaw,
            pitch: app.view.pitch,
            distance: app.view.distance,
            roll: 0.0,
            pan: [0.0, 0.0],
        }
    };
    let camera = camera_for_pose(pose)?;
    // The Solid raster is never narrower than SOLID_MIN_ASPECT and is shown contained: in a
    // narrower view it fills the width, with equal bars above and below.
    let shown = height.min(width / SOLID_MIN_ASPECT);
    let at = project(
        &camera,
        corner.point.as_vec3(),
        ScreenSize::new(width, shown),
    )?;
    Some((at.x, at.y + (height - shown) / 2.0))
}

/// The pickable rings, as `(x, y)` in the view.
fn rings(page: &Page) -> Vec<(f32, f32)> {
    page.ui()
        .global::<ManipulateModel>()
        .get_pick_rings()
        .iter()
        .filter(|ring| ring.kind == 0)
        .map(|ring| (ring.x, ring.y))
        .collect()
}

/// The corners whose projection lies on the ring at `at`.
fn under<'a>(page: &Page, all: &'a [PickCorner], at: (f32, f32)) -> Vec<&'a PickCorner> {
    all.iter()
        .filter(|corner| {
            projected(page, corner)
                .is_some_and(|p| (p.0 - at.0).hypot(p.1 - at.1) <= RING_TOLERANCE)
        })
        .collect()
}

/// The brilliant on the Solid view from below, the lower girdle selected and the keyboard
/// focus on the stone's view.
fn ready_to_pick(page: &Page) {
    open(page, &file_text(&brilliant()));
    solid_tab(page);
    page.click_control("Bottom");
    let (_, _, width, height) = page.rect_of_id("SolidView::touch");
    page.click_at(page.view_point((width - 30.0, height * 0.5)));
    select(page, LOWER_GIRDLE);
}

fn pick_mode(page: &Page) -> bool {
    page.ui().global::<ManipulateModel>().get_pick_mode()
}

fn lit(page: &Page) -> i32 {
    page.ui().global::<ManipulateModel>().get_pick_lit()
}

fn cutoff(page: &Page) -> i32 {
    page.ui().global::<SolidModel>().get_tier_cutoff()
}

fn can_undo(page: &Page) -> bool {
    page.ui().global::<AppModel>().get_can_undo()
}

/// Fails when M does not enter, an arrow steps the wrong way or does not wrap,
/// Enter does not accept, or the accepted corner is not the lit ring's.
#[test]
fn m_arrows_and_return_cut_the_tier_to_the_lit_corner() {
    Browser::new().page(|page| {
        ready_to_pick(page);
        let before = design_text(page);
        let cut = cutoff(page);
        let all = corners(&brilliant(), LOWER_GIRDLE);

        page.press("m");
        page.wait_ms(300);
        assert!(pick_mode(page));
        assert_ne!(
            cutoff(page),
            cut,
            "the stone is shown as cut before the tier"
        );
        let count = page
            .ui()
            .global::<ManipulateModel>()
            .get_pick_rings()
            .row_count();
        assert!(count >= 3, "{count} rings");
        let last = i32::try_from(count - 1).expect("few rings");

        assert_eq!(lit(page), -1);
        for (key, expected) in [
            ("Right", 0),
            ("Right", 1),
            ("Down", 2),
            ("Left", 1),
            ("Up", 0),
            ("Left", last),
            ("Right", 0),
        ] {
            page.press(key);
            assert_eq!(lit(page), expected, "after {key}");
        }
        page.press("x");
        assert_eq!(lit(page), 0, "another key is ignored");
        assert!(pick_mode(page));

        let ring = page
            .ui()
            .global::<ManipulateModel>()
            .get_pick_rings()
            .row_data(0)
            .expect("the lit ring");
        assert_eq!(ring.kind, 0);
        let expected: Vec<TierMeetPick> = under(page, &all, (ring.x, ring.y))
            .iter()
            .map(|corner| corner.pick)
            .collect();
        page.press("Return");
        page.wait_ms(300);
        page.workers().finish_solves();
        assert!(!pick_mode(page));
        assert_eq!(cutoff(page), cut);
        let chosen = stored(page, LOWER_GIRDLE).expect("a pick");
        assert!(
            expected.iter().any(|pick| pick.same_corner(&chosen, 96)),
            "{chosen:?} is not the corner under the lit ring"
        );
        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(300);
        assert_eq!(design_text(page), before, "one undo step");
        assert!(!can_undo(page));
    });
}

/// Fails when Escape keeps the parked Cut slider or writes anything, and when the
/// pill does not enter the mode.
#[test]
fn the_pill_enters_and_escape_restores_without_an_edit() {
    Browser::new().page(|page| {
        ready_to_pick(page);
        let before = design_text(page);
        let cut = cutoff(page);
        page.click_control("Pick Meet");
        page.wait_ms(300);
        assert!(pick_mode(page));
        let (_, _, width, height) = page.rect_of_id("SolidView::touch");
        page.click_at(page.view_point((width - 30.0, height * 0.5)));
        assert!(pick_mode(page), "a click off every ring picks nothing");
        page.press("Right");
        page.press("Escape");
        page.wait_ms(300);
        assert!(!pick_mode(page));
        assert_eq!(cutoff(page), cut);
        assert_eq!(design_text(page), before);
        assert!(!can_undo(page));
    });
}

/// Fails when a ring is not drawn on its corner, when the click handler maps the
/// pointer differently from the rings, or when a drag counts as a click. Two window sizes.
#[test]
fn a_click_on_the_projected_corner_picks_it_and_a_drag_does_not() {
    for (width, height) in [(1280, 800), (1600, 1000)] {
        Browser::new().page(|page| {
            page.resize(width, height);
            ready_to_pick(page);
            let before = design_text(page);
            let all = corners(&brilliant(), LOWER_GIRDLE);
            page.click_control("Pick Meet");
            page.wait_ms(300);

            let start = rings(page)[0];
            let from = page.view_point(start);
            page.drag(from, (from.0 + 40.0, from.1 + 30.0));
            page.wait_ms(300);
            assert!(pick_mode(page), "a drag is no click");
            assert_eq!(design_text(page), before);

            let published = rings(page);
            assert_ne!(published.len(), 0);
            for &ring in &published {
                assert!(
                    !under(page, &all, ring).is_empty(),
                    "no corner projects to the ring at {ring:?}"
                );
            }
            let corner = under(page, &all, published[0])[0];
            let at = projected(page, corner).expect("in view");
            page.click_at(page.view_point(at));
            page.wait_ms(300);
            page.workers().finish_solves();
            assert!(!pick_mode(page), "{width}x{height}");
            let chosen = stored(page, LOWER_GIRDLE).expect("a pick");
            assert!(
                under(page, &all, at)
                    .iter()
                    .any(|corner| corner.pick.same_corner(&chosen, 96)),
                "{width}x{height}: {chosen:?}"
            );
        });
    }
}

/// The refusal. Fails when a tier nothing is cut before can enter pick mode.
#[test]
fn a_tier_that_cannot_take_a_pick_refuses() {
    Browser::new().page(|page| {
        ready_to_pick(page);
        // Nothing is cut before the first tier of the cutting order.
        select(page, GIRDLE);
        let tools = page.ui().global::<ManipulateModel>();
        assert!(!tools.get_pick_available());
        assert_ne!(tools.get_pick_blocked_reason().as_str(), "");
        page.press("m");
        page.wait_ms(300);
        assert!(!pick_mode(page));
    });
}

/// Fails when the row shows another tier's state, when Clear takes another tier's
/// pick (or index 0), when Cancel Pick edits, or when a tier or form without a meet keeps a
/// stale row.
#[test]
fn the_meet_point_row_and_clear_act_on_the_loaded_tier() {
    Browser::new().page(|page| {
        open(page, &two_picks());
        solid_tab(page);
        // The meet point row lies far down the Tier tab.
        page.show_inspector_tab(0);
        let form = page.ui().global::<InspectorModel>();
        let lower = stored(page, LOWER_GIRDLE);
        assert!(lower.is_some() && stored(page, UPPER_GIRDLE).is_some());

        select(page, LOWER_GIRDLE);
        assert_eq!(form.get_meet_pick_tier(), 6);
        assert_eq!(form.get_meet_pick_state(), 1, "met");
        assert!(form.get_meet_pick_chip().contains("Girdle"));
        assert!(page.has("Pick Meet Point"));
        assert!(page.has("Clear Picked Meet Point"));

        select(page, UPPER_GIRDLE);
        assert_eq!(form.get_meet_pick_tier(), 3);
        assert_eq!(form.get_meet_pick_state(), 4, "lost");
        assert_eq!(form.get_meet_pick_chip().as_str(), "corner lost");
        assert_ne!(form.get_meet_pick_note().as_str(), "");
        assert!(page.has("Pick Meet Point Again"));

        // Picking, and leaving it again without an edit.
        select(page, LOWER_GIRDLE);
        let before = design_text(page);
        page.scroll_into_view("Pick Meet Point");
        page.click("Pick Meet Point");
        page.wait_ms(300);
        assert!(pick_mode(page));
        assert!(page.has("Picking in the view..."));
        assert!(!page.has("Clear Picked Meet Point"));
        page.scroll_into_view("Cancel Pick");
        page.click("Cancel Pick");
        page.wait_ms(300);
        assert!(!pick_mode(page));
        assert_eq!(design_text(page), before);

        select(page, UPPER_GIRDLE);
        page.scroll_into_view("Clear Picked Meet Point");
        page.click("Clear Picked Meet Point");
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(300);
        assert_eq!(stored(page, UPPER_GIRDLE), None);
        assert_eq!(stored(page, LOWER_GIRDLE), lower, "the other pick stays");
        assert_eq!(form.get_meet_pick_state(), 0);
        assert!(!page.has("Clear Picked Meet Point"));
        assert_eq!(
            page.toasts().last().map(|toast| toast.message.clone()),
            Some("Upper Girdle no longer has a picked corner.".to_owned())
        );
        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(300);
        assert_eq!(design_text(page), before, "one undo step");
        assert_eq!(form.get_meet_pick_state(), 4);

        // An explicit scale has no corner, and an unsaved tier is not the row's tier.
        select(page, TABLE);
        assert!(!page.has("Clear Picked Meet Point"));
        assert!(!page.has("Meet Point"));
        select(page, LOWER_GIRDLE);
        assert!(page.has("Meet Point"));
        form.invoke_new_tier();
        page.wait_ms(300);
        assert!(!page.has("Meet Point"));
    });
}

/// Starts the pick-corner lesson and walks to its "Pick the corner" step.
fn reach_the_pick_step(page: &Page) {
    let guide = page.ui().global::<GuideModel>();
    guide.invoke_start_guide("tiers-meets-pick-corner".into());
    page.wait_ms(500);
    page.workers().finish_solves();
    for _ in 0..10 {
        if guide.get_current().title == "Pick the corner" {
            page.wait_ms(500);
            return;
        }
        guide.invoke_go_on();
        page.wait_ms(3000);
        page.workers().finish_solves();
        page.wait_ms(2000);
    }
    panic!("the lesson never reached the pick step");
}

fn table_has_a_pick(page: &Page) -> bool {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    let design = &state.session.design;
    design
        .tiers
        .iter()
        .position(|tier| tier.name == "Table")
        .is_some_and(|at| design.tier_meet_pick(at).is_some())
}

/// The control. Fails when an uninterrupted automatic pick does not cut the table to
/// a corner, once.
#[test]
fn an_uninterrupted_automatic_pick_cuts_the_tier_once() {
    Browser::new().page(|page| {
        reach_the_pick_step(page);
        assert!(!table_has_a_pick(page));
        let before = design_text(page);
        page.ui().global::<GuideModel>().invoke_go_on();
        page.wait_ms(1000);
        page.workers().finish_solves();
        page.wait_ms(7000);
        assert!(table_has_a_pick(page));
        assert!(!pick_mode(page));
        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(300);
        assert_eq!(design_text(page), before, "one undo step");
    });
}

/// Fails when the poll of a cancelled automatic pick clicks, or times out, the pick
/// mode the learner armed again before its first tick.
#[test]
fn a_cancelled_automatic_pick_leaves_the_next_session_alone() {
    Browser::new().page(|page| {
        reach_the_pick_step(page);
        let before = design_text(page);
        page.ui().global::<GuideModel>().invoke_go_on();
        assert!(pick_mode(page), "the recipe armed pick mode");
        let tools = page.ui().global::<ManipulateModel>();
        for on in [false, true] {
            tools.set_pick_mode(on);
            tools.invoke_pick_toggled();
        }
        page.wait_ms(8000);
        page.workers().finish_solves();
        page.wait_ms(500);
        assert!(pick_mode(page), "the learner's session is still armed");
        assert!(!rings(page).is_empty(), "and it has corners to click");
        assert_eq!(design_text(page), before);
        assert!(!table_has_a_pick(page));
    });
}

/// Arms the automatic pick with the camera under the stone, where no corner of the table
/// shows.
fn go_on_without_rings(page: &Page) {
    reach_the_pick_step(page);
    solid_tab(page);
    page.click_control("Bottom");
    page.wait_ms(300);
    page.ui().global::<GuideModel>().invoke_go_on();
    assert!(pick_mode(page), "the recipe armed pick mode");
}

fn error_toasts(page: &Page) -> usize {
    page.toasts()
        .iter()
        .filter(|toast| toast.kind == "error")
        .count()
}

/// Fails when an automatic pick that finds no ring stays armed past its 60 polls of
/// 100 ms, edits, reports an error, or goes on to touch the session armed after it.
#[test]
fn an_automatic_pick_without_a_ring_times_out_its_own_session_only() {
    Browser::new().page(|page| {
        go_on_without_rings(page);
        let before = design_text(page);
        let undo = can_undo(page);
        let errors = error_toasts(page);
        page.wait_ms(5000);
        assert!(rings(page).is_empty(), "no corner shows from below");
        assert!(pick_mode(page), "still waiting after 50 polls");
        page.wait_ms(1500);
        assert!(!pick_mode(page), "off after 60 polls");
        assert_eq!(design_text(page), before);
        assert_eq!(can_undo(page), undo);
        assert_eq!(error_toasts(page), errors);

        page.click_control("Pick Meet");
        page.wait_ms(8000);
        assert!(pick_mode(page), "the next session stays");
        assert_eq!(design_text(page), before);
    });
}

/// Fails when the timeout of a cancelled automatic pick turns off the pick mode the
/// learner armed again, which has no ring either.
#[test]
fn a_cancelled_pick_without_a_ring_does_not_time_out_the_next_session() {
    Browser::new().page(|page| {
        go_on_without_rings(page);
        let before = design_text(page);
        // Cancel and arm again with the pill, before the first poll.
        page.click_control("Pick Meet");
        assert!(!pick_mode(page));
        page.click_control("Pick Meet");
        assert!(pick_mode(page));
        page.wait_ms(8000);
        assert_eq!(rings(page).len(), 0);
        assert!(pick_mode(page), "the learner's session is still armed");
        assert_eq!(design_text(page), before);
    });
}

/// Fails when the poll writes a pick after the design changed under it.
#[test]
fn an_automatic_pick_does_nothing_to_a_changed_design() {
    Browser::new().page(|page| {
        reach_the_pick_step(page);
        page.ui().global::<GuideModel>().invoke_go_on();
        assert!(pick_mode(page));
        page.ui().global::<AppModel>().invoke_undo();
        let changed = design_text(page);
        page.wait_ms(8000);
        page.workers().finish_solves();
        page.wait_ms(500);
        assert!(!table_has_a_pick(page));
        assert_eq!(design_text(page), changed);
    });
}

/// Fails when the poll acts after the learner left the step that asked for it.
#[test]
fn an_automatic_pick_does_nothing_once_its_step_is_left() {
    Browser::new().page(|page| {
        reach_the_pick_step(page);
        let before = design_text(page);
        let guide = page.ui().global::<GuideModel>();
        guide.invoke_go_on();
        assert!(pick_mode(page));
        guide.invoke_back();
        page.wait_ms(8000);
        page.workers().finish_solves();
        page.wait_ms(500);
        assert!(!table_has_a_pick(page));
        assert_eq!(design_text(page), before);
    });
}
