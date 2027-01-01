//! The number fields and the zone lists of the window: read for [`settle_typed`], and written
//! from the state.
//!
//! [`settle_typed`]: `crate::gui::rough_colour::wizard::state::State::settle_typed`

use crate::{
    ParamEditRow, ZoneListRow,
    gui::{
        model_sync::push_rows,
        rough_colour::wizard::{
            compare::{TextRow, warning_rows},
            host::Host,
            typed::{TypedTexts, text_for},
            zone_rows,
        },
    },
    locate_io::rig_form::parse_number,
};
use pleochroma::cast::f64_to_f32;
use pleochroma_editor::material_reference::text::count_text;
use slint::{Model, SharedString};

/// The texts of the number fields as they stand.
pub fn typed_texts(host: &Host) -> TypedTexts {
    let w = &host.window;
    TypedTexts {
        softness: w.get_softness_text().to_string(),
        params: w
            .get_param_rows()
            .iter()
            .map(|row| row.value.to_string())
            .collect(),
        panel_setback: w.get_panel_setback_text().to_string(),
        panel_size: w.get_panel_size_text().to_string(),
        roughness: w.get_roughness_text().to_string(),
        planned: w.get_planned_text().to_string(),
        iterations: w.get_iterations_text().to_string(),
        edge_band: w.get_edge_band_text().to_string(),
    }
}

/// Writes one field when it shows another number than `value`.
fn write(shown: &SharedString, value: f32, set: impl FnOnce(SharedString)) {
    if let Some(text) = text_for(shown, value) {
        set(text.into());
    }
}

/// Shows the state's numbers in the fields that show other ones. A text that cannot be read
/// stays.
pub fn push_typed(host: &Host) {
    let (inputs, softness, band) = {
        let state = host.state.borrow();
        let softness = state
            .geometry
            .as_ref()
            .map_or(0.0, |geometry| geometry.boundary_softness_mm);
        (state.inputs, softness, state.edge_band_px)
    };
    let w = &host.window;
    write(&w.get_softness_text(), softness, |t| w.set_softness_text(t));
    write(
        &w.get_panel_setback_text(),
        f64_to_f32(inputs.panel_setback_mm),
        |t| w.set_panel_setback_text(t),
    );
    write(
        &w.get_panel_size_text(),
        f64_to_f32(inputs.panel_size_mm),
        |t| w.set_panel_size_text(t),
    );
    write(&w.get_roughness_text(), inputs.roughness, |t| {
        w.set_roughness_text(t);
    });
    write(&w.get_planned_text(), f64_to_f32(inputs.planned_mm), |t| {
        w.set_planned_text(t);
    });
    write(&w.get_iterations_text(), inputs.iterations as f32, |t| {
        w.set_iterations_text(t);
    });
    write(&w.get_edge_band_text(), band as f32, |t| {
        w.set_edge_band_text(t);
    });
}

/// Shows the zones: the list, the numbers of the selected one and the typed fields.
pub fn push_zones(host: &Host) {
    push_zone_list(host);
    push_params(host, true);
    push_typed(host);
}

