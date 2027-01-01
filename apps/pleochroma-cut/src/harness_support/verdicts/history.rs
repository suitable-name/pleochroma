//! The History lesson's edit after Undo: what it does and what it must show.
//!
//! In "A new change drops the undone steps" the design stands at the restored step, one real
//! edit is made, and the undone steps are gone. The video target's
//! lesson registry names the step by [`LibraryStep`] and the UI harness runs the same
//! [`edit_after_undo`].

/// A lesson step whose behaviour is defined here and not in the video target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryStep {
    /// [`edit_after_undo`].
    EditAfterUndo,
}

/// The lesson steps that must run a [`LibraryStep`]: guide id, step index, step.
pub const LIBRARY_STEPS: &[(&str, usize, LibraryStep)] =
    &[("solving-history", 7, LibraryStep::EditAfterUndo)];

/// Whether the registry of guide `id` (step index and library step of every row) runs each
/// library step the guide needs at its index.
///
/// # Errors
///
/// The first step that runs something else.
pub fn check_library_steps(
    id: &str,
    registry: &[(usize, Option<LibraryStep>)],
) -> Result<(), String> {
    for &(guide, at, step) in LIBRARY_STEPS {
        if guide == id && !registry.contains(&(at, Some(step))) {
            return Err(format!("{id}: step {at} must run {step:?}"));
        }
    }
    Ok(())
}

/// The editor as [`edit_after_undo`] acts on it.
pub trait HistoryEditor {
    /// The tier table.
    fn tiers(&self) -> Vec<TierFace>;

    /// Whether there is a step to undo, and one to redo.
    fn history(&self) -> (bool, bool);

    /// Types `angle` into the angle field of the tier `tier` and commits it.
    ///
    /// # Errors
    ///
    /// Why the value could not be typed.
    fn type_angle(&mut self, tier: &str, angle: &str) -> Result<(), String>;

    /// Waits until nothing is left to redo; `false` when that does not happen.
    fn wait_until_no_redo(&mut self) -> bool;
}

/// The step "A new change drops the undone steps".
///
/// The design stands at the first change again (Crown Main 36, Pavilion Main 40, as the step
/// before states), so a new edit is made and the undone steps have to be gone.
///
/// # Errors
///
/// The precondition that does not hold, the failed input, or what the edit left wrong.
pub fn edit_after_undo(editor: &mut impl HistoryEditor) -> Result<(), String> {
    if !editor.history().1 {
        return Err("the design stands at the newest step: no undone step to drop".to_owned());
    }
    let before = editor.tiers();
    angles_read(&before, &[("Crown Main", 36.0), ("Pavilion Main", 40.0)])
        .map_err(|why| format!("the design is not at the restored step: {why}"))?;
    editor.type_angle("Crown Main", "37")?;
    if !editor.wait_until_no_redo() {
        return Err("a new change after Undo did not drop the undone steps".to_owned());
    }
    new_history_branch(
        &before,
        &editor.tiers(),
        ("Crown Main", 37.0),
        editor.history(),
    )
}

/// One tier as the tier table shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TierFace {
    /// The tier's name.
    pub name: String,
    /// The angle text (the magnitude).
    pub angle: String,
    /// The index text.
    pub indices: String,
}

/// Whether `tier` shows `degrees`.
fn reads(tier: &TierFace, degrees: f64) -> bool {
    tier.angle
        .trim()
        .parse::<f64>()
        .is_ok_and(|shown| (shown - degrees).abs() < 0.01)
}

fn tier<'a>(tiers: &'a [TierFace], name: &str) -> Result<&'a TierFace, String> {
    tiers
        .iter()
        .find(|tier| tier.name.trim().eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("there is no tier {name}"))
}

/// Whether each named tier shows its angle.
///
/// # Errors
///
/// The first tier that is missing or shows another angle.
pub fn angles_read(tiers: &[TierFace], wanted: &[(&str, f64)]) -> Result<(), String> {
    for &(name, degrees) in wanted {
        let shown = tier(tiers, name)?;
        if !reads(shown, degrees) {
            return Err(format!("{name} does not read {degrees}"));
        }
    }
    Ok(())
}

/// Whether an edit after Undo made a new history branch.
///
/// `name` now shows `degrees` (it did not before) with the same indices, every other tier is
/// untouched, the edit can be undone and nothing is left to redo.
///
/// # Errors
///
/// What differs, as a sentence.
pub fn new_history_branch(
    before: &[TierFace],
    after: &[TierFace],
    (name, degrees): (&str, f64),
    (can_undo, can_redo): (bool, bool),
) -> Result<(), String> {
    let old = tier(before, name)?;
    if reads(old, degrees) {
        return Err(format!("{name} read {degrees} before the edit"));
    }
    if before.len() != after.len() {
        return Err("the edit added or removed a tier".to_owned());
    }
    for (was, now) in before.iter().zip(after) {
        if was.name.trim().eq_ignore_ascii_case(name) {
            if was.name != now.name || was.indices != now.indices || !reads(now, degrees) {
                return Err(format!("{name} does not read {degrees} after the edit"));
            }
        } else if was != now {
            return Err(format!("the edit also changed {}", was.name));
        }
    }
    if !can_undo {
        return Err("the edit left no step to undo".to_owned());
    }
    if can_redo {
        return Err("a new change after Undo did not drop the undone steps".to_owned());
    }
    Ok(())
}
