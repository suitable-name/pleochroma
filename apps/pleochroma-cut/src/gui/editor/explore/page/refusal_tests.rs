//! Tests of what the panel refuses (a moved design, another stone, a busy editor), of the mark a
//! changed material puts on a result, and of the picture standing alone.

use super::covers_the_picture;
use crate::{
    PathsAlone, PathsModel,
    bridge::render_thread::RenderContext,
    gui::editor::{
        explore::{
            deps, design_moved, materials_moved, note_stone, preview_changed,
            staged::PathsBench,
            state::{PanelState, StoredSense, with_panel},
        },
        stone_preview,
    },
    harness_support::refuse_next_thread,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::{
    explore_view::text::{BUSY_TEXT, STALE_STONE_TEXT, STALE_TEXT},
    stone_preview::PreviewOwner,
};
use slint::{ComponentHandle, Model};
use std::sync::Arc;

/// The angle of the open design's "Pavilion Main" tier.
fn angle(bench: &PathsBench) -> f64 {
    bench
        .state
        .borrow()
        .design
        .tiers
        .iter()
        .find(|tier| tier.name == "Pavilion Main")
        .expect("the pavilion main tier")
        .angle_deg
}

/// Presses "Apply" on `card`; the message and the angle afterwards.
fn apply(bench: &PathsBench, card: i32) -> (String, f64) {
    bench.quietly(|ui| ui.global::<PathsModel>().invoke_apply(card));
    (bench.said(), angle(bench))
}

fn undo(bench: &PathsBench) {
    let undone = bench.state.borrow_mut().undo();
    assert!(matches!(undone, Ok(Some(_))), "nothing was undone");
}

fn near(angle: f64, wanted: f64) -> bool {
    (angle - wanted).abs() < 1e-9
}

/// A custom material that looks like sapphire.
fn garnet() -> GemMaterial {
    let mut garnet = GemMaterial::sapphire();
    garnet.name = "My Garnet".to_owned();
    garnet
}

/// The same material with another body color.
fn edited_garnet() -> GemMaterial {
    garnet().with_body_color_bands(&[[550.0, 60.0, 0.3]], 1.0)
}

/// Replaces the window's custom materials.
fn list(bench: &PathsBench, materials: Vec<GemMaterial>) {
    RenderContext::lock(&bench.render_ctx).custom_materials = Arc::new(materials);
}

/// A bench over a design cut in the custom material.
fn garnet_bench(paths: u32) -> PathsBench {
    let bench = PathsBench::new();
    list(&bench, vec![garnet()]);
    bench.state.borrow_mut().session.design.material.name = Some("My Garnet".to_owned());
    bench.show(paths, false);
    bench
}

#[test]
fn apply_works_again_after_apply_and_undo() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        bench.show(2, false);

        let (_, applied) = apply(&bench, 0);
        assert!(near(applied, -41.5), "{applied}");

        let (said, refused) = apply(&bench, 1);
        assert_eq!(said, STALE_TEXT);
        assert!(near(refused, -41.5), "{refused}");

        undo(&bench);
        assert!(near(angle(&bench), -41.0));
        let (_, second) = apply(&bench, 1);
        assert!(near(second, -42.0), "{second}");

        undo(&bench);
        let held = bench.state.borrow_mut();
        bench.quietly(|ui| ui.global::<PathsModel>().invoke_apply(0));
        drop(held);
        assert_eq!(bench.said(), BUSY_TEXT);
        assert!(near(angle(&bench), -41.0));

        let bench = garnet_bench(2);
        list(&bench, vec![edited_garnet()]);
        let (said, edited) = apply(&bench, 0);
        assert_eq!(said, STALE_STONE_TEXT);
        assert!(near(edited, -41.0), "{edited}");

        list(&bench, Vec::new());
        let (said, gone) = apply(&bench, 0);
        assert_eq!(said, STALE_STONE_TEXT);
        assert!(near(gone, -41.0), "{gone}");
    });
}

/// Gives the panel a look at the design.
fn keep_a_look() {
    with_panel(|panel| {
        panel.sense = Some(StoredSense {
            generation: 1,
            base: PathsBench::base(),
        });
    });
}

/// Reads the mark of a result of another stone, or of the stone it was made for.
fn expect_mark(bench: &PathsBench, marked: bool) {
    let model = bench.ui.global::<PathsModel>();
    let (refusal, title) = if marked {
        (STALE_STONE_TEXT, "Your design at the run")
    } else {
        ("", "Your design now")
    };
    assert_eq!(model.get_stale(), marked);
    assert_eq!(model.get_refusal().as_str(), refusal);
    assert_eq!(model.get_base_tile().title.as_str(), title);
}

