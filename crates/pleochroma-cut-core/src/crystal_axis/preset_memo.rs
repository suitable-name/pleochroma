//! [`ColorPresetMemo`]: the color-named presets of the materials a document is shown with,
//! owned by the caller that shows them.
//!
//! [`color_presets`] runs six spectral integrations on every call. A window shows the presets
//! as buttons, picks one on a click and writes a row per stone from them, so it keeps one memo
//! and asks it every time. The Stone tab and the Rough Planner share that memo and may have
//! different materials picked, so it keeps the last four materials: going from one view
//! to the other works nothing out again. There is no process-wide cache.

use super::presets::{ColorPreset, color_presets};
use glam::Vec3;
use pleochroma::optics::materials::GemMaterial;
use std::sync::{Arc, Mutex, PoisonError};

/// A material, with its own frame taken out, and its presets.
type Held = (GemMaterial, Arc<[ColorPreset]>);

/// How many materials a memo keeps: the design's, the planner form's, the shown plan's and one
/// to change to.
const KEPT: usize = 4;

/// The presets of the last few materials, each worked out once while it is kept.
///
/// The material's own crystal frame (`c_axis`, `alpha_axis`) is no input: every preset
/// replaces it, so turning a stone asks for nothing new. Clones share what they hold.
#[derive(Debug, Clone, Default)]
pub struct ColorPresetMemo {
    /// Most recently asked first.
    held: Arc<Mutex<Vec<Held>>>,
    /// A work counter for tests; a normal build of an app has no such field.
    #[cfg(any(test, feature = "test-fixtures"))]
    computes: Arc<std::sync::atomic::AtomicU32>,
}

impl ColorPresetMemo {
    /// The presets of `material`, as [`color_presets`] gives them: the held list when the
    /// material is one of those kept, else a fresh one that is then held.
    #[must_use]
    pub fn presets(&self, material: &GemMaterial) -> Arc<[ColorPreset]> {
        let mut inputs = material.clone();
        inputs.c_axis = Vec3::Y;
        inputs.alpha_axis = None;
        // A panic while the lock was held leaves whole entries only, all usable.
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = held.iter().position(|(of, _)| *of == inputs) {
            let entry = held.remove(at);
            let presets = Arc::clone(&entry.1);
            held.insert(0, entry);
            drop(held);
            return presets;
        }
        let presets: Arc<[ColorPreset]> = color_presets(&inputs).into();
        #[cfg(any(test, feature = "test-fixtures"))]
        self.computes
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        held.insert(0, (inputs, Arc::clone(&presets)));
        held.truncate(KEPT);
        drop(held);
        presets
    }

    /// How many times this memo (with its clones) worked the presets out.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn computes(&self) -> u32 {
        self.computes.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        crystal_axis::{CrystalOrientation, default_rule, preset_computes},
        rough_plan::{DesignPlacement, fit::StonePose, orientation::stone_orientation_row},
    };

    fn material(name: &str) -> GemMaterial {
        GemMaterial::by_name(name).unwrap_or_else(|| panic!("{name} is a built-in material"))
    }

    /// Fails when the buttons, a click and the stone rows
    /// of one material work the presets out more than once between them, when another
    /// material is answered from the held list, or when going back to the first one works it
    /// out again.
    #[test]
    fn display_selection_and_rows_share_one_calculation_per_material() {
        let tanzanite = material("Tanzanite");
        let rule = default_rule(&tanzanite).expect("tanzanite has a rule");
        let rough = CrystalOrientation::from_angles(0.0, 0.0, Some(0.0));
        let pose = StonePose {
            center_mm: [0.0; 3],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            mm_per_unit: 1.0,
        };
        let memo = ColorPresetMemo::default();
        let row = || {
            stone_orientation_row(
                &rough,
                &pose,
                &DesignPlacement::IDENTITY,
                &tanzanite,
                Some(&rule),
                None,
                &memo,
            )
            .expect("a proper pose")
        };
        let before = preset_computes();
        let shown = memo.presets(&tanzanite);
        let picked = memo.presets(&tanzanite).first().copied();
        let rows = [row(), row(), row()];
        assert_eq!(memo.computes(), 1);
        assert_eq!(
            preset_computes() - before,
            1,
            "no caller went round the memo"
        );
        assert_eq!(picked, shown.first().copied());

        // Control: a turned frame is the same input.
        let mut turned = tanzanite.clone();
        turned.c_axis = Vec3::X;
        turned.alpha_axis = Some(Vec3::Z);
        assert_eq!(memo.presets(&turned), shown);
        assert_eq!(memo.computes(), 1);

        // The values are those of a row and a list that remember nothing.
        assert_eq!(shown.to_vec(), color_presets(&tanzanite));
        let fresh = stone_orientation_row(
            &rough,
            &pose,
            &DesignPlacement::IDENTITY,
            &tanzanite,
            Some(&rule),
            None,
            &ColorPresetMemo::default(),
        );
        assert_eq!(rows.first(), fresh.as_ref());

        // Another material is worked out; the first one is still kept after it.
        let alexandrite = material("Alexandrite");
        assert_eq!(
            memo.presets(&alexandrite).to_vec(),
            color_presets(&alexandrite)
        );
        assert_eq!(memo.computes(), 2);
        assert_eq!(memo.presets(&tanzanite), shown);
        assert_eq!(memo.computes(), 2);
    }

    /// Fails when the memo keeps more than its bound, or drops the material
    /// asked most recently instead of the one asked longest ago.
    #[test]
    fn the_material_asked_longest_ago_is_the_one_dropped() {
        let memo = ColorPresetMemo::default();
        let names = ["Tanzanite", "Alexandrite", "Andalusite", "Sapphire"];
        for name in names {
            let _ = memo.presets(&material(name));
        }
        let _ = memo.presets(&material("Tanzanite"));
        assert_eq!(memo.computes(), 4);
        // A fifth material drops Alexandrite, the one asked longest ago.
        let _ = memo.presets(&material("Ruby"));
        let _ = memo.presets(&material("Tanzanite"));
        assert_eq!(memo.computes(), 5);
        let _ = memo.presets(&material("Alexandrite"));
        assert_eq!(memo.computes(), 6);
    }
}
