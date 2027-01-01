//! The material editor dialog's part of the color editor: how many rows its material has, what
//! they open on, how they follow the optical character and what "Apply Color" holds.

use pleochroma::{
    color::body_color::srgb_to_lab,
    optics::materials::{AbsorptionUnit, OpticalCharacter, variants::TensorRank},
};
use pleochroma_cut_core::{
    MaterialSelection,
    material::{DirectionRows, RayBandRows, color::nearest_legacy_rgb, rows_for_character},
};
use pleochroma_editor::{
    lch_color::{self, LchSolve},
    material_editor::form::optical_character_from_index,
};
use slint::ComponentHandle as _;

use super::{
    SharedAxes, StoneSize, TARGET_DIALOG, lch::LchOpenPorts, lch::RowsOpening, lch::show_rows,
    lch::show_single, lch::sliders, lock_axes,
};
use crate::{
    BodyColorEditorModel, ColorEditorHost, MainWindow, PhysicscolorModel,
    gui::optics::{
        dialog_color::{self, DialogColor},
        draft_session::DraftSession,
    },
};

/// The optical character of the dialog's combo index; an index outside the list is isotropic.
fn dialog_character(character_idx: i32) -> OpticalCharacter {
    optical_character_from_index(character_idx).unwrap_or(OpticalCharacter::Isotropic)
}

/// The number of directions of a material of `character`.
const fn rank_of(character: OpticalCharacter) -> TensorRank {
    match character {
        OpticalCharacter::UniaxialPositive | OpticalCharacter::UniaxialNegative => {
            TensorRank::Uniaxial
        }
        OpticalCharacter::BiaxialPositive | OpticalCharacter::BiaxialNegative => {
            TensorRank::Biaxial
        }
        OpticalCharacter::Isotropic => TensorRank::Isotropic,
    }
}

/// The rank of the material editor dialog's material, from its optical-character combo index.
pub(super) fn dialog_rank(character_idx: i32) -> TensorRank {
    rank_of(dialog_character(character_idx))
}

/// The rows the dialog's color editor opens on for a material of `character`: the held
/// per-direction color, converted to that number of directions, else the held single color on
/// every row (what "Convert" does for a design), else none.
pub(super) fn dialog_seed(
    held: &DialogColor,
    character: OpticalCharacter,
    size: StoneSize,
) -> Vec<[f64; 3]> {
    let rank = rank_of(character);
    let rows = lch_color::axis_rows(rank).len();
    let on_every_row = |selection: &MaterialSelection| {
        lch_color::lch_from_material(selection, size.width_mm)
            .map_or_else(Vec::new, |lch| vec![lch; rows])
    };
    let converted = held
        .rays
        .as_ref()
        .and_then(|rays| rows_for_character(rays, character));
    match converted {
        // The dialog's per-ray rows are per millimetre, like a Custom Color.
        Some(DirectionRows::PerRay(rays)) => lch_color::axis_lch_from_tensor(
            &rays.to_tensor(),
            AbsorptionUnit::PerMm,
            rank,
            size.width_mm,
        ),
        Some(DirectionRows::Single(single)) => {
            on_every_row(&MaterialSelection::none().with_body_color_bands(
                held.triple,
                (!single.is_empty()).then_some(single),
                None,
            ))
        }
        None => on_every_row(&dialog_color::as_selection(held)),
    }
}

/// What the dialog's rows of `rank` open on.
const fn dialog_opening(rank: TensorRank, size: StoneSize, seeded: Vec<[f64; 3]>) -> RowsOpening {
    RowsOpening {
        rank,
        host_known: true,
        size,
        seeded,
        material_name: None,
        ticket: None,
        view_ticket: None,
    }
}

/// Opens the dialog target's rows for the optical character at `character_idx`: one row per
/// direction of a uniaxial or biaxial material. Returns `false` for an isotropic one, which keeps
/// the single color editor.
pub(super) fn open_dialog_rows(
    ui: &MainWindow,
    ports: &LchOpenPorts,
    character_idx: i32,
    size: StoneSize,
) -> bool {
    let rank = dialog_rank(character_idx);
    if lch_color::axis_rows(rank).len() < 2 {
        return false;
    }
    let seeded = dialog_seed(&ports.drafts.color(), dialog_character(character_idx), size);
    show_rows(ui, ports, dialog_opening(rank, size, seeded));
    true
}

/// The single color the dialog's editor opens on for the character at `character_idx`, `None`
/// for a dialog that holds no color.
pub(super) fn dialog_single_seed(
    drafts: &DraftSession,
    character_idx: i32,
    size: StoneSize,
) -> Option<[f64; 3]> {
    dialog_seed(&drafts.color(), dialog_character(character_idx), size)
        .first()
        .copied()
}

/// The rows the dialog's open editor shows after the optical character changed. `None`: nothing
/// changes, because another host (or none) shows the editor or the character keeps the number of
/// directions.
fn rows_after_character(
    shown: Option<ColorEditorHost>,
    from: TensorRank,
    to: TensorRank,
    typed: &[[f64; 3]],
) -> Option<Vec<[f64; 3]>> {
    (shown == Some(ColorEditorHost::MaterialDialog) && from != to)
        .then(|| lch_color::lch_for_rank(typed, to))
}

