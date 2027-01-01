//! What an edited text changes and what it loses: the changes found on each paired tier and
//! the sentences of the summary.

use super::ApplyReport;
use crate::raw_text::{capitalise, counted, sentence, tier_label};
use pleochroma_cut_core::{ConstraintTier, Design};
use std::collections::BTreeSet;

/// The most parse notes the apply summary lists one by one.
const MAX_LISTED_WARNINGS: usize = 5;

/// One kind of change a paired tier can show; the kinds are independent.
#[derive(Debug, Clone, Copy)]
pub(super) enum Change {
    /// The angle changed and was taken.
    Angle,
    /// The angle changed in the text, but a relation drives it, so it was not taken.
    AngleIgnored,
    /// The name changed.
    Name,
    /// The index list changed.
    Indices,
    /// The mast written in the text changed.
    Depth,
    /// The instruction text (the `G` part) changed.
    Notes,
    /// The tier followed a meet rule that the text's depth or instruction replaces.
    MeetReplaced,
}

/// What changed on one paired tier: the set of [`Change`]s that happened.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct TierDiff {
    /// The bit set of the changes, one bit per [`Change`].
    changes: u8,
    /// How many detached index marks were dropped because their indices are gone.
    pub(super) detached_dropped: usize,
}

impl TierDiff {
    /// Records that `change` happened.
    pub(super) const fn mark(&mut self, change: Change) {
        self.changes |= 1 << change as u8;
    }

    /// Records `change` when `happened`.
    pub(super) const fn mark_if(&mut self, change: Change, happened: bool) {
        if happened {
            self.mark(change);
        }
    }

    /// Whether `change` happened.
    pub(super) const fn has(self, change: Change) -> bool {
        self.changes & (1 << change as u8) != 0
    }
}

/// What [`plan_apply`](super::plan_apply) found, before it is worded.
#[derive(Default)]
pub(super) struct Findings {
    /// Header, gear, symmetry and footnote lines that change.
    pub(super) meta_changed: Vec<String>,
    /// What those changes cost or leave alone.
    pub(super) meta_lost: Vec<String>,
    /// Tiers the text adds.
    pub(super) added: Vec<String>,
    /// Tiers the text removes.
    removed: Vec<String>,
    /// Renamed tiers, as "old to new".
    renamed: Vec<String>,
    /// Tiers whose angle changes.
    angles: Vec<String>,
    /// Tiers whose index list changes.
    indices: Vec<String>,
    /// Tiers whose cut depth changes.
    depths: Vec<String>,
    /// Tiers whose instruction text changes.
    notes: Vec<String>,
    /// Whether the tier order changes.
    pub(super) reordered: bool,
    /// Tiers that followed a meet rule and now keep a fixed depth.
    meet_replaced: Vec<String>,
    /// Tiers whose angle the text changed although a relation drives it.
    ignored_angles: Vec<String>,
    /// Tiers whose depth target is dropped because the text sets the depth.
    pub(super) dropped_targets: Vec<String>,
    /// Tiers whose relation is dropped because a tier it reads is removed.
    pub(super) dropped_relations: Vec<String>,
    /// Tiers that lose detached index marks.
    detached_dropped: Vec<String>,
    /// One sentence per tier that loses facet assignments.
    finish_losses: Vec<String>,
    /// Meet rules that now name a tier that is gone.
    pub(super) broken_meets: Vec<String>,
    /// Notes of removed tiers.
    removed_notes: usize,
    /// Cheater offsets of removed tiers.
    removed_offsets: usize,
    /// Targets of removed tiers.
    removed_targets: usize,
    /// Relations of removed tiers.
    removed_relations: usize,
    /// The parser's notes about lines it ignored.
    pub(super) parse_notes: Vec<String>,
}

impl Findings {
    /// Records what changed on one paired tier: `old_position` is the tier's place in the
    /// design and `position` its place in the new list.
    pub(super) fn record(
        &mut self,
        old: &ConstraintTier,
        new: &ConstraintTier,
        old_position: usize,
        position: usize,
        diff: TierDiff,
    ) {
        let label = tier_label(new, position);
        if diff.has(Change::Name) {
            self.renamed
                .push(format!("{} to {label}", tier_label(old, old_position)));
        }
        if diff.has(Change::Angle) {
            self.angles.push(label.clone());
        }
        if diff.has(Change::AngleIgnored) {
            self.ignored_angles.push(label.clone());
        }
        if diff.has(Change::Indices) {
            self.indices.push(label.clone());
        }
        if diff.has(Change::Depth) {
            self.depths.push(label.clone());
        }
        if diff.has(Change::Notes) {
            self.notes.push(label.clone());
        }
        if diff.has(Change::MeetReplaced) {
            self.meet_replaced.push(label.clone());
        }
        if diff.detached_dropped > 0 {
            self.detached_dropped.push(label);
        }
    }

