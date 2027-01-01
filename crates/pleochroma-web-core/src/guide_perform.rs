//! What Next does for the learner in the browser, without the window.
//!
//! A lesson step may carry a recipe (`pleochroma_editor::guide::Perform`) that names what the
//! learner would do, in the desktop's words. [`plan`] turns one into the [`Atom`]s the page
//! carries out through its own callbacks, one after the other. A recipe the page cannot do
//! comes back as a [`Gap`], and its step keeps the Skip Step button.
//!
//! The plan is all or nothing: a gap anywhere in a sequence refuses the whole recipe, so a step
//! never ends half done. Planning never reads the design. The page resolves a tier name to a row
//! when it runs the atom, because an earlier atom of the same recipe may have moved the rows.

use pleochroma_cut_core::{
    Design, FreshDesignSpec,
    design::{ConcaveTier, ConcaveTool},
};
use pleochroma_editor::{
    guide::{
        CMD_ADOPT_ALL, CMD_COMPARE, CMD_DELETE, CMD_DUPLICATE, CMD_MOVE_DOWN, CMD_MOVE_UP,
        CMD_SOLVE, CMD_UNDO, ConcaveEntry, HistoryView, OptimizeView, Perform, StepSeries,
        TierAction, TierEntry, resolve_concave, viewing_events,
    },
    loading::{ConcaveTierFormFields, concave_tier_form_fields},
};
use std::fmt;

/// A palette command of the desktop's, as the browser has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// The Solve button.
    Solve,
    /// Undo.
    Undo,
    /// Duplicate the selected tier.
    Duplicate,
    /// Delete the selected tier.
    Delete,
    /// Move the selected tier one place earlier.
    MoveUp,
    /// Move the selected tier one place later.
    MoveDown,
    /// The tier table's Adopt all.
    AdoptAll,
    /// Baseline > Set as Baseline on the command bar.
    Snapshot,
    /// Baseline > Compare... on the command bar.
    Compare,
    /// The Solid view's Snap pill.
    Snap,
    /// The Solid view's Slice pill.
    Slice,
    /// The keyboard shortcuts list.
    Shortcuts,
    /// The User Guide dialog.
    Manual,
    /// Help for This Screen: the browser's User Guide, its only manual page.
    HelpContext,
}

impl Command {
    /// Every command, in the order of the desktop's table.
    pub const ALL: [Self; 14] = [
        Self::Solve,
        Self::Undo,
        Self::Duplicate,
        Self::Delete,
        Self::MoveUp,
        Self::MoveDown,
        Self::AdoptAll,
        Self::Snapshot,
        Self::Compare,
        Self::Snap,
        Self::Slice,
        Self::Shortcuts,
        Self::Manual,
        Self::HelpContext,
    ];

    /// The id the shared recipes use (`pleochroma_editor::guide::PERFORM_COMMANDS`).
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Solve => CMD_SOLVE,
            Self::Undo => CMD_UNDO,
            Self::Duplicate => CMD_DUPLICATE,
            Self::Delete => CMD_DELETE,
            Self::MoveUp => CMD_MOVE_UP,
            Self::MoveDown => CMD_MOVE_DOWN,
            Self::AdoptAll => CMD_ADOPT_ALL,
            Self::Snapshot => "solve.snapshot",
            Self::Compare => CMD_COMPARE,
            Self::Snap => "view.snap",
            Self::Slice => "view.slice",
            Self::Shortcuts => "help.shortcuts",
            Self::Manual => "help.manual",
            Self::HelpContext => "help.context",
        }
    }

    /// The command with this id.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|command| command.id() == id)
    }

    /// The lesson event the page itself reports once it has done this command, for the two
    /// commands that are plain view toggles with nothing to wait for.
    ///
    /// The other commands report from the place their action succeeds (a solve finishing, a
    /// Baseline being set), so the executor leaves those events to that place.
    #[must_use]
    pub const fn reported_event(self) -> Option<&'static str> {
        match self {
            Self::Snap => Some(viewing_events::SNAP_TOGGLED),
            Self::Slice => Some(viewing_events::SLICE_STARTED),
            _ => None,
        }
    }
}

/// Why the browser cannot do a recipe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gap {
    /// A Solid view with a tracer over it (view mode 2 or 5): the browser has none.
    SolidWithTracer(i32),
    /// A recipe naming something that does not exist.
    Unknown(String),
}

