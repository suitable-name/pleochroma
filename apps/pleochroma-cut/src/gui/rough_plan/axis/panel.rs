//! The Crystal Axis panel of the rough: Unknown or Set, the angles, and the ways to find the
//! axis (Align to Face, Align to Edge, Fit to Crystal Length, From Color Zones).
//!
//! The axis is part of the rough model (`RoughModel::orientation`), so every change is one step
//! of the shape undo stack like any other edit of the rough. A drag on the axis in the 3D view
//! changes it live and counts as one step when the pointer goes up (`view::axis_gizmo`).
//!
//! The pure half (how a typed field changes the orientation, the notes, the warning that the axis
//! or the rules changed since planning) is tested here; the window half reads and writes the
//! session and the `RoughPlanModel` fields.

use super::{PickMode, material};
use crate::{
    RoughPlanModel,
    gui::{
        rough_plan::{
            editing,
            host::{Host, on_idle_host},
            settle::{self, settle_or_answer, show_text},
            view, zoning_hooks,
        },
        tutorial_events::raise_weak,
    },
};
use pleochroma::optics::{materials::OpticalCharacter, zoning::ZonedAbsorption};
use pleochroma_cut_core::{
    crystal_axis::{CrystalOrientation, orientation_sentence_for_character},
    material::is_biaxial,
    rough_plan::{
        RoughModel,
        orientation::{fit_to_crystal_length_of, orientation_from_color_zones},
    },
};
use pleochroma_editor::{
    crystal_axis::has_crystal_axis,
    guide::viewing_events::ROUGH_AXIS_SET,
    rough_planner::{
        axis::panel::{
            FIELD_AZIMUTH, FIELD_TILT, changed_since_planning, edited_orientation, fit_note,
            number,
        },
        problem::FieldProblem,
        typed::ShownText,
    },
};
use slint::{ComponentHandle, SharedString};
use std::rc::Rc;

/// The ids of the three fields, in the order of their numbers: what a refused text is marked by.
const FIELD_IDS: [&str; 3] = ["axis-tilt", "axis-turn", "axis-second"];

/// Registers the axis panel's callbacks.
pub(super) fn setup(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    model.on_axis_make_set(|| on_idle_host(make_set));
    model.on_axis_unknown(|| on_idle_host(make_unknown));
    model.on_axis_edit(|field, text| on_idle_host(|host| edit_field(host, field, &text)));
    model.on_axis_pick_start(|kind| on_idle_host(|host| pick_start(host, kind)));
    model.on_axis_fit_length(|| on_idle_host(fit_length));
    model.on_axis_from_zones(|| on_idle_host(from_zones));
}

/// Makes the axis a plain one along the rough's Y axis (the starting point to edit from).
fn make_set(host: &Rc<Host>) {
    if !settle_or_answer(host) {
        return;
    }
    if host.session.borrow().history.model.orientation.is_none() {
        apply_orientation(
            host,
            Some(CrystalOrientation::from_angles(0.0, 0.0, None)),
            None,
        );
    }
}

/// Unknown: the rough has no Crystal Axis.
fn make_unknown(host: &Rc<Host>) {
    if settle_or_answer(host) {
        apply_orientation(host, None, None);
    }
}

/// Makes `orientation` the rough's Crystal Axis as one undo step, shows `note` under the panel,
/// ends any pick, and mirrors it all into the window.
pub(in crate::gui::rough_plan) fn apply_orientation(
    host: &Rc<Host>,
    orientation: Option<CrystalOrientation>,
    note: Option<(String, i32)>,
) {
    {
        let mut session = host.session.borrow_mut();
        session.history.model.orientation = orientation;
        session.history.commit();
        session.after_history();
        session.axis.note = note;
        session.axis.pick = PickMode::Off;
    }
    editing::push_history_flags(host);
    super::sync(host);
    view::redraw(host);
    if orientation.is_some() {
        // A tutorial step may wait for the rough's axis to be set.
        raise_weak(&host.main, ROUGH_AXIS_SET);
    }
}

/// Sets the axis while a drag in the 3D view is under way: no undo step yet, the angles, the
/// sentence and the view follow. Everything else in the panel waits for the end of the drag.
pub(in crate::gui::rough_plan) fn set_live(host: &Rc<Host>, orientation: CrystalOrientation) {
    host.session.borrow_mut().history.model.orientation = Some(orientation);
    let model = host.window.global::<RoughPlanModel>();
    let biaxial = model.get_axis_biaxial();
    push_angles(
        &model,
        &mut host.session.borrow_mut().texts.fields.axis,
        &orientation,
        biaxial,
    );
    view::redraw(host);
}

