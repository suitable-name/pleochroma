//! The generated text and the design behind its lines. A dialog keeps one base until Revert.

use super::{ApplyPlan, plan_for, stale_problem, synced};
use crate::raw_text::{ParsedText, TextProblem, generate_text, parse_text, same, same_all};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::{Design, MaterialSelection};
use std::sync::Arc;

/// The source shared by a base and every plan made from it. Design equality deliberately
/// ignores id numbering and compares relations by position. Replacement writes the actual
/// ids and maps, so even two otherwise identical tiers must keep their identities.
#[derive(Debug)]
pub(super) struct Source(pub(super) Design);

impl Source {
    pub(super) fn matches(&self, design: &Design) -> bool {
        let saved = &self.0;
        saved.tier_ids == design.tier_ids
            && saved.concave_tier_ids == design.concave_tier_ids
            && saved.next_tier_id == design.next_tier_id
            && saved.tier_relations == design.tier_relations
            && saved.tier_targets == design.tier_targets
            && saved.tier_frosting == design.tier_frosting
            && saved.tier_surfaces == design.tier_surfaces
            && saved.tier_meet_picks == design.tier_meet_picks
            && saved == design
    }
}

impl PartialEq for Source {
    fn eq(&self, other: &Self) -> bool {
        self.matches(&other.0)
    }
}

/// A snapshot for repeated live checks. It keeps stable ids and full precision outside the
/// editable text, and shares the original design with plans so checks need no further solve.
#[derive(Debug, Clone, PartialEq)]
pub struct TextBase {
    text: Arc<str>,
    parsed: Arc<ParsedText>,
    source: Arc<Source>,
}

impl TextBase {
    /// Captures the design and its text together. Supply the masts solved for this design.
    ///
    /// # Errors
    ///
    /// Returns a sentence if tier ids cannot be assigned safely, the mast count differs,
    /// or the text cannot be written or read.
    pub fn generate(
        design: &Design,
        solved: &[SolvedTier],
        custom: &[GemMaterial],
    ) -> Result<Self, String> {
        Self::generate_with_material(design, solved, custom, &design.material)
    }

    /// Like [`Self::generate`], using the export selection of an embedded material for the
    /// refractive index. The snapshot still checks the editor's original selection.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Self::generate`].
    pub fn generate_with_material(
        design: &Design,
        solved: &[SolvedTier],
        custom: &[GemMaterial],
        material: &MaterialSelection,
    ) -> Result<Self, String> {
        let mut source = synced(design)
            .map_err(|problem| problem.message)?
            .into_owned();
        source.material.clone_from(material);
        let text = generate_text(&source, solved, custom)?;
        source.material.clone_from(&design.material);
        Self::capture(source, text)
    }

    fn capture(source: Design, text: String) -> Result<Self, String> {
        let parsed = parse_text(&text).map_err(|problem| problem.to_string())?;
        if parsed.schedule.tiers.len() != source.tiers.len() {
            return Err(stale_problem().to_string());
        }
        Ok(Self {
            text: text.into(),
            parsed: Arc::new(parsed),
            source: Arc::new(Source(source)),
        })
    }

    /// The original editable instructions.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    pub(in crate::raw_text) fn check_source(&self, design: &Design) -> Result<(), TextProblem> {
        let current = synced(design)?;
        if self.source.matches(&current) {
            Ok(())
        } else {
            Err(stale_problem())
        }
    }

    /// Plans an edit against the captured lines, using the same catalogue as at generation.
    ///
    /// # Errors
    ///
    /// Returns a [`TextProblem`] if the design changed or the edit cannot be applied.
    pub fn plan_apply(
        &self,
        design: &Design,
        edited: &str,
        custom: &[GemMaterial],
    ) -> Result<ApplyPlan, TextProblem> {
        self.check_source(design)?;
        plan_for(Arc::clone(&self.source), &self.parsed, edited, custom)
    }

    /// A caller with only a string has no id snapshot. Verify every field visible in that
    /// string against today's solved, written instructions before trusting its positions.
    pub(in crate::raw_text) fn from_text(
        design: &Design,
        text: &str,
        custom: &[GemMaterial],
    ) -> Result<Self, TextProblem> {
        let source = synced(design)?;
        let solved = source.solve().map_err(|_| stale_problem())?;
        let generated = generate_text(&source, &solved, custom).map_err(|_| stale_problem())?;
        let current = Self::capture(source.into_owned(), generated).map_err(|_| stale_problem())?;
        if text != current.text() {
            // Accept equivalent spacing, number spellings and line endings. Compare at the
            // writer's precision, preserving the distinction between a culet and a table.
            let mut supplied = parse_text(text).map_err(|_| stale_problem())?.schedule;
            let written = &current.parsed.schedule;
            supplied.line_ending = written.line_ending;
            if supplied != *written
                || !same(supplied.gear_index_offset, written.gear_index_offset)
                || supplied.tiers.iter().zip(&written.tiers).any(|(a, b)| {
                    !same(a.angle_deg, b.angle_deg) || !same_all(&a.indices, &b.indices)
                })
            {
                return Err(stale_problem());
            }
        }
        Ok(current)
    }
}
