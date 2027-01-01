//! Builds a real [`AscSchedule`] from a [`Design`]'s current state.
//!
//! That is [`Design::to_asc_schedule`] and its already-solved/catalogue-aware/fallible
//! siblings, plus the `G`-field notes text ([`constraint_notes`]) and the
//! round-trip safety check on a `MeetNamed` target's name
//! ([`meet_name_is_asc_safe`]).

use crate::{
    cutting_sheet::format_index,
    design::{ConcaveTier, ConstraintTier, Design, DesignSolveError, SolveMismatch, TierRef},
    manufacturability::ManufacturabilityWarning,
};
use pleochroma::{
    geometry::meet_solver::{MeetConstraint, SolvedTier},
    optics::materials::GemMaterial,
};
use pleochroma_formats::asc::{AscLineEnding, AscSchedule, AscTier};

// How many full schedules (names, notes, headers and the material's `I` line) this thread has
// built: the test-only witness that a plane count or a plane range does not build one.
#[cfg(test)]
thread_local! {
    static FULL_SCHEDULE_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static INDEX_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
impl Design {
    /// How many times the calling thread has resolved a design's effective refractive index
    /// (a material lookup) for the `I` line of a schedule.
    pub(crate) fn index_lookup_count() -> usize {
        INDEX_LOOKUPS.with(std::cell::Cell::get)
    }

    /// How many full schedules the calling thread has built so far, through
    /// [`Self::try_to_asc_schedule_from_solved_with`] (which every other `to_asc_schedule*`
    /// entry point ends in).
    pub(crate) fn full_schedule_build_count() -> usize {
        FULL_SCHEDULE_BUILDS.with(std::cell::Cell::get)
    }
}

impl Design {
    /// Builds a real [`AscSchedule`] from this design's current state: every
    /// tier's mast is [`Self::solve`]'d, and its `G`-field notes text comes from
    /// [`constraint_notes`] -- verbatim from [`ConstraintTier::original_notes`] for
    /// as long as a tier's constraint is still the pinned
    /// [`MeetConstraint::ScaleReference`] import produced, else synthesized fresh
    /// from the tier's current [`MeetConstraint`] kind (parsing that synthesized text
    /// back reclassifies to the same variant, so this still round-trips
    /// semantically even once a tier has actually been edited). This is what makes
    /// `.asc` export and [`Self::planes`] both work from the same authored state.
    ///
    /// A thin wrapper over [`Self::to_asc_schedule_from_solved`] that solves first --
    /// see that method for the caller ([`crate::manufacturability`]) that needs this
    /// without paying for a second solve.
    ///
    /// Built-ins-only for its `I` line -- see [`Self::effective_refractive_index`]'s
    /// own doc comment. A caller with a resolved custom catalogue on hand should call
    /// [`Self::to_asc_schedule_with`] instead.
    ///
    /// # Errors
    ///
    /// Propagates [`Self::solve`]'s error.
    pub fn to_asc_schedule(&self) -> Result<AscSchedule, DesignSolveError> {
        self.to_asc_schedule_with(&[])
    }

    /// Like [`Self::to_asc_schedule`], but also consults `custom` -- see
    /// [`Self::effective_refractive_index_with`] -- so the exported `I` line reflects
    /// a CUSTOM catalogue material's own `n_D`. Passing `&[]` gives the same schedule as
    /// [`Self::to_asc_schedule`].
    ///
    /// # Errors
    ///
    /// Propagates [`Self::solve`]'s error.
    pub fn to_asc_schedule_with(
        &self,
        custom: &[GemMaterial],
    ) -> Result<AscSchedule, DesignSolveError> {
        let solved = self.solve()?;
        Ok(self.to_asc_schedule_from_solved_with(&solved, custom))
    }

    /// [`Self::to_asc_schedule`]'s schedule-building half, taking an
    /// already-[`Self::solve`]'d (or [`Self::resolve_dirty`]'d) mast list instead of
    /// solving `self` again.
    ///
    /// Exists so [`crate::manufacturability::check_manufacturability`] can run
    /// checks off an already-solved design rather than forcing a fresh solve, since a
    /// solve of a meet-derived design is expensive (see `Design::solve`).
    /// [`Self::to_asc_schedule`] just solves and delegates here, so the two cannot drift.
    ///
    /// Built-ins-only for its `I` line, same caveat as [`Self::to_asc_schedule`] --
    /// see [`Self::to_asc_schedule_from_solved_with`] for the catalogue-aware sibling.
    ///
    /// # Panics
    ///
    /// `solved` must have one entry per tier `self` currently has, in the same order
    /// -- the same alignment contract [`Self::resolve_dirty`] documents on its own
    /// `previous` parameter. Mismatched lengths panic here rather than zipping a
    /// tier to the wrong mast.
    #[must_use]
    pub fn to_asc_schedule_from_solved(&self, solved: &[SolvedTier]) -> AscSchedule {
        self.to_asc_schedule_from_solved_with(solved, &[])
    }

    /// Catalogue-aware sibling of [`Self::to_asc_schedule_from_solved`] (see
    /// [`Self::to_asc_schedule_with`]). Passing `custom` as `&[]` gives the same schedule
    /// as [`Self::to_asc_schedule_from_solved`], byte for byte.
    ///
    /// # Panics
    ///
    /// Same alignment contract as [`Self::to_asc_schedule_from_solved`].
    #[must_use]
    pub fn to_asc_schedule_from_solved_with(
        &self,
        solved: &[SolvedTier],
        custom: &[GemMaterial],
    ) -> AscSchedule {
        self.try_to_asc_schedule_from_solved_with(solved, custom)
            .unwrap_or_else(|e| {
                panic!(
                    "to_asc_schedule_from_solved: `solved` ({} masts) is not aligned with this \
                     design's current {} tier(s) -- only valid for a mast list this exact \
                     design (or one that differs only via ModifyTier/SetConstraint) actually \
                     produced",
                    e.got_tiers, e.expected_tiers
                )
            })
    }

    /// Fallible sibling of [`Self::to_asc_schedule_from_solved`]: returns
    /// [`SolveMismatch`] instead of panicking when `solved` is not aligned
    /// with [`Self::tiers`]. Identical construction otherwise -- the two
    /// share this method's body, so they can never drift apart.
    ///
    /// # Errors
    ///
    /// [`SolveMismatch`] when `solved.len() != self.tiers.len()`.
    pub fn try_to_asc_schedule_from_solved(
        &self,
        solved: &[SolvedTier],
    ) -> Result<AscSchedule, SolveMismatch> {
        self.try_to_asc_schedule_from_solved_with(solved, &[])
    }

    /// Catalogue-aware, fallible sibling of [`Self::to_asc_schedule_from_solved_with`]
    /// -- returns [`SolveMismatch`] instead of panicking, exactly like
    /// [`Self::try_to_asc_schedule_from_solved`] but also consulting `custom` for the
    /// `I` line (see [`Self::effective_refractive_index_with`]). Every other `_with`
    /// entry point in this module (and [`Self::try_to_asc_schedule_from_solved`]
    /// itself) ultimately calls through here, so this is the one place the `I` line
    /// is actually decided.
    ///
    /// # Errors
    ///
    /// [`SolveMismatch`] when `solved.len() != self.tiers.len()`.
    pub fn try_to_asc_schedule_from_solved_with(
        &self,
        solved: &[SolvedTier],
        custom: &[GemMaterial],
    ) -> Result<AscSchedule, SolveMismatch> {
        self.schedule_from_solved(solved, || {
            // The effective RI (see `Self::effective_refractive_index_with`), not the
            // raw legacy field -- catalogue-aware when `custom` names a match.
            #[cfg(test)]
            INDEX_LOOKUPS.with(|lookups| lookups.set(lookups.get() + 1));
            self.effective_refractive_index_with(custom)
        })
    }

    /// The schedule of [`Self::try_to_asc_schedule_from_solved`] for a path that reads only
    /// the facet planes of it (the geometry: planes, provenance, boundaries, finishes). Its
    /// `I` line is the legacy [`ScheduleMeta::refractive_index`](crate::design::ScheduleMeta)
    /// as stored: no material is looked up for a number the planes never read. Tiers,
    /// angles, masts, indices and names are the very ones of the full schedule, so every plane
    /// built from it is bit for bit the same.
    pub(crate) fn try_geometry_schedule_from_solved(
        &self,
        solved: &[SolvedTier],
    ) -> Result<AscSchedule, SolveMismatch> {
        self.schedule_from_solved(solved, || self.meta.refractive_index)
    }

    /// [`Self::try_geometry_schedule_from_solved`] with the alignment contract of
    /// [`Self::to_asc_schedule_from_solved`].
    ///
    /// # Panics
    ///
    /// Same alignment contract as [`Self::to_asc_schedule_from_solved`].
    pub(crate) fn geometry_schedule_from_solved(&self, solved: &[SolvedTier]) -> AscSchedule {
        self.try_geometry_schedule_from_solved(solved)
            .unwrap_or_else(|e| {
                panic!(
                    "geometry_schedule_from_solved: `solved` ({} masts) is not aligned with this \
                     design's current {} tier(s)",
                    e.got_tiers, e.expected_tiers
                )
            })
    }

    /// The one construction of a schedule from a solve; `refractive_index` gives the `I` line,
    /// and runs only once the alignment is checked.
    fn schedule_from_solved(
        &self,
        solved: &[SolvedTier],
        refractive_index: impl FnOnce() -> f64,
    ) -> Result<AscSchedule, SolveMismatch> {
        if solved.len() != self.tiers.len() {
            return Err(SolveMismatch {
                expected_tiers: self.tiers.len(),
                got_tiers: solved.len(),
            });
        }
        #[cfg(test)]
        FULL_SCHEDULE_BUILDS.with(|builds| builds.set(builds.get() + 1));
        // The tier that sets the stone's size, the same one the cutting instructions name: the
        // first explicit-depth girdle tier in cutting order (the template's convention).
        let sizing_tier = self.sizing_tier();
        let tiers = self
            .tiers
            .iter()
            .zip(solved)
            .enumerate()
            .map(|(k, (tier, solved))| {
                // A design keeps only the folded tier name; the writer puts it
                // after the first index, GemCAD's default label placement.
                AscTier::new(
                    tier.angle_deg,
                    solved.mast,
                    tier.name.clone(),
                    tier.indices.clone(),
                )
                .with_notes(constraint_notes(tier, Some(k) == sizing_tier))
            })
            .collect();
        Ok(AscSchedule {
            gemcad_version: self.meta.gemcad_version.clone(),
            gear_teeth: self.meta.gear_teeth,
            gear_index_offset: self.meta.gear_index_offset,
            symmetry_order: self.meta.symmetry_order,
            mirror: self.meta.mirror,
            refractive_index: refractive_index(),
            headers: self.meta.headers.clone(),
            footnotes: self.meta.footnotes.clone(),
            tiers,
            warnings: Vec::new(),
            // `GemCAD`'s own line ending; see `AscLineEnding`'s doc comment.
            line_ending: AscLineEnding::default(),
        })
    }

    /// The schedule a file-writing path should write:
    /// [`Self::to_asc_schedule_from_solved_with_cheater_offsets`] (the cheater offsets baked
    /// into the indices, as the design file's `.asc` export does) plus the concave tiers as
    /// footnotes (see [`Self::append_concave_footnotes`]).
    ///
    /// A separate method, not a change to [`Self::to_asc_schedule_from_solved`],
    /// because that one also feeds [`Self::planes_from_solved`] (which re-imports its
    /// own schedule) and the manufacturability prefix schedules; footnotes and shifted
    /// indices there would be wrong. A design without concave tiers and without cheater
    /// offsets gets exactly the plain schedule.
    ///
    /// # Panics
    ///
    /// Same alignment contract as [`Self::to_asc_schedule_from_solved`].
    #[must_use]
    pub fn to_asc_schedule_for_export(&self, solved: &[SolvedTier]) -> AscSchedule {
        let mut schedule = self.to_asc_schedule_from_solved_with_cheater_offsets(solved, &[]);
        self.append_concave_footnotes(&mut schedule);
        schedule
    }

    /// [`Self::to_asc_schedule_for_export`] for a design on a custom catalogue (the `I` line
    /// takes the custom material's own index), for a caller whose `solved` is aligned with the
    /// tiers by construction.
    ///
    /// # Panics
    ///
    /// Same alignment contract as [`Self::to_asc_schedule_from_solved`].
    #[must_use]
    pub fn to_asc_schedule_for_export_with(
        &self,
        solved: &[SolvedTier],
        custom: &[GemMaterial],
    ) -> AscSchedule {
        self.try_to_asc_schedule_for_export_with(solved, custom)
            .unwrap_or_else(|e| {
                panic!(
                    "to_asc_schedule_for_export_with: `solved` ({} masts) is not aligned with \
                     this design's current {} tier(s)",
                    e.got_tiers, e.expected_tiers
                )
            })
    }

    /// [`Self::to_asc_schedule_for_export`] for a design on a custom catalogue (the `I` line
    /// takes the custom material's own index, see [`Self::effective_refractive_index_with`]),
    /// returning [`SolveMismatch`] instead of panicking. The one schedule every file-writing
    /// export (desktop, command line, browser) builds, so each writes the cheater offsets into
    /// the indices and the concave tiers as footnotes alike.
    ///
    /// # Errors
    ///
    /// [`SolveMismatch`] when `solved.len() != self.tiers.len()`.
    pub fn try_to_asc_schedule_for_export_with(
        &self,
        solved: &[SolvedTier],
        custom: &[GemMaterial],
    ) -> Result<AscSchedule, SolveMismatch> {
        let mut schedule = self.try_to_asc_schedule_from_solved_with(solved, custom)?;
        self.bake_cheater_offsets_into_indices(&mut schedule);
        self.append_concave_footnotes(&mut schedule);
        Ok(schedule)
    }

    /// Appends two `F` footnotes per concave tier to `schedule`, in
    /// [`Self::cutting_order`]: the facet line
    /// `"{name}  {φ:.2}  {indices}  {instructions}"` and the tool line from
    /// [`ConcaveTier::second_line_fields_ascii`],
    /// both without the `F ` prefix the writer adds and both ending in
    /// [`CONCAVE_FOOTNOTE_MARKER`]. Concave tiers are never emitted as `.asc` tiers.
    ///
    /// The lines are ASCII (the angles read `deg`, not `°`): GemCad-family programs read an
    /// `.asc` as single-byte text, where a degree sign shows up as stray characters.
    ///
    /// Re-import reads an earlier export's footnotes back as ordinary
    /// [`ScheduleMeta::footnotes`](crate::design::ScheduleMeta::footnotes), possibly
    /// describing tiers since edited. So every footnote carrying the marker
    /// ([`strip_generated_concave_footnotes`]) is dropped from `schedule` first (never from
    /// the design), while the user's own footnotes are kept. Line breaks inside free text
    /// become spaces because the writer refuses a footnote that spans lines. Does nothing
    /// for a design without concave tiers.
    pub fn append_concave_footnotes(&self, schedule: &mut AscSchedule) {
        if self.concave_tiers.is_empty() {
            return;
        }
        let mut generated = Vec::with_capacity(self.concave_tiers.len() * 2);
        for tier_ref in self.cutting_order() {
            let TierRef::Concave(index) = tier_ref else {
                continue;
            };
            let tier = &self.concave_tiers[index];
            generated.push(generated_footnote(&facet_footnote(tier)));
            generated.push(concave_tool_footnote(
                &tier.second_line_fields_ascii().join("  "),
            ));
        }
        strip_generated_concave_footnotes(&mut schedule.footnotes, &self.concave_tiers);
        schedule.footnotes.extend(generated);
    }

    /// What a file export of this design loses, for the UI to say before saving:
    /// `.asc`, `.gem` and `.gcs` cannot represent concave tiers, so they are
    /// omitted from the tier records. Empty for a planar design.
    #[must_use]
    pub fn export_warnings(&self) -> Vec<ManufacturabilityWarning> {
        if self.concave_tiers.is_empty() {
            Vec::new()
        } else {
            vec![ManufacturabilityWarning::ConcaveTiersOmittedFromExport {
                count: self.concave_tiers.len(),
            }]
        }
    }

    /// Things a file export keeps only in a weaker form, as plain sentences for the
    /// UI to show after the export (nothing is lost, so no question needs asking, which
    /// is why this is not part of [`Self::export_warnings`]): `.asc`, `.gem` and
    /// `.gcs` hold every tier's angle as a plain number, so a tier relation is not
    /// carried -- only its current result. Empty for a design without relations.
    #[must_use]
    pub fn export_notes(&self) -> Vec<String> {
        if self.tier_relations.is_empty() {
            Vec::new()
        } else {
            vec!["Tier relations are exported as plain angles.".to_owned()]
        }
    }

    /// [`Self::to_asc_schedule_from_solved_with`], but also bakes every tier's
    /// authored [`Self::cheater_offsets_deg`] into that tier's own exported
    /// `indices` -- see [`Self::cheater_offsets_deg`] for why. `.asc` has no field for a
    /// cheater angle, so the offset survives in an exported `.asc` only as a shift of the
    /// index-wheel positions it does carry. The shift is `offset_deg / 360 * gear_teeth`
    /// (in the tooth-position units of [`pleochroma_formats::asc::AscTier::indices`]),
    /// added to every index and rounded to 3 decimals. A positive offset moves the facet
    /// toward higher index numbers, the same sign as
    /// `design::export::planes::apply_cheater_offsets`. A tier without indices has
    /// nothing to shift, so its offset appears only in the geometry and the design file.
    ///
    /// Only the file-writing path (`catalogue_asc_extended_from_solved`) should call this.
    /// The geometry entry points build their schedules with
    /// [`Self::to_asc_schedule_from_solved`] instead and rotate the plane normals in
    /// `apply_cheater_offsets`; baking the offset into indices there too would apply it
    /// twice.
    ///
    /// # Panics
    ///
    /// Same alignment contract as [`Self::to_asc_schedule_from_solved`].
    #[must_use]
    pub fn to_asc_schedule_from_solved_with_cheater_offsets(
        &self,
        solved: &[SolvedTier],
        custom: &[GemMaterial],
    ) -> AscSchedule {
        let mut schedule = self.to_asc_schedule_from_solved_with(solved, custom);
        self.bake_cheater_offsets_into_indices(&mut schedule);
        schedule
    }

    /// [`Self::to_asc_schedule_from_solved_with_cheater_offsets`]'s own mutation
    /// half -- see that method's doc comment.
    fn bake_cheater_offsets_into_indices(&self, schedule: &mut AscSchedule) {
        if self.cheater_offsets_deg.is_empty() {
            return;
        }
        let gear_teeth = f64::from(self.meta.gear_teeth_abs());
        // The geometry drops a facet that repeats an earlier plane (as drawn, turns included)
        // and draws the plane that is kept once, at the retained facet's index turned by the
        // retained tier's offset. A facet that is an alias of another tier's plane is therefore
        // exported as the retained facet (its index and its tier's shift), so the file draws
        // the plane the model has.
        let built = self.turned_asc_planes(schedule);
        let positions: Vec<Vec<f64>> = schedule
            .tiers
            .iter()
            .enumerate()
            .map(|(tier_index, tier)| {
                tier.indices
                    .iter()
                    .enumerate()
                    .map(|(slot, &own)| {
                        let (owner_tier, owner_slot) = built
                            .provenance
                            .get(tier_index)
                            .and_then(|slots| slots.get(slot))
                            .and_then(|&plane| built.owners.get(plane))
                            .map_or((tier_index, slot), |owner| (owner.tier, owner.slot));
                        let base = schedule
                            .tiers
                            .get(owner_tier)
                            .and_then(|owner| owner.indices.get(owner_slot))
                            .copied()
                            .unwrap_or(own);
                        let shift = self
                            .cheater_offset_deg(owner_tier)
                            .map_or(0.0, |deg| deg / 360.0 * gear_teeth);
                        if shift == 0.0 {
                            base
                        } else {
                            wrap_onto_wheel(base + shift, gear_teeth)
                        }
                    })
                    .collect()
            })
            .collect();
        for (tier, row) in schedule.tiers.iter_mut().zip(positions) {
            tier.indices = row;
        }
    }
}

/// `position` rounded to three decimals and brought onto the index wheel, `0 <= result < gear`
/// (a position at or past the gear starts the wheel again). A gear of zero leaves the rounded
/// position as it is.
fn wrap_onto_wheel(position: f64, gear: f64) -> f64 {
    let rounded = (position * 1000.0).round() / 1000.0;
    if gear <= 0.0 {
        return rounded;
    }
    let wrapped = rounded.rem_euclid(gear);
    if wrapped >= gear { 0.0 } else { wrapped }
}

/// Builds one tier's `.asc` `G`-field text.
///
/// While `tier.constraint` is still the pinned [`MeetConstraint::ScaleReference`]
/// [`Design::from_asc_schedule`] produced for it, this returns
/// [`ConstraintTier::original_notes`] verbatim (whatever the file actually said --
/// `"Cut to TCP"`, `"GMP"`, `"Cut to mast depth X."`, anything at all, not just the
/// handful of instructions this crate classifies), so an untouched import's schedule
/// re-exports with the exact notes a human reads while cutting. `original_notes` is
/// `None` for a tier [`Design::from_asc_schedule`] never built (a brand-new tier, or
/// one already replaced by an edit), which falls through to the synthesized text
/// below same as a tier whose constraint has actually changed.
///
/// Synthesized text reclassifies to the same [`MeetConstraint`] variant via
/// `AscTier::meet_instruction`/`meet_tier_inputs_from_asc`, so an edited tier still
/// round-trips semantically (not byte-for-byte):
///
/// - [`MeetConstraint::MeetExisting`] -> empty (no `G` field -- the common case).
/// - [`MeetConstraint::MeetNamed`] -> `"Meet <names>"`, the exact instruction text
///   `pleochroma_formats::asc::MeetInstruction::Meet` parses -- PROVIDED every name in
///   the list passes [`meet_name_is_asc_safe`]; a name containing whitespace/`,`/
///   `;`, or with leading/trailing punctuation, splits into the wrong token(s) or a
///   different tier's name on re-parse (`pleochroma_formats::asc`'s own tokenizer
///   splits and trims exactly those characters -- see that module's
///   `extract_meet_names`). This function does not itself refuse such a name (the
///   export format is unchanged -- see
///   [`crate::manufacturability::check_meet_name_asc_safety`] for the warning that
///   flags it instead), so a caller relying on byte-for-byte reclassification must
///   check that separately.
/// - [`MeetConstraint::ScaleReference`] -> `"Set stone size."` on `sets_stone_size`, the
///   tier [`Design::sizing_tier`] names, else empty. One of several phrasings
///   `pleochroma_formats::asc::MeetInstruction::ScaleReference` recognizes. Only one cut
///   sets the size of the stone, so no other explicit-depth tier gets the instruction. The
///   depth itself stays in the line's mast, and [`Design::from_asc_schedule`] pins every
///   tier to its mast whatever its text says, so the geometry round-trips unchanged.
fn constraint_notes(tier: &ConstraintTier, sets_stone_size: bool) -> String {
    if let (MeetConstraint::ScaleReference(_), Some(original_notes)) =
        (&tier.constraint, &tier.original_notes)
    {
        return original_notes.clone();
    }
    match &tier.constraint {
        MeetConstraint::MeetNamed(names) => format!("Meet {}", names.join(", ")),
        MeetConstraint::ScaleReference(_) if sets_stone_size => "Set stone size.".to_string(),
        MeetConstraint::MeetExisting | MeetConstraint::ScaleReference(_) => String::new(),
    }
}

/// `true` iff `name` would survive a plain `.asc` export/re-import as this exact token.
///
/// That is, [`constraint_notes`]'s `"Meet <names>"` text, re-parsed by
/// `pleochroma_formats::asc`'s own `G`-field tokenizer (splits a `Meet` instruction's
/// text on `,`/`;`/whitespace, then trims each token of leading/trailing
/// non-alphanumeric characters -- see that crate's `extract_meet_names`), would
/// resolve back to `name` and nothing else.
///
/// Unsafe: an empty name (nothing to resolve at all); one containing whitespace,
/// `,` or `;` (the parser's own token separators -- a compound tier name like
/// `"Crown Main"` would split into two unrelated tokens, neither of which names
/// this tier); or one with a leading or trailing character that is not
/// alphanumeric (stripped by the parser's `trim_matches`, so e.g. the mirrored-tier
/// convention `"Main'"` -- see [`ConstraintTier::mirrored_to_other_block`] --
/// reparses as `"Main"`, a DIFFERENT tier's name entirely).
///
/// Used by [`crate::manufacturability::check_meet_name_asc_safety`] to warn on an
/// authored [`MeetConstraint::MeetNamed`] target that would not survive this round
/// trip; [`constraint_notes`] itself keeps writing the name verbatim regardless
/// (the export format is unchanged -- see that function's own doc comment).
#[must_use]
pub fn meet_name_is_asc_safe(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    if name
        .chars()
        .any(|c| c.is_whitespace() || c == ',' || c == ';')
    {
        return false;
    }
    let first = name.chars().next().expect("checked non-empty above");
    let last = name.chars().next_back().expect("checked non-empty above");
    first.is_alphanumeric() && last.is_alphanumeric()
}

/// The tag that ends every `.asc` footnote [`Design::append_concave_footnotes`] writes.
///
/// It follows two spaces, as a field of its own, and tells a generated line from a note the
/// user typed, however much that note looks like a tool line (a sheet line pasted into the
/// footnotes, say). Only lines carrying it are ever removed as generated.
pub const CONCAVE_FOOTNOTE_MARKER: &str = "[concave tier]";

/// `text` as one line: line breaks become spaces (the `.asc` writer refuses a footnote
/// that spans lines) and the ends are trimmed.
fn single_line(text: &str) -> String {
    text.split(['\r', '\n'])
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_owned()
}

/// The text of a concave tier's facet line from its parts, as one line:
/// `"{name}  {angle}  {indices}  {instructions}"`.
fn facet_line(name: &str, angle: &str, indices: &str, instructions: &str) -> String {
    single_line(&format!("{name}  {angle}  {indices}  {instructions}"))
}

/// The facet line of a concave tier's two footnotes, without the marker:
/// `"{name}  {phi:.2}  {indices}  {instructions}"`.
fn facet_footnote(tier: &ConcaveTier) -> String {
    let indices = tier
        .indices
        .iter()
        .map(|&i| format_index(i))
        .collect::<Vec<_>>()
        .join(" ");
    facet_line(
        &tier.name,
        &format!("{:.2}", tier.angle_deg),
        &indices,
        &tier.instructions,
    )
}

/// `line` with [`CONCAVE_FOOTNOTE_MARKER`] appended as its own field.
fn marked(line: &str) -> String {
    format!("{line}  {CONCAVE_FOOTNOTE_MARKER}")
}

/// One generated footnote of a concave tier, made from `text`: a single line, ASCII for the
/// degree sign (` deg`, as [`ConcaveTier::second_line_fields_ascii`] writes it) and ending in
/// the marker. Any other character that is not ASCII (a letter with an accent in a tier's name,
/// say) is written as `?`. Every generated footnote goes through here, so the shape is defined
/// once.
fn generated_footnote(text: &str) -> String {
    let ascii: String = text
        .replace('\u{b0}', " deg")
        .chars()
        .map(|c| if c.is_ascii() { c } else { '?' })
        .collect();
    marked(&single_line(&ascii))
}

/// The facet-line footnote [`Design::append_concave_footnotes`] writes for a concave tier, from
/// the tier's parts as text.
///
/// The line is `"{name}  {angle}  {indices}  {instructions}"` and the marker
/// ([`CONCAVE_FOOTNOTE_MARKER`]), as one ASCII line. For a caller that holds a tier only as
/// stored text (a library record's schedule row) and so cannot hand over a [`ConcaveTier`].
/// `angle` and `indices` are already formatted (`-62.00`, `3 11.50 19`).
#[must_use]
pub fn concave_facet_footnote(
    name: &str,
    angle: &str,
    indices: &str,
    instructions: &str,
) -> String {
    generated_footnote(&facet_line(name, angle, indices, instructions))
}

/// The tool-line footnote [`Design::append_concave_footnotes`] writes for a concave tier.
///
/// `tool_line` is the line as it is displayed (the four columns of
/// [`ConcaveTier::second_line_fields`] joined by two spaces). The result is one ASCII line
/// ending in [`CONCAVE_FOOTNOTE_MARKER`].
#[must_use]
pub fn concave_tool_footnote(tool_line: &str) -> String {
    generated_footnote(tool_line)
}

/// Whether `line` ends with [`CONCAVE_FOOTNOTE_MARKER`] as a field of its own.
fn is_marked(line: &str) -> bool {
    line.strip_suffix(CONCAVE_FOOTNOTE_MARKER)
        .is_some_and(|rest| rest.ends_with("  "))
}

/// The two unmarked lines older exports wrote for `tier`; the tool line used `°`. Matched
/// by exact content, and only for the tiers the design has now.
fn legacy_footnotes(tier: &ConcaveTier) -> [String; 2] {
    [
        facet_footnote(tier),
        single_line(&tier.second_line_fields().join("  ")),
    ]
}

/// Removes every generated concave footnote from `footnotes`.
///
/// That is each line ending with [`CONCAVE_FOOTNOTE_MARKER`] (what
/// [`Design::append_concave_footnotes`] writes, two per concave tier), and the unmarked lines an
/// older file holds for one of `tiers` (byte-equal to what it would have written for that
/// tier). Anything else is a user's footnote and stays, in order -- including one shaped exactly
/// like a tool line.
///
/// Every `.asc` export runs this on the footnotes an earlier export left in the schedule,
/// so an edited tier leaves no stale line behind. An unmarked legacy line for a tier that
/// has since been edited no longer matches, so it is kept as a user note.
pub fn strip_generated_concave_footnotes(footnotes: &mut Vec<String>, tiers: &[ConcaveTier]) {
    let legacy: Vec<String> = tiers.iter().flat_map(legacy_footnotes).collect();
    footnotes.retain(|line| !is_marked(line) && !legacy.contains(line));
}
