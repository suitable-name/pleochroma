//! The simulated desktop editor: what each [`Perform`] does to a real [`EditorSession`].

use super::super::{
    CMD_ADOPT_ALL, CMD_DELETE, CMD_DUPLICATE, CMD_MOVE_DOWN, CMD_MOVE_UP, CMD_SOLVE, CMD_UNDO,
    Goal, GoalContext, GuideFacts, InspectorTab, NEW_DESIGN_CREATED, Perform, StartingState,
    StepSeries, TierAction, TierEffect, TierEntry, goal_met, resolve_concave, resolve_tier,
    solving_events::{SNAPSHOT_TAKEN, SOLVE_REQUESTED},
    start,
    tests::plan_recipe,
    tier_position,
    viewing_events::{
        CONTEXT_HELP_OPENED, HELP_OPENED, SHORTCUTS_OPENED, SLICE_STARTED, SNAP_TOGGLED,
    },
};
use crate::{
    EditorSession,
    loading::{
        ConcaveTierFormFields, concave_tier_form_fields, eval_number, parse_concave_tier_form,
    },
    retarget::validity::analyze,
    tier_save::concave_tier_save_edit,
};
use pleochroma_cut_core::{Edit, MaterialSelection};

/// The editor as a learner has it: the session, the UI events reported during the current step,
/// whether the last solve closed the stone, the row picked in the tier table, and the UI reports.
pub(super) struct Sim {
    pub(super) session: EditorSession,
    pub(super) events: Vec<String>,
    pub(super) solved: bool,
    selected: Option<String>,
    pub(super) reports: GuideFacts,
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

impl Sim {
    /// The editor a guide starts from.
    pub(super) fn start(state: &StartingState) -> Option<Self> {
        let session = match state {
            StartingState::NewEmpty | StartingState::Template(_) => start::started_session(state)?,
            // A guide about the open design is played over the Rich Teaching Design.
            StartingState::CurrentDesign | StartingState::RequiresOpenDesign => {
                start::started_session(&StartingState::Template(5))?
            }
        };
        Some(Self {
            session,
            events: Vec::new(),
            solved: false,
            selected: None,
            reports: GuideFacts::UNKNOWN,
        })
    }

    /// Whether `goal` holds in the editor as it is now.
    pub(super) fn met(&self, goal: &Goal) -> bool {
        let reports = GuideFacts {
            multi_selected: Some(self.session.multi_selected.clone()),
            ..self.reports.clone()
        };
        let context = GoalContext::new(&self.session.design)
            .facts(&reports)
            .solved_closed(self.solved)
            .events(&self.events);
        goal_met(goal, &context)
    }

    /// The row of the tier called `name`.
    pub(super) fn row(&self, name: &str) -> Result<usize, String> {
        tier_position(&self.session.design, name)
            .ok_or_else(|| format!("there is no tier called {name:?}"))
    }

    /// The row picked in the tier table.
    fn picked(&self) -> Result<usize, String> {
        let name = self
            .selected
            .as_deref()
            .ok_or_else(|| "no row is picked".to_owned())?;
        self.row(name)
    }

    /// Applies an edit the way the editor does. An edit marks the design not solved.
    pub(super) fn apply(&mut self, edit: Edit) -> Result<(), String> {
        self.session.apply(edit).map_err(debug)?;
        self.solved = false;
        Ok(())
    }

    /// Save a new or edited row, including any relation typed into the Angle field.
    fn tier(&mut self, entry: &TierEntry) -> Result<(), String> {
        let design = &self.session.design;
        let save = resolve_tier(design, entry)?;
        let (_, edit) = plan_recipe(design, &save)?;
        self.apply(edit)
    }

    /// A palette command. `Ok(false)` for one this simulation cannot play.
    fn command(&mut self, id: &str) -> Result<bool, String> {
        match id {
            CMD_SOLVE => {
                self.solved = analyze(&self.session.design, false).is_ok();
                self.events.push(SOLVE_REQUESTED.to_owned());
            }
            CMD_UNDO => {
                self.session
                    .undo()
                    .map_err(debug)?
                    .ok_or("there is nothing to undo")?;
                self.solved = false;
            }
            CMD_DUPLICATE => {
                let row = self.picked()?;
                self.session
                    .duplicate_tier(row)
                    .map_err(debug)?
                    .ok_or("the tier does not exist")?;
                self.solved = false;
            }
            CMD_DELETE => {
                let row = self.picked()?;
                self.session.remove_tier(row).map_err(debug)?;
                self.selected = None;
                self.solved = false;
            }
            CMD_MOVE_UP | CMD_MOVE_DOWN => {
                let row = self.picked()?;
                let direction = if id == CMD_MOVE_UP { -1 } else { 1 };
                // A tier at the end of the table stays where it is.
                self.session.move_tier(row, direction).map_err(debug)?;
                self.solved = false;
            }
            CMD_ADOPT_ALL => {
                self.session.adopt_all_imported_meets().map_err(debug)?;
                self.solved = false;
            }
            other => {
                let Some(event) = event_of(other) else {
                    return Ok(false);
                };
                self.events.push(event.to_owned());
            }
        }
        Ok(true)
    }

    /// Save a concave draft through the same parser and edit as the form.
    pub(super) fn concave(
        &mut self,
        at: Option<usize>,
        fields: &ConcaveTierFormFields,
    ) -> Result<(), String> {
        let design = &self.session.design;
        let tier = parse_concave_tier_form(fields, design.meta.gear_teeth)
            .map_err(|error| error.message)?;
        let save = concave_tier_save_edit(design, at, tier);
        save.map_or(Ok(()), |edit| self.apply(edit))
    }

