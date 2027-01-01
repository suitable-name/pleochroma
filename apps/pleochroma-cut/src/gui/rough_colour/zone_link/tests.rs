//! What the planner's 3D view does with the wizard, over a wizard on a shown fit.

use super::*;
use crate::gui::rough_colour::wizard::{
    actions::{locate_changed, plan_saved, refresh_from_planner},
    host::{STEP_RUNNING, close},
    state::DragRefusal,
    steps::Step,
    test_fixtures::{Planner, context, cylinder_state, shown_fit_state, wizard},
    view_model::push_all,
};
use glam::DVec3;
use pleochroma::optics::zoning::ZoneShape;
use pleochroma_cut_core::rough_plan::colour_fit::zones::ZoneParameter;
use pleochroma_cut_ui_units::on_ui_thread;
use slint::Model as _;
use std::sync::{Arc, atomic::AtomicBool};

/// Sets the outer radius of zone 1.
fn radius(value: f64) -> ZoneEdit {
    ZoneEdit::SetParameter {
        zone: 1,
        parameter: ZoneParameter::ROut,
        value,
    }
}

/// A ray straight down from above the point `(x, y)` of the cube.
fn ray_from(x: f64, y: f64) -> MeshRay {
    MeshRay {
        origin: DVec3::new(x, y, 20.0),
        dir: DVec3::NEG_Z,
    }
}

#[test]
fn a_drag_in_the_planner_closes_compare_and_accept() {
    on_ui_thread(|| {
        let host = wizard(&Planner::default(), shown_fit_state());
        push_all(&host);
        let w = &host.window;
        let open = |row| w.get_step_ok().row_data(row);
        let shown = || {
            assert_eq!((open(6), open(7)), (Some(true), Some(true)));
            assert_eq!(w.get_next_hint().as_str(), "Next: Compare.");
            assert!(w.get_fit_rows().row_count() > 0);
        };
        shown();

        assert!(drag_to(&radius(3.5)).is_err(), "no drag under way");
        shown();

        assert_eq!(drag_begin(), Ok(()));
        assert_eq!(drag_to(&radius(3.5)), Ok(()));
        assert_eq!((open(6), open(7)), (Some(false), Some(false)));
        assert_eq!(w.get_next_hint().as_str(), "Run the fit first.");
        assert_eq!(w.get_fit_rows().row_count(), 0);

        assert_eq!(drag_to(&radius(4.0)), Ok(()));
        let row = w.get_zone_rows().row_data(1).expect("zone 1");
        assert!(row.summary.contains("outer radius 4"), "{}", row.summary);

        assert!(drag_end());
        assert_eq!(host.state.borrow().zone_undo.len(), 1);
        assert!(!drag_end());
    });
    on_ui_thread(|| {
        assert_eq!(drag_to(&radius(3.5)), Ok(()));
        assert!(!drag_end());
    });
}

#[test]
fn a_brush_click_in_the_planner_closes_compare_and_accept() {
    on_ui_thread(|| {
        let mut state = shown_fit_state();
        state.step = Step::Surfaces;
        let host = wizard(&Planner::default(), state);
        push_all(&host);
        let w = &host.window;
        let open = |row| w.get_step_ok().row_data(row);
        let painted = || host.state.borrow().windows.len();
        let (hit, miss) = (ray_from(1.0, -1.0), ray_from(50.0, 0.0));

        w.set_paint_mode(1);
        assert_eq!(mesh_click(&hit), MeshClick::NotUsed, "the window is hidden");
        assert_eq!(painted(), 0);

        w.show().expect("a window");
        assert_eq!(mesh_click(&miss), MeshClick::Used);
        assert_eq!(painted(), 0);
        assert_eq!(open(6), Some(true));
        let before = w.get_windows_text();

        assert_eq!(mesh_click(&hit), MeshClick::Used);
        assert!(painted() > 0);
        assert_eq!((open(6), open(7)), (Some(false), Some(false)));
        assert_ne!(w.get_windows_text(), before);

        w.set_paint_mode(0);
        assert_eq!(mesh_click(&hit), MeshClick::NotUsed, "no paint mode");

        w.set_paint_mode(1);
        host.state.borrow_mut().context = None;
        assert_eq!(mesh_click(&hit), MeshClick::NotUsed, "no rough");
    });
    on_ui_thread(|| {
        assert_eq!(mesh_click(&ray_from(1.0, -1.0)), MeshClick::NotUsed);
    });
}

