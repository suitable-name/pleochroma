//! Read the original meet one token at a time. Each remaining component carries the
//! identity it must still name after the entire edit, including unbound components.

use super::plan::{MeetPlanError, Plan};
use crate::loading::naming::name_tokens;
use pleochroma::geometry::meet_solver::{
    MeetConstraint, MeetNameResolver, MeetTierInput, TokenResolution,
};
use pleochroma_cut_core::{ConstraintTier, Design, EditError, TierId};

/// Keep the solver's actual input too. A padded legacy alias can mask a real
/// binding to another row when the editor reads its trimmed spelling.
pub(super) struct Inputs {
    stored: Vec<MeetTierInput>,
    trimmed: Option<Vec<MeetTierInput>>,
}

impl Inputs {
    pub(super) fn new(design: &Design) -> Self {
        let stored = design.meet_tier_inputs();
        let differs = stored.iter().zip(&design.tiers).any(|(input, tier)| {
            input
                .names
                .iter()
                .map(String::as_str)
                .ne(name_tokens(&tier.name))
        });
        let trimmed = differs.then(|| {
            let mut inputs = design.meet_tier_inputs();
            for (input, tier) in inputs.iter_mut().zip(&design.tiers) {
                input.names = name_tokens(&tier.name).map(str::to_owned).collect();
            }
            inputs
        });
        Self { stored, trimmed }
    }
}

/// Include the entire entry as a potential literal name. Its components
/// also matter unless an existing stored name already takes precedence.
pub fn meet_references(design: &Design) -> impl Iterator<Item = (usize, &str)> {
    design
        .tiers
        .iter()
        .enumerate()
        .flat_map(move |(index, tier)| {
            std::iter::once(&tier.constraint)
                .chain(&tier.imported_meet)
                .filter_map(|constraint| match constraint {
                    MeetConstraint::MeetNamed(entries) => Some(entries),
                    _ => None,
                })
                .flatten()
                .flat_map(move |entry| {
                    let compound = entry.contains('-')
                        && !design.tiers.iter().any(|other| {
                            other
                                .name
                                .split('/')
                                .any(|name| name.eq_ignore_ascii_case(entry))
                        });
                    std::iter::once(entry.as_str())
                        .chain(
                            entry
                                .split('-')
                                .filter(move |s| compound && !s.trim().is_empty()),
                        )
                        .map(move |token| (index, token))
                })
        })
}

/// For a pure insertion, each original row has exactly one new position.
/// Compare the solver and editor views separately. A padded import may
/// already disagree between views and a safe insertion must preserve both.
pub fn check_generated_insertion(
    design: &Design,
    at: usize,
    added: &[ConstraintTier],
) -> Result<(), MeetPlanError> {
    if at > design.tiers.len() {
        return Err(MeetPlanError::Edit(EditError::at(at, design.tiers.len())));
    }
    let references: Vec<_> = meet_references(design).collect();
    if references.is_empty() || added.is_empty() {
        return Ok(());
    }

    // Only the resolver's geometry and aliases are needed. Do not apply a
    // trial edit or allocate any IDs, including on a directly seeded design.
    let before = Inputs::new(design);
    let mut proposed = design.clone();
    proposed.tiers.splice(at..at, added.iter().cloned());
    let after = Inputs::new(&proposed);
    let check = |old: &[MeetTierInput], new: &[MeetTierInput]| {
        let old = MeetNameResolver::new(old);
        let new = MeetNameResolver::new(new);
        for &(index, token) in &references {
            let mut expected = old.resolve_token(token);
            if let TokenResolution::Tiers(refs) | TokenResolution::Partial(refs) = &mut expected {
                for position in refs {
                    if *position >= at {
                        *position += added.len();
                    }
                }
            }
            if new.resolve_token(token) != expected {
                return Err(MeetPlanError::Binding {
                    index,
                    token: token.to_owned(),
                });
            }
        }
        Ok(())
    };
    check(&before.stored, &after.stored)?;
    if before.trimmed.is_some() || after.trimmed.is_some() {
        check(
            before.trimmed.as_deref().unwrap_or(&before.stored),
            after.trimmed.as_deref().unwrap_or(&after.stored),
        )?;
    }
    Ok(())
}

