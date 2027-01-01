//! The rename of a layer. The field's text and the number of its layer live in the model, so a
//! name that is still in the field is applied before every action of the window.

use super::{
    actions,
    session::{Host, with_session},
};
use crate::ColorPatternModel;
use pleochroma_editor::color_pattern::layer_actions::{name_of, rename_action};
use slint::{ComponentHandle, Model};

/// Takes the open rename out of the model and closes it: the layer's number and the typed text,
/// `None` without one.
pub(super) fn take(model: &ColorPatternModel<'_>) -> Option<(i32, String)> {
    let id = model.get_rename_id();
    if id < 0 {
        return None;
    }
    model.set_rename_id(-1);
    Some((id, model.get_rename_text().to_string()))
}

/// Opens the name field of the layer `id`, after the one that was open is applied.
pub(super) fn start(host: &Host, id: i32) {
    settle_typed(host);
    let Some(name) = with_session(host, |session| name_of(&session.core, id)).flatten() else {
        return;
    };
    let model = host.window.global::<ColorPatternModel>();
    model.set_rename_text(name.into());
    model.set_rename_id(id);
}

/// Whether settling the current draft would create a history step before Undo or Redo.
pub(super) fn draft_changed(host: &Host) {
    let model = host.window.global::<ColorPatternModel>();
    let id = model.get_rename_id();
    let text = model.get_rename_text();
    let name = text.trim();
    let changed = id >= 0
        && !name.is_empty()
        && model.get_zone_rows().iter().any(|row| row.id == id && row.name != name);
    model.set_rename_would_change(changed);
}

/// Closes the name field and keeps the old name.
pub(super) fn cancel(host: &Host) {
    host.window.global::<ColorPatternModel>().set_rename_id(-1);
}

/// Applies the name that is still in the field. No borrow of the session may be held around
/// this call.
pub(super) fn settle_typed(host: &Host) {
    let Some((id, text)) = take(&host.window.global::<ColorPatternModel>()) else {
        return;
    };
    let action = with_session(host, |session| rename_action(&session.core, id, text)).flatten();
    if let Some(action) = action {
        actions::act(host, action);
    }
}

#[cfg(test)]
mod tests {
    use super::{super::session::Session, *};
    use crate::ColorPatternWindow;
    use pleochroma::optics::materials::GemMaterial;
    use pleochroma_cut_core::material::pattern::{OwnColor, TemplateId};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::color_pattern::session::PatternAction;

    #[test]
    fn a_typed_name_is_taken_once_from_the_model() {
        on_ui_thread(|| {
            let window = ColorPatternWindow::new().expect("the window is built");
            let model = window.global::<ColorPatternModel>();
            assert_eq!(take(&model), None);
            model.set_rename_id(7);
            model.set_rename_text("Rim".into());
            assert_eq!(take(&model), Some((7, "Rim".to_owned())));
            assert_eq!(model.get_rename_id(), -1);
            assert_eq!(take(&model), None);
        });
    }

    #[test]
    fn a_name_still_in_the_field_is_part_of_what_is_saved() {
        let pattern = super::super::store_tests::solved(TemplateId::Split);
        for (text, saved, changed) in [
            ("Rim", "Rim", true),
            ("   ", "Right Half", false),
            ("Right Half", "Right Half", false),
        ] {
            let mut session = Session::blank(
                pattern.clone(),
                GemMaterial::diamond(),
                OwnColor::single([50.0, 30.0, 100.0]),
            );
            let id = session.core.layer_at(1).expect("the layer").number();
            let action = rename_action(&session.core, id, text.to_owned()).expect("the layer");
            assert_eq!(session.apply(action, 0.0).changed, changed, "{text:?}");
            assert_eq!(session.core.can_undo(), changed, "{text:?}");
            let outcome = session.apply(PatternAction::Save, 0.0);
            let stored = outcome.save.expect("the solved pattern is saved");
            assert_eq!(stored.zones[0].name, saved, "{text:?}");
            if changed {
                session.apply(PatternAction::Undo, 0.0);
                assert_eq!(session.core.pattern().zones[0].name, "Right Half");
            }
        }
    }
}
