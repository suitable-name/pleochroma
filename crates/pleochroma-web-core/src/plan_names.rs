//! Names of the plans in the browser's store.
//!
//! An import takes a free name, a rename to a name another plan has is refused, and a save under
//! a taken name replaces one plan of it. Names are compared exactly, as on the desktop. Two
//! stored plans that share a name already stay as they are.

use crate::plan_heads::PlanHead;
use pleochroma_cut_core::rough_plan::saved::{
    dto::RoughColourDto, format::LoadedPlan, naming::unique_plan_name,
};
use pleochroma_editor::rough_planner::saved_texts::name_taken_message;

/// A stored plan, as far as names are concerned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedPlan {
    /// The plan's number in the store.
    pub id: u32,
    /// The plan's name.
    pub name: String,
    /// When the plan was saved, Unix seconds.
    pub created_at: i64,
}

/// The name an import is stored under.
#[must_use]
pub fn import_name(stored: &[NamedPlan], wanted: &str) -> String {
    unique_plan_name(wanted, |candidate| {
        stored.iter().any(|plan| plan.name == candidate)
    })
}

/// Why plan `id` cannot be called `name`; `None` when it can. Its own name is no obstacle.
#[must_use]
pub fn rename_refusal(stored: &[NamedPlan], id: u32, name: &str) -> Option<String> {
    stored
        .iter()
        .any(|plan| plan.id != id && plan.name == name)
        .then(|| name_taken_message(name, &import_name(stored, name)))
}

impl From<&PlanHead> for NamedPlan {
    fn from(head: &PlanHead) -> Self {
        Self {
            id: head.id,
            name: head.name.clone(),
            created_at: head.created_at,
        }
    }
}

/// The plan a save under a name replaces, and how many others have the name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replaced {
    /// The plan's number in the store.
    pub id: u32,
    /// When that plan was saved, Unix seconds.
    pub created_at: i64,
    /// How many other plans have the name.
    pub namesakes: usize,
}

/// The plan a save under `name` replaces: `source`, the opened plan the layouts came from, when
/// it has the name, else the newest of the name (of equal times the higher number). `None` for
/// a free name.
#[must_use]
pub fn replaced_by(stored: &[NamedPlan], name: &str, source: Option<u32>) -> Option<Replaced> {
    let named = || stored.iter().filter(|plan| plan.name == name);
    let chosen = named()
        .find(|plan| Some(plan.id) == source)
        .or_else(|| named().max_by_key(|plan| (plan.created_at, plan.id)))?;
    Some(Replaced {
        id: chosen.id,
        created_at: chosen.created_at,
        namesakes: named().count() - 1,
    })
}

/// Whether the color, and the choices for stones, of `old` are gone after the save.
///
/// The save writes the color `new_color`. A save of the plan the layouts came from
/// (`from_source`) carries that plan's choices.
#[must_use]
pub fn lost_sections(
    old: &LoadedPlan,
    new_color: Option<&RoughColourDto>,
    from_source: bool,
) -> (bool, bool) {
    let color = old
        .colour
        .as_ref()
        .is_some_and(|color| new_color != Some(color));
    let choices = !from_source
        && (!old.overrides.stones.is_empty() || !old.wizard_pose_choices.is_empty());
    (color, choices)
}

#[cfg(test)]
mod tests {
    mod replacing;

    use super::*;

    fn stored(plans: &[(u32, &str, i64)]) -> Vec<NamedPlan> {
        plans
            .iter()
            .map(|&(id, name, created_at)| NamedPlan {
                id,
                name: name.to_owned(),
                created_at,
            })
            .collect()
    }

    /// One import: the stored names, the file's name and the name it gets.
    struct Import {
        names: &'static [&'static str],
        wanted: &'static str,
        answer: &'static str,
    }

    #[test]
    fn an_import_takes_the_first_free_name() {
        let case = |names, wanted, answer| Import {
            names,
            wanted,
            answer,
        };
        for Import {
            names,
            wanted,
            answer,
        } in [
            case(&[], "Aqua", "Aqua"),
            case(&["Pebble"], "Aqua", "Aqua"),
            case(&["aqua"], "Aqua", "Aqua"),
            case(&["Aqua"], "Aqua", "Aqua (2)"),
            case(&["Aqua", "Aqua", "Aqua (2)"], "Aqua", "Aqua (3)"),
            case(&["Aqua (2)"], "Aqua (2)", "Aqua (3)"),
        ] {
            let plans: Vec<(u32, &str, i64)> = names.iter().map(|&name| (1, name, 0)).collect();
            assert_eq!(import_name(&stored(&plans), wanted), answer, "{names:?}");
        }
    }

    #[test]
    fn a_taken_name_is_refused_with_a_free_one() {
        let plans = stored(&[
            (1, "A", 0),
            (2, "B", 0),
            (3, "A (2)", 0),
            (4, "Twin", 0),
            (5, "Twin", 0),
        ]);
        // In two parts: the whole sentence has one owner, the shared texts.
        let sentence = concat!(
            "Another saved plan is ",
            "called \"A\". Type another name, for example \"A (3)\"."
        );
        assert_eq!(rename_refusal(&plans, 2, "A").as_deref(), Some(sentence));
        assert_eq!(rename_refusal(&plans, 2, "B"), None);
        assert_eq!(rename_refusal(&plans, 2, "C"), None);
        assert_eq!(
            rename_refusal(&plans, 4, "Twin"),
            Some(name_taken_message("Twin", "Twin (2)"))
        );
        assert_eq!(rename_refusal(&plans, 9, "A").as_deref(), Some(sentence));
    }
}