#[test]
fn an_edited_material_marks_the_shown_result() {
    on_ui_thread(|| {
        let bench = garnet_bench(1);
        keep_a_look();

        list(&bench, vec![edited_garnet()]);
        bench.quietly(materials_moved);
        expect_mark(&bench, true);
        assert!(with_panel(|panel| panel.sense.is_none()));

        let held = bench.state.borrow_mut();
        list(&bench, vec![garnet()]);
        note_stone(&deps().expect("the panel is wired"));
        drop(held);
        assert!(with_panel(|panel| panel.stone_changed));

        bench.quietly(materials_moved);
        expect_mark(&bench, false);

        with_panel(PanelState::drop_result);
        bench.quietly(materials_moved);
        let model = bench.ui.global::<PathsModel>();
        assert!(!model.get_has_result() && !model.get_stale());

        let plain = PathsBench::new();
        plain.show(1, false);
        keep_a_look();
        list(&plain, vec![garnet()]);
        plain.quietly(materials_moved);
        assert!(with_panel(|panel| panel.sense.is_some()));
    });
}

/// Tells the panel which design is open now.
fn moved(bench: &PathsBench) {
    let id = bench.state.borrow().current_design_id();
    bench.quietly(|ui| design_moved(ui, &id));
}

/// Why the picture stands alone now.
fn alone(bench: &PathsBench) -> PathsAlone {
    bench.ui.global::<PathsModel>().get_alone()
}

/// Shows the layer of the viewer's reflection.
fn show_layer(bench: &PathsBench) {
    bench.quietly(|ui| ui.global::<PathsModel>().invoke_show_in_live_render(1));
}

#[test]
fn the_picture_stands_alone_only_where_the_gallery_covers_it() {
    on_ui_thread(|| {
        assert_eq!(
            [0, 1, 2, 3, 4].map(covers_the_picture),
            [false, true, true, false, false]
        );
        let bench = PathsBench::new();
        bench.show(2, false);
        let model = bench.ui.global::<PathsModel>();
        for (mode, covered) in [(1, true), (2, true), (3, false), (4, false), (0, false)] {
            model.set_mode(mode);
            show_layer(&bench);
            if covered {
                assert_eq!(alone(&bench), PathsAlone::Layer, "mode {mode}");
                assert_eq!(
                    model.get_alone_text().as_str(),
                    "Showing: Viewer's Reflection"
                );
            } else {
                assert_eq!(alone(&bench), PathsAlone::No, "mode {mode}");
            }
            model.invoke_back_to_paths();
            assert_eq!(alone(&bench), PathsAlone::No);
        }

        model.set_mode(2);
        bench.quietly(|_| model.invoke_preview(0));
        assert_eq!(alone(&bench), PathsAlone::Preview);
        let title = model.get_cards().row_data(0).expect("a card").title;
        assert_eq!(
            model.get_alone_text().as_str(),
            format!("Previewing: {title}")
        );
        bench.quietly(preview_changed);
        assert!(model.get_viewport_alone());
        moved(&bench);
        assert_eq!(alone(&bench), PathsAlone::Preview);
        let held = stone_preview::current(&bench.ui).map(|(owner, _)| owner);
        let Some(owner @ PreviewOwner::Path { .. }) = held else {
            panic!("a path holds the stone");
        };
        stone_preview::end(&bench.ui, &owner);
        bench.quietly(preview_changed);
        assert_eq!(alone(&bench), PathsAlone::No);

        bench.quietly(|_| model.invoke_preview(0));
        model.set_mode(3);
        bench.quietly(|_| model.invoke_preview(1));
        assert_eq!(alone(&bench), PathsAlone::No);

        model.set_mode(2);
        show_layer(&bench);
        let nudged = bench.state.borrow_mut().nudge_angles(&[2], 0.5);
        assert!(nudged.is_ok(), "the nudge was refused");
        moved(&bench);
        assert_eq!(alone(&bench), PathsAlone::No);

        show_layer(&bench);
        assert_eq!(alone(&bench), PathsAlone::Layer);
        bench.quietly(|_| model.invoke_close_gallery());
        assert_eq!(alone(&bench), PathsAlone::No);

        show_layer(&bench);
        let fault = refuse_next_thread("paths-ticker");
        bench.quietly(|_| model.invoke_explore());
        assert!(fault.reached());
        assert_eq!(alone(&bench), PathsAlone::No);
    });
}