#[test]
fn a_brush_click_during_a_step_has_a_reason() {
    on_ui_thread(|| {
        let mut state = shown_fit_state();
        state.step = Step::Surfaces;
        let host = wizard(&Planner::default(), state);
        host.window.set_paint_mode(1);
        host.window.show().expect("a window");
        assert!(
            host.state
                .borrow_mut()
                .begin_job(1, Arc::new(AtomicBool::new(false)))
        );

        assert_eq!(
            mesh_click(&ray_from(1.0, -1.0)),
            MeshClick::Refused(STEP_RUNNING)
        );
        assert!(host.state.borrow().windows.is_empty());

        for (click, used, reason) in [
            (MeshClick::NotUsed, false, None),
            (MeshClick::Used, true, None),
            (MeshClick::Refused(STEP_RUNNING), true, Some(STEP_RUNNING)),
        ] {
            assert_eq!(click.is_used(), used, "{click:?}");
            assert_eq!(click.refusal(), reason, "{click:?}");
        }
    });
}

#[test]
fn the_planner_and_a_handle_drag_take_the_typed_numbers_too() {
    const SENTENCE: &str = "The softness is not a number.";
    on_ui_thread(|| {
        let planner = Planner::default();
        let host = wizard(&planner, cylinder_state());
        host.window.show().expect("a window");
        let geometry_softness = || {
            host.state
                .borrow()
                .geometry
                .as_ref()
                .map_or(0.0, |g| g.boundary_softness_mm)
        };
        let outer = || match host.state.borrow().geometry.as_ref().expect("zones").zones[0].shape {
            ZoneShape::CoaxialCylinder { r_out, .. } => r_out,
            _ => panic!("a cylinder"),
        };

        host.window.set_softness_text("0.5".into());
        assert_eq!(drag_begin(), Ok(()));
        let origin = host.state.borrow().drag_origin.clone().expect("a drag");
        let held = origin.geometry.map(|g| g.boundary_softness_mm);
        assert_eq!(held, Some(0.5));
        assert!(!drag_end());
        assert!((geometry_softness() - 0.5).abs() < f32::EPSILON);
        assert_eq!(host.state.borrow().zone_undo.len(), 1);

        host.window.set_softness_text("abc".into());
        assert_eq!(drag_begin(), Err(SENTENCE.to_owned()));
        assert!(host.state.borrow().drag_origin.is_none());
        assert_eq!(host.window.get_error_text().as_str(), SENTENCE);
        assert!(drag_to(&radius(4.0)).is_err());
        assert!((outer() - 3.0).abs() < 1e-12);

        let kept = |what: &str| {
            assert_eq!(host.window.get_error_text().as_str(), SENTENCE, "{what}");
            assert_eq!(host.window.get_softness_text().as_str(), "abc", "{what}");
            assert!((geometry_softness() - 0.5).abs() < f32::EPSILON, "{what}");
        };
        planner.context.replace(Some(context(1, None)));
        host.state.borrow_mut().context = Some(context(1, None));
        refresh_from_planner(&host, None);
        kept("refresh");

        planner.context.replace(Some(context(1, Some(7))));
        plan_saved(&host);
        kept("plan saved");
        let plan = host.state.borrow().context.as_ref().and_then(|c| c.plan_id);
        assert_eq!(plan, Some(7));

        locate_changed(&host);
        kept("locate");
    });
}

#[test]
fn a_drag_that_a_step_ended_says_so_in_the_planner() {
    on_ui_thread(|| {
        let host = wizard(&Planner::default(), shown_fit_state());
        let outer = || match host.state.borrow().geometry.as_ref().expect("zones").zones[0].shape {
            ZoneShape::CoaxialCylinder { r_out, .. } => r_out,
            _ => panic!("a cylinder"),
        };
        assert_eq!(drag_begin(), Ok(()));
        assert_eq!(drag_to(&radius(3.5)), Ok(()));
        assert!(
            host.state
                .borrow_mut()
                .begin_job(1, Arc::new(AtomicBool::new(false)))
        );
        assert_eq!(
            drag_to(&radius(4.0)),
            Err(DragRefusal::StepRunning.to_string())
        );
        host.state.borrow_mut().job = None;
        assert_eq!(drag_to(&radius(4.0)), Err(DragRefusal::NoDrag.to_string()));
        close();
        assert_eq!(drag_to(&radius(4.0)), Ok(()), "no wizard, nothing to say");
        assert!((outer() - 3.5).abs() < 1e-12);
    });
}
