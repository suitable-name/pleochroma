//! The checked read of the stored inputs a cached picture or curve set is named by.
//!
//! An absent row is a value (`Ok`: no frosting, no zones, no axis, no effects). A row that
//! cannot be read is an error naming the input, never that value: a failed read would otherwise
//! compare equal to an input that was genuinely empty when the render started.

use crate::bridge::preview_render::{AxisKey, EffectsKey, frosting_hash};
use crate::gui::batch::stored_materials::stored_stamp;
use pleochroma::optics::raytracer::surface::FacetingMachine;
use pleochroma_vault::{db::sqlite::Database, model::preview::PreviewMaterialState};
use std::fmt;

/// Why a rendered result is not stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefusedInputs {
    /// A stored input could not be read, or the write failed. The sentence says which.
    Storage(String),
    /// A stored input differs from what the result was rendered with.
    Changed(String),
}

impl fmt::Display for RefusedInputs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(sentence) | Self::Changed(sentence) => f.write_str(sentence),
        }
    }
}

impl From<anyhow::Error> for RefusedInputs {
    fn from(error: anyhow::Error) -> Self {
        Self::Storage(format!("{error:#}"))
    }
}

/// The stored inputs that tilt curves depend on, beside the persisted material state.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CurveInputs {
    /// [`frosting_hash`] of the design's frosting, or zero for polished facets.
    pub frosting: u64,
    /// The design's own crystal axis.
    pub axis: Option<AxisKey>,
    /// The optics stamp of the stored material.
    pub optics: Option<String>,
}

/// What a picture depends on: the curves' inputs and the effects drawn on the stone.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RenderInputs {
    /// The inputs the curves depend on too.
    pub curves: CurveInputs,
    /// The design's surface finish, abraded edge, inclusions and play-of-color.
    pub effects: EffectsKey,
}

impl CurveInputs {
    /// Reads the design's inputs and the named material's current optics stamp.
    ///
    /// # Errors
    ///
    /// Returns a sentence identifying the failed input.
    pub fn read(db: &Database, entry_id: i64, material_name: Option<&str>) -> Result<Self, String> {
        Self::of_design(db, entry_id, stored_stamp(db, material_name)?)
    }

    /// Reads the design inputs with the optics stamp captured by the caller.
    ///
    /// # Errors
    ///
    /// Returns a sentence identifying the failed input.
    pub fn of_design(db: &Database, entry_id: i64, optics: Option<String>) -> Result<Self, String> {
        let axis = db
            .preview_axis(entry_id)
            .map_err(|e| format!("the crystal axis could not be read: {e:#}"))?
            .map(AxisKey::from_preview);
        Ok(Self {
            frosting: stored_frosting_hash(db, entry_id)?,
            axis,
            optics,
        })
    }

    /// The input digest compared before curves are stored.
    #[must_use]
    pub fn digest(&self) -> u64 {
        hashed(&format!(
            "curves|{}|{:?}|{:?}",
            self.frosting, self.axis, self.optics
        ))
    }
}

impl RenderInputs {
    /// Reads the design's inputs and the named material's current optics stamp.
    ///
    /// # Errors
    ///
    /// Returns a sentence identifying the failed input.
    pub fn read(
        db: &Database,
        entry_id: i64,
        material_name: Option<&str>,
        machine: &FacetingMachine,
    ) -> Result<Self, String> {
        let curves = CurveInputs::read(db, entry_id, material_name)?;
        Ok(Self {
            curves,
            effects: stored_effects_key(db, entry_id, machine)?,
        })
    }

    /// Reads the design inputs with the optics stamp captured by the caller.
    ///
    /// # Errors
    ///
    /// Returns a sentence identifying the failed input.
    pub fn of_design(
        db: &Database,
        entry_id: i64,
        optics: Option<String>,
        machine: &FacetingMachine,
    ) -> Result<Self, String> {
        let curves = CurveInputs::of_design(db, entry_id, optics)?;
        Ok(Self {
            curves,
            effects: stored_effects_key(db, entry_id, machine)?,
        })
    }

    /// The input digest compared before a picture is stored.
    #[must_use]
    pub fn digest(&self) -> u64 {
        hashed(&format!(
            "picture|{}|{:?}",
            self.curves.digest(),
            self.effects
        ))
    }
}

