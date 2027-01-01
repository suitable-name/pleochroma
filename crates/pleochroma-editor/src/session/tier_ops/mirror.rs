//! Mirror availability, reflected meet targets and the single edit that adds the copy.

use super::{EditChange, EditorSession, check_copy};
use crate::{
    depth_rule::{DepthSource, copy_tier, depth_source},
    loading::naming::{name_tokens, unique_mirror_name},
    tier_label::shown_tier_name,
    tier_save::names_for_flat_insertion,
};
use pleochroma::geometry::meet_solver::{MeetConstraint, MeetNameResolver, TokenResolution};
use pleochroma_cut_core::{ConstraintTier, Design, EditError, TierTarget, is_girdle_angle};
use std::{collections::BTreeSet, fmt};

/// What [`EditorSession::mirror_tier_to_other_block`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirrorOutcome {
    /// See [`EditChange`].
    pub change: EditChange,
    /// Where the mirrored tier was appended.
    pub new_index: usize,
    /// Its name.
    pub label: String,
    /// Active named meets on the copy, in source order.
    pub kept_meets: Vec<String>,
    /// Source names without an unambiguous, usable reflected meet.
    pub dropped_meets: Vec<String>,
}

impl MirrorOutcome {
    /// Whether a named meet of the source has no counterpart on the copy: the front ends show a
    /// warning then.
    #[must_use]
    pub const fn lost_meets(&self) -> bool {
        !self.dropped_meets.is_empty()
    }

    /// Confirmation including any missing matches and the actual fallback rule.
    #[must_use]
    pub fn sentence(&self) -> String {
        let summary = format!("Mirrored as {}.", self.label);
        if self.dropped_meets.is_empty() {
            return summary;
        }
        let dropped = self.dropped_meets.join(", ");
        let result = if self.kept_meets.is_empty() {
            "The copy meets the nearest existing vertex.".to_owned()
        } else {
            format!("The copy meets {}.", self.kept_meets.join(", "))
        };
        format!("{summary} Dropped unmatched meets ({dropped}). {result}")
    }
}

/// Why Mirror could not create an opposite tier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirrorTierError {
    /// A vertical tier belongs to the girdle on either side.
    NoOtherBlock {
        /// The tier's name in the tier table.
        label: String,
    },
    /// A table width cannot move to the pavilion.
    TableTarget {
        /// The tier's name in the tier table.
        label: String,
    },
    /// Applying the copy failed.
    Edit(EditError),
}

impl fmt::Display for MirrorTierError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoOtherBlock { label } => write!(
                f,
                "{label} is a girdle tier, so it has no other block to mirror to."
            ),
            Self::TableTarget { label } => write!(
                f,
                "{label} sets the table width, which only the crown has. Give it another depth rule before you mirror it."
            ),
            Self::Edit(cause) => f.write_str(
                &crate::edit_error_text::edit_error_text_without_design(cause),
            ),
        }
    }
}

impl std::error::Error for MirrorTierError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Edit(cause) => Some(cause),
            _ => None,
        }
    }
}

impl From<EditError> for MirrorTierError {
    fn from(error: EditError) -> Self {
        Self::Edit(error)
    }
}

impl EditorSession {
    /// Whether this tier exists and can be copied to the opposite block.
    #[must_use]
    pub fn can_mirror_tier(&self, index: usize) -> bool {
        self.mirror_refusal(index).is_none()
    }

    /// Why the tier at `index` cannot be copied to the opposite block, `None` when it can.
    #[must_use]
    pub fn mirror_refusal(&self, index: usize) -> Option<String> {
        match self.mirror_source(index) {
            Ok(Some(_)) => None,
            Ok(None) => Some("Only a flat tier can be mirrored to the other block.".to_owned()),
            Err(error) => Some(error.to_string()),
        }
    }

    fn mirror_source(&self, index: usize) -> Result<Option<&ConstraintTier>, MirrorTierError> {
        let Some(tier) = self.design.tiers.get(index) else {
            return Ok(None);
        };
        if is_girdle_angle(tier.angle_deg) {
            return Err(MirrorTierError::NoOtherBlock {
                label: shown_tier_name(&self.design, index),
            });
        }
        if matches!(
            depth_source(&self.design, index),
            Some(DepthSource::Target(
                TierTarget::TableWidthMm(_) | TierTarget::TableWidthRatio(_)
            ))
        ) {
            return Err(MirrorTierError::TableTarget {
                label: shown_tier_name(&self.design, index),
            });
        }
        Ok(Some(tier))
    }

