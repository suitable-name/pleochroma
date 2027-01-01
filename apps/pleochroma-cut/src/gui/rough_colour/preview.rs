//! What the Rough Planner needs to color its previews and to turn stones.
//!
//! The plan's stored color and the cutter's pose choice as plain data, the color of a
//! planned stone, and the "Stone Orientation" option on the results.
//!
//! Window-free. The planner calls [`read_plan_color`] where a plan's color can have changed,
//! hands the [`PreviewInputs`] to its worker threads, and they call [`stone_colours`] with the
//! effective layout.
//! The draw is the rasteriser's, which paints flat facet colors, so the color of a stone is the
//! color it shows face-up: the absorption of each zone of the rough, weighted by the zone's share
//! of the face-up path, which comes from the same cheap predictor the pose choice uses. The color
//! comes from the zones of the rough alone, not from the plan's material.

use super::store::{
    AdoptRequest, HostMaterial, PoseChoices, StagedAdoption, load_pose_choices,
    load_rough_colour_zones, stage_adoption,
};

mod pose_job;
#[cfg(test)]
mod read_tests;

use crate::gui::optics::crystal_optics::gem_material_from_row;
use anyhow::Result;
use std::{cell::RefCell, sync::Arc};
use pleochroma::{
    color::{Illuminant, body_colors},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::GemMaterial,
        zoning::ZonedAbsorption,
    },
};
use pleochroma_cut_core::rough_plan::{
    PlacedStone, RoughLayout, rough_to_stone_map,
    zoned_plan::{DesignPlacement, FaceUpPredictor, PoseGoal, StonePlacement},
};
use pleochroma_editor::rough_planner::inputs::{ListedMaterial, listed_material};
use pleochroma_vault::{db::sqlite::Database, model::material::CustomMaterialRow};
pub use pose_job::{PoseCommit, PoseJobs, PoseTicket, commit_poses, score_poses};

/// The host material of a plan, owned (a custom row is kept as the row, because adopting copies
/// the row, not the material built from it).
#[derive(Debug, Clone)]
pub enum OwnedHost {
    /// A catalogue (custom) material (boxed: the variants differ a lot in size).
    Custom(Box<CustomMaterialRow>),
    /// A built-in preset (boxed for the same reason).
    BuiltIn(Box<GemMaterial>),
}

impl OwnedHost {
    /// The host as the material the preview is built from.
    #[must_use]
    pub fn material(&self) -> GemMaterial {
        match self {
            Self::Custom(row) => gem_material_from_row(row),
            Self::BuiltIn(material) => (**material).clone(),
        }
    }

    /// The host as `store::stage_adoption` takes it.
    #[must_use]
    pub fn as_host(&self) -> HostMaterial<'_> {
        match self {
            Self::Custom(row) => HostMaterial::Custom(row),
            Self::BuiltIn(material) => HostMaterial::BuiltIn(material),
        }
    }
}

/// The host material the planner's material list shows as `name` (compared ASCII
/// case-insensitively), by the list's own naming ([`listed_material`]).
///
/// `None` for a name that stands for nothing.
///
/// # Errors
///
/// The library cannot be read. No built-in material stands in for a catalogue material then.
pub fn resolve_host(db: &Database, name: &str) -> Result<Option<OwnedHost>> {
    let failed: RefCell<Option<anyhow::Error>> = RefCell::new(None);
    let found = listed_material(name, |stored| {
        db.get_custom_material(stored).unwrap_or_else(|error| {
            failed.borrow_mut().get_or_insert(error);
            None
        })
    });
    if let Some(error) = failed.into_inner() {
        return Err(error.context(format!(
            "The material '{name}' could not be read from the library"
        )));
    }
    Ok(found.map(|found| match found {
        ListedMaterial::BuiltIn(material) => OwnedHost::BuiltIn(material),
        ListedMaterial::Catalogue(row) => OwnedHost::Custom(Box::new(row)),
    }))
}