/// The drag ended: the axis it reached is one undo step.
pub(in crate::gui::rough_plan) fn finish_live(host: &Rc<Host>) {
    {
        let mut session = host.session.borrow_mut();
        session.history.commit();
        session.after_history();
    }
    editing::push_history_flags(host);
    super::sync(host);
}

/// The text of the field `field` now.
fn field_text(model: &RoughPlanModel<'_>, field: i32) -> SharedString {
    match field {
        FIELD_TILT => model.get_axis_tilt(),
        FIELD_AZIMUTH => model.get_axis_azimuth(),
        _ => model.get_axis_second(),
    }
}

/// Applies `text` of the field `field` as one undo step, when it changes the orientation.
/// Without a set axis it does nothing.
///
/// # Errors
///
/// The message for a text the field cannot take; the field is marked and keeps it.
fn apply_text(host: &Rc<Host>, field: i32, text: &str) -> Result<(), FieldProblem> {
    let Some(current) = host.session.borrow().history.model.orientation else {
        return Ok(());
    };
    let slot = usize::try_from(field).unwrap_or(0).min(FIELD_IDS.len() - 1);
    let next = match edited_orientation(&current, field, text) {
        Ok(next) => next,
        Err(message) => {
            host.session.borrow_mut().axis.note = Some((message.clone(), 3));
            push(host);
            return Err(FieldProblem {
                field: FIELD_IDS[slot],
                message,
            });
        }
    };
    let model = host.window.global::<RoughPlanModel>();
    if field_text(&model, field) == text {
        host.session.borrow_mut().texts.fields.axis[slot].accept(text);
    }
    if next == current {
        let mut session = host.session.borrow_mut();
        if session.axis.note.as_ref().is_some_and(|&(_, level)| level == 3) {
            session.axis.note = None;
        }
        drop(session);
        push(host);
    } else {
        apply_orientation(host, Some(next), None);
    }
    Ok(())
}

/// A field of the panel was typed.
fn edit_field(host: &Rc<Host>, field: i32, text: &str) {
    if let Err(refused) = apply_text(host, field, text) {
        settle::refuse(host, refused.field, &refused.message);
    }
}

/// An "Align to ..." button: starts the pick (`1` a face, `2` the ends of an edge) or cancels it
/// (`0`). The next clicks on the 3D view make it (`view::axis_gizmo`).
fn pick_start(host: &Rc<Host>, kind: i32) {
    // Cancelling a pick starts nothing.
    if kind != 0 && !settle_or_answer(host) {
        return;
    }
    let (pick, note) = match kind {
        1 => (
            PickMode::Face,
            Some(("Click a face of the rough in the 3D view.".to_string(), 0)),
        ),
        2 => (
            PickMode::EdgeFirst,
            Some((
                "Click the first end of the edge on the rough in the 3D view.".to_string(),
                0,
            )),
        ),
        _ => (PickMode::Off, None),
    };
    {
        let mut session = host.session.borrow_mut();
        session.axis.pick = pick;
        session.axis.note = note;
    }
    // A pick works on the rough, so the 3D view shows it.
    if pick.is_on() {
        view::axis_view::show_rough(host);
    }
    push(host);
}

/// Fit to Crystal Length: the axis along the rough's longest direction.
fn fit_length(host: &Rc<Host>) {
    if !settle_or_answer(host) {
        return;
    }
    let (model, second): (RoughModel, Option<f64>) = {
        let session = host.session.borrow();
        (
            session.history.model.clone(),
            session
                .history
                .model
                .orientation
                .and_then(|o| o.second_turn_deg),
        )
    };
    if let Some(fit) = fit_to_crystal_length_of(&model, second) {
        apply_orientation(
            host,
            Some(fit.orientation),
            Some(fit_note(fit.confidence, fit.elongation)),
        );
    } else {
        host.session.borrow_mut().axis.note = Some((
            "The rough has no length direction to fit. Model the rough first.".to_string(),
            3,
        ));
        push(host);
    }
}

/// From Color Zones: the axis along the accepted coaxial color zone of the rough color.
fn from_zones(host: &Rc<Host>) {
    if !settle_or_answer(host) {
        return;
    }
    let second = host
        .session
        .borrow()
        .history
        .model
        .orientation
        .and_then(|o| o.second_turn_deg);
    let found = zoning_hooks::colour_zones(&host.session.borrow())
        .and_then(|zoned| orientation_from_color_zones(&zoned, second));
    if let Some(orientation) = found {
        apply_orientation(
            host,
            Some(orientation),
            Some((
                "The crystal axis follows the axis of the color zone.".to_string(),
                1,
            )),
        );
    } else {
        host.session.borrow_mut().axis.note = Some((
            "There is no accepted color zone along the crystal.".to_string(),
            3,
        ));
        push(host);
    }
}

