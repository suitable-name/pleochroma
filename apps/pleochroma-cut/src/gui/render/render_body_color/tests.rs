use std::{
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::{
        AbsorptionUnit,
        body_color::BODY_COLOR_PRESETS,
        variants::{TensorRank, VariantProvenance},
    },
};
use pleochroma_cut_core::material::VariantChoice;
use pleochroma_editor::{lch_color::LchSolve, material::ColorEntry};
use slint::ComponentHandle;

use super::*;
use crate::{
    MainWindow, ViewportModel,
    bridge::render_thread::{ColorTarget, PlanesOwner, ViewFollows},
};

mod control;
mod list;
mod picks;
mod rows;
mod saved;
mod swatches;
mod view_color;

/// A view that does not follow the design's material: the picture toolbar's own color applies.
fn unlinked() -> ViewFollows {
    ViewFollows {
        material_linked: false,
        ..ViewFollows::default()
    }
}

const YELLOW: [f32; 3] = BODY_COLOR_PRESETS[5].absorption_rgb;

/// A pleochroic uniaxial tensor with different o and e bands, light enough that a 7 mm stone is
/// clearly not black.
fn pleochroic_tensor() -> AbsorptionTensor {
    AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::energy(550.0, 1500.5, 0.08)],
        vec![AbsorptionBand::new(430.0, 40.0, 0.05)],
    )
}

/// A choice of the built-in kind (not a Custom Color) with a pleochroic tensor.
fn named_choice() -> VariantChoice {
    VariantChoice {
        key: "user.test".to_owned(),
        label: "Mine".to_owned(),
        absorption: pleochroic_tensor(),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.0,
    }
}

/// The variant a cutter saved for Sapphire (what `saved_variants` of the port returns).
fn saved_variant() -> ColorVariant {
    ColorVariant {
        key: "user.test".to_owned(),
        label: "Mine".to_owned(),
        material: "Sapphire".to_owned(),
        absorption: pleochroic_tensor(),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.0,
        provenance: VariantProvenance::User,
    }
}

/// A solve of one direction that never ran the solver: one energy band at `centre_nm`.
fn fake_solve(centre_nm: f32) -> LchSolve {
    LchSolve {
        lch: [50.0, 30.0, 265.0],
        path_mm: 5.0,
        delta_e: 0.0,
        reachable: true,
        bands: vec![[centre_nm, 1500.0, 0.2]],
        swatches: vec![[0.5, 0.5, 0.5]],
    }
}

fn sapphire() -> GemMaterial {
    GemMaterial::sapphire()
}

fn diamond() -> GemMaterial {
    GemMaterial::diamond()
}

/// The list of `host` with the saved variant of Sapphire and the `shown` color.
fn list_of(host: &GemMaterial, shown: &MaterialSelection) -> ColorList {
    color_list(Some(host), &[saved_variant()], shown)
}

fn input<'a>(
    target: ColorTarget,
    shown: &'a MaterialSelection,
    list: &'a ColorList,
) -> ControlInput<'a> {
    ControlInput {
        target,
        physics: false,
        zoned: false,
        shown,
        items: &list.items,
        host: Some(&list.host),
        stone_width_mm: 0.0,
    }
}

fn position_of(list: &ColorList, wanted: &ColorEntry) -> usize {
    list.items
        .iter()
        .position(|item| item.entry == *wanted)
        .expect("the entry is listed")
}

fn with_variant(choice: VariantChoice) -> MaterialSelection {
    MaterialSelection::none().with_color_variant(Some(choice))
}

fn with_triple(rgb: [f32; 3]) -> MaterialSelection {
    MaterialSelection::none().with_body_color(Some(rgb))
}


