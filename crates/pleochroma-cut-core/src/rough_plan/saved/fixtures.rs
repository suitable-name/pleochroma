//! Shared fixtures of the saved-plan tests: a layout whose every figure follows from first
//! principles (so it passes the loader's cross-checks), and the helpers that write it.
//!
//! The layout is cut in the order Y, X, Z (`Yxz`: slabs across Y, bars across X, pieces
//! across Z) with a kerf of 0.3 mm and an allowance of 0.2 mm per side:
//!
//! | piece | slab (Y) | bar (X) | piece (Z) | piece box `[x, y, z]` | origin |
//! |-------|-----|-----|-----|-----------------|----------------|
//! | 0     | 4.0 | 3.0 | 3.5 | `[3.0, 4.0, 3.5]` | `[0, 0, 0]`    |
//! | 1     | 4.0 | 3.0 | 3.2 | `[3.0, 4.0, 3.2]` | `[0, 0, 3.8]`  |
//! | 2     | 3.0 | 2.5 | 3.0 | `[2.5, 3.0, 3.0]` | `[0, 4.3, 0]`  |
//!
//! (piece 1 starts after piece 0's 3.5 mm and one 0.3 mm kerf, slab 1 after slab 0's 4.0 mm
//! and one kerf). A stone is its piece less 0.4 mm on every axis (0.2 mm allowance per side).
//! The volumes 10, 8 and 5 mm³ are chosen freely; everything else follows: a carat is
//! `volume * SG / 200` (1 ct is 0.2 g, SG is g/cm³, 1 cm³ is 1000 mm³), the totals are sums,
//! the yield is the total volume over the rough's volume. The pieces reach at most 7.3 mm in
//! Y and 7.0 mm in Z, inside every rough the tests use (the smallest box is the pebble's
//! 18.4 x 11 x 9.6 mm).

use super::{
    axis::{FreePoseDto, StoneChoiceDto},
    convert::CandidateSource,
    dto::{SavedDesignDto, SavedPlanDto},
    format::{RankedLayout, SerializeInput, serialize_plan_to_toml},
};
use crate::crystal_axis::{ColorPresetId, OrientationRule, OrientationRuleKind, RuleStrength};
use crate::rough_plan::{
    Axis, BarCut, CutOrder, CutPlan, PlacedStone, PlanSettings, RoughBase, RoughCut, RoughLayout,
    RoughModel, SlabCut,
    fit::StonePose,
    orientation::{PlanSettingsOverrides, RuleChoice, RuleSetting},
};
use pleochroma_vault::model::solid_extents::SOLID_EXTENTS_VERSION;