    /// Append the opposite tier in one undo step. Keep its indices, detached
    /// facets and scale or target. The new ID has no angle relation or pick.
    /// For an active named meet, keep shared girdle references and redirect
    /// the others to matching opposite tiers. Fall back to an existing vertex
    /// only when no usable name survives. A missing source returns `Ok(None)`.
    ///
    /// Each source name is suffixed by [`unique_mirror_name`]. An unnamed
    /// source gets a free block name for the reflected angle.
    ///
    /// # Errors
    ///
    /// [`MirrorTierError`] for a girdle tier, a table-width target or a failed edit.
    /// See [`Self::can_mirror_tier`] for availability.
    pub fn mirror_tier_to_other_block(
        &mut self,
        index: usize,
        name_suffix: &str,
    ) -> Result<Option<MirrorOutcome>, MirrorTierError> {
        let Some(source) = self.mirror_source(index)? else {
            return Ok(None);
        };
        let mut mirrored = source.mirrored_to_other_block(name_suffix);
        let new_index = self.design.tiers.len();
        let mut kept_meets = Vec::new();
        let mut dropped_meets = Vec::new();
        // An explicit target overrides even a dormant stored list.
        if self.design.tier_target(index).is_none()
            && let MeetConstraint::MeetNamed(entries) = &source.constraint
        {
            (kept_meets, dropped_meets) = reflected_meets(&self.design, entries);
            mirrored.constraint = if kept_meets.is_empty() {
                MeetConstraint::MeetExisting
            } else {
                MeetConstraint::MeetNamed(kept_meets.clone())
            };
        }
        let existing_names =
            names_for_flat_insertion(&self.design, new_index, std::slice::from_ref(&mirrored));
        mirrored.name = unique_mirror_name(
            &source.name,
            name_suffix,
            mirrored.angle_deg,
            &existing_names,
        );
        check_copy(&self.design, new_index, &mirrored)?;
        let label = mirrored.name.clone();
        let change = self.apply(copy_tier(&self.design, index, new_index, mirrored))?;
        Ok(Some(MirrorOutcome {
            change,
            new_index,
            label,
            kept_meets,
            dropped_meets,
        }))
    }
}

/// Index positions form a set. Zero has a side for angles only.
fn index_set(tier: &ConstraintTier) -> BTreeSet<u64> {
    tier.indices
        .iter()
        .map(|&i| if i == 0.0 { 0 } else { i.to_bits() })
        .collect()
}

fn opposite(design: &Design, index: usize) -> Option<usize> {
    let source = design.tiers.get(index)?;
    if is_girdle_angle(source.angle_deg) {
        return Some(index);
    }
    let indices = index_set(source);
    let mut matches = design.tiers.iter().enumerate().filter(|(_, other)| {
        other.angle_deg.to_bits() == (-source.angle_deg).to_bits() && index_set(other) == indices
    });
    let (at, _) = matches.next()?;
    matches.next().is_none().then_some(at)
}

/// The editor understands padded imports. The stored spelling still has to
/// work in the solver, which may only recognize the unmodified alias.
struct MeetNames<'a> {
    design: &'a Design,
    editor: MeetNameResolver<'a>,
    stored: MeetNameResolver<'a>,
}

impl MeetNames<'_> {
    fn has_literal(&self, token: &str) -> bool {
        self.design
            .tiers
            .iter()
            .any(|tier| name_tokens(&tier.name).any(|name| name.eq_ignore_ascii_case(token)))
    }

    fn source(&self, token: &str) -> Option<usize> {
        let TokenResolution::Tiers(refs) = self.editor.resolve_token(token) else {
            return None;
        };
        let &[at] = refs.as_slice() else { return None };
        // Exact spelling wins over folded spelling. The solver takes the
        // first of equal matches, but a copy must not guess between them.
        let exact = name_tokens(&self.design.tiers.get(at)?.name).any(|name| name == token);
        if self.design.tiers.iter().enumerate().any(|(i, tier)| {
            i != at
                && name_tokens(&tier.name).any(|name| {
                    if exact {
                        name == token
                    } else {
                        name.eq_ignore_ascii_case(token)
                    }
                })
        }) {
            return None;
        }
        match self.stored.resolve_token(token) {
            TokenResolution::Tiers(indices) if indices != refs => None,
            TokenResolution::Partial(_) => None,
            _ => Some(at),
        }
    }

    fn reflected_name(&self, token: &str) -> Option<(usize, String)> {
        let from = self.source(token)?;
        let to = opposite(self.design, from)?;
        let resolves = |name: &str| matches!(self.stored.resolve_token(name), TokenResolution::Tiers(indices) if indices == [to]);
        if from == to && resolves(token) {
            return Some((to, token.to_owned()));
        }
        let tier = self.design.tiers.get(to)?;
        for raw in tier.name.split('/') {
            let name = raw.trim();
            if name.is_empty() || self.source(name) != Some(to) {
                continue;
            }
            if resolves(name) {
                return Some((to, name.to_owned()));
            }
            if resolves(raw) {
                return Some((to, raw.to_owned()));
            }
        }
        None
    }
}

fn reflected_meets(design: &Design, entries: &[String]) -> (Vec<String>, Vec<String>) {
    let stored = design.meet_tier_inputs();
    let mut editor = design.meet_tier_inputs();
    for (input, tier) in editor.iter_mut().zip(&design.tiers) {
        input.names = name_tokens(&tier.name).map(str::to_owned).collect();
    }
    let names = MeetNames {
        design,
        editor: MeetNameResolver::new(&editor),
        stored: MeetNameResolver::new(&stored),
    };
    let mut seen = BTreeSet::new();
    let mut kept = Vec::new();
    let mut dropped: Vec<String> = Vec::new();
    for token in entries.iter().flat_map(|entry| name_tokens(entry)) {
        // A literal hyphenated name wins over a compound. If only some
        // components can be reflected, retain those and report the rest.
        let mut visit = |part: &str| {
            if let Some((at, name)) = names.reflected_name(part) {
                if seen.insert(at) {
                    kept.push(name);
                }
            } else if !dropped.iter().any(|name| name == part) {
                dropped.push(part.to_owned());
            }
        };
        if token.contains('-') && !names.has_literal(token) {
            for part in token.split('-').map(str::trim).filter(|s| !s.is_empty()) {
                visit(part);
            }
        } else {
            visit(token);
        }
    }
    (kept, dropped)
}