struct Part<'a> {
    text: &'a str,
    target: Option<usize>,
    resolved: bool,
}

pub(super) struct Bindings<'a> {
    editor: Resolver<'a>,
    stored: Option<Resolver<'a>>,
    ids: &'a [TierId],
}

impl<'a> Bindings<'a> {
    pub(super) fn new(inputs: &'a Inputs, ids: &'a [TierId]) -> Self {
        Self {
            editor: Resolver::new(inputs.trimmed.as_deref().unwrap_or(&inputs.stored)),
            stored: inputs
                .trimmed
                .as_ref()
                .map(|_| Resolver::new(&inputs.stored)),
            ids,
        }
    }

    pub(super) fn names(&self, constraint: &MeetConstraint, tier: usize) -> bool {
        let MeetConstraint::MeetNamed(names) = constraint else {
            return false;
        };
        names.iter().any(|name| {
            self.editor.targets(name).contains(&tier)
                || self
                    .stored
                    .as_ref()
                    .is_some_and(|s| s.targets(name).contains(&tier))
        })
    }

    /// The editor can recognize extra padded aliases. A real hit, even one
    /// part of a compound, must agree with the corresponding editor hit.
    fn parts<'t>(&self, token: &'t str, index: usize) -> Result<Vec<Part<'t>>, MeetPlanError> {
        let mut parts = self.editor.parts(token, index)?;
        if let Some(stored) = &self.stored {
            let raw = stored.parts(token, index)?;
            // A stored token can include the same padding as the name it reads.
            // Keep its exact spelling only when the trimmed lookup agrees on the row.
            if let ([part], [actual]) = (parts.as_mut_slice(), raw.as_slice())
                && let Some(target) = actual.target
                && part.target.is_none()
                && token != token.trim()
                && self.editor.targets(token.trim()) == [target]
            {
                part.target = Some(target);
            }
            if raw.iter().all(|part| part.target.is_none()) {
                for part in &mut parts {
                    part.resolved = false;
                }
            } else {
                if parts.len() != raw.len() {
                    return Err(MeetPlanError::Binding {
                        index,
                        token: token.to_owned(),
                    });
                }
                for (part, actual) in parts.iter_mut().zip(raw) {
                    if actual.target.is_some() && actual.target != part.target {
                        return Err(MeetPlanError::Binding {
                            index,
                            token: token.to_owned(),
                        });
                    }
                    part.resolved = actual.target.is_some();
                }
            }
        }
        Ok(parts)
    }
}

struct Resolver<'a> {
    solver: MeetNameResolver<'a>,
    inputs: &'a [MeetTierInput],
}

impl<'a> Resolver<'a> {
    fn new(inputs: &'a [MeetTierInput]) -> Self {
        Self {
            solver: MeetNameResolver::new(inputs),
            inputs,
        }
    }

    fn targets(&self, text: &str) -> Vec<usize> {
        match self.solver.resolve_token(text) {
            TokenResolution::Tiers(refs) | TokenResolution::Partial(refs) => refs,
            TokenResolution::Ignorable | TokenResolution::Unresolved => Vec::new(),
        }
    }

    /// The solver takes a literal whole name before splitting. A single resolved
    /// tier alone cannot distinguish that case from a repeated or partial compound.
    fn parts<'t>(&self, token: &'t str, index: usize) -> Result<Vec<Part<'t>>, MeetPlanError> {
        let conflict = || MeetPlanError::Binding {
            index,
            token: token.to_owned(),
        };
        let refs = self.targets(token);
        if let [target] = refs.as_slice()
            && self.inputs[*target]
                .names
                .iter()
                .any(|name| name.eq_ignore_ascii_case(token))
        {
            return Ok(vec![Part {
                text: token,
                target: Some(*target),
                resolved: true,
            }]);
        }
        if !token.contains('-') {
            let target = match refs.as_slice() {
                [] => None,
                [target] => Some(*target),
                _ => return Err(conflict()),
            };
            return Ok(vec![Part {
                text: token,
                target,
                resolved: target.is_some(),
            }]);
        }
        let mut parts = Vec::new();
        for text in token.split('-') {
            let target = match self.solver.resolve_token(text) {
                TokenResolution::Tiers(resolved) => match resolved.as_slice() {
                    [one] if refs.contains(one) => Some(*one),
                    _ => return Err(conflict()),
                },
                TokenResolution::Unresolved | TokenResolution::Ignorable => None,
                TokenResolution::Partial(_) => return Err(conflict()),
            };
            parts.push(Part {
                text,
                target,
                resolved: target.is_some(),
            });
        }
        // Never invent an interpretation for a compound that disagrees with the resolver.
        if refs
            .iter()
            .any(|r| !parts.iter().any(|part| part.target == Some(*r)))
        {
            return Err(conflict());
        }
        Ok(parts)
    }
}