pub const IDENTITY: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
pub const QUARTER_TURN: [[f64; 3]; 3] = [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]];
pub const TURN_3_4_5: [[f64; 3]; 3] = [[0.6, 0.0, -0.8], [0.0, 1.0, 0.0], [0.8, 0.0, 0.6]];
/// A right-handed frame whose table normal (`axes[1]`) is the rough's X axis.
pub const FACING_X: [[f64; 3]; 3] = [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

pub const MINIMAL_HEADER: &str = "format = \"pleochroma-rough-plan\"\nversion = 1\n";

/// The specific gravity of the fixture plan's material.
pub const SPECIFIC_GRAVITY: f64 = 3.51;

/// The stamp the fixture plan records for its library.
pub const LIBRARY_STAMP: u32 = 77;

/// One stone: the `piece` box at `origin`, 0.4 mm smaller in every axis, of `volume_mm3`.
fn stone(
    entry_id: i64,
    origin: [f64; 3],
    piece: [f64; 3],
    volume_mm3: f64,
    axes: [[f64; 3]; 3],
) -> PlacedStone {
    PlacedStone {
        entry_id,
        piece_origin_mm: origin,
        piece_size_mm: piece,
        stone_size_mm: piece.map(|side| side - 0.4),
        table_axis: Axis::Y,
        carat: volume_mm3 * SPECIFIC_GRAVITY / 200.0,
        volume_mm3,
        pose: StonePose {
            center_mm: [0, 1, 2].map(|i| 0.5f64.mul_add(piece[i], origin[i])),
            axes,
            mm_per_unit: 2.0,
        },
    }
}

/// The three stones of the fixture layout (designs 1, 2 and 1) with three different poses.
#[must_use]
pub fn sample_stones() -> Vec<PlacedStone> {
    vec![
        stone(1, [0.0, 0.0, 0.0], [3.0, 4.0, 3.5], 10.0, IDENTITY),
        stone(2, [0.0, 0.0, 3.8], [3.0, 4.0, 3.2], 8.0, QUARTER_TURN),
        stone(1, [0.0, 4.3, 0.0], [2.5, 3.0, 3.0], 5.0, TURN_3_4_5),
    ]
}

/// The fixture layout for a rough of `rough_volume_mm3`.
#[must_use]
pub fn sample_layout_with_volume(rough_volume_mm3: f64) -> RoughLayout {
    let stones = sample_stones();
    let total_volume_mm3: f64 = stones.iter().map(|s| s.volume_mm3).sum();
    let total_carat: f64 = stones.iter().map(|s| s.carat).sum();
    RoughLayout {
        cut_order: CutOrder::Yxz,
        stones,
        cut_plan: CutPlan {
            slabs: vec![
                SlabCut {
                    thickness_mm: 4.0,
                    bars: vec![BarCut {
                        width_mm: 3.0,
                        pieces_mm: vec![3.5, 3.2],
                    }],
                },
                SlabCut {
                    thickness_mm: 3.0,
                    bars: vec![BarCut {
                        width_mm: 2.5,
                        pieces_mm: vec![3.0],
                    }],
                },
            ],
        },
        total_carat,
        total_volume_mm3,
        yield_fraction: total_volume_mm3 / rough_volume_mm3,
        exact_fit: false,
    }
}

/// The volume of `model` as the loader measures it.
///
/// # Panics
///
/// Panics when the test rough cannot be measured.
#[must_use]
pub fn volume_of(model: &RoughModel) -> f64 {
    model
        .measure()
        .expect("the test rough has a volume")
        .volume_mm3
}

/// The fixture layout on `model`.
#[must_use]
pub fn sample_layout_in(model: &RoughModel) -> RoughLayout {
    sample_layout_with_volume(volume_of(model))
}

/// The fixture layout on the plain block.
#[must_use]
pub fn sample_layout() -> RoughLayout {
    sample_layout_in(&plain_block())
}

/// The fixture layout on `model` with stone 1's pose axes replaced.
#[must_use]
pub fn layout_with_axes(model: &RoughModel, axes: [[f64; 3]; 3]) -> RoughLayout {
    let mut layout = sample_layout_in(model);
    layout.stones[1].pose.axes = axes;
    layout
}

/// An exact single-stone fit on `model`: one stone of 12 mm³ whose piece is its own
/// 2.0 x 3.0 x 2.5 mm box at (1, 1, 1), one slab, bar and piece of that box in the order
/// X, Y, Z (as the planner writes it).
#[must_use]
pub fn exact_fit_layout_in(model: &RoughModel) -> RoughLayout {
    let mut placed = stone(1, [1.0, 1.0, 1.0], [2.0, 3.0, 2.5], 12.0, IDENTITY);
    placed.stone_size_mm = placed.piece_size_mm;
    RoughLayout {
        cut_order: CutOrder::Xyz,
        total_carat: placed.carat,
        total_volume_mm3: placed.volume_mm3,
        yield_fraction: placed.volume_mm3 / volume_of(model),
        stones: vec![placed],
        cut_plan: CutPlan {
            slabs: vec![SlabCut {
                thickness_mm: 2.0,
                bars: vec![BarCut {
                    width_mm: 3.0,
                    pieces_mm: vec![2.5],
                }],
            }],
        },
        exact_fit: true,
    }
}

#[must_use]
pub const fn settings() -> PlanSettings {
    PlanSettings {
        max_designs: 6,
        max_stones: 0,
        kerf_mm: 0.3,
        allowance_mm: 0.2,
        skin_mm: 0.0,
        min_width_mm: 1.0,
        specific_gravity: SPECIFIC_GRAVITY,
    }
}

/// The two sample designs the fixture layout uses (ids 1 and 2).
#[must_use]
pub fn sample_designs() -> Vec<SavedDesignDto> {
    vec![
        SavedDesignDto {
            entry_id: 1,
            title: "Barion Oval".to_string(),
            fingerprint: [1.3912, 0.67512, 0.4123],
            width_caliper: Some(1.25),
            extents_version: SOLID_EXTENTS_VERSION,
        },
        SavedDesignDto {
            entry_id: 2,
            title: "Emerald".to_string(),
            fingerprint: [1.5, 0.6, 0.35],
            width_caliper: Some(0.8),
            extents_version: SOLID_EXTENTS_VERSION,
        },
    ]
}

/// A plan written from the pieces as they are, without the loader's checks.
#[must_use]
pub fn write_with(
    model: &RoughModel,
    layouts: &[RankedLayout<'_>],
    designs: &[SavedDesignDto],
) -> String {
    write_with_settings(model, &settings(), layouts, designs)
}

/// [`write_with`] for a plan planned with `settings` (the stone cap, say) instead of the
/// fixture's.
///
/// # Panics
///
/// Panics when the fixture plan cannot be written.
#[must_use]
pub fn write_with_settings(
    model: &RoughModel,
    settings: &PlanSettings,
    layouts: &[RankedLayout<'_>],
    designs: &[SavedDesignDto],
) -> String {
    serialize_plan_to_toml(&SerializeInput {
        name: "Test plan",
        created_at: 1_790_000_000,
        library_id: Some(LIBRARY_STAMP),
        model,
        material_name: "Aquamarine",
        weighed_ct: Some(8.9),
        settings,
        candidate_source: CandidateSource::Library,
        designs,
        layouts,
    })
    .expect("the plan serialises")
}

/// A plan of `layouts` (ranked 1, 2, ...) with the fixture designs they use (a design no
/// stone uses is refused, so none at all when there are no layouts).
#[must_use]
pub fn write(model: &RoughModel, layouts: &[RoughLayout]) -> String {
    let ranked: Vec<RankedLayout<'_>> = layouts
        .iter()
        .enumerate()
        .map(|(i, layout)| RankedLayout {
            rank: i + 1,
            layout,
        })
        .collect();
    let used: Vec<SavedDesignDto> = sample_designs()
        .into_iter()
        .filter(|design| {
            layouts
                .iter()
                .any(|layout| layout.stones.iter().any(|s| s.entry_id == design.entry_id))
        })
        .collect();
    write_with(model, &ranked, &used)
}

/// A 20 x 12 x 10 mm block with `cuts`.
#[must_use]
pub const fn block(cuts: Vec<RoughCut>) -> RoughModel {
    RoughModel::new(
        RoughBase::Block {
            x_mm: 20.0,
            y_mm: 12.0,
            z_mm: 10.0,
        },
        cuts,
    )
}

/// The 20 x 12 x 10 mm block (2400 mm³).
#[must_use]
pub const fn plain_block() -> RoughModel {
    block(Vec::new())
}

/// The loader's refusal of `text`.
#[must_use]
pub fn expect_error(text: &str) -> String {
    super::format::parse_and_validate_plan(text).expect_err("the plan must be refused")
}

/// The document of `text`.
///
/// # Panics
///
/// Panics when `text` is not a plan document.
#[must_use]
pub fn document(text: &str) -> SavedPlanDto {
    toml::from_str(text).expect("the document parses")
}

/// The orientation rule `kind` within `tolerance_deg`, of `strength`.
#[must_use]
pub const fn rule(
    kind: OrientationRuleKind,
    tolerance_deg: f64,
    strength: RuleStrength,
) -> RuleChoice {
    RuleChoice::Set(OrientationRule {
        kind,
        tolerance_deg,
        strength,
    })
}

/// A set of settings that uses every field of the rule tables.
#[must_use]
pub fn busy_overrides() -> PlanSettingsOverrides {
    let mut overrides = PlanSettingsOverrides::default();
    overrides.set_plan(RuleSetting {
        choice: rule(
            OrientationRuleKind::InTablePlane,
            10.0,
            RuleStrength::Required,
        ),
        reason: "cut for color".to_string(),
        remembered_weight: None,
    });
    overrides.set_design(
        1,
        RuleSetting {
            choice: RuleChoice::Ignore,
            reason: "this one lies flat".to_string(),
            remembered_weight: None,
        },
    );
    overrides.set_design(
        2,
        RuleSetting {
            choice: rule(
                OrientationRuleKind::CustomAngle {
                    tilt_deg: 30.0,
                    azimuth_deg: Some(45.0),
                },
                12.5,
                RuleStrength::Preferred {
                    weight_per_deg: 0.5,
                },
            ),
            reason: String::new(),
            remembered_weight: None,
        },
    );
    overrides.set_design(
        3,
        RuleSetting {
            choice: rule(
                OrientationRuleKind::FaceUp(ColorPresetId::BestBlueFaceUp),
                15.0,
                RuleStrength::Preferred {
                    weight_per_deg: 0.25,
                },
            ),
            reason: String::new(),
            remembered_weight: None,
        },
    );
    overrides
}

/// A free pose of a stone that stands apart from the fixture layout's poses.
#[must_use]
pub const fn free_pose() -> StonePose {
    StonePose {
        center_mm: [1.0, 2.0, 3.0],
        axes: [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
        mm_per_unit: 2.5,
    }
}

/// The file form of a full stone choice: box pose 2, the pose of [`free_pose`] and a Reason.
#[must_use]
pub fn stone_dto(layout: u32, stone: u32, locked: bool) -> StoneChoiceDto {
    StoneChoiceDto {
        layout,
        stone,
        pose: Some(2),
        locked,
        reason: "keep".to_string(),
        free_pose: Some(FreePoseDto {
            center_mm: [1.0, 2.0, 3.0],
            axes: [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
            mm_per_unit: 2.5,
        }),
    }
}

/// The fixture plan as a document with `edit` applied, written with the version its content
/// needs.
///
/// # Panics
///
/// Panics when the edited document cannot be written.
#[must_use]
pub fn edited(edit: impl FnOnce(&mut SavedPlanDto)) -> String {
    let mut dto = document(&write(&plain_block(), &[sample_layout()]));
    edit(&mut dto);
    dto.version = dto.content_version();
    toml::to_string_pretty(&dto).expect("the document is written")
}