/// Shows the rows for the new optical character at `character_idx`, and notes the character for
/// a later opening.
pub(super) fn follow_character(ui: &MainWindow, ports: &LchOpenPorts, character_idx: i32) {
    let model = ui.global::<BodyColorEditorModel>();
    model.set_dialog_character_idx(character_idx);
    let shown = ports.shown_host();
    let (from, mut typed) = {
        let state = lock_axes(&ports.axes);
        (state.rank, state.lch.clone())
    };
    if typed.is_empty() {
        typed = vec![sliders(&model)];
    }
    let to = dialog_rank(character_idx);
    let Some(rows) = rows_after_character(shown, from, to, &typed) else {
        return;
    };
    if rows.len() > 1 {
        let size = (ports.size_of)(TARGET_DIALOG);
        show_rows(ui, ports, dialog_opening(to, size, rows));
    } else if let Some(lch) = rows.first().copied() {
        show_single(ui, ports, lch);
    }
}

/// The color the dialog holds after "Apply Color" on a uniaxial or biaxial material: the rows of
/// every direction as per-ray band rows, and the nearest legacy triple of the face-up color for
/// the single-color readers. `None` when the solves do not match `rank`.
pub(super) fn dialog_rows(
    rank: TensorRank,
    solves: &[LchSolve],
    path_mm: f64,
) -> Option<DialogColor> {
    let tensor = lch_color::tensor_from_solves(rank, solves)?;
    let face_up = lch_color::direction_swatches(&tensor, path_mm)
        .first()
        .copied()?;
    let triple = nearest_legacy_rgb(srgb_to_lab(face_up.map(f64::from)));
    // A colorless stone has no rows to keep: the triple alone describes it.
    let rays = RayBandRows::from_tensor(&tensor).filter(|rays| {
        !rays.o.is_empty()
            && !rays.e.is_empty()
            && rays.beta.as_ref().is_none_or(|beta| !beta.is_empty())
    });
    Some(DialogColor {
        bands: None,
        triple: Some(triple),
        rays,
    })
}

/// The color the dialog holds after "Apply Color" on the single color editor: the solve's bands
/// (none for a solve without bands) beside its nearest legacy triple.
pub(super) fn single_color(solve: &LchSolve) -> DialogColor {
    DialogColor {
        bands: (!solve.bands.is_empty()).then(|| solve.bands.clone()),
        triple: Some(solve.legacy_triple()),
        rays: None,
    }
}

/// "Apply Color" of the dialog's row editor: the rows are held by the dialog until Save, the
/// triple goes through the same path as the single editor's result. `false` while not every row
/// is matched.
pub(super) fn apply_dialog_rows(
    ui: &MainWindow,
    drafts: &DraftSession,
    axes: &SharedAxes,
) -> bool {
    let (rank, path, rows, solves) = {
        let state = lock_axes(axes);
        (
            state.rank,
            state.path_mm,
            state.lch.len(),
            state.solves.clone(),
        )
    };
    let solves: Vec<LchSolve> = solves.into_iter().flatten().collect();
    if solves.is_empty() || solves.len() != rows {
        return false;
    }
    let Some(held) = dialog_rows(rank, &solves, path) else {
        return false;
    };
    let [r, g, b] = held.triple.unwrap_or_default();
    drafts.hold_pick(held);
    ui.global::<PhysicscolorModel>()
        .invoke_fixed_color_picked(r, g, b);
    true
}

#[cfg(test)]
mod tests {
    use super::super::tests::fake_solve;
    use super::*;
    use pleochroma_editor::material_editor::form::optical_character_to_index;

    /// A free pick keeps the solver's bands, not three values only.
    #[test]
    fn an_applied_color_is_kept_as_bands() {
        let mut solve = fake_solve([50.0, 40.0, 265.0]);
        assert_eq!(
            single_color(&solve),
            DialogColor {
                bands: Some(vec![[460.0, 1500.0, 0.2]]),
                triple: Some(solve.legacy_triple()),
                rays: None,
            }
        );
        solve.bands = Vec::new();
        assert_eq!(
            single_color(&solve),
            DialogColor {
                bands: None,
                triple: Some(solve.legacy_triple()),
                rays: None,
            }
        );
    }

    /// The dialog's optical-character combo (isotropic, uniaxial +/-, biaxial +/-) gives the rows.
    #[test]
    fn the_dialogs_optical_character_decides_how_many_color_rows_it_has() {
        let rows = |character| {
            lch_color::axis_rows(dialog_rank(optical_character_to_index(character))).len()
        };
        assert_eq!(rows(OpticalCharacter::Isotropic), 1);
        assert_eq!(rows(OpticalCharacter::UniaxialPositive), 2);
        assert_eq!(rows(OpticalCharacter::UniaxialNegative), 2);
        assert_eq!(rows(OpticalCharacter::BiaxialPositive), 3);
        assert_eq!(rows(OpticalCharacter::BiaxialNegative), 3);
        assert_eq!(
            dialog_rank(-1),
            TensorRank::Isotropic,
            "out of range is the single color"
        );
    }