/// The zone list, the suggestions, the marks and the lines of the fit.
pub(super) fn push_zone_list(host: &Host) {
    let (zone_list, suggestions, mark_text, fit_rows) = {
        let state = host.state.borrow();
        let list: Vec<ZoneListRow> = zone_rows::zone_rows(&state.geometry_or_empty())
            .into_iter()
            .enumerate()
            .map(|(i, r)| ZoneListRow {
                title: r.title.into(),
                summary: r.summary.into(),
                selected: i == state.selected_zone,
            })
            .collect();
        let suggestions: Vec<String> = state
            .suggestions
            .iter()
            .map(|s| {
                format!(
                    "{} (score {:.2}, {})",
                    zone_rows::shape_name(&s.shape),
                    s.score,
                    count_text(s.views_supporting, "view", "views")
                )
            })
            .collect();
        let mark_text = match &state.pending_first {
            Some(_) => format!("First boundary kept. {}", state.marks.summary()),
            None => state.marks.summary(),
        };
        let fit_rows = state.fit_output().map_or_default(|f| {
            let mut r = vec![TextRow {
                text: format!(
                    "Fitted {}; residual rms {:.2} sigma; {}.",
                    count_text(f.fit.n_zones, "zone", "zones"),
                    f.fit.residual_rms,
                    crate::gui::rough_colour::wizard::compare::model_name(f.fit.chosen_fit().kind)
                ),
                warn: false,
            }];
            r.extend(warning_rows(&f.fit));
            r
        });
        (list, suggestions, mark_text, fit_rows)
    };
    let w = &host.window;
    push_rows(&w.get_zone_rows(), zone_list, |new| w.set_zone_rows(new));
    push_rows(&w.get_suggestions(), super::strings(suggestions), |new| {
        w.set_suggestions(new);
    });
    w.set_mark_text(mark_text.into());
    push_rows(&w.get_fit_rows(), super::rows(fit_rows), |new| {
        w.set_fit_rows(new);
    });
    // The handles of the selected zone in the Rough Planner's 3D view follow the zones.
    crate::gui::rough_plan::redraw_rough_view();
}

/// The parameter rows of the selected zone, in the list the window holds, so that a box keeps
/// the keyboard. A box keeps its shown text when the row at its place has the same name and
/// either `fields` is `false` (a text was just refused) or nobody can read the text yet.
pub(super) fn push_params(host: &Host, fields: bool) {
    let mut rows: Vec<ParamEditRow> = {
        let state = host.state.borrow();
        zone_rows::param_rows(
            &state.geometry_or_empty(),
            &state.locks,
            state.selected_zone,
        )
        .into_iter()
        .map(|p| ParamEditRow {
            name: p.name.into(),
            hint: p.hint.into(),
            value: p.value.into(),
            locked: p.locked,
        })
        .collect()
    };
    let shown = host.window.get_param_rows();
    for (at, row) in rows.iter_mut().enumerate() {
        if let Some(old) = shown.row_data(at)
            && old.name == row.name
            && (!fields || parse_number(&old.value, "").is_err())
        {
            row.value = old.value;
        }
    }
    push_rows(&shown, rows, |new| host.window.set_param_rows(new));
}

#[cfg(test)]
mod tests {
    use super::{push_zones, typed_texts};
    use crate::gui::rough_colour::wizard::{
        test_fixtures::{Planner, cylinder_state, wizard},
        view_model::push_all,
        zone_rows::{ShapeKind, default_shape},
    };
    use glam::DVec3;
    use pleochroma_cut_core::rough_plan::colour_fit::zones::{ZoneEdit, ZoneParameter};
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::Model as _;

    #[test]
    fn a_push_keeps_the_rows_and_a_text_that_cannot_be_read() {
        on_ui_thread(|| {
            let host = wizard(&Planner::default(), cylinder_state());
            push_all(&host);
            let w = &host.window;
            let rows = w.get_param_rows();
            let values = || typed_texts(&host).params;

            w.invoke_param_edited(0, "abc".into());
            push_zones(&host);
            assert_eq!(w.get_param_rows(), rows);
            assert_eq!(values()[0], "abc");

            let outer = ZoneEdit::SetParameter {
                zone: 1,
                parameter: ZoneParameter::ROut,
                value: 7.0,
            };
            assert!(matches!(host.state.borrow_mut().apply_zone_edit(&outer), Ok(true)));
            push_zones(&host);
            assert_eq!(w.get_param_rows(), rows);
            assert_eq!(values(), ["abc", "7"]);

            host.state
                .borrow_mut()
                .add_zone(default_shape(ShapeKind::Slab, DVec3::ZERO, 12.0))
                .expect("room for a slab");
            push_zones(&host);
            assert_eq!(w.get_param_rows(), rows);
            assert_eq!(values(), ["-1.5", "1.5"]);

            host.state.borrow_mut().selected_zone = 0;
            push_zones(&host);
            assert_eq!(w.get_param_rows(), rows);
            assert_eq!(rows.row_count(), 0);
        });
    }
}