impl fmt::Display for Gap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SolidWithTracer(mode) => write!(
                f,
                "view mode {mode} (Solid with a tracer over it) is not in the browser"
            ),
            Self::Unknown(what) => f.write_str(what),
        }
    }
}

/// Why the page stopped carrying out a recipe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The control that refused it already told the learner (a toast, a message under the field).
    Reported,
    /// Not yet told: say it.
    Say(String),
}

impl Stop {
    /// A stop that has not been reported yet, with the words to report it in.
    #[must_use]
    pub fn say(message: impl Into<String>) -> Self {
        Self::Say(message.into())
    }
}

/// The concave form's twelve fields, as the inspector's draft holds them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConcaveForm {
    /// The fields as text, exactly as `parse_concave_tier_form` reads them back.
    pub fields: ConcaveTierFormFields,
    /// The tool combo's index (0 CYL, 1 CON, 2 CIR, 3 DSC, 4 SPH).
    pub tool_index: i32,
}

/// The combo index of the tool with this code (the desktop's order); 0 for an unknown code.
#[must_use]
pub fn tool_index(code: &str) -> i32 {
    ConcaveTool::ALL
        .iter()
        .position(|tool| tool.code().eq_ignore_ascii_case(code.trim()))
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(0)
}

/// The form `tier` fills in when a lesson types it.
#[must_use]
pub fn concave_form(tier: &ConcaveTier) -> ConcaveForm {
    concave_tier_form_fields(tier).into()
}

impl From<ConcaveTierFormFields> for ConcaveForm {
    fn from(fields: ConcaveTierFormFields) -> Self {
        let tool_index = tool_index(&fields.tool);
        Self { fields, tool_index }
    }
}

impl ConcaveForm {
    /// Allow a lesson to open or fill a form only while the learner has no pending changes.
    ///
    /// # Errors
    ///
    /// The learner must decide what to do with a dirty draft, including a new unsaved tier.
    pub fn ensure_ready(active: bool, dirty: bool, warning: bool) -> Result<(), Stop> {
        if active && (dirty || warning) {
            return Err(Stop::say(
                "Save or discard the concave tier you are editing first.",
            ));
        }
        Ok(())
    }

    /// Prepare Save from the row as it stands when the browser runs this atom.
    ///
    /// # Errors
    ///
    /// Returns the learner's message if the row no longer exists.
    pub fn edit(design: &Design, tier: &str, change: &ConcaveEntry) -> Result<(usize, Self), Stop> {
        let (at, fields) = resolve_concave(design, tier, change).map_err(Stop::say)?;
        Ok((at, fields.into()))
    }
}

/// One thing the page does for the learner.
#[derive(Clone, Debug, PartialEq)]
pub enum Atom {
    /// A new design from the New Design dialog's Empty form. The unsaved-changes question
    /// comes first, so it may finish later than the atoms before it.
    NewDesign {
        /// The dialog's "Start From" card (0 is Empty).
        template_index: i32,
        /// The design the form describes.
        spec: Box<FreshDesignSpec>,
    },
    /// The Tier form's Add Tier or Save Tier.
    Tier(TierEntry),
    /// A Facets control, row action or group operation resolved when its turn arrives.
    TierAction(TierAction),
    /// Open a blank concave form and add the given tier.
    AddConcave(Box<ConcaveForm>),
    /// Edit fields on a live concave row.
    EditConcave {
        /// The row to open.
        tier: String,
        /// The fields to change when this atom runs.
        change: ConcaveEntry,
    },
    /// Picks the row called this.
    Select(String),
    /// The Steps panel's Generate, with Keep Linked as the recipe says.
    Steps(StepSeries),
    /// The Tier form's Remove Relation on the tier called this.
    ClearRelation(String),
    /// "Mirror to other block" on a tier.
    Mirror {
        /// The tier to mirror.
        tier: String,
        /// The name suffix.
        suffix: String,
    },
    /// The Tier form's Note field and Set button.
    Note {
        /// The tier the note belongs to.
        tier: String,
        /// The note; blank clears it.
        text: String,
    },
    /// The Tier form's Cheater Offset field and Set button.
    Cheater {
        /// The tier the offset belongs to.
        tier: String,
        /// The offset in degrees; blank clears it.
        text: String,
    },
    /// Apply Material with this material picked.
    Material(String),
    /// The Preform tab's Girdle Width and Apply Yield Inputs.
    Yield {
        /// The girdle width in millimetres.
        girdle_diameter_mm: f64,
    },
    /// The view the shared view mode (0 Solid, 1 Path, 3 Diagram, 4 Ray) stands for.
    ViewMode(i32),
    /// The inspector's tab (0 Tier, 1 Preform, 2 Optimize, 3 Schedule, 4 History, 5 Stone).
    InspectorTab(i32),
    /// Picks a view at the top of the History tab: Steps, Variants or Trials.
    HistoryView(HistoryView),
    /// Picks a view at the top of the Optimize tab: Search, Tune or Paths.
    OptimizeView(OptimizeView),
    /// A palette command.
    Command(Command),
    /// Pick in View for the tier called this, then the first corner it may be cut to.
    PickMeetCorner(String),
}