/// The hash of `text`, the form both digests take.
fn hashed(text: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// The persisted preview material, size and provenance of `entry_id` (the default for a design
/// without a row).
///
/// # Errors
///
/// A sentence when the row cannot be read.
pub fn stored_material(db: &Database, entry_id: i64) -> Result<PreviewMaterialState, String> {
    db.get_preview_material_state(entry_id)
        .map_err(|e| format!("the preview material could not be read: {e:#}"))
}

/// The [`frosting_hash`] of `entry_id`'s stored frosting; `0` for a polished design.
///
/// # Errors
///
/// A sentence when the frosting cannot be read.
pub fn stored_frosting_hash(db: &Database, entry_id: i64) -> Result<u64, String> {
    db.diagram_frosting(entry_id)
        .map(|rows| frosting_hash(&rows))
        .map_err(|e| format!("the frosting could not be read: {e:#}"))
}

/// The title of `entry_id` and the sentence about its frosting, when that cannot be read.
///
/// A record holds the frosting, so a frosting that cannot be read fails the whole record and is
/// the reason every batch gives for it. The title is empty when it cannot be read either.
pub fn unread_frosting(db: &Database, entry_id: i64) -> Option<(String, String)> {
    let sentence = stored_frosting_hash(db, entry_id).err()?;
    let title = db
        .entry_titles_for(&[entry_id])
        .ok()
        .and_then(|mut titles| titles.remove(&entry_id));
    Some((title.unwrap_or_default(), sentence))
}

/// The [`EffectsKey`] of the effects that `entry_id` states in the library.
///
/// The effects are the surface finish, abraded edge, inclusions and play-of-color
/// ([`EffectsKey::of_stored`] and [`EffectsKey::with_stored_inclusions`], with the faceting
/// machine the picture is drawn for); [`EffectsKey::NONE`] for a design that states none.
fn stored_effects_key(
    db: &Database,
    entry_id: i64,
    machine: &FacetingMachine,
) -> Result<EffectsKey, String> {
    let finish = db
        .diagram_surface_finish(entry_id)
        .map_err(|e| format!("the surface finish could not be read: {e:#}"))?;
    let inclusions = db.diagram_inclusion_effects(entry_id).map_err(|e| {
        format!("the inclusion effects could not be read: {e:#}")
    })?;
    let surfaces = EffectsKey::of_stored(&finish, machine);
    Ok(surfaces.with_stored_inclusions(inclusions.as_deref()))
}

/// A digest of the design's stored frosting, crystal axis and render effects and the optics
/// stamp from the batch's snapshot, for a picture.
///
/// Which of these inputs move the entry's revision stamp is stated at `same_inputs`.
///
/// # Errors
///
/// A sentence naming the input that could not be read.
pub fn render_inputs_digest_with(
    db: &Database,
    entry_id: i64,
    optics: Option<&str>,
    machine: &FacetingMachine,
) -> Result<u64, String> {
    Ok(RenderInputs::of_design(db, entry_id, optics.map(str::to_owned), machine)?.digest())
}

/// The digest of the curves' inputs with the optics stamp from the batch's snapshot.
///
/// # Errors
///
/// A sentence naming the input that could not be read.
pub fn curve_inputs_digest_with(
    db: &Database,
    entry_id: i64,
    optics: Option<&str>,
) -> Result<u64, String> {
    Ok(CurveInputs::of_design(db, entry_id, optics.map(str::to_owned))?.digest())
}

/// `Changed` when a result was made from inputs of another digest; `what` names the inputs.
///
/// A frosting stored through the vault moves the entry's revision stamp; the design's own
/// crystal axis, its effects and an edit of its material do not. The digest covers all of them,
/// so a result is refused whichever of them changed.
fn same_inputs(
    entry_id: i64,
    now: u64,
    made_from: Option<u64>,
    what: &str,
) -> Result<(), RefusedInputs> {
    match made_from {
        Some(made_from) if made_from != now => Err(RefusedInputs::Changed(format!(
            "The result for entry {entry_id} was not stored: its {what} changed after the batch \
             read them"
        ))),
        _ => Ok(()),
    }
}

/// Reads the inputs once, compares them with what a result was rendered with and returns them
/// for the fingerprint, so the comparison and the fingerprint see the same values.
///
/// `rendered` is the input digest taken when the design was resolved. `None` skips comparison.
    ///
    /// # Errors
    ///
    /// Returns [`RefusedInputs::Storage`] when a read fails or [`RefusedInputs::Changed`] when an
    /// input differs.
pub fn checked_inputs(
    db: &Database,
    entry_id: i64,
    material_name: Option<&str>,
    rendered: Option<u64>,
    machine: &FacetingMachine,
) -> Result<RenderInputs, RefusedInputs> {
    let inputs = RenderInputs::read(db, entry_id, material_name, machine)
        .map_err(RefusedInputs::Storage)?;
    same_inputs(
        entry_id,
        inputs.digest(),
        rendered,
        "frosting, crystal axis, effects or material",
    )?;
    Ok(inputs)
}

/// [`checked_inputs`] for tilt curves, whose inputs leave the effects out.
///
/// `swept` is the digest taken when the design was resolved. `None` skips the comparison.
///
/// # Errors
///
/// Returns [`RefusedInputs::Storage`] when a read fails or [`RefusedInputs::Changed`] when an
/// input differs.
pub fn checked_curve_inputs(
    db: &Database,
    entry_id: i64,
    material_name: Option<&str>,
    swept: Option<u64>,
) -> Result<CurveInputs, RefusedInputs> {
    let inputs = CurveInputs::read(db, entry_id, material_name).map_err(RefusedInputs::Storage)?;
    same_inputs(
        entry_id,
        inputs.digest(),
        swept,
        "frosting, crystal axis or material",
    )?;
    Ok(inputs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::batch::test_records::{design_file_text, store_design_file};
    use pleochroma_cut_core::material::MaterialSelection;
    use pleochroma_vault::model::{frosting::StoredTierFrosting, preview::PreviewAxis};

    #[test]
    fn a_frosting_write_moves_the_stamp_and_an_axis_write_does_not() {
        let db = Database::new(Some(":memory:")).expect("in-memory database opens");
        let text = design_file_text(MaterialSelection::none(), None, None);
        let id = store_design_file(&db, "stamp.psdd", text.into_bytes());
        let read = || {
            (
                db.entry_updated_at(id).expect("the stamp reads"),
                CurveInputs::read(&db, id, None)
                    .expect("the digest reads")
                    .digest(),
            )
        };
        let (stamp, digest) = read();

        db.set_preview_axis(
            id,
            Some(PreviewAxis {
                tilt_deg: 30.0,
                azimuth_deg: 120.0,
                second_deg: None,
            }),
        )
        .expect("the axis stores");
        let (axis_stamp, axis_digest) = read();
        assert_eq!(axis_stamp, stamp);
        assert_ne!(axis_digest, digest);

        db.set_diagram_frosting(id, &[StoredTierFrosting::whole(1)])
            .expect("the frosting stores");
        let (frosted_stamp, frosted_digest) = read();
        assert_ne!(frosted_stamp, axis_stamp);
        assert_ne!(frosted_digest, axis_digest);
    }

    #[test]
    fn the_key_of_stored_effects_follows_the_machine_given() {
        use super::super::test_faults::{Library, SideInput};
        let library = Library::with_prior_results();
        let turned = FacetingMachine {
            arm_offset_deg: 12.0,
            ..FacetingMachine::DEFAULT
        };
        let read = || {
            let db = library.db.lock().expect("the database lock is not poisoned");
            let of = |machine: &FacetingMachine| {
                (
                    RenderInputs::read(&db, library.entry_id, None, machine)
                        .expect("the inputs read"),
                    render_inputs_digest_with(&db, library.entry_id, None, machine)
                        .expect("the digest reads"),
                )
            };
            (of(&FacetingMachine::DEFAULT), of(&turned))
        };
        let (plain, other) = read();
        assert_eq!(plain, other, "a design without a finish");
        assert_eq!(plain.0.digest(), other.0.digest());

        library.change(SideInput::TierFinish);
        let (plain, other) = read();
        assert_ne!(plain.0.effects, other.0.effects);
        assert_eq!(plain.0.curves, other.0.curves);
        assert_ne!(plain.0.digest(), other.0.digest());
        assert_ne!(plain.1, other.1);
    }

    #[test]
    fn curves_and_pictures_have_digests_of_their_own() {
        let c = CurveInputs::default();
        let p = RenderInputs::default();
        assert_ne!(c.digest(), p.digest());

        let changed = [
            CurveInputs {
                frosting: 1,
                ..c.clone()
            },
            CurveInputs {
                axis: Some(AxisKey::from_preview(PreviewAxis {
                    tilt_deg: 30.0,
                    azimuth_deg: 120.0,
                    second_deg: None,
                })),
                ..c.clone()
            },
            CurveInputs {
                optics: Some("a".into()),
                ..c
            },
        ];
        let mut curve_digests = vec![c.digest()];
        curve_digests.extend(changed.iter().map(CurveInputs::digest));
        let mut picture_digests = vec![p.digest()];
        picture_digests.extend(changed.iter().map(|curves| {
            RenderInputs {
                curves: curves.clone(),
                ..p.clone()
            }
            .digest()
        }));
        picture_digests.push(
            RenderInputs {
                effects: EffectsKey::NONE.with_stored_inclusions(Some("silk")),
                ..p.clone()
            }
            .digest(),
        );
        for (digests, count) in [(curve_digests, 4), (picture_digests, 5)] {
            let distinct: std::collections::BTreeSet<u64> = digests.into_iter().collect();
            assert_eq!(distinct.len(), count);
        }

        assert_eq!(same_inputs(7, 1, None, "x"), Ok(()));
        assert_eq!(same_inputs(7, 1, Some(1), "x"), Ok(()));
        assert_eq!(
            same_inputs(7, 1, Some(2), "frosting, crystal axis or material"),
            Err(RefusedInputs::Changed(
                "The result for entry 7 was not stored: its frosting, crystal axis or material \
                 changed after the batch read them"
                    .into()
            ))
        );
    }
}