/// One entry per surviving original token, even when two end up with the same spelling.
/// Deduplicating before validation could hide a new binding for an unresolved token.
pub(super) struct Expected {
    index: usize,
    token: String,
    targets: Vec<(Option<TierId>, bool)>,
}

impl Expected {
    pub(super) fn validate(all: &[Self], after: &Design) -> Result<(), MeetPlanError> {
        let inputs = Inputs::new(after);
        let bindings = Bindings::new(&inputs, &after.tier_ids);
        for expected in all {
            let parts = bindings.parts(&expected.token, expected.index)?;
            if parts.len() != expected.targets.len()
                || parts
                    .iter()
                    .zip(&expected.targets)
                    .any(|(part, &(target, required))| {
                        part.target.map(|i| bindings.ids[i]) != target
                            || (required && !part.resolved)
                    })
            {
                return Err(MeetPlanError::Binding {
                    index: expected.index,
                    token: expected.token.clone(),
                });
            }
        }
        Ok(())
    }
}

/// A literal token follows its slot. Aliases (and slots with no counterpart) use
/// the first new name. An empty replacement would strand this reference.
fn renamed<'a>(old: &str, new: &'a str, text: &str) -> Option<&'a str> {
    let slot = name_tokens(old)
        .position(|name| name == text)
        .or_else(|| name_tokens(old).position(|name| name.eq_ignore_ascii_case(text)));
    slot.and_then(|i| name_tokens(new).nth(i))
        .or_else(|| name_tokens(new).next())
}

impl Plan<'_> {
    fn rewrite_token(
        &self,
        original: &Bindings<'_>,
        token: &str,
        index: usize,
    ) -> Result<Option<Expected>, MeetPlanError> {
        let mut kept = Vec::new();
        let mut targets = Vec::new();
        for part in original.parts(token, index)? {
            let mut text = part.text;
            if let Some(target) = part.target {
                if self.removed.contains(&target) {
                    continue;
                }
                if let Some((at, old, new)) = self.rename()
                    && target == at
                {
                    text = renamed(old, new, text).ok_or(MeetPlanError::Unnamed {
                        index: target,
                        dependant: index,
                    })?;
                }
            }
            kept.push(text);
            targets.push((part.target.map(|i| original.ids[i]), part.resolved));
        }
        Ok((!kept.is_empty()).then(|| Expected {
            index,
            token: kept.join("-"),
            targets,
        }))
    }

    pub(super) fn rewrite(
        &self,
        original: &Bindings<'_>,
        index: usize,
        constraint: &mut MeetConstraint,
        expected: &mut Vec<Expected>,
    ) -> Result<(), MeetPlanError> {
        let MeetConstraint::MeetNamed(names) = constraint else {
            return Ok(());
        };
        let mut rewritten = Vec::with_capacity(names.len());
        let mut changed = false;
        for token in names.iter() {
            if let Some(entry) = self.rewrite_token(original, token, index)? {
                changed |= entry.token != *token;
                if !rewritten.contains(&entry.token) {
                    rewritten.push(entry.token.clone());
                }
                expected.push(entry);
            } else {
                changed = true;
            }
        }
        if changed {
            *constraint = if rewritten.is_empty() {
                MeetConstraint::MeetExisting
            } else {
                MeetConstraint::MeetNamed(rewritten)
            };
        }
        Ok(())
    }
}