/// The atoms that carry out `perform`, in order.
///
/// # Errors
///
/// The first [`Gap`] in the recipe: the whole recipe is refused, never a part of it.
pub fn plan(perform: &Perform) -> Result<Vec<Atom>, Gap> {
    let mut atoms = Vec::new();
    collect(perform, &mut atoms)?;
    Ok(atoms)
}

fn collect(perform: &Perform, out: &mut Vec<Atom>) -> Result<(), Gap> {
    match perform {
        Perform::NewDesign {
            template_index,
            spec,
        } => out.push(Atom::NewDesign {
            template_index: *template_index,
            spec: spec.clone(),
        }),
        Perform::Tier(entry) => out.push(Atom::Tier(entry.clone())),
        Perform::TierAction(action) => out.push(Atom::TierAction(action.clone())),
        Perform::AddConcaveTier(tier) => out.push(Atom::AddConcave(Box::new(concave_form(tier)))),
        Perform::EditConcaveTier { tier, change } => out.push(Atom::EditConcave {
            tier: tier.clone(),
            change: change.clone(),
        }),
        Perform::SelectTier(name) => out.push(Atom::Select(name.clone())),
        Perform::Steps(series) => out.push(Atom::Steps(series.clone())),
        Perform::MirrorTier { tier, suffix } => out.push(Atom::Mirror {
            tier: tier.clone(),
            suffix: suffix.clone(),
        }),
        Perform::ClearRelation(tier) => out.push(Atom::ClearRelation(tier.clone())),
        Perform::PickMeetCorner(tier) => out.push(Atom::PickMeetCorner(tier.clone())),
        Perform::GearIndexOffset(_) => {
            return Err(Gap::Unknown(
                "setting the index offset with Next is not in the browser".to_owned(),
            ));
        }
        Perform::TierNote { tier, text } => out.push(Atom::Note {
            tier: tier.clone(),
            text: text.clone(),
        }),
        Perform::CheaterOffset { tier, text } => out.push(Atom::Cheater {
            tier: tier.clone(),
            text: text.clone(),
        }),
        Perform::Material(name) => out.push(Atom::Material(name.clone())),
        Perform::Yield { girdle_diameter_mm } => out.push(Atom::Yield {
            girdle_diameter_mm: *girdle_diameter_mm,
        }),
        Perform::ViewMode(mode) => out.push(view_mode(*mode)?),
        Perform::InspectorTab(tab) => out.push(Atom::InspectorTab(tab.index())),
        Perform::OptimizeView(view) => out.push(Atom::OptimizeView(*view)),
        Perform::HistoryView(view) => out.push(Atom::HistoryView(*view)),
        Perform::Command(id) => {
            let command = Command::from_id(id)
                .ok_or_else(|| Gap::Unknown(format!("{id:?} is not a command the page knows")))?;
            out.push(Atom::Command(command));
        }
        Perform::Sequence(parts) => {
            for part in parts {
                collect(part, out)?;
            }
        }
    }
    Ok(())
}

fn view_mode(mode: i32) -> Result<Atom, Gap> {
    match mode {
        0 | 1 | 3 | 4 => Ok(Atom::ViewMode(mode)),
        2 | 5 => Err(Gap::SolidWithTracer(mode)),
        _ => Err(Gap::Unknown(format!("view mode {mode} does not exist"))),
    }
}

#[cfg(test)]
mod tests;