/// Everything the previews of one saved plan need.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewInputs {
    /// The plan's saved plan id.
    pub plan_id: i64,
    /// The rough's zones, rough frame, mm.
    pub rough_zoned: ZonedAbsorption,
}

/// What the library holds for the color of one saved plan.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanColorRead {
    /// The cutter's stored pose choices.
    pub poses: PoseChoices,
    /// The stored Stone Orientation of the plan.
    pub option: PoseOption,
    /// The plan's rough color.
    pub color: StoredColor,
}

/// The rough color of a saved plan.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum StoredColor {
    /// The plan has none.
    #[default]
    Absent,
    /// It has one the previews can show.
    Ready(Arc<PreviewInputs>),
    /// It has one that cannot be shown; the sentence for the cutter.
    Unusable(String),
}

/// The pose choices and the rough color of plan `plan_id`.
///
/// A color that cannot be read is [`StoredColor::Unusable`], not an error: the poses still
/// count.
///
/// # Errors
///
/// The pose choices cannot be read.
pub fn read_plan_color(db: &Database, plan_id: i64) -> Result<PlanColorRead> {
    let poses = load_pose_choices(db, plan_id)?;
    let option = if db.plan_best_color(plan_id)? {
        PoseOption::BestColour
    } else {
        PoseOption::Keep
    };
    let color = match load_rough_colour_zones(db, plan_id) {
        Ok(None) => StoredColor::Absent,
        Ok(Some(colour)) => StoredColor::Ready(Arc::new(PreviewInputs {
            plan_id,
            rough_zoned: colour.zoned,
        })),
        Err(error) => StoredColor::Unusable(cannot_be_used(&error)),
    };
    Ok(PlanColorRead {
        poses,
        option,
        color,
    })
}

/// Why a stored rough color is not shown, as a sentence for the cutter.
#[must_use]
pub fn cannot_be_used(error: &anyhow::Error) -> String {
    let reason = format!("{error:#}");
    let reason = reason.trim_end();
    let reason = reason.strip_suffix('.').unwrap_or(reason);
    if reason.is_empty() {
        "The plan's rough color cannot be used.".to_owned()
    } else {
        format!("The plan's rough color cannot be used: {reason}.")
    }
}

