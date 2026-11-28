//! [`WebApp`]: everything the browser app knows, held once in an
//! `Rc<RefCell<WebApp>>` ([`super::Ctx::state`]). The UI is refreshed from it by the
//! small `push_*` functions in [`super::push`]; nothing reads state back out of the
//! Slint window except the values the user just edited there.
//!
//! The loaded design itself ([`DesignState`], [`DesignSource`]) is
//! `pleochroma_web_core::design_state`, where its snapshot bookkeeping is tested natively.

use super::settings::RenderSettings;
use crate::render::viewport::ViewState;
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
pub use pleochroma_web_core::design_state::{DesignSource, DesignState};
use pleochroma_web_core::{
    custom_material::{builtin_name_conflict, builtin_name_message},
    settings::DEFAULT_AUTO_SOLVE_BUDGET_MS,
    solve::TierWarning,
};
use std::time::Duration;

/// The last solve, stamped with the design generation it was computed against.
#[derive(Default)]
pub enum SolveState {
    /// Nothing solved since the design was loaded or last edited.
    #[default]
    NotSolved,
    /// A solve that succeeded (it may still describe a solid that does not close;
    /// `status`/`problem` say so).
    Solved {
        /// `EditorSession::current_generation` at solve time.
        generation: u64,
        /// One entry per tier, in tier order.
        tiers: Vec<SolvedTier>,
        /// `status_text_and_is_problem_from_solved`'s banner text.
        status: String,
        /// Whether `status` describes a problem.
        problem: bool,
        /// Wall time of the solve.
        took: Duration,
        /// The viewport planes built from `tiers` (what the renderer traces).
        planes: Vec<pleochroma::geometry::GpuFacetPlane>,
        /// The tier-tagged manufacturability warnings of this solve
        /// (`SolveOutcome::warnings`); the tier table tints their rows and lists them.
        warnings: Vec<TierWarning>,
    },
    /// A solve that failed (a missing scale anchor, an unresolvable target).
    Failed {
        /// `EditorSession::current_generation` at solve time.
        generation: u64,
        /// The solver's own message.
        message: String,
    },
}

/// Which history step just ran, for [`WebApp::keep_solve_after_step`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    /// A new edit through the session (`EditorSession::apply`).
    Applied,
    /// A redo: the edit it ran is the newest one on the undo stack.
    Redone,
    /// An undo: the edit it took back is the newest one on the redo stack.
    Undone,
}

/// An uploaded `.hdr` environment map, held for the renderer, which sends it to the
/// render Workers and the analysis Worker to decode. Checked against the browser caps on
/// upload (see `crate::io::hdr`).
pub struct HdrUpload {
    /// The file name, shown in the render view.
    pub name: String,
    /// The raw file bytes.
    pub bytes: Vec<u8>,
    /// Width in texels, from the header.
    pub width: u32,
    /// Height in texels, from the header.
    pub height: u32,
}

/// Everything the browser app knows. See the module doc comment.
pub struct WebApp {
    /// The loaded design, `None` until one is created, opened or restored.
    pub design: Option<DesignState>,
    /// The last solve of [`Self::design`].
    pub solve: SolveState,
    /// Custom materials restored from opened design files, by name; offered after
    /// the built-ins in the material combo and consulted by every save.
    pub custom_materials: Vec<GemMaterial>,
    /// Material, lighting, exposure, light direction, backdrop, bounces, samples,
    /// camera and the current view tab.
    pub settings: RenderSettings,
    /// The render target size and camera pose the renderer uses.
    pub view: ViewState,
    /// An uploaded environment map, if any.
    pub hdr: Option<HdrUpload>,
    /// The tier selected in the tier list and the Solid / Diagram views. A plain selection
    /// also empties `EditorSession::multi_selected`. The views
    /// redraw on their own when this or the multi-selection changes; call
    /// `crate::views::request_refresh` for an immediate redraw.
    pub selected_tier: Option<usize>,
    /// The auto-solve budget in milliseconds (the dock's "Auto-solve" combo: Off, 150 ms,
    /// 300 ms, 1 s, 3 s; persisted in the settings payload). After an edit a debounced
    /// re-solve is scheduled while the design's own last solve took less than this; `0`
    /// is off, and an edited design then reads "stale" until Solve is pressed.
    pub auto_solve_budget_ms: u32,
}