    /// Generates the step series as specified in the Steps panel.
    fn steps(&mut self, series: &StepSeries) -> Result<(), String> {
        let made = if series.linked {
            self.session.generate_step_series_linked(
                &series.name,
                &series.start,
                &series.step,
                series.count,
                &series.indices,
                &series.anchor,
            )
        } else {
            self.session.generate_step_series(
                &series.name,
                &series.start,
                &series.step,
                series.count,
                &series.indices,
                &series.anchor,
            )
        };
        made?;
        self.solved = false;
        Ok(())
    }

    fn tier_action(&mut self, action: &TierAction) -> Result<(), String> {
        let effect = action.apply(&mut self.session)?;
        if let Some(event) = effect.event() {
            self.events.push(event.to_owned());
        }
        if effect != TierEffect::MultiSelected {
            self.solved = false;
        }
        if effect == TierEffect::Deleted {
            self.selected = None;
        }
        Ok(())
    }

    /// Clicks the first ring whose tiers all have names.
    fn pick_corner(&mut self, name: &str) -> Result<(), String> {
        let row = self.row(name)?;
        let design = &self.session.design;
        let solved = design.solve().map_err(debug)?;
        let corner = design
            .pick_corners(&solved, row)
            .ok_or_else(|| format!("{name} has no corner to pick"))?
            .into_iter()
            .find(|corner| corner.unnamed_tier.is_none())
            .ok_or_else(|| format!("{name} has no corner to pick"))?;
        if self
            .session
            .pick_meet_corner(row, &corner)
            .map_err(debug)?
            .is_none()
        {
            return Err(format!("the corner pick did not change {name}"));
        }
        self.solved = false;
        Ok(())
    }

    /// Carries out `perform`. `Ok(false)` when part of it is a UI action this simulation cannot
    /// play.
    pub(super) fn play(&mut self, perform: &Perform) -> Result<bool, String> {
        match perform {
            Perform::NewDesign {
                template_index,
                spec,
            } => {
                self.session = EditorSession::from_template((**spec).clone(), *template_index);
                self.solved = false;
                self.selected = None;
                self.events.push(NEW_DESIGN_CREATED.to_owned());
            }
            Perform::Tier(entry) => self.tier(entry)?,
            Perform::AddConcaveTier(tier) => self.concave(None, &concave_tier_form_fields(tier))?,
            Perform::EditConcaveTier { tier, change } => {
                let (at, fields) = resolve_concave(&self.session.design, tier, change)?;
                self.concave(Some(at), &fields)?;
            }
            Perform::SelectTier(name) => {
                self.row(name)?;
                self.selected = Some(name.clone());
            }
            Perform::Steps(series) => self.steps(series)?,
            Perform::MirrorTier { tier, suffix } => {
                let row = self.row(tier)?;
                self.session
                    .mirror_tier_to_other_block(row, suffix)
                    .map_err(debug)?
                    .ok_or("the tier does not exist")?;
                self.solved = false;
            }
            Perform::PickMeetCorner(name) => self.pick_corner(name)?,
            Perform::TierAction(action) => self.tier_action(action)?,
            Perform::ClearRelation(tier) => {
                let row = self.row(tier)?;
                self.session.clear_tier_relation(row).map_err(debug)?;
                self.solved = false;
            }
            Perform::TierNote { tier, text } => {
                let index = self.row(tier)?;
                let note = (!text.trim().is_empty()).then(|| text.clone());
                self.apply(Edit::SetTierNote { index, note })?;
            }
            Perform::CheaterOffset { tier, text } => {
                let index = self.row(tier)?;
                let offset_deg = if text.trim().is_empty() {
                    None
                } else {
                    Some(eval_number(text, None).map_err(|error| error.to_string())?)
                };
                self.apply(Edit::SetCheaterOffset { index, offset_deg })?;
            }
            Perform::GearIndexOffset(text) => {
                let gear_index_offset =
                    eval_number(text, None).map_err(|error| error.to_string())?;
                self.apply(Edit::SetGearIndexOffset {
                    teeth: gear_index_offset,
                })?;
            }
            Perform::Material(name) => {
                let mut material = MaterialSelection::none();
                material.name = Some(name.clone());
                self.apply(Edit::SetMaterial {
                    material: Box::new(material),
                })?;
            }
            Perform::Yield { girdle_diameter_mm } => {
                self.apply(Edit::SetGirdleDiameterMm {
                    girdle_diameter_mm: Some(*girdle_diameter_mm),
                })?;
            }
            Perform::ViewMode(mode) => self.reports.view_mode = Some(*mode),
            Perform::InspectorTab(tab) => self.reports.inspector_tab = Some(*tab),
            Perform::OptimizeView(view) => {
                self.reports.inspector_tab = Some(InspectorTab::Optimize);
                self.reports.optimize_view = Some(*view);
            }
            Perform::HistoryView(view) => {
                self.reports.inspector_tab = Some(InspectorTab::History);
                self.reports.history_view = Some(*view);
            }
            Perform::Command(id) => return self.command(id),
            Perform::Sequence(parts) => {
                let mut played = true;
                for part in parts {
                    played &= self.play(part)?;
                }
                return Ok(played);
            }
        }
        Ok(true)
    }
}

/// The UI event the desktop reports when palette command `id` has run, for a command that
/// changes nothing in the design.
fn event_of(id: &str) -> Option<&'static str> {
    match id {
        "solve.snapshot" => Some(SNAPSHOT_TAKEN),
        "view.snap" => Some(SNAP_TOGGLED),
        "view.slice" => Some(SLICE_STARTED),
        "help.shortcuts" => Some(SHORTCUTS_OPENED),
        "help.manual" => Some(HELP_OPENED),
        "help.context" => Some(CONTEXT_HELP_OPENED),
        _ => None,
    }
}
