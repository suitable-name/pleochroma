//! The crystal axis state of a planner window that is not part of the undoable model.
//!
//! Which pick the next click on the 3D view makes, the stone being turned by hand, the note
//! under the axis panel and the materials looked up in the library.

use super::notes::{StoneKey, StoneNotes};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::rough_plan::{
    fit::StonePose, job::FreeKit, orientation::PlanSettingsOverrides,
};
use std::collections::{BTreeMap, BTreeSet};

/// What the next click on the 3D view picks for the Crystal Axis.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum PickMode {
    /// No pick: a click does what it always did.
    #[default]
    Off,
    /// The next click picks a face of the rough; its normal becomes the Crystal Axis.
    Face,
    /// The next click picks the first end of an edge.
    EdgeFirst,
    /// The first end is picked (rough frame, mm); the next click picks the second.
    EdgeSecond([f64; 3]),
}

impl PickMode {
    /// The code the window shows: `0` none, `1` a face, `2` the first end of an edge, `3` the
    /// second end.
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::Off => 0,
            Self::Face => 1,
            Self::EdgeFirst => 2,
            Self::EdgeSecond(_) => 3,
        }
    }

    /// Whether a pick is under way.
    #[must_use]
    pub const fn is_on(self) -> bool {
        !matches!(self, Self::Off)
    }
}

/// The stone being turned by hand and what the turning needs.
pub struct FreeEdit {
    /// The identity of the result list the kit was made for.
    pub results: u64,
    /// The stone.
    pub key: StoneKey,
    /// What the turning needs.
    pub kit: FreeKit,
}

/// Which poses the shown rows were worked out with.
///
/// The pose of every stone the planner chose one for (a box pose or a free pose; a lock or a
/// Reason is no pose) and the color wizard's stored choices. The rows are shown again when it
/// changes.
#[derive(Clone, Default, PartialEq)]
pub struct PoseSignature {
    planner: BTreeMap<(u32, u32), (u8, Option<StonePose>)>,
    wizard: BTreeMap<(u32, u32), u8>,
}

impl PoseSignature {
    /// The signature of the planner's choices `overrides` and the wizard's `wizard` (stored
    /// pose index by `(layout, stone)`, missing for pose `0`).
    #[must_use]
    pub fn of(overrides: &PlanSettingsOverrides, wizard: &BTreeMap<(u32, u32), u8>) -> Self {
        Self {
            planner: overrides
                .stones
                .iter()
                .filter(|(_, choice)| choice.is_overridden())
                .map(|(key, choice)| (*key, (choice.pose, choice.free_pose)))
                .collect(),
            wizard: wizard.clone(),
        }
    }

    /// The layouts (the first half of the keys) with a stone whose pose differs from the one in
    /// `other`, or is missing on one side.
    #[must_use]
    pub fn layouts_that_differ(&self, other: &Self) -> BTreeSet<u32> {
        let planner = self
            .planner
            .keys()
            .chain(other.planner.keys())
            .filter(|&key| self.planner.get(key) != other.planner.get(key));
        let wizard = self
            .wizard
            .keys()
            .chain(other.wizard.keys())
            .filter(|&key| self.wizard.get(key) != other.wizard.get(key));
        planner.chain(wizard).map(|key| key.0).collect()
    }
}

/// The crystal axis state of the window.
#[derive(Default)]
pub struct AxisState {
    /// Catalogue materials looked up so far, by the name the material list shows.
    pub materials: BTreeMap<String, GemMaterial>,
    /// Names whose lookup has been asked for (so a material is looked up once).
    pub asked: BTreeSet<String>,
    /// The pick the next click on the 3D view makes.
    pub pick: PickMode,
    /// The stone being turned by hand, if any.
    pub free: Option<FreeEdit>,
    /// The note under the axis panel: the last pick, fit or typed value, and its level: `0`
    /// neutral, `1` good, `2` weak, `3` error.
    pub note: Option<(String, i32)>,
    /// The answers to the buttons of the stone rows.
    pub stone_notes: StoneNotes,
    /// Why the last value typed into a design's rule was refused, with the design's entry id.
    pub design_rule_error: Option<(i64, String)>,
}

/// How many catalogue materials the window keeps looked up at once.
pub const MAX_MATERIALS: usize = 32;

impl AxisState {
    /// Keeps the looked-up catalogue material `name`. Past [`MAX_MATERIALS`] every other
    /// material than `name` and `keep` is dropped (with its asked mark), so the cache is bounded.
    pub fn remember_material(&mut self, name: String, material: GemMaterial, keep: &str) {
        if self.materials.len() >= MAX_MATERIALS && !self.materials.contains_key(&name) {
            self.materials.retain(|known, _| known == keep);
            let materials = &self.materials;
            self.asked.retain(|asked| materials.contains_key(asked));
        }
        self.materials.insert(name, material);
    }

