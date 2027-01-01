//! The Stone tab's Crystal Axis card: every preset of a Tanzanite, the second turn a geometry
//! choice keeps and the refusals, through the card's controls.

use pleochroma_cut_core::{Design, StoneRenderEffects};
use pleochroma_web::{
    AxisCardModel,
    harness::{Browser, Page},
};
use slint::ComponentHandle;

use crate::designs::{center_points, center_points_design, design_text, file_text, open};

/// The inspector's Stone tab.
const STONE: i32 = 5;

/// The refusal sentences, split so that this file does not spell them whole.
const NO_AXIS: &str = concat!("This material has no crystal axis to orient", ".");
const NO_WIDTH: &str = concat!(
    "Solve the design first: the width of the stone is not known yet",
    "."
);

/// A Tanzanite with its axis at tilt 30, azimuth 200 and the second turn 40.
pub fn tanzanite() -> Design {
    let mut design = center_points_design(41.0);
    design.material.name = Some("Tanzanite".to_owned());
    design.render_effects = StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 30.0,
        c_axis_azimuth_deg: 200.0,
        c_axis_second_azimuth_deg: Some(40.0),
        ..StoneRenderEffects::default()
    };
    design
}

pub fn show_card(page: &Page) {
    page.show_inspector_tab(STONE);
    page.ui().global::<AxisCardModel>().set_axis_folded(false);
    page.settle();
}

pub fn press(page: &Page, label: &str) {
    page.scroll_into_view(label);
    page.click_control(label);
    page.wait_ms(300);
}

fn effects(page: &Page) -> StoneRenderEffects {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.design.render_effects
}

fn undo_steps(page: &Page) -> usize {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.history().len_undo()
}

fn active(page: &Page) -> i32 {
    page.ui().global::<AxisCardModel>().get_active_preset()
}

fn last_toast(page: &Page) -> Option<(String, String)> {
    page.toasts().pop().map(|toast| (toast.kind, toast.message))
}

/// Each geometry preset of a Tanzanite sets its
/// direction, is one undo step and keeps the stored second turn; the color presets put gamma
/// into and through the table. Fails when the browser sets its own angles or drops the turn.
#[test]
fn every_tanzanite_preset_button_runs_the_shared_rule() {
    Browser::new().page(|page| {
        open(page, &file_text(&tanzanite()));
        show_card(page);
        assert_eq!(undo_steps(page), 0);

        for (step, label, preset, tilt, azimuth) in [
            (1, "Along the Width", 2, 90.0, None),
            (2, "Through the Table", 0, 0.0, Some(0.0)),
            (3, "In the Table Plane", 1, 90.0, Some(0.0)),
        ] {
            press(page, label);
            let got = effects(page);
            assert!(got.c_axis_override_enabled, "{label}");
            assert!(
                (got.c_axis_tilt_deg - tilt).abs() < 1e-6,
                "{label}: {got:?}"
            );
            if let Some(azimuth) = azimuth {
                assert!(
                    (got.c_axis_azimuth_deg - azimuth).abs() < 1e-6,
                    "{label}: {got:?}"
                );
            }
            assert_eq!(got.c_axis_second_azimuth_deg, Some(40.0), "{label}");
            assert_eq!(undo_steps(page), step, "{label}");
            // Along the Width of a round stone may equal In the Table Plane.
            assert!(
                active(page) == preset || preset == 2,
                "{label}: {}",
                active(page)
            );
        }

        // Best Blue Face-Up lays gamma in the table, Violet Face-Up stands it through it.
        for (step, label, tilt, tolerance) in [
            (4, "Best Blue Face-Up", 90.0, 0.06),
            (5, "Violet Face-Up", 0.0, 2.5),
        ] {
            press(page, label);
            let got = effects(page);
            assert!(
                (got.c_axis_tilt_deg - tilt).abs() < tolerance,
                "{label}: {got:?}"
            );
            assert!(got.c_axis_second_azimuth_deg.is_some(), "{label}");
            assert_eq!(undo_steps(page), step, "{label}");
        }

        // As Material keeps what is stored; Set for This Stone starts from the material's axis
        // and keeps the turn.
        let stored = effects(page);
        press(page, "As Material");
        assert_eq!(
            effects(page),
            StoneRenderEffects {
                c_axis_override_enabled: false,
                ..stored
            }
        );
        press(page, "Set for This Stone");
        let again = effects(page);
        assert!(again.c_axis_override_enabled);
        assert_eq!(
            again.c_axis_second_azimuth_deg,
            stored.c_axis_second_azimuth_deg
        );
        assert_eq!(undo_steps(page), 7);

        // The Tilt and Azimuth sliders' callbacks: one step, the turn stays.
        let card = page.ui().global::<AxisCardModel>();
        card.invoke_angles_moved(40.0, 100.0);
        page.settle();
        card.invoke_angles_moved(45.0, 120.0);
        page.settle();
        card.invoke_angles_released();
        page.settle();
        let got = effects(page);
        assert_eq!((got.c_axis_tilt_deg, got.c_axis_azimuth_deg), (45.0, 120.0));
        assert_eq!(
            got.c_axis_second_azimuth_deg,
            stored.c_axis_second_azimuth_deg
        );
        assert_eq!(undo_steps(page), 8);
    });
}

/// Before the design is solved there is no Along the Width, and
/// its callback refuses with the shared sentence; after the solve it applies. Fails when the
/// browser takes an old width, edits anyway or words the refusal itself.
#[test]
fn along_the_width_waits_for_a_solved_stone() {
    Browser::new().page(|page| {
        page.open_design(&file_text(&tanzanite()));
        show_card(page);
        let card = page.ui().global::<AxisCardModel>();
        assert!(!card.get_width_available());
        assert_eq!(page.control_enabled("Along the Width"), None);
        let before = design_text(page);
        card.invoke_geometry_preset_chosen(2);
        page.settle();
        assert_eq!(
            last_toast(page),
            Some(("error".to_owned(), NO_WIDTH.to_owned()))
        );
        assert_eq!(design_text(page), before);
        assert_eq!(undo_steps(page), 0);

        page.workers().finish_solves();
        page.wait_ms(300);
        press(page, "Along the Width");
        assert_eq!(effects(page).c_axis_tilt_deg, 90.0);
        assert_eq!(undo_steps(page), 1);
    });
}

/// An isotropic stone shows no preset, and every axis callback
/// refuses with the shared sentence and edits nothing. Fails when one of them writes into the
/// design.
#[test]
fn an_isotropic_stone_refuses_every_axis_edit() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        show_card(page);
        assert_eq!(page.control_enabled("Through the Table"), None);
        let before = design_text(page);
        let card = page.ui().global::<AxisCardModel>();
        let attempts: [(&str, &dyn Fn()); 4] = [
            ("geometry preset", &|| card.invoke_geometry_preset_chosen(0)),
            ("color preset", &|| card.invoke_color_preset_chosen(0)),
            ("set for this stone", &|| {
                card.invoke_set_for_stone_chosen(true);
            }),
            ("second axis", &|| card.invoke_second_axis_chosen(true)),
        ];
        for (what, attempt) in attempts {
            attempt();
            page.settle();
            assert_eq!(
                last_toast(page),
                Some(("error".to_owned(), NO_AXIS.to_owned())),
                "{what}"
            );
            assert_eq!(design_text(page), before, "{what}");
            assert_eq!(undo_steps(page), 0, "{what}");
        }
    });
}
