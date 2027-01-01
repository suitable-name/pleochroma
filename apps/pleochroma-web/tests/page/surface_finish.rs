//! The Tier tab's Surface Finish section, the scratch ticks and the Faceting Machine: what a
//! pick stores, what a mark shows and what the machine changes.

use pleochroma_cut_core::design::{SurfaceFinish, SurfaceGrade, TierSurface};
use pleochroma_web::{
    FacetingMachineModel, PreferencesModel, SurfaceModel, TierTableModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, Model};

use crate::designs::{center_points_design, design_text, file_text, open};

/// The crown tier's row in the tier table.
const CROWN: usize = 3;
pub const GRADE_LIST: &str = "Surface Finish Grade of This Tier";
const FACET_FINISH: &str = "Finish of the Chosen Facet";

/// Selects the crown tier on the Tier tab of the Advanced interface.
pub fn load_crown(page: &Page) {
    page.ui()
        .global::<TierTableModel>()
        .invoke_select_tier(i32::try_from(CROWN).expect("a small table"));
    page.show_inspector_tab(0);
    page.wait_ms(300);
}

/// Picks `entry` in the list labelled `list`.
pub fn pick(page: &Page, list: &str, entry: &str) {
    page.scroll_into_view(list);
    page.click_control(list);
    page.click(entry);
    page.wait_ms(300);
}

pub fn surface(page: &Page) -> TierSurface {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    let design = &state.session.design;
    design.tier_surface(CROWN).cloned().expect("a surface")
}

/// The stored single-facet overrides as `(position, grade)`.
fn overrides(page: &Page) -> Vec<(f64, SurfaceGrade)> {
    surface(page)
        .facets
        .iter()
        .map(|(position, finish)| (*position, finish.grade))
        .collect()
}

fn undo_steps(page: &Page) -> usize {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.history().len_undo()
}

fn summary(page: &Page) -> String {
    page.ui().global::<SurfaceModel>().get_summary().to_string()
}

/// A grade, a ground facet and the wrapped
/// positions -72 and 96 of a 96 wheel each store one undo step with its words. Fails when the
/// browser matches positions by their bits, or keeps its own grade or menu order.
#[test]
fn grades_and_wrapped_facets_are_stored_one_step_each() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &file_text(&center_points_design(41.0)));
        load_crown(page);
        let original = design_text(page);
        let model = page.ui().global::<SurfaceModel>();
        assert_eq!(model.get_facet_labels().row_data(0), Some("0".into()));
        assert_eq!(model.get_facet_labels().row_data(2), Some("24".into()));

        pick(page, GRADE_LIST, "Commercial");
        assert_eq!(surface(page).finish.grade, SurfaceGrade::Commercial);
        assert_eq!(summary(page), "Commercial");
        assert_eq!(undo_steps(page), 1);

        pick(page, FACET_FINISH, "Ground (Fine)");
        assert_eq!(overrides(page), [(0.0, SurfaceGrade::GroundFine)]);
        assert_eq!(summary(page), "Commercial, 1 facet differs");
        assert_eq!(undo_steps(page), 2);

        // The chips of the desktop wrap; the section's callback takes the same positions.
        // Entry 6 is Ground (Fine), entry 0 Follow Tier.
        let crown = i32::try_from(CROWN).expect("a small table");
        model.invoke_facet_option_chosen(crown, -72.0, 6);
        page.wait_ms(300);
        assert_eq!(summary(page), "Commercial, 2 facets differ");
        assert_eq!(undo_steps(page), 3);
        model.invoke_facet_option_chosen(crown, 96.0, 0);
        page.wait_ms(300);
        assert_eq!(overrides(page), [(24.0, SurfaceGrade::GroundFine)]);
        assert_eq!(undo_steps(page), 4);

        for _ in 0..4 {
            page.press("Ctrl+Z");
            page.wait_ms(300);
        }
        assert_eq!(design_text(page), original);
    });
}

/// The ticks as the direction of each, `(0, 0)` for a dot without a tick.
fn ticks(page: &Page) -> Vec<(f32, f32)> {
    let model = page.ui().global::<SurfaceModel>();
    model
        .get_ticks()
        .iter()
        .map(|tick| (tick.x1 - tick.x0, tick.y1 - tick.y0))
        .collect()
}

fn long(tick: (f32, f32)) -> bool {
    tick.0.hypot(tick.1) > 0.5
}

/// Whether some tick of `a` points elsewhere than the one of `b` at its place.
fn turned(a: &[(f32, f32)], b: &[(f32, f32)]) -> bool {
    a.iter().zip(b).any(|(a, b)| {
        let lengths = a.0.hypot(a.1) * b.0.hypot(b.1);
        lengths > 0.0 && (a.0.mul_add(b.1, -(a.1 * b.0)) / lengths).abs() > 0.1
    })
}

