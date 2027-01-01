//! The captions under the color editor's swatches.

use std::sync::atomic::AtomicBool;

use pleochroma::optics::materials::variants::TensorRank;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::lch_color;
use slint::{ComponentHandle as _, Model as _, ModelRc};

use super::super::{AxisState, StoneSize, push_axes, push_solve};
use crate::{BodyColorEditorModel, MainWindow, gui::window_local};

/// Both ways that show a single-color solve name the width of the stone it was solved for.
#[test]
fn this_stone_is_captioned_with_its_width() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<BodyColorEditorModel>();
        let labels = || {
            model
                .get_swatch_labels()
                .iter()
                .map(String::from)
                .collect::<Vec<_>>()
        };
        let solved = |stone: StoneSize| {
            lch_color::solve_lch([50.0, 30.0, 265.0], stone.path_mm, &AtomicBool::new(false))
                .expect("not cancelled")
        };

        for (girdle, caption) in [
            (None, "This stone 7.0 mm"),
            (Some(10.0), "This stone 10.0 mm"),
        ] {
            let stone = StoneSize::of_girdle(girdle);
            let solve = solved(stone);
            push_solve(&model, &solve, stone);
            assert_eq!(labels(), ["3 mm", "5 mm", "10 mm", caption]);

            model.set_swatch_labels(ModelRc::default());
            push_axes(
                &model,
                &AxisState {
                    host_known: true,
                    path_mm: stone.path_mm,
                    stone_width_mm: stone.width_mm,
                    lch: vec![solve.lch],
                    solves: vec![Some(solve)],
                    ..AxisState::closed()
                },
            );
            assert_eq!(labels(), ["3 mm", "5 mm", "10 mm", caption]);
        }

        let stone = StoneSize::of_girdle(None);
        let solve = solved(stone);
        push_axes(
            &model,
            &AxisState {
                host_known: true,
                rank: TensorRank::Uniaxial,
                path_mm: stone.path_mm,
                stone_width_mm: stone.width_mm,
                lch: vec![solve.lch; 2],
                solves: vec![Some(solve.clone()), Some(solve)],
                ..AxisState::closed()
            },
        );
        assert_eq!(labels(), ["Face-Up", "Along", "Across"]);
        window_local::release_all();
    });
}
