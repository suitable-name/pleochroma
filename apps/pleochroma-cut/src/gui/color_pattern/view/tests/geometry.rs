//! What the selected card is told about its layer's shape: the note about hidden values and the
//! name of the one slider of the Simple interface.

use super::super::present_zone_geometry;
use crate::{ColorPatternModel, ColorPatternWindow, gui::color_pattern::session::Session};
use pleochroma::optics::{materials::GemMaterial, zoning::ZoneShape};
use pleochroma_cut_core::material::pattern::{
    ColorPattern, OwnColor, PatternAxis, TemplateId, template,
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::color_pattern::session::PatternAction;
use slint::ComponentHandle;

fn diamond_session(pattern: ColorPattern) -> Session {
    Session::blank(
        pattern,
        GemMaterial::diamond(),
        OwnColor::single([50.0, 30.0, 100.0]),
    )
}

#[test]
fn the_note_follows_the_selected_layer() {
    on_ui_thread(|| {
        let window = ColorPatternWindow::new().expect("the window is built");
        let model = window.global::<ColorPatternModel>();
        let mut session = diamond_session(template(
            TemplateId::CoreAndRim,
            PatternAxis::TABLE_NORMAL,
        ));
        assert_ne!(session.offered, [] as [pleochroma_editor::color_pattern::simple::HiddenShape; 0]);
        let shown = |session: &Session| {
            present_zone_geometry(&model, session);
            model.get_advanced_in_use()
        };

        assert!(!shown(&session), "the base");
        session.apply(PatternAction::SelectRow(0), 0.0);
        assert!(!shown(&session), "a solid layer");
        session.apply(PatternAction::ParamChanged(0, 10.0), 0.0);
        assert!(shown(&session), "a hollow layer");
        session.apply(PatternAction::SelectRow(1), 0.0);
        assert!(!shown(&session), "the base again");
    });
}

#[test]
fn the_card_gets_the_name_of_the_measure() {
    on_ui_thread(|| {
        let window = ColorPatternWindow::new().expect("the window is built");
        let model = window.global::<ColorPatternModel>();
        // The name, the hint, whether the slider is on and its readout.
        let shown = |session: &Session| {
            present_zone_geometry(&model, session);
            (
                model.get_size_label().to_string(),
                model.get_size_hint().to_string(),
                model.get_size_enabled(),
                model.get_size_text().to_string(),
            )
        };
        let expected = |label: &str, hint: &str, enabled: bool, text: &str| {
            (label.to_owned(), hint.to_owned(), enabled, text.to_owned())
        };
        let selected = |pattern: ColorPattern| {
            let mut session = diamond_session(pattern);
            session.apply(PatternAction::SelectRow(0), 0.0);
            session
        };

        let mut split = selected(template(TemplateId::Split, PatternAxis::TABLE_NORMAL));
        assert_eq!(
            shown(&split),
            expected(
                "Position",
                "Where the plane cuts the stone. 0 is the center. It scales with the stone.",
                true,
                "0 % of width",
            )
        );
        let sectors = selected(template(TemplateId::Sectors, PatternAxis::TABLE_NORMAL));
        assert_eq!(
            shown(&sectors),
            expected(
                "Angle",
                "How wide the wedge opens. Its first side stays where it is.",
                true,
                "120\u{b0}",
            )
        );

        split.apply(PatternAction::SelectRow(1), 0.0);
        assert_eq!(
            shown(&split),
            expected(
                "Size",
                "The base layer fills everything the other layers do not cover.",
                false,
                "",
            )
        );

        let mut freeform = template(TemplateId::Split, PatternAxis::TABLE_NORMAL);
        freeform.zones[0].shape = ZoneShape::MeshShell {
            vertices: Vec::new(),
            triangles: Vec::new(),
        };
        assert_eq!(
            shown(&selected(freeform)),
            expected("Size", "A freeform layer has no size to set.", false, "")
        );
    });
}
