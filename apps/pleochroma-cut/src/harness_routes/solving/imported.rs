//! Making Deep Solve usable: a tier of an imported design is adopted, with the tier table's
//! own row menu, until Deep Solve has something to repair.

use super::{
    super::{
        control::Control,
        library,
        operator::{Operator, Pause},
        table::Step,
    },
    open_inspector_tab, scroll,
};
use crate::{EditorModel, EditorTierItem, MainWindow};
use slint::{ComponentHandle, Model, SharedString};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// How long a load or a solve after an edit may take.
const LOAD_TIMEOUT: Duration = Duration::from_secs(20);
/// The constraint kind of a tier pinned to its exact scale value.
const PINNED: i32 = 2;
const TABLE: &str = "EditorTierTable";
const MENU: &str = "Tier Actions";

/// The model slot, the action's tier index, and the tier's identity across edits.
struct TierTarget {
    slot: usize,
    index: i32,
    identity: SharedString,
}

impl TierTarget {
    fn new(editor: &EditorModel<'_>, slot: usize, index: i32) -> Result<Self, String> {
        let identity = editor
            .get_tier_form_identities()
            .row_data(slot)
            .filter(|identity| !identity.is_empty() && (0..i32::MAX).contains(&index))
            .ok_or_else(|| format!("tier at model slot {slot} has no usable identity or index"))?;
        Ok(Self {
            slot,
            index,
            identity,
        })
    }

    fn current(&self, editor: &EditorModel<'_>) -> Option<EditorTierItem> {
        let row = editor.get_tiers().row_data(self.slot)?;
        let identity = editor.get_tier_form_identities().row_data(self.slot)?;
        self.matches(row.index, &identity).then_some(row)
    }

    fn matches(&self, index: i32, identity: &str) -> bool {
        index == self.index && identity == self.identity.as_str()
    }
}

/// Whether some tier still has a meet its file stated to adopt.
fn has_imported_meet(ui: &MainWindow) -> bool {
    ui.global::<EditorModel>()
        .get_tiers()
        .iter()
        .any(|row| !row.imported_meet_text.is_empty() && row.constraint_kind == PINNED)
}

/// Opens the visible Actions button belonging to this tier, then chooses a real menu item.
fn row_menu(op: &mut dyn Operator, target: &TierTarget, label: &str) -> Result<(), String> {
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    if editor.get_tier_table_collapsed() {
        op.press(Control::starting("TIERS (").inside_component(TABLE))?;
    }
    let number = target.index + 1;
    let button_name = format!("Actions for Tier {number}");
    let button = Control::named(&button_name)
        .role(AccessibleRole::Button)
        .inside_component(TABLE);
    let revealed = scroll::reveal(op, button, scroll::Area::TierRows)?;
    let prefix = format!("Tier {number}, ");
    let rows = op.find(
        Control::starting(&prefix)
            .role(AccessibleRole::ListItem)
            .inside_component(TABLE),
    );
    let [row] = rows.as_slice() else {
        return Err(format!(
            "expected one visible {prefix:?} row, found {}",
            rows.len()
        ));
    };
    let row_button = Control::named(&button_name)
        .role(AccessibleRole::Button)
        .inside_labelled(&row.label);
    let actions = op.find(row_button);
    let [action] = actions.as_slice() else {
        return Err(format!(
            "{prefix:?} has {} reachable Actions buttons",
            actions.len()
        ));
    };
    let menu = Control::named(MENU).role(AccessibleRole::List);
    if revealed.rect != action.rect
        || !row.rect.covers(&action.rect)
        || target.current(&editor).is_none()
        || op.shows(menu)
    {
        return Err(format!(
            "cannot identify a fresh Tier Actions click for tier {number}"
        ));
    }
    op.press(row_button)?;
    op.pause(Pause::Menu)?;
    let item = Control::named(label)
        .role(AccessibleRole::Button)
        .inside_labelled(MENU);
    if editor.get_row_menu_item().index != target.index
        || target.current(&editor).is_none()
        || op.find(menu).len() != 1
        || op.find(item).len() != 1
    {
        return Err(format!("{button_name} did not open its own enabled {label:?} item"));
    }
    op.press(item)?;
    if op.shows(menu) {
        return Err(format!("{label} for tier {number} did not close the row menu"));
    }
    Ok(())
}