/// The angles and the sentence of `orientation`: all that a drag of the axis changes. A field
/// whose value did not change keeps what is typed into it.
fn push_angles(
    model: &RoughPlanModel<'_>,
    texts: &mut [ShownText; 3],
    orientation: &CrystalOrientation,
    biaxial: bool,
) {
    let tilt = number(orientation.axis.tilt_deg());
    let field = model.get_axis_tilt();
    if let Some(text) = show_text(model, &mut texts[0], FIELD_IDS[0], &field, &tilt) {
        model.set_axis_tilt(text);
    }
    let azimuth = number(orientation.axis.azimuth_deg());
    let field = model.get_axis_azimuth();
    if let Some(text) = show_text(model, &mut texts[1], FIELD_IDS[1], &field, &azimuth) {
        model.set_axis_azimuth(text);
    }
    // A biaxial stone's axis is named as the gamma direction, any other as the c axis.
    let character = if biaxial {
        OpticalCharacter::BiaxialPositive
    } else {
        OpticalCharacter::UniaxialPositive
    };
    model.set_axis_sentence(
        orientation_sentence_for_character(orientation, None, character).into(),
    );
}

/// Whether the rough color has a zone that "From Color Zones" can take the axis from.
fn zones_possible(zones: Option<&ZonedAbsorption>) -> bool {
    zones.is_some_and(|zones| orientation_from_color_zones(zones, None).is_some())
}