#[cfg(test)]
thread_local! {
    /// How many predictors [`stone_colours`] built on this thread.
    static PREDICTORS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The color `stone` (already in its chosen pose) shows face-up, from the plan's zones.
///
/// `predictor` is that of the rough of `inputs`.
///
/// Each zone's absorption weighted by its share of the face-up path (the predictor of the pose
/// choice), seen under D65 over the face-up path length. `None` when the placement is unusable.
///
/// `design_height_units` is the design's own height from table to culet in model units. The stone
/// is as high as that times its pose's millimetres per unit, which for a freely tilted stone is
/// less than its bounding box along the nearest rough axis; without it (`None`, or a number that
/// is not a positive height) the box height stands in.
#[must_use]
pub fn stone_colour(
    inputs: &PreviewInputs,
    predictor: &FaceUpPredictor,
    stone: &PlacedStone,
    design: DesignPlacement,
    design_height_units: Option<f64>,
) -> Option<[u8; 3]> {
    // Refuses an unusable placement; the zones themselves are read where they are, in the rough.
    rough_to_stone_map(&stone.pose, &design)?;
    let height_mm = design_height_units
        .filter(|height| height.is_finite() && *height > 0.0)
        .map_or_else(
            || stone.stone_size_mm[stone.table_axis.index()],
            |height| height * stone.pose.mm_per_unit,
        );
    let face_up = predictor.predict(stone, &stone.pose, height_mm);
    let weighted = face_up
        .fractions
        .iter()
        .enumerate()
        .filter_map(|(index, share)| {
            if *share <= 0.0 {
                return None;
            }
            let zone = inputs.rough_zoned.zone_absorption(index)?;
            Some((pleochroma::cast::f64_to_f32(*share), &zone.tensor))
        });
    let tensor = face_up_tensor(weighted);
    Some(
        body_colors(&tensor, face_up.path_mm, Illuminant::D65)
            .unpolarised
            .srgb,
    )
}

/// The zones' absorption weighted by their share of the face-up path, per principal direction:
/// a dichroic or trichroic zone keeps its directions instead of being read as its ordinary ray
/// A zone without a third direction counts its ordinary ray there,
/// as the unpolarised mean (2 o + e) / 3 does.
fn face_up_tensor<'a>(
    zones: impl Iterator<Item = (f32, &'a AbsorptionTensor)>,
) -> AbsorptionTensor {
    let scaled = |bands: &[AbsorptionBand], share: f32| -> Vec<AbsorptionBand> {
        bands
            .iter()
            .map(|band| AbsorptionBand {
                peak: band.peak * share,
                ..*band
            })
            .collect()
    };
    let (mut o_ray, mut e_ray, mut beta_ray) = (Vec::new(), Vec::new(), Vec::new());
    let mut has_beta = false;
    for (share, tensor) in zones {
        // A clear zone adds no band, and must not add an empty third direction either.
        if !tensor.has_bands() {
            continue;
        }
        o_ray.extend(scaled(&tensor.o_ray, share));
        e_ray.extend(scaled(&tensor.e_ray, share));
        has_beta |= tensor.beta_ray.is_some();
        beta_ray.extend(scaled(
            tensor.beta_ray.as_deref().unwrap_or(&tensor.o_ray),
            share,
        ));
    }
    AbsorptionTensor::from_parts(o_ray, e_ray, has_beta.then_some(beta_ray), false)
}

/// The color of every stone of `layout` (already posed), in stone order.
///
/// `None` for a stone whose design placement `placement_of` does not know, or whose placement
/// is unusable (it keeps the palette color). `height_of` gives a design's height in model units
/// (see [`stone_colour`]); a design it does not know is colored with the box height.
#[must_use]
pub fn stone_colours(
    inputs: &PreviewInputs,
    layout: &RoughLayout,
    placement_of: &dyn Fn(i64) -> Option<DesignPlacement>,
    height_of: &dyn Fn(i64) -> Option<f64>,
) -> Vec<Option<[u8; 3]>> {
    #[cfg(test)]
    PREDICTORS.with(|built| built.set(built.get() + 1));
    let predictor = FaceUpPredictor::new(&inputs.rough_zoned);
    layout
        .stones
        .iter()
        .map(|stone| {
            let design = placement_of(stone.entry_id)?;
            stone_colour(inputs, &predictor, stone, design, height_of(stone.entry_id))
        })
        .collect()
}

// ---- adopting a stone ------------------------------------------------------------------------

/// The stone a "Use color" click adopts.
#[derive(Debug, Clone, Copy)]
pub struct AdoptTarget<'a> {
    /// The plan's name: the first stem of the new material's name.
    pub rough_name: &'a str,
    /// The stone's design's title: the second stem of the new material's name.
    pub design_title: &'a str,
    /// The result the stone is in: the effective layout, with every stone in the pose it is
    /// cut in.
    pub layout: &'a RoughLayout,
    /// The stone's place in the result.
    pub stone_index: usize,
    /// How the stone's design sits in the planner's caliper frame.
    pub design: DesignPlacement,
    /// The design's rotating-caliper width, in model units (`DesignInfo::width_units`): what the
    /// editor's girdle width measures, so the editor's millimetres per unit equal the pose's.
    pub design_width_units: f64,
}