/// Adopts the first imported, pinned tier whose block keeps another pinned tier.
fn adopt(op: &mut dyn Operator, skip: Option<&TierTarget>) -> Result<TierTarget, String> {
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let rows = editor.get_tiers();
    let (slot, row) = rows
        .iter()
        .enumerate()
        .find(|(_, row)| {
            !row.imported_meet_text.is_empty()
                && row.constraint_kind == PINNED
                && skip.is_none_or(|prior| prior.index != row.index)
                && rows
                    .iter()
                    .filter(|other| other.block == row.block && other.constraint_kind == PINNED)
                    .count()
                    >= 2
        })
        .ok_or("there is no imported, still-pinned tier to adopt")?;
    let target = TierTarget::new(&editor, slot, row.index)?;
    row_menu(op, &target, "Adopt")?;
    op.wait_for(
        &format!(
            "Adopt did not change tier {} from its pinned constraint",
            row.index + 1
        ),
        &mut || {
            target.current(&editor).is_some_and(|after| {
                after.constraint_kind != PINNED && after.imported_meet_text.is_empty()
            })
        },
    )?;
    op.credit("EditorModel.adopt_meet");
    Ok(target)
}

/// Gives the block that lost its anchor one again: Add Anchor, the file's scale value, Return.
fn add_anchor(
    op: &mut dyn Operator,
    adopted: &TierTarget,
    recorded: &[(SharedString, String)],
) -> Result<(), String> {
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let (slot, row) = editor
        .get_tiers()
        .iter()
        .enumerate()
        .find(|(_, row)| row.needs_anchor)
        .ok_or("the row that needs an anchor disappeared")?;
    let target = TierTarget::new(&editor, slot, row.index)?;
    let scale = recorded
        .iter()
        .find(|(identity, _)| *identity == target.identity)
        .or_else(|| recorded.iter().find(|(identity, _)| *identity == adopted.identity))
        .map(|(_, text)| text.as_str())
        .ok_or("the tier that needs an anchor recorded no scale value in the file")?;
    row_menu(op, &target, "Add Anchor")?;
    op.wait_for(
        "Add Anchor did not open the Tier form on that row",
        &mut || {
            target.current(&editor).is_some()
                && editor.get_selected_tier_index() == target.index
                && editor.get_inspector_tab() == 0
                && !editor.get_inspector_collapsed()
        },
    )?;
    scroll::type_into(
        op,
        Control::named("Exact Scale Value").role(AccessibleRole::TextInput),
        scroll::Area::Inspector(None),
        scale,
    )?;
    // The form has no Save button: Return applies it.
    op.keys("Return")?;
    op.wait_within(
        LOAD_TIMEOUT,
        "Add Anchor did not commit the recorded exact scale on the tier that needed it",
        &mut || {
            !editor.get_solve_running()
                && target.current(&editor).is_some_and(|after| {
                    after.constraint_kind == PINNED && after.constraint_text.as_str() == scale
                })
                && !editor.get_tiers().iter().any(|row| row.needs_anchor)
        },
    )
}

fn pinned_scales(editor: &EditorModel<'_>) -> Result<Vec<(SharedString, String)>, String> {
    editor
        .get_tiers()
        .iter()
        .enumerate()
        .filter(|(_, row)| row.constraint_kind == PINNED)
        .map(|(slot, row)| {
            let target = TierTarget::new(editor, slot, row.index)?;
            Ok((target.identity, row.constraint_text.to_string()))
        })
        .collect()
}

/// The "Make Deep Solve usable" step: adopts a tier of the loaded imported design.
pub(super) fn make_deep_solve_usable(op: &mut dyn Operator, step: Step<'_>) -> Result<(), String> {
    open_inspector_tab(op, 0)?;
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    if editor.get_deep_solve_available() {
        return Ok(());
    }
    if !has_imported_meet(&ui) {
        library::open_adoptable_design(op, step)?;
        open_inspector_tab(op, 0)?;
    }
    let recorded = pinned_scales(&editor)?;
    let first = adopt(op, None)?;
    op.wait_within(
        LOAD_TIMEOUT,
        "the solve after Adopt did not settle",
        &mut || {
            !editor.get_solve_running()
                && (editor.get_deep_solve_available()
                    || editor.get_tiers().iter().any(|row| row.needs_anchor)
                    || editor.get_status_is_problem())
        },
    )?;
    if editor.get_tiers().iter().any(|row| row.needs_anchor) {
        add_anchor(op, &first, &recorded)?;
    }
    if !editor.get_deep_solve_available() {
        adopt(op, Some(&first))?;
    }
    op.wait_within(
        LOAD_TIMEOUT,
        "Deep Solve stayed dim on a design that solves",
        &mut || {
            editor.get_deep_solve_available()
                && !editor.get_solve_running()
                && !editor.get_status_is_problem()
        },
    )
}
#[cfg(test)]
mod tests {
    use super::TierTarget;

    #[test]
    fn tier_action_checks_index_and_identity_instead_of_the_model_slot() {
        let target = TierTarget {
            slot: 2,
            index: 4,
            identity: "3:flat:10".into(),
        };
        assert!(target.matches(4, "3:flat:10"));
        assert!(!target.matches(2, "3:flat:10"));
        assert!(!target.matches(4, "3:flat:11"));
        assert!(!target.matches(4, "4:flat:10"));
    }
}