    /// Forgets the lookups that found nothing, so a material added to the library since is
    /// looked up again the next time it is asked for.
    pub fn retire_misses(&mut self) {
        let materials = &self.materials;
        self.asked.retain(|asked| materials.contains_key(asked));
    }

    /// The lookup of `name` never ran: it is asked for again the next time.
    pub fn forget_lookup(&mut self, name: &str) {
        self.asked.remove(name);
    }

    /// Forgets the edit in progress (a pick, a stone being turned): the model it belonged to is
    /// gone.
    pub fn reset_edit(&mut self) {
        self.pick = PickMode::Off;
        self.free = None;
        self.note = None;
        self.stone_notes.clear_all();
        self.design_rule_error = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signature_names_the_layouts_whose_poses_differ() {
        use pleochroma_cut_core::rough_plan::orientation::StoneChoice;

        let signature = |planner: &[((u32, u32), u8)], wizard: &[((u32, u32), u8)]| {
            let mut overrides = PlanSettingsOverrides::default();
            for &((layout, stone), pose) in planner {
                overrides.set_stone_choice(
                    layout,
                    stone,
                    StoneChoice {
                        pose,
                        ..StoneChoice::default()
                    },
                );
            }
            PoseSignature::of(&overrides, &wizard.iter().copied().collect())
        };
        let a = signature(&[((0, 0), 1)], &[((4, 0), 2)]);
        let b = signature(&[((0, 0), 2), ((2, 1), 1)], &[((4, 0), 2), ((5, 1), 3)]);
        let expected = BTreeSet::from([0, 2, 5]);
        assert_eq!(a.layouts_that_differ(&b), expected);
        assert_eq!(b.layouts_that_differ(&a), expected);
        assert_eq!(a.layouts_that_differ(&a), BTreeSet::new());
    }

    #[test]
    fn a_pick_has_a_code_and_only_off_is_not_a_pick() {
        assert_eq!(PickMode::Off.code(), 0);
        assert_eq!(PickMode::Face.code(), 1);
        assert_eq!(PickMode::EdgeFirst.code(), 2);
        assert_eq!(PickMode::EdgeSecond([0.0; 3]).code(), 3);
        assert!(!PickMode::Off.is_on());
        assert!(PickMode::EdgeSecond([1.0, 2.0, 3.0]).is_on());
    }

    /// A name whose lookup found nothing is asked again after the retirement; a found one stays.
    #[test]
    fn retiring_the_misses_keeps_found_materials_and_frees_missed_names() {
        let mut state = AxisState::default();
        let sapphire = GemMaterial::by_name("Sapphire").expect("built in");
        state.materials.insert("Found".into(), sapphire);
        state
            .asked
            .extend(["Found".to_string(), "Missing".to_string()]);
        state.retire_misses();
        assert!(state.asked.contains("Found") && !state.asked.contains("Missing"));
    }

    #[test]
    fn a_forgotten_lookup_frees_one_name() {
        let mut state = AxisState::default();
        let sapphire = GemMaterial::by_name("Sapphire").expect("built in");
        state.materials.insert("Found".into(), sapphire);
        state
            .asked
            .extend(["Mine".to_string(), "Other".to_string()]);
        state.forget_lookup("Mine");
        state.forget_lookup("Nobody");
        assert_eq!(state.asked, BTreeSet::from(["Other".to_string()]));
        assert!(state.materials.contains_key("Found"));
    }

    /// The looked-up materials never pass the bound and the material of the plan survives a sweep.
    #[test]
    fn the_looked_up_materials_are_bounded_and_the_planned_one_survives() {
        let mut state = AxisState::default();
        let sapphire = GemMaterial::by_name("Sapphire").expect("built in");
        state.remember_material("Plan".into(), sapphire.clone(), "Plan");
        for index in 0..MAX_MATERIALS * 2 {
            state.remember_material(format!("M{index}"), sapphire.clone(), "Plan");
            assert!(state.materials.len() <= MAX_MATERIALS);
        }
        assert!(state.materials.contains_key("Plan"));
    }

    #[test]
    fn resetting_the_edit_clears_the_pick_and_the_note() {
        let mut state = AxisState {
            pick: PickMode::Face,
            note: Some(("x".to_string(), 1)),
            design_rule_error: Some((7, "x".into())),
            ..AxisState::default()
        };
        let key = StoneKey {
            result: 0,
            stone: 0,
        };
        state.stone_notes.tell(key, "x", 1);
        state.reset_edit();
        assert_eq!(state.pick, PickMode::Off);
        assert!(state.note.is_none() && state.free.is_none());
        assert!(state.stone_notes.of(key).is_none());
        assert!(state.design_rule_error.is_none());
    }
}