/// Stages the adoption of one planned stone, taken as it is in the layout: its color as the
/// custom material "<plan> - <design> color" (`store::stage_adoption`).
///
/// Nothing is written; `StagedAdoption::commit` writes it once the editor takes the change, so a
/// refused open does not touch the cutter's materials. The stone's width is the design's real
/// width (`design_width_units` times the pose's millimetres per unit).
///
/// # Errors
///
/// The result has no such stone, or `store::stage_adoption` refuses (an unusable pose, a
/// material of the cutter's own, a vault read).
pub fn stage_adopt(
    db: &Database,
    host: &OwnedHost,
    rough_zoned: &ZonedAbsorption,
    target: &AdoptTarget<'_>,
) -> Result<StagedAdoption> {
    let Some(stone) = target.layout.stones.get(target.stone_index) else {
        anyhow::bail!("This layout has no stone {}", target.stone_index + 1);
    };
    stage_adoption(
        db,
        &AdoptRequest {
            rough_name: target.rough_name,
            design_title: target.design_title,
            rough_zoned,
            placement: StonePlacement {
                pose: stone.pose,
                design: target.design,
            },
            stone_width_mm: target.design_width_units * stone.pose.mm_per_unit,
            host: host.as_host(),
        },
    )
}

// ---- the "Stone Orientation" option ------------------------------------------------------------

/// The choice on the results: "Keep planner pose" or "Best color".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PoseOption {
    /// Every stone keeps the pose the planner gave it.
    #[default]
    Keep,
    /// Every stone takes the box-symmetric pose with the most of the innermost zone face-up.
    BestColour,
}

impl PoseOption {
    /// The value of `Zoning.pose_option`.
    #[must_use]
    pub const fn index(self) -> i32 {
        match self {
            Self::Keep => 0,
            Self::BestColour => 1,
        }
    }

