//! Where the picture offers Slice and Pick Meet, what ends with it, and what the hint line says
//! after it changes.

use super::{
    super::{
        CrystalAxisModel, SESSION, follow_picture, meet_pick, rest_the_hint_line, set_hint,
        view_offers_tools,
    },
    stage::{Stage, brilliant_to_pick},
};
use crate::{
    MainWindow, ManipulateModel, MessageModel, SolidPreviewModel, ViewportModel,
    gui::solid_preview::facet_selection,
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::manipulate::HandleKind;
use slint::ComponentHandle as _;

const NEEDS_SOLID: &str =
    "Select Solid in the view switch first: Pick Meet needs the stone's facets.";
const NEEDS_OWN_DESIGN: &str =
    "Go back to your own design first: Pick Meet works on the design in the editor.";

/// Lower Girdle selected, the Cut To slider at 2.
fn ready_to_pick() -> Stage {
    let stage = Stage::of(brilliant_to_pick(), "Diamond");
    stage.select(6);
    stage.land();
    stage
        .ui
        .global::<SolidPreviewModel>()
        .set_tier_cutoff(2);
    stage
}

fn arm(stage: &Stage) {
    stage.ui.global::<ManipulateModel>().set_pick_mode(true);
    meet_pick::toggled(&stage.ui, &stage.ctx);
}

#[test]
fn the_tools_need_the_editors_design_and_the_solid_layer() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let pictures = [
            (0, 1),
            (1, 1),
            (2, 1),
            (3, 1),
            (4, 1),
            (5, 1),
            (0, 0),
            (0, 2),
            (0, 3),
        ];
        for (mode, owner) in pictures {
            ui.global::<SolidPreviewModel>().set_view_mode(mode);
            ui.global::<ViewportModel>().set_view_owner(owner);
            let offered = owner == 1 && matches!(mode, 0 | 2 | 5);
            assert_eq!(view_offers_tools(&ui), offered, "mode {mode}, owner {owner}");
        }
    });
}

#[test]
fn a_picture_without_the_tools_ends_pick_meet() {
    on_ui_thread(|| {
        // View mode, view owner, whether Pick Meet stays.
        let rows = [
            (2, 1, true),
            (1, 1, false),
            (4, 1, false),
            (3, 1, false),
            (0, 2, false),
        ];
        for (mode, owner, stays) in rows {
            let stage = ready_to_pick();
            arm(&stage);
            let preview = stage.ui.global::<SolidPreviewModel>();
            assert!(meet_pick::is_armed());
            // Girdle and Pavilion Main stay cut: the stone Lower Girdle is cut from.
            assert_eq!(preview.get_tier_cutoff(), 1);
            preview.set_view_mode(mode);
            stage.ui.global::<ViewportModel>().set_view_owner(owner);
            follow_picture(&stage.ui, &stage.ctx);
            let row = format!("mode {mode}, owner {owner}");
            assert_eq!(meet_pick::is_armed(), stays, "{row}");
            assert_eq!(
                stage.ui.global::<ManipulateModel>().get_pick_mode(),
                stays,
                "{row}"
            );
            assert_eq!(preview.get_tier_cutoff(), if stays { 1 } else { 2 }, "{row}");
        }
    });
}

#[test]
fn pick_meet_is_refused_with_the_reason_in_a_picture_without_it() {
    on_ui_thread(|| {
        let stage = ready_to_pick();
        let preview = stage.ui.global::<SolidPreviewModel>();
        let viewport = stage.ui.global::<ViewportModel>();
        let model = stage.ui.global::<ManipulateModel>();
        let said = || stage.ui.global::<MessageModel>().get_text().to_string();
        for (mode, owner, reason) in [
            (1, 1, NEEDS_SOLID),
            (3, 1, NEEDS_SOLID),
            (0, 2, NEEDS_OWN_DESIGN),
        ] {
            preview.set_view_mode(mode);
            viewport.set_view_owner(owner);
            arm(&stage);
            let row = format!("mode {mode}, owner {owner}");
            assert!(!model.get_pick_mode(), "{row}");
            assert!(!meet_pick::is_armed(), "{row}");
            assert_eq!(preview.get_tier_cutoff(), 2, "{row}");
            assert_eq!(said(), reason, "{row}");
        }

        preview.set_view_mode(0);
        viewport.set_view_owner(1);
        stage
            .ui
            .global::<crate::EditorModel>()
            .set_selected_tier_index(-1);
        let before = said();
        arm(&stage);
        assert!(!model.get_pick_mode(), "no tier");
        assert_eq!(said(), before, "no tier");

        stage
            .ui
            .global::<crate::EditorModel>()
            .set_selected_tier_index(6);
        arm(&stage);
        assert!(meet_pick::is_armed());
        arm(&stage);
        assert!(meet_pick::is_armed(), "armed already");
        assert_eq!(preview.get_tier_cutoff(), 1);
    });
}

#[test]
fn arming_pick_meet_clears_the_readout() {
    on_ui_thread(|| {
        for (selected, armed) in [(true, true), (false, false)] {
            let stage = Stage::of(brilliant_to_pick(), "Diamond");
            if selected {
                stage.select(6);
                stage.land();
            }
            let preview = stage.ui.global::<SolidPreviewModel>();
            preview.set_hover_text("P1 at 0".into());
            facet_selection::set_hovered_facet(&stage.ctx.preview_state, Some(3));
            arm(&stage);
            assert_eq!(meet_pick::is_armed(), armed);
            let (text, hovered) = if armed {
                ("", None)
            } else {
                ("P1 at 0", Some(3))
            };
            assert_eq!(preview.get_hover_text(), text, "tier selected: {selected}");
            assert_eq!(
                facet_selection::cached_overlay().hovered,
                hovered,
                "tier selected: {selected}"
            );
        }
    });
}

#[test]
fn the_hint_line_follows_the_picture() {
    on_ui_thread(|| {
        let stage = Stage::new("Diamond");
        stage
            .ctx
            .state
            .borrow_mut()
            .set_tier_relation(3, "[Crown Main] + 6.5")
            .expect("the Upper Girdle follows Crown Main");
        stage.replan();
        stage.land();
        stage.select(3);
        stage.land();
        let (ui, ctx) = (&stage.ui, &stage.ctx);
        let model = ui.global::<ManipulateModel>();
        let preview = ui.global::<SolidPreviewModel>();
        let axis = ui.global::<CrystalAxisModel>();
        let hint = || model.get_hint_text().to_string();
        let followed = hint();
        assert_ne!(followed, "");
        let view = |mode: i32| {
            preview.set_view_mode(mode);
            follow_picture(ui, ctx);
        };

        view(1);
        assert_eq!(hint(), "");
        view(0);
        assert_eq!(hint(), followed);
        set_hint(ui, "");
        rest_the_hint_line(ui, ctx);
        assert_eq!(hint(), followed);

        model.set_dragging(true);
        set_hint(ui, "drag");
        view(1);
        assert_eq!(hint(), "drag", "under a facet drag");
        model.set_dragging(false);
        preview.set_view_mode(0);

        axis.set_dragging(true);
        view(1);
        assert_eq!(hint(), "drag", "under an axis drag");
        axis.set_dragging(false);
        preview.set_view_mode(0);

        axis.set_hovered(0);
        set_hint(ui, "axis");
        view(2);
        assert_eq!(hint(), "axis");

        SESSION.with_mut(|session| session.hovered = Some(HandleKind::Depth));
        set_hint(ui, "depth");
        rest_the_hint_line(ui, ctx);
        assert_eq!(hint(), "depth");
    });
}