    /// Two solved directions become per-ray rows of a pleochroic tensor, with the nearest legacy
    /// triple beside them, and no isotropic bands.
    #[test]
    fn the_dialogs_rows_become_per_ray_bands_beside_a_legacy_triple() {
        use std::sync::atomic::AtomicBool;
        let cancel = AtomicBool::new(false);
        let blue = lch_color::solve_lch([50.0, 40.0, 265.0], 5.0, &cancel).expect("solves");
        let green = lch_color::solve_lch([60.0, 40.0, 140.0], 5.0, &cancel).expect("solves");
        let held = dialog_rows(TensorRank::Uniaxial, &[blue.clone(), green.clone()], 5.0)
            .expect("two rows fit a uniaxial material");
        assert_eq!(held.bands, None);
        assert!(held.triple.is_some());
        let rays = held.rays.as_ref().expect("per-ray rows");
        assert!(!rays.is_biaxial());
        assert_eq!(rays.o, blue.bands);
        assert_eq!(rays.e, green.bands);
        assert!(rays.to_tensor().is_pleochroic);
        // The wrong number of solves for the rank gives nothing.
        assert!(dialog_rows(TensorRank::Biaxial, &[blue.clone(), green], 5.0).is_none());
        assert!(dialog_rows(TensorRank::Uniaxial, &[blue], 5.0).is_none());
    }

    #[test]
    fn the_open_rows_change_only_with_the_number_of_directions() {
        use TensorRank::{Biaxial, Isotropic, Uniaxial};
        let blue = [50.0, 40.0, 265.0];
        let green = [60.0, 40.0, 140.0];
        let dialog = Some(ColorEditorHost::MaterialDialog);
        let two = [blue, green];
        assert_eq!(
            rows_after_character(dialog, Uniaxial, Biaxial, &two),
            Some(vec![blue, blue, green])
        );
        assert_eq!(rows_after_character(dialog, Uniaxial, Uniaxial, &two), None);
        let stone = Some(ColorEditorHost::StoneTab);
        assert_eq!(rows_after_character(stone, Uniaxial, Biaxial, &two), None);
        assert_eq!(rows_after_character(None, Uniaxial, Biaxial, &two), None);
        assert_eq!(
            rows_after_character(dialog, Uniaxial, Isotropic, &two).map(|rows| rows.len()),
            Some(1)
        );
        assert_eq!(
            rows_after_character(dialog, Isotropic, Uniaxial, &[blue]),
            Some(vec![blue, blue])
        );
    }

    /// The rows the dialog's editor opens on: the held per-direction color, converted, else the
    /// held single color on every row, else nothing.
    #[test]
    fn the_dialogs_rows_open_on_the_held_color() {
        let rays = RayBandRows {
            o: vec![[460.0, 2500.0, 0.25]],
            e: vec![[620.0, 2500.0, 0.25]],
            beta: None,
        };
        let held = DialogColor {
            rays: Some(rays.clone()),
            ..DialogColor::default()
        };
        let size = StoneSize::of_girdle(Some(5.0 / 1.5));
        let seed = dialog_seed(&held, OpticalCharacter::UniaxialNegative, size);
        assert_eq!(seed.len(), 2);
        assert_eq!(
            seed,
            lch_color::axis_lch_from_tensor(
                &rays.to_tensor(),
                AbsorptionUnit::PerMm,
                TensorRank::Uniaxial,
                size.width_mm
            )
        );
        // Two directions fill three: the middle one reads as the one along the axis.
        let three = dialog_seed(&held, OpticalCharacter::BiaxialPositive, size);
        assert_eq!(three.len(), 3);
        assert_eq!(three[0], three[1]);
        // And one direction takes their mean.
        assert_eq!(
            dialog_seed(&held, OpticalCharacter::Isotropic, size).len(),
            1
        );
        let biaxial_held = DialogColor {
            rays: Some(RayBandRows {
                beta: Some(vec![[540.0, 2500.0, 0.25]]),
                ..rays
            }),
            ..DialogColor::default()
        };
        assert_eq!(
            dialog_seed(&biaxial_held, OpticalCharacter::UniaxialPositive, size).len(),
            2
        );
        // A single legacy color goes on every row.
        let single = DialogColor {
            triple: Some([0.2, 0.4, 2.8]),
            ..DialogColor::default()
        };
        let seed = dialog_seed(&single, OpticalCharacter::BiaxialPositive, size);
        assert_eq!(seed.len(), 3);
        assert!(seed.iter().all(|row| *row == seed[0]));
        assert_eq!(
            dialog_seed(
                &DialogColor::default(),
                OpticalCharacter::UniaxialNegative,
                size
            ),
            [] as [[f64; 3]; 0]
        );
    }
}