pub fn open_machine(page: &Page, open: bool) {
    page.ui().global::<PreferencesModel>().set_dialog_open(open);
    page.wait_ms(300);
}

pub fn press(page: &Page, label: &str) {
    page.scroll_into_view(label);
    page.click_control(label);
    page.wait_ms(300);
}

/// The crown in a Commercial polish with its marks shown on the Solid view.
pub fn polished_crown(page: &Page) {
    page.click("Advanced Interface");
    let mut design = center_points_design(41.0);
    let crown = design.tier_ids[CROWN];
    design.tier_surfaces.insert(
        crown,
        TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::Commercial)),
    );
    open(page, &file_text(&design));
    page.click("Solid");
    page.wait_ms(500);
    load_crown(page);
    press(page, "Show Surface Finish");
}

/// A polish draws a tick on every mark, a ground finish a dot in
/// the ground tint. Fails when the browser draws ticks on a ground facet or tints it itself.
#[test]
fn a_ground_tier_has_dots_and_no_ticks() {
    Browser::new().page(|page| {
        polished_crown(page);
        let polished = ticks(page);
        assert!(!polished.is_empty(), "the crown faces the camera");
        assert!(polished.iter().copied().all(long), "{polished:?}");

        pick(page, GRADE_LIST, "Ground (Coarse)");
        let ground = ticks(page);
        assert_eq!(ground.len(), polished.len());
        assert!(!ground.iter().copied().any(long), "{ground:?}");
        let tints: Vec<slint::Color> = page
            .ui()
            .global::<SurfaceModel>()
            .get_ticks()
            .iter()
            .map(|tick| tick.tint)
            .collect();
        assert!(
            tints
                .iter()
                .all(|&tint| tint == slint::Color::from_rgb_u8(200, 60, 90)),
            "{tints:?}"
        );
    });
}

/// A Custom Angle is stored on the tier and
/// turns the ticks, and a mast to the side then leaves them; without it the mast turns them.
/// The machine's sentence, figure and sweep follow its controls. Fails when the browser keeps
/// its own direction rule or preset radii.
#[test]
fn the_custom_angle_holds_against_the_side_mast() {
    Browser::new().page(|page| {
        polished_crown(page);
        let crown = i32::try_from(CROWN).expect("a small table");
        let plain = ticks(page);

        open_machine(page, true);
        press(page, "Mast to the Side");
        let machine = page.ui().global::<FacetingMachineModel>();
        assert!((machine.get_mast_distance_mm() - 30.0).abs() < 1e-3);
        assert!(
            machine.get_angles_text().contains("fan out from"),
            "{}",
            machine.get_angles_text()
        );
        assert_eq!(machine.get_scratch_commands().matches('M').count(), 3);
        assert!(turned(&plain, &ticks(page)), "the mast turns the ticks");
        open_machine(page, false);

        press(page, "Custom Scratch Angle");
        let model = page.ui().global::<SurfaceModel>();
        assert_eq!(surface(page).finish.lap_deg, Some(0.0));
        assert_eq!(undo_steps(page), 1);
        let level = ticks(page);
        // The Angle slider's release.
        model.set_angle_deg(90.0);
        model.invoke_controls_changed(crown);
        page.wait_ms(300);
        assert_eq!(surface(page).finish.lap_deg, Some(90.0));
        assert_eq!(undo_steps(page), 2);
        let fixed = ticks(page);
        assert!(turned(&level, &fixed), "a quarter turn");

        open_machine(page, true);
        press(page, "Reset to the Plain Machine");
        assert!(
            machine.get_angles_text().contains("run 0 degrees"),
            "{}",
            machine.get_angles_text()
        );
        assert_eq!(ticks(page), fixed, "the tier's own angle");
        press(page, "Mast to the Side");
        assert_eq!(ticks(page), fixed, "the side mast too");

        // The sweep names on a 100 mm lap: 55 to 65 and 20 to 95 percent of the radius.
        for (name, inner, outer) in [("Narrow", 55.0, 65.0), ("Wide", 20.0, 95.0)] {
            press(page, name);
            assert!(
                (machine.get_sweep_inner_mm() - inner).abs() < 1e-3,
                "{name}"
            );
            assert!(
                (machine.get_sweep_outer_mm() - outer).abs() < 1e-3,
                "{name}"
            );
        }
        press(page, "Custom");
        assert_eq!(machine.get_sweep_preset(), 3);
        assert!(
            (machine.get_sweep_outer_mm() - 95.0).abs() < 1e-3,
            "radii kept"
        );
    });
}