/// Mirrors the axis, its words, the pick, the note and the warning into the window.
pub(super) fn push(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    let known = material::picked_name(host).and_then(|name| material::known_material(host, &name));
    let (orientation, pick, note, stale, zones) = {
        let session = host.session.borrow();
        let stale = if session.run.shown.layouts.is_empty() {
            None
        } else {
            session.run.shown.plan_model.as_ref().and_then(|planned| {
                changed_since_planning(
                    planned.orientation,
                    session.history.model.orientation,
                    &session.run.shown.plan_overrides,
                    &session.history.overrides,
                )
            })
        };
        (
            session.history.model.orientation,
            session.axis.pick,
            session.axis.note.clone(),
            stale,
            zoning_hooks::colour_zones(&session),
        )
    };
    model.set_axis_available(known.as_ref().is_some_and(has_crystal_axis));
    let biaxial = known
        .as_ref()
        .is_some_and(|material| is_biaxial(material.optical_character));
    model.set_axis_biaxial(biaxial);
    model.set_axis_set(orientation.is_some());
    if let Some(orientation) = orientation {
        let field = model.get_axis_second();
        let second = orientation.second_turn_deg.map_or_else(String::new, number);
        let mut session = host.session.borrow_mut();
        let texts = &mut session.texts.fields.axis;
        push_angles(&model, texts, &orientation, biaxial);
        if let Some(text) = show_text(&model, &mut texts[2], FIELD_IDS[2], &field, &second) {
            model.set_axis_second(text);
        }
    } else {
        model.set_axis_sentence("".into());
    }
    model.set_axis_zones_possible(zones_possible(zones.as_ref()));
    let pick_changed = model.get_axis_pick() != pick.code();
    model.set_axis_pick(pick.code());
    let (text, level) = note.unwrap_or_default();
    model.set_axis_note(text.into());
    model.set_axis_note_level(level);
    model.set_axis_stale_text(stale.unwrap_or_default().into());
    if pick_changed {
        view::click_meaning_changed(host);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        RoughPlannerWindow,
        gui::rough_plan::{
            editor_link::tests::memory_db,
            host::{close_planner_window, host_for_test},
        },
    };
    use glam::DVec3;
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::GemMaterial,
        zoning::{Zone, ZoneAbsorption, ZoneShape},
    };
    use pleochroma_editor::rough_planner::inputs::built_in_choices;

    fn axis(tilt: f64, azimuth: f64) -> CrystalOrientation {
        CrystalOrientation::from_angles(tilt, azimuth, None)
    }

    #[test]
    fn a_push_leaves_a_typed_text_alone_until_the_value_changes() {
        use crate::gui::rough_plan::{settle::settle_typed, test_host};

        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (_main, host) = host_for_test(&memory_db());
            test_host::sapphire(&host);
            test_host::block(&host, ["40", "30", "25"]);
            test_host::axis(&host, 10.0, 0.0);
            let model = host.window.global::<RoughPlanModel>();

            model.set_axis_tilt("25".into());
            crate::gui::rough_plan::axis::sync(&host);
            assert_eq!(model.get_axis_tilt().as_str(), "25");
            test_host::axis(&host, 12.0, 0.0);
            assert_eq!(model.get_axis_tilt().as_str(), "12");

            model.set_axis_tilt("33".into());
            apply_orientation(&host, None, None);
            assert_eq!(settle_typed(&host), Ok(()));
            assert!(host.session.borrow().history.model.orientation.is_none());
            close_planner_window();
        });
    }

    #[test]
    fn a_drag_of_the_axis_writes_only_the_angles() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (_main, host) = host_for_test(&memory_db());
            let choices = built_in_choices();
            let sapphire = choices
                .iter()
                .position(|choice| choice.name.contains("Sapphire"))
                .and_then(|index| i32::try_from(index).ok())
                .expect("Sapphire is built in");
            host.session.borrow_mut().choices = choices;
            let model = host.window.global::<RoughPlanModel>();
            model.set_material_index(sapphire);
            apply_orientation(&host, Some(axis(0.0, 0.0)), None);
            model.set_axis_note("untouched".into());
            model.set_axis_zones_possible(true);
            model.set_axis_stale_text("untouched".into());
            let could_undo = model.get_can_undo();

            set_live(&host, axis(35.0, 20.0));
            assert_eq!(model.get_axis_tilt().as_str(), "35");
            assert_eq!(model.get_axis_azimuth().as_str(), "20");
            assert!(model.get_axis_sentence().as_str().contains("35"));
            assert_eq!(model.get_axis_note().as_str(), "untouched");
            assert!(model.get_axis_zones_possible());
            assert_eq!(model.get_axis_stale_text().as_str(), "untouched");
            assert_eq!(model.get_can_undo(), could_undo);
            assert!(host.session.borrow().history.model_differs_from_committed());

            finish_live(&host);
            assert_eq!(model.get_axis_note().as_str(), "");
            assert!(!model.get_axis_zones_possible());
            assert_eq!(model.get_axis_stale_text().as_str(), "");
            assert!(!host.session.borrow().history.model_differs_from_committed());
            // The drag is one step: one Undo is back at the axis from before it.
            assert!(host.session.borrow_mut().history.undo_step());
            assert_eq!(
                host.session.borrow().history.model.orientation,
                Some(axis(0.0, 0.0))
            );

            apply_orientation(&host, None, None);
            assert_eq!(model.get_axis_sentence().as_str(), "");
            assert!(!model.get_axis_set());
            close_planner_window();
        });
    }

    #[test]
    fn the_sentence_names_the_axis_by_the_kind_of_material() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let window = RoughPlannerWindow::new().expect("the planner window is built");
            let model = window.global::<RoughPlanModel>();
            let mut texts = <[ShownText; 3]>::default();
            push_angles(&model, &mut texts, &axis(35.256, 20.0), false);
            assert_eq!(model.get_axis_tilt().as_str(), "35.26");
            assert!(!model.get_axis_sentence().as_str().contains("gamma direction"));
            push_angles(&model, &mut texts, &axis(35.256, 20.0), true);
            assert!(model.get_axis_sentence().as_str().contains("gamma direction"));
        });
    }

    #[test]
    fn the_zone_entry_follows_the_rough_color() {
        let base = ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
            480.0, 40.0, 0.02,
        )]));
        assert!(!zones_possible(None));
        let mut zoned = ZonedAbsorption::new(base.clone());
        assert!(!zones_possible(Some(&zoned)), "no zone");
        zoned.zones.push(Zone {
            shape: ZoneShape::HalfSpace {
                normal: DVec3::Y,
                offset: 1.0,
            },
            absorption: base.clone(),
        });
        assert!(!zones_possible(Some(&zoned)), "a zone without an axis");
        zoned.zones.push(Zone {
            shape: ZoneShape::CoaxialCylinder {
                axis_point: DVec3::new(0.0, -3.0, 0.0),
                axis_dir: DVec3::X,
                r_in: 0.0,
                r_out: 3.0,
            },
            absorption: base,
        });
        assert!(zones_possible(Some(&zoned)));
    }

    #[test]
    fn only_a_material_with_a_crystal_axis_offers_the_panel() {
        let sapphire = GemMaterial::by_name("Sapphire").expect("a built-in material");
        assert!(has_crystal_axis(&sapphire));
        assert!(!is_biaxial(sapphire.optical_character), "sapphire is uniaxial");
        let tanzanite = GemMaterial::by_name("Tanzanite").expect("a built-in material");
        assert!(has_crystal_axis(&tanzanite));
        assert!(is_biaxial(tanzanite.optical_character), "tanzanite is biaxial");
    }
}