impl WebApp {
    /// A fresh app with restored (or default) `settings` and no design.
    #[must_use]
    pub const fn new(settings: RenderSettings) -> Self {
        let view = ViewState::from_settings(&settings);
        Self {
            design: None,
            solve: SolveState::NotSolved,
            custom_materials: Vec::new(),
            settings,
            view,
            hdr: None,
            selected_tier: None,
            auto_solve_budget_ms: DEFAULT_AUTO_SOLVE_BUDGET_MS,
        }
    }

    /// The current design's generation, or `None` without a design.
    #[must_use]
    pub fn generation(&self) -> Option<u64> {
        self.design.as_ref().map(|d| d.session.current_generation())
    }

    /// The cached solve's tiers when it matches the current generation.
    #[must_use]
    pub fn current_solved(&self) -> Option<&[SolvedTier]> {
        match (&self.solve, self.generation()) {
            (
                SolveState::Solved {
                    generation, tiers, ..
                },
                Some(current),
            ) if *generation == current => Some(tiers),
            _ => None,
        }
    }

    /// Keeps a finished solve current after the step the design just took, when that step
    /// only changed a finish (`Edit::keeps_masts`: render effects, material, frosting,
    /// surface, note, RI range, crystal-axis plan). Such an edit moves no mast and no
    /// plane, so the solve is re-stamped to the new generation instead of the design
    /// reading "Not solved since the last edit". Returns whether it was kept.
    ///
    /// Only a `Solved` record exactly one generation behind (this step is the only edit
    /// since the solve) with the design's tier count is re-stamped; a stale or failed
    /// design, a solve from older edits and every edit that moves masts stay as they were.
    /// A shown Deep Solve verdict is re-stamped too, whatever the solve's state: it checks
    /// geometry only, which this step did not change. Everything else keyed by the generation
    /// (the views, the table rows, the figures and verdict, the live scene, the Optimize result)
    /// still sees a new generation and re-runs, as haze and material change what they score.
    ///
    /// Call it once, right after the step, before the views and the auto-solve look at the
    /// state. [`StepKind`] says which history entry holds the edit the step ran.
    pub fn keep_solve_after_step(&mut self, step: StepKind) -> bool {
        let Some(design) = self.design.as_ref() else {
            return false;
        };
        let session = &design.session;
        let history = &session.history;
        let edit = match step {
            // A fresh edit clears the redo stack; anything else with redo steps left is not
            // known to be the newest edit (it may be an undo), so it is not trusted.
            StepKind::Applied if history.can_redo() => None,
            StepKind::Applied | StepKind::Redone => history.peek_undo(),
            StepKind::Undone => history.peek_redo(),
        };
        if !edit.is_some_and(|edit| edit.keeps_masts(&session.design)) {
            return false;
        }
        self.keep_deep_solve_current();
        self.restamp_solve()
    }

    /// Re-stamps a shown Deep Solve verdict to the current generation after a finish-only step
    /// (one generation behind, as for the solve record).
    fn keep_deep_solve_current(&self) {
        if let Some(now) = self.generation() {
            crate::editor::deep_solve::keep_current(now.saturating_sub(1), now);
        }
    }

    /// Keeps a finished solve current after a History-tab jump that walked `finish_only`
    /// steps only (`JumpOutcome::finish_only`: every step crossed, either direction, was a
    /// finish edit). A jump bumps the generation once however many steps it walked, so the
    /// same "exactly one generation behind" rule as for a single edit applies. Returns
    /// whether the solve was kept; call it once, right after the jump, and only when the
    /// jump succeeded and moved.
    pub fn keep_solve_after_jump(&mut self, finish_only: bool) -> bool {
        if finish_only {
            self.keep_deep_solve_current();
        }
        finish_only && self.restamp_solve()
    }