    /// The option a `Zoning.pose_option_changed` value names.
    #[must_use]
    pub const fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Keep),
            1 => Some(Self::BestColour),
            _ => None,
        }
    }

    /// What the pose choice optimises: the share of the innermost zone (the last one, which is the
    /// core of a watermelon) face-up. A rough without shaped zones has nothing to choose.
    #[must_use]
    pub const fn goal(self, zoned: &ZonedAbsorption) -> PoseGoal {
        match self {
            Self::Keep => PoseGoal::KeepCanonical,
            Self::BestColour if zoned.zones.is_empty() => PoseGoal::KeepCanonical,
            Self::BestColour => PoseGoal::MostOfZone(zoned.zones.len()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_colour::{
        store::load_material_zoning,
        test_store::{
            LibraryFile, absorber, layout_of, memory_library, save_custom, stone_at, watermelon,
        },
    };
    use pleochroma::optics::zoning::ZoneAbsorption;
    use pleochroma_cut_core::rough_plan::zoned_plan::{adopt_colour, pose_variant};
    use pleochroma_editor::rough_planner::inputs::built_in_material;

    fn stone(centre_y: f64) -> PlacedStone {
        stone_at([0.0, centre_y, 0.0])
    }

    fn inputs() -> PreviewInputs {
        PreviewInputs {
            plan_id: 1,
            rough_zoned: watermelon(),
        }
    }

    /// [`stone_colour`] with a predictor of its own.
    fn single(
        inputs: &PreviewInputs,
        stone: &PlacedStone,
        design: DesignPlacement,
        height: Option<f64>,
    ) -> Option<[u8; 3]> {
        let predictor = FaceUpPredictor::new(&inputs.rough_zoned);
        stone_colour(inputs, &predictor, stone, design, height)
    }

    #[test]
    fn a_layout_builds_one_predictor_for_all_its_stones() {
        let inputs = inputs();
        let built = || PREDICTORS.with(std::cell::Cell::get);
        let of_layout = |stones: Vec<PlacedStone>| {
            stone_colours(
                &inputs,
                &layout_of(stones, false),
                &|entry| (entry == 1).then_some(DesignPlacement::IDENTITY),
                &|_| None,
            )
        };
        let alone =
            |centre_y| single(&inputs, &stone(centre_y), DesignPlacement::IDENTITY, None);

        let before = built();
        let all = of_layout(vec![stone(-3.0), stone(0.0), stone(30.0)]);
        assert_eq!(built(), before + 1);
        assert_eq!(all, [alone(-3.0), alone(0.0), alone(30.0)]);
        assert!(all.iter().all(Option::is_some));

        assert_eq!(of_layout(Vec::new()), [] as [Option<[u8; 3]>; 0]);

        let mut unknown = stone(0.0);
        unknown.entry_id = 2;
        let all = of_layout(vec![stone(-3.0), unknown, stone(30.0)]);
        assert_eq!(all, [alone(-3.0), None, alone(30.0)]);
    }

    /// The color of the bands of `tensors`, each scaled by its share, over `path_mm`.
    fn expected(shares: &[f64], tensors: &[&AbsorptionTensor], path_mm: f64) -> [u8; 3] {
        let scaled = |bands: &[AbsorptionBand], share: f32| -> Vec<AbsorptionBand> {
            bands
                .iter()
                .map(|band| AbsorptionBand {
                    peak: band.peak * share,
                    ..*band
                })
                .collect()
        };
        let (mut o_ray, mut e_ray) = (Vec::new(), Vec::new());
        for (&share, tensor) in shares.iter().zip(tensors) {
            if share <= 0.0 {
                continue;
            }
            let share = pleochroma::cast::f64_to_f32(share);
            o_ray.extend(scaled(&tensor.o_ray, share));
            e_ray.extend(scaled(&tensor.e_ray, share));
        }
        let tensor = AbsorptionTensor::from_parts(o_ray, e_ray, None, false);
        body_colors(&tensor, path_mm, Illuminant::D65)
            .unpolarised
            .srgb
    }

    #[test]
    fn the_color_of_a_stone_does_not_depend_on_the_material() {
        let band = |peak| vec![AbsorptionBand::new(600.0, 40.0, peak)];
        let zoned = watermelon();
        let mut dichroic = watermelon();
        dichroic.zones[0].absorption =
            ZoneAbsorption::per_mm(AbsorptionTensor::uniaxial(band(0.9), band(0.2)));
        let mut clear_rind = watermelon();
        clear_rind.base = ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new()));

        let colour_of = |rough: &ZonedAbsorption, stone: &PlacedStone| {
            let inputs = PreviewInputs {
                plan_id: 1,
                rough_zoned: rough.clone(),
            };
            single(&inputs, stone, DesignPlacement::IDENTITY, None).expect("a color")
        };
        let expected_of = |rough: &ZonedAbsorption, stone: &PlacedStone, shares: Option<&[f64]>| {
            let face_up = FaceUpPredictor::new(rough).predict(stone, &stone.pose, 6.0);
            let shares = shares.unwrap_or(&face_up.fractions[..2]);
            expected(
                shares,
                &[&rough.base.tensor, &rough.zones[0].absorption.tensor],
                face_up.path_mm,
            )
        };

        let (rind, core) = (stone(30.0), stone(-3.0));
        let in_rind = colour_of(&zoned, &rind);
        assert_eq!(in_rind, expected_of(&zoned, &rind, Some(&[1.0, 0.0])));
        let in_core = colour_of(&zoned, &core);
        assert_eq!(in_core, expected_of(&zoned, &core, None));
        assert_ne!(in_rind, in_core);
        let in_dichroic = colour_of(&dichroic, &core);
        assert_eq!(in_dichroic, expected_of(&dichroic, &core, None));
        assert_ne!(in_dichroic, in_core);
        assert_eq!(
            colour_of(&clear_rind, &core),
            expected_of(&clear_rind, &core, None)
        );
    }

    #[test]
    fn the_host_is_the_material_the_list_shows_under_the_name() {
        let db = memory_library();
        assert!(matches!(
            resolve_host(&db, "Quartz"),
            Ok(Some(OwnedHost::BuiltIn(_)))
        ));
        assert!(resolve_host(&db, "Unobtainium").unwrap().is_none());
    }

    #[test]
    fn an_unreadable_library_is_no_missing_material() {
        let library = LibraryFile::new();
        let db = library.open();
        save_custom(&db, "My Garnet");
        assert!(matches!(
            resolve_host(&db, "Quartz"),
            Ok(Some(OwnedHost::BuiltIn(_)))
        ));
        assert!(matches!(
            resolve_host(&db, "My Garnet"),
            Ok(Some(OwnedHost::Custom(_)))
        ));
        assert!(resolve_host(&db, "Unobtainium").unwrap().is_none());

        rusqlite::Connection::open(&library.path)
            .expect("a second handle")
            .execute_batch("DROP TABLE custom_gem_materials")
            .expect("dropped");
        let message = format!("{:#}", resolve_host(&db, "My Garnet").unwrap_err());
        assert!(
            message.starts_with("The material 'My Garnet' could not be read from the library"),
            "{message}"
        );
        // The library is asked first for a second name: no built-in stands in.
        assert!(resolve_host(&db, "Sphene").is_err());
        assert!(matches!(
            resolve_host(&db, "Quartz"),
            Ok(Some(OwnedHost::BuiltIn(_)))
        ));
    }

    /// A host is found by its whole name or its second name, never by a
    /// material name that merely occurs inside the text ("Fine Blue Sapphire" is no sapphire).
    #[test]
    fn a_host_is_matched_by_its_whole_name_not_by_a_substring() {
        let db = memory_library();
        let quartz = built_in_material("quartz").expect("the whole name in any letter case");
        assert!(quartz.name.eq_ignore_ascii_case("Quartz"));
        assert!(built_in_material("Fine Blue Quartz").is_none());
        assert!(
            resolve_host(&db, "Rough Quartz Crystal")
                .unwrap()
                .is_none()
        );
        let target = GemMaterial::alias_target("Sphene").expect("a second name");
        assert_eq!(
            built_in_material("Sphene").map(|m| m.name),
            Some(target.to_string())
        );
    }

    /// A dichroic zone keeps its two directions in the face-up tensor,
    /// weighted by its share of the path, not the ordinary ray in both.
    #[test]
    fn the_face_up_tensor_keeps_the_directions_of_a_dichroic_zone() {
        let band = |peak| vec![AbsorptionBand::new(600.0, 40.0, peak)];
        let dichroic = AbsorptionTensor::uniaxial(band(0.8), band(0.2));
        let plain = AbsorptionTensor::isotropic(band(0.4));
        let tensor = face_up_tensor([(0.5_f32, &dichroic), (0.5, &plain)].into_iter());
        assert!(tensor.pleochroic());
        assert!((tensor.o_ray[0].peak - 0.4).abs() < 1e-6);
        assert!((tensor.e_ray[0].peak - 0.1).abs() < 1e-6);
        assert!(tensor.beta_ray.is_none());
        let only_plain = face_up_tensor([(1.0_f32, &plain)].into_iter());
        assert!(!only_plain.pleochroic());
    }

    #[test]
    fn the_core_shows_red_and_the_rind_shows_pale() {
        let inputs = inputs();
        // A stone in the core (the rod is at y = -3, the table normal is +y, the path runs from
        // the table down through the rod) against one in the pale rind far above it.
        let in_core = single(&inputs, &stone(-3.0), DesignPlacement::IDENTITY, None).unwrap();
        let in_rind = single(&inputs, &stone(30.0), DesignPlacement::IDENTITY, None).unwrap();
        // The 600 nm absorber of the core darkens the red and green channels, so the core is
        // darker than the rind and differs from it.
        let sum = |c: [u8; 3]| u32::from(c[0]) + u32::from(c[1]) + u32::from(c[2]);
        assert!(sum(in_core) < sum(in_rind), "{in_core:?} vs {in_rind:?}");
        assert_ne!(in_core, in_rind);
    }

    #[test]
    fn an_unusable_placement_has_no_colour() {
        let inputs = inputs();
        let bad = DesignPlacement {
            width_dir: [0.0, 0.0],
            centre_units: [0.0; 3],
        };
        assert!(single(&inputs, &stone(0.0), bad, None).is_none());
        let all = stone_colours(
            &inputs,
            &layout_of(vec![stone(0.0)], false),
            &|_| None,
            &|_| None,
        );
        assert_eq!(all, vec![None]);
        // A height that is none is the box height.
        let colour = |height| {
            single(&inputs, &stone(0.0), DesignPlacement::IDENTITY, height).expect("a color")
        };
        let boxed = colour(None);
        assert_eq!(colour(Some(0.0)), boxed);
        assert_eq!(colour(Some(f64::NAN)), boxed);
    }

    #[test]
    fn colours_come_in_stone_order() {
        let inputs = inputs();
        let layout = layout_of(vec![stone(-3.0), stone(30.0)], false);
        let all = stone_colours(
            &inputs,
            &layout,
            &|_| Some(DesignPlacement::IDENTITY),
            &|_| None,
        );
        assert_eq!(all.len(), 2);
        assert_ne!(all[0], all[1]);
    }

    #[test]
    fn a_rough_without_zones_has_nothing_to_turn() {
        let plain = ZonedAbsorption::new(absorber(480.0, 0.1));
        assert_eq!(PoseOption::BestColour.goal(&plain), PoseGoal::KeepCanonical);
    }

    /// Stages and commits the adoption of `target`, as Use Color does once the editor takes it;
    /// the material's name and whether it replaced an earlier color.
    fn adopt(
        db: &Database,
        host: &OwnedHost,
        rough_zoned: &ZonedAbsorption,
        target: &AdoptTarget<'_>,
    ) -> Result<(String, bool)> {
        let staged = stage_adopt(db, host, rough_zoned, target)?;
        staged.commit(db)?;
        Ok((staged.material_name().to_owned(), staged.replaces()))
    }

    #[test]
    fn an_adoption_uses_the_pose_of_the_picked_stone() {
        let db = memory_library();
        let zoned = watermelon();
        let host = OwnedHost::BuiltIn(Box::new(
            GemMaterial::by_name("Quartz").unwrap_or_else(GemMaterial::diamond),
        ));
        let mut layout = layout_of(vec![stone(0.0)], false);
        layout.stones[0].pose.mm_per_unit = 2.0;
        let mut turned = layout.clone();
        turned.stones[0].pose = pose_variant(&layout.stones[0].pose, 1).expect("pose 1");

        let mut stored = Vec::new();
        for picked in [&layout, &turned] {
            let target = AdoptTarget {
                rough_name: "Melon",
                design_title: "Round",
                layout: picked,
                stone_index: 0,
                design: DesignPlacement::IDENTITY,
                design_width_units: 3.0,
            };
            let (name, _) = adopt(&db, &host, &zoned, &target).unwrap();
            assert_eq!(name, "Melon - Round color");
            let adopted = load_material_zoning(&db, &name)
                .unwrap()
                .expect("zoning row")
                .zoning;
            let placement = StonePlacement {
                pose: picked.stones[0].pose,
                design: DesignPlacement::IDENTITY,
            };
            let expected = adopt_colour("Melon", "Round", &zoned, &placement, 6.0)
                .expect("adoptable")
                .zoning;
            assert_eq!(adopted, expected);
            stored.push(adopted);
        }
        assert_ne!(stored[0], stored[1], "the stone's pose reaches the adopted zones");

        let target = AdoptTarget {
            rough_name: "Melon",
            design_title: "Round",
            layout: &layout,
            stone_index: 3,
            design: DesignPlacement::IDENTITY,
            design_width_units: 3.0,
        };
        let missing = adopt(&db, &host, &zoned, &target).unwrap_err();
        assert_eq!(missing.to_string(), "This layout has no stone 4");
        let no_width = AdoptTarget {
            stone_index: 0,
            design_width_units: 0.0,
            ..target
        };
        let refused = adopt(&db, &host, &zoned, &no_width).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "This stone's color cannot be used: its pose, its size or the color zones of the plan are not usable"
        );
    }

    #[test]
    fn the_option_values_match_the_ui() {
        assert_eq!(PoseOption::Keep.index(), 0);
        assert_eq!(PoseOption::BestColour.index(), 1);
        assert_eq!(PoseOption::from_index(1), Some(PoseOption::BestColour));
        assert_eq!(PoseOption::from_index(7), None);
        assert_eq!(PoseOption::default(), PoseOption::Keep);
    }
}