    /// Name every affected tier, even when the changed index list summary is truncated.
    pub(super) fn note_finish_losses(
        &mut self,
        tier: &ConstraintTier,
        position: usize,
        frosting: usize,
        surfaces: usize,
    ) {
        let losses = match (frosting, surfaces) {
            (0, 0) => return,
            (n, 0) => counted(n, "frosting mark"),
            (0, n) => counted(n, "surface override"),
            (f, s) => format!(
                "{} and {}",
                counted(f, "frosting mark"),
                counted(s, "surface override")
            ),
        };
        let label = tier_label(tier, position);
        self.finish_losses
            .push(format!("The index changes remove {losses} from {label}."));
    }

    /// Records the design tiers no edited tier continues, and what is attached to them.
    pub(super) fn note_removed(&mut self, design: &Design, pairs: &[Option<usize>]) {
        let kept: BTreeSet<usize> = pairs.iter().flatten().copied().collect();
        for (index, tier) in design.tiers.iter().enumerate() {
            if kept.contains(&index) {
                continue;
            }
            self.removed.push(tier_label(tier, index));
            let id = design.tier_ids[index];
            self.removed_notes += usize::from(design.tier_notes.contains_key(&index));
            self.removed_offsets += usize::from(design.cheater_offsets_deg.contains_key(&index));
            self.removed_targets += usize::from(design.tier_targets.contains_key(&id));
            self.removed_relations += usize::from(design.tier_relations.contains_key(&id));
        }
    }

    /// The sentence about what goes with the removed tiers, when anything does.
    fn removed_with(&self) -> Option<String> {
        let parts: Vec<String> = [
            (self.removed_notes, "note"),
            (self.removed_offsets, "cheater offset"),
            (self.removed_targets, "target"),
            (self.removed_relations, "relation"),
        ]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, noun)| counted(count, noun))
        .collect();
        (!parts.is_empty()).then(|| format!("Removed along with them: {}.", parts.join(", ")))
    }

    /// The parser's notes, the first few in full and a counted sentence for the rest.
    fn parse_note_lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .parse_notes
            .iter()
            .take(MAX_LISTED_WARNINGS)
            .map(|note| capitalise(note))
            .collect();
        let rest = self.parse_notes.len().saturating_sub(MAX_LISTED_WARNINGS);
        if rest > 0 {
            let verb = if rest == 1 { "is" } else { "are" };
            lines.push(format!(
                "{} about the text {verb} not listed.",
                counted(rest, "more note")
            ));
        }
        lines
    }

    /// Words the findings for the person reading the summary.
    ///
    /// One name reads in the singular ("Added tier: X1."); two or more use the plural.
    pub(super) fn into_report(mut self) -> ApplyReport {
        let mut changed = std::mem::take(&mut self.meta_changed);
        changed.extend(sentence("Added tier:", "Added tiers:", &self.added));
        changed.extend(sentence("Renamed:", "Renamed:", &self.renamed));
        changed.extend(sentence(
            "Angle changes on:",
            "Angle changes on:",
            &self.angles,
        ));
        changed.extend(sentence(
            "Index list changes on:",
            "Index list changes on:",
            &self.indices,
        ));
        changed.extend(sentence(
            "Cut depth changes on:",
            "Cut depth changes on:",
            &self.depths,
        ));
        changed.extend(sentence(
            "Instruction text changes on:",
            "Instruction text changes on:",
            &self.notes,
        ));
        if self.reordered {
            changed.push("The order of the tiers changes.".to_owned());
        }

        let mut lost = Vec::new();
        lost.extend(sentence("Removed tier:", "Removed tiers:", &self.removed));
        lost.extend(self.removed_with());
        lost.extend(sentence(
            "This tier followed a meet rule and now keeps the fixed depth written in the text:",
            "These tiers followed a meet rule and now keep the fixed depth written in the text:",
            &self.meet_replaced,
        ));
        lost.extend(sentence(
            "This tier has a depth target that the depth in the text replaces:",
            "These tiers have a depth target that the depth in the text replaces:",
            &self.dropped_targets,
        ));
        lost.extend(sentence(
            "This tier follows a relation, so the angle in the text is ignored:",
            "These tiers follow a relation, so the angle in the text is ignored:",
            &self.ignored_angles,
        ));
        lost.extend(sentence(
            "This tier loses its relation because a tier it reads is removed:",
            "These tiers lose their relation because a tier it reads is removed:",
            &self.dropped_relations,
        ));
        lost.extend(sentence(
            "This tier loses its detached index marks because the indices changed:",
            "These tiers lose their detached index marks because the indices changed:",
            &self.detached_dropped,
        ));
        lost.append(&mut self.finish_losses);
        lost.extend(sentence(
            "This meet rule now names a tier that is gone:",
            "These meet rules now name a tier that is gone:",
            &self.broken_meets,
        ));
        lost.extend(std::mem::take(&mut self.meta_lost));
        lost.extend(self.parse_note_lines());
        ApplyReport { changed, lost }
    }
}