    /// Re-stamps a `Solved` record exactly one generation behind the session, with the
    /// design's tier count, to the current generation.
    fn restamp_solve(&mut self) -> bool {
        let Some(design) = self.design.as_ref() else {
            return false;
        };
        let session = &design.session;
        let current = session.current_generation();
        match &mut self.solve {
            SolveState::Solved {
                generation, tiers, ..
            } if generation.checked_add(1) == Some(current)
                && tiers.len() == session.design.tiers.len() =>
            {
                *generation = current;
                true
            }
            _ => false,
        }
    }

    /// Installs `design` in place of the current one (continuing the generation
    /// counter, so any in-flight job sees the change) and forgets the old solve.
    pub fn replace_design(&mut self, mut design: DesignState) {
        if let Some(previous) = &self.design {
            design.session.continue_generation_from(&previous.session);
        }
        self.design = Some(design);
        self.solve = SolveState::NotSolved;
        self.selected_tier = None;
    }

    /// Registers (or replaces, by case-insensitive name) a custom material.
    ///
    /// The tab-wide catalogue only; the design keeps the material's snapshot itself
    /// ([`DesignState::remember_custom_snapshot`]), so a save carries the snapshot of the
    /// material the design names.
    ///
    /// # Errors
    ///
    /// The refusal text when `material`'s name is a built-in material's: the catalogue is
    /// tab-wide and custom materials win over built-ins of the same name, so such a
    /// material would silently replace the built-in everywhere it is selected.
    pub fn register_custom_material(&mut self, material: GemMaterial) -> Result<(), String> {
        if let Some(builtin) = builtin_name_conflict(&material.name) {
            return Err(builtin_name_message(&material.name, &builtin));
        }
        if let Some(existing) = self
            .custom_materials
            .iter_mut()
            .find(|m| m.name.eq_ignore_ascii_case(&material.name))
        {
            *existing = material;
        } else {
            self.custom_materials.push(material);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::settings::RenderSettings;
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{Edit, FreshDesignSpec, MaterialSelection, PreformSpec};
    use pleochroma_editor::EditorSession;

    fn app() -> WebApp {
        let spec = FreshDesignSpec {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: true,
            material: MaterialSelection::none(),
            preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        };
        let session = EditorSession::from_template(spec, 1);
        let mut app = WebApp::new(RenderSettings::default());
        app.replace_design(DesignState::new(
            session,
            DesignSource::Template("test".to_string()),
        ));
        app
    }

    /// Installs a solve of the current generation, as `solve::install` does.
    fn solve_now(app: &mut WebApp) {
        let design = app.design.as_ref().expect("design");
        let tiers = design.session.design.solve().expect("solves");
        app.solve = SolveState::Solved {
            generation: design.session.current_generation(),
            tiers,
            status: String::new(),
            problem: false,
            took: Duration::ZERO,
            planes: Vec::new(),
            warnings: Vec::new(),
        };
    }

    fn apply(app: &mut WebApp, edit: Edit) {
        app.design
            .as_mut()
            .expect("design")
            .session
            .apply(edit)
            .expect("applies");
    }

    fn finish_edit() -> Edit {
        Edit::SetMaterial {
            material: Box::default(),
        }
    }

    fn moving_edit() -> Edit {
        Edit::SetConstraint {
            index: 0,
            constraint: MeetConstraint::ScaleReference(0.7),
        }
    }

    #[test]
    fn a_finish_edit_on_a_solved_design_stays_solved() {
        let mut app = app();
        solve_now(&mut app);
        let before = app.generation();
        apply(&mut app, finish_edit());
        assert_ne!(app.generation(), before, "the session counts the edit");
        assert!(app.current_solved().is_none(), "not re-stamped yet");
        assert!(app.keep_solve_after_step(StepKind::Applied));
        assert!(app.current_solved().is_some());
        // A second finish edit re-stamps again.
        apply(&mut app, finish_edit());
        assert!(app.keep_solve_after_step(StepKind::Applied));
        assert!(app.current_solved().is_some());
    }

    #[test]
    fn a_finish_edit_on_a_stale_design_stays_stale() {
        let mut app = app();
        apply(&mut app, finish_edit());
        assert!(
            !app.keep_solve_after_step(StepKind::Applied),
            "never solved"
        );
        assert!(app.current_solved().is_none());

        // Solved, then a geometry edit leaves it stale; a finish edit after that must not
        // re-stamp the solve of two edits ago.
        solve_now(&mut app);
        apply(&mut app, moving_edit());
        apply(&mut app, finish_edit());
        assert!(!app.keep_solve_after_step(StepKind::Applied));
        assert!(app.current_solved().is_none());
    }

    #[test]
    fn a_geometry_edit_still_goes_stale() {
        let mut app = app();
        solve_now(&mut app);
        apply(&mut app, moving_edit());
        assert!(!app.keep_solve_after_step(StepKind::Applied));
        assert!(app.current_solved().is_none());
    }

    #[test]
    fn undo_and_redo_of_a_finish_edit_keep_the_solve() {
        let mut app = app();
        solve_now(&mut app);
        apply(&mut app, finish_edit());
        assert!(app.keep_solve_after_step(StepKind::Applied));

        let session = &mut app.design.as_mut().expect("design").session;
        session.undo().expect("undo").expect("a step");
        assert!(app.keep_solve_after_step(StepKind::Undone));
        assert!(app.current_solved().is_some());

        let session = &mut app.design.as_mut().expect("design").session;
        session.redo().expect("redo").expect("a step");
        assert!(app.keep_solve_after_step(StepKind::Redone));
        assert!(app.current_solved().is_some());
    }

    /// Jumps the session to `position` the way the History tab does and keeps the solve.
    fn jump(app: &mut WebApp, position: usize) -> bool {
        let session = &mut app.design.as_mut().expect("design").session;
        let outcome = session.jump_to(position).expect("jumps");
        app.keep_solve_after_jump(outcome.finish_only)
    }

    #[test]
    fn a_jump_over_finish_steps_keeps_the_solve_both_ways() {
        let mut app = app();
        solve_now(&mut app);
        apply(&mut app, finish_edit());
        assert!(app.keep_solve_after_step(StepKind::Applied));
        apply(&mut app, finish_edit());
        assert!(app.keep_solve_after_step(StepKind::Applied));
        let end = app
            .design
            .as_ref()
            .expect("design")
            .session
            .history_position();
        assert!(jump(&mut app, end - 2), "two steps back");
        assert!(app.current_solved().is_some());
        assert!(jump(&mut app, end), "two steps forward");
        assert!(app.current_solved().is_some());
    }

    #[test]
    fn a_jump_over_a_geometry_step_goes_stale() {
        let mut app = app();
        solve_now(&mut app);
        apply(&mut app, moving_edit());
        apply(&mut app, finish_edit());
        solve_now(&mut app);
        assert!(!jump(&mut app, 0), "back over the geometry step");
        assert!(app.current_solved().is_none());
        solve_now(&mut app);
        assert!(!jump(&mut app, 2), "forward over it");
        assert!(app.current_solved().is_none());
    }

    #[test]
    fn a_jump_on_a_stale_design_stays_stale() {
        let mut app = app();
        apply(&mut app, finish_edit());
        assert!(!jump(&mut app, 0));
        assert!(app.current_solved().is_none());
    }

    #[test]
    fn undoing_a_geometry_edit_after_a_finish_edit_goes_stale() {
        let mut app = app();
        solve_now(&mut app);
        apply(&mut app, finish_edit());
        assert!(app.keep_solve_after_step(StepKind::Applied));
        apply(&mut app, moving_edit());
        // Pretend that state was solved, then undo the geometry edit: the newest undo
        // entry is the older finish edit, but the step undone was a mast move.
        solve_now(&mut app);
        let session = &mut app.design.as_mut().expect("design").session;
        session.undo().expect("undo").expect("a step");
        assert!(!app.keep_solve_after_step(StepKind::Undone));
        assert!(
            !app.keep_solve_after_step(StepKind::Applied),
            "redo steps remain"
        );
    }
}
