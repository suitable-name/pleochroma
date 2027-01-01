//! The New Design template gallery: its cards, and how a template becomes a design.
//!
//! The template data itself lives in `pleochroma_cut_core::templates` (nine
//! entries, each a statically verified closed solid); this module
//!
//! - lists them as cards -- [`template_cards`] in the flat order the web app and the
//!   worked-example guide index (card `i` creates template `i`, `0` is "Empty"), and
//!   [`gallery_cards`] grouped for the desktop dialog ("Shapes", then "Round variants
//!   and teaching designs", then the blank card), each card carrying the template's
//!   own index so the grouping never changes what an index means;
//! - decides what a dialog choice builds ([`create_from_template`]): the template on
//!   its default preform, remapped to the chosen gear, in the chosen material, at the
//!   chosen girdle width -- with the pavilion angles adapted by the retarget engine's
//!   Shift (the pavilion moves only as far as safety asks, the crown follows it) when
//!   the material's index differs from the one the template was designed for and a
//!   facet would otherwise lose its margin, and kept as authored when no angle has to
//!   move or the adapted stone would not be valid. An adapted template keeps its meet points:
//!   the retarget engine puts every tier that met a point back on the point of the same
//!   planes and judges that stone (`retarget::keep_meets`), and `adapt_keeping_meets` says
//!   so when it could not.
//!
//! Everything here is pure (no window, no thread), so the decisions are unit tested.

use std::sync::Arc;

use crate::{
    EditorSession,
    loading::eval_number,
    material::GEAR_PRESETS,
    material_lookup::{MaterialProblem, explicit_name},
    retarget::{
        CrownShift, PlanTarget, RetargetPlan,
        check::{CheckInputs, MetricsRequest, RetargetCheck, check_retarget},
        plan::{shift_for_target, shift_part},
        validity::{RetargetValidity, ValidityStatus},
        view::{missing_material, resolved_material_from_selection_for_design},
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Design, Edit, FreshDesignError, FreshDesignSpec, MaterialSelection, PreformSpec, RemapRounding,
    templates::{TEMPLATES, TemplateSpec},
};

const EMPTY_NAME: &str = "Empty";
const EMPTY_SHAPE: &str = "Blank design";
/// What the card of the empty design says.
pub const EMPTY_DESCRIPTION: &str = "No starting tiers: you build them yourself.";

/// One selectable gallery card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateCard {
    /// The card's title and the "Start From" selection text.
    pub name: String,
    /// A short shape/fold line under the name.
    pub shape: String,
    /// One sentence describing the design.
    pub description: String,
}

/// The widest girdle New Design accepts, millimeters.
pub const MAX_NEW_GIRDLE_WIDTH_MM: f64 = 200.0;

/// Reads the typed girdle width: empty is "not set yet"; else a number or a calculation above 0
/// and at most [`MAX_NEW_GIRDLE_WIDTH_MM`].
///
/// # Errors
///
/// The sentence that says why the text cannot be used.
pub fn parse_new_girdle_width(text: &str) -> Result<Option<f64>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let width = eval_number(text, None).map_err(|error| error.message("Girdle Width", text))?;
    if width.is_finite() && width > 0.0 && width <= MAX_NEW_GIRDLE_WIDTH_MM {
        Ok(Some(width))
    } else {
        Err(format!(
            "The girdle width must be a number above 0 and at most {MAX_NEW_GIRDLE_WIDTH_MM} mm."
        ))
    }
}

/// The number of gallery cards: Empty plus every template, without building them.
#[must_use]
pub const fn template_card_count() -> usize {
    TEMPLATES.len() + 1
}

/// Every gallery card, in display order: "Empty" first, then every
/// `pleochroma_cut_core::templates::TEMPLATES` entry in order -- every one of them
/// selectable.
#[must_use]
pub fn template_cards() -> Vec<TemplateCard> {
    let mut cards = vec![TemplateCard {
        name: EMPTY_NAME.to_string(),
        shape: EMPTY_SHAPE.to_string(),
        description: EMPTY_DESCRIPTION.to_string(),
    }];
    for spec in pleochroma_cut_core::templates::TEMPLATES {
        cards.push(TemplateCard {
            name: spec.name.to_string(),
            shape: spec.shape.to_string(),
            description: spec.description.to_string(),
        });
    }
    cards
}

/// Which section of the New Design dialog a card is listed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GalleryGroup {
    /// The "Empty" card on its own: no tiers, every setting typed by hand.
    Blank,
    /// "Shapes": the featured templates (round brilliant, oval, cushion, emerald, princess).
    Shapes,
    /// "Round variants and teaching designs".
    Variants,
}

impl GalleryGroup {
    /// The section heading.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Blank => "Blank",
            Self::Shapes => "Shapes",
            Self::Variants => "Round Variants and Teaching Designs",
        }
    }

    /// The number the Slint card struct carries: `0` blank, `1` shapes, `2` variants.
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::Blank => 0,
            Self::Shapes => 1,
            Self::Variants => 2,
        }
    }
}

/// One card of the dialog's grouped gallery.
#[derive(Debug, Clone, PartialEq)]
pub struct GalleryCard {
    /// The index [`EditorSession::try_from_template`] takes: `0` is "Empty", `n >= 1` is
    /// `TEMPLATES[n - 1]`. Not the card's position in [`gallery_cards`].
    pub template_index: i32,
    /// The section the card is listed in.
    pub group: GalleryGroup,
    /// The card's position inside its section (left to right, top to bottom).
    pub slot: usize,
    /// The card's title.
    pub name: String,
    /// A short shape/fold line under the name.
    pub shape: String,
    /// One sentence describing the design.
    pub description: String,
    /// The refractive index the template's angles were designed for; `None` for "Empty".
    pub design_ri: Option<f64>,
    /// The built-in material that index belongs to; `None` for "Empty".
    pub default_material: Option<String>,
    /// The gears the dialog offers for this template, the template's own gear first.
    /// For "Empty": every preset (a custom tooth count is typed in the form).
    pub allowed_gears: Vec<i32>,
}

impl GalleryCard {
    /// "Designed for Sapphire (n 1.768)" -- the line under a template's name; a blank
    /// design has none.
    #[must_use]
    pub fn designed_for(&self) -> String {
        match (&self.default_material, self.design_ri) {
            (Some(material), Some(ri)) => format!("Designed for {material} (n {ri:.3})"),
            _ => String::new(),
        }
    }
}

/// The template behind a session template index (`1..=N`), or `None` for "Empty" (`0`)
/// and for any index the table has no entry for.
#[must_use]
pub fn template_spec(template_index: i32) -> Option<&'static TemplateSpec> {
    template_index
        .checked_sub(1)
        .and_then(|position| usize::try_from(position).ok())
        .and_then(|position| TEMPLATES.get(position))
}

/// The session template index of `TEMPLATES[position]`.
fn session_index(position: usize) -> i32 {
    i32::try_from(position).map_or(i32::MAX, |p| p.saturating_add(1))
}

/// The dialog's cards in section order.
///
/// The featured shapes come first, then the round variants and teaching designs, then
/// the blank card. Inside a section the order is the order of `TEMPLATES`, so the
/// featured shapes read round brilliant, oval, cushion, emerald, princess.
#[must_use]
pub fn gallery_cards() -> Vec<GalleryCard> {
    let card_of =
        |position: usize, spec: &TemplateSpec, group: GalleryGroup, slot: usize| GalleryCard {
            template_index: session_index(position),
            group,
            slot,
            name: spec.name.to_string(),
            shape: spec.shape.to_string(),
            description: spec.description.to_string(),
            design_ri: Some(spec.design_ri),
            default_material: Some(spec.default_material.to_string()),
            allowed_gears: spec.allowed_gears_among(&GEAR_PRESETS),
        };
    let mut cards = Vec::with_capacity(TEMPLATES.len() + 1);
    for (group, featured) in [
        (GalleryGroup::Shapes, true),
        (GalleryGroup::Variants, false),
    ] {
        let mut slot = 0;
        for (position, spec) in TEMPLATES.iter().enumerate() {
            if spec.featured == featured {
                cards.push(card_of(position, spec, group, slot));
                slot += 1;
            }
        }
    }
    cards.push(GalleryCard {
        template_index: 0,
        group: GalleryGroup::Blank,
        slot: 0,
        name: EMPTY_NAME.to_string(),
        shape: EMPTY_SHAPE.to_string(),
        description: EMPTY_DESCRIPTION.to_string(),
        design_ri: None,
        default_material: None,
        allowed_gears: GEAR_PRESETS.to_vec(),
    });
    cards
}

/// The design a gallery thumbnail shows.
///
/// That is the template at its own gear on its own preform (a stone with a closed solid
/// from the first frame), or for "Empty" -- and for an index with no template -- the bare
/// legacy preform.
///
/// # Errors
///
/// [`FreshDesignError`] when the spec of the template cannot build a design.
pub fn gallery_design(template_index: i32) -> Result<Design, FreshDesignError> {
    let spec = template_spec(template_index).map_or_else(
        || FreshDesignSpec {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: true,
            material: MaterialSelection::none(),
            preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        },
        |template| template.fresh_spec(template.default_material_selection()),
    );
    EditorSession::try_from_template(spec, template_index).map(|session| session.design)
}

/// How far a material's index may sit from a template's design index before its angles move.
///
/// Quartz (1.544) against the 1.54 the teaching designs assumed is close enough to leave
/// alone; sapphire (1.768) against quartz is not.
pub const RI_TOLERANCE: f64 = 0.02;

/// Whether a stone designed for index `design_ri` and cut from a material of index
/// `material_n_d` needs its pavilion angles adapted.
#[must_use]
pub const fn adaptation_needed(design_ri: f64, material_n_d: f64) -> bool {
    (design_ri - material_n_d).abs() > RI_TOLERANCE
}

/// What creating a design did about its facet angles.
#[derive(Debug, Clone, PartialEq)]
pub enum AngleAdaptation {
    /// The material's index matches the one the template was designed for: the
    /// template's angles are untouched.
    NotNeeded,
    /// The material's index differs, but no angle has to move: no pavilion facet has to get
    /// steeper to stay safe in the material (the Shift's rule,
    /// `retarget::plan::shift_part`). The template's angles are untouched.
    SafeAsAuthored {
        /// The index the template was designed for.
        n_from: f64,
        /// The material's index.
        n_to: f64,
    },
    /// The pavilion angles were shifted as far as the material's index asks (the crown follows
    /// the pavilion) and the validity gate passed.
    Adapted {
        /// The index the template was designed for.
        n_from: f64,
        /// The material's index.
        n_to: f64,
        /// The gate's one-line verdict, e.g. "Valid: girdle 2.1 % (was 2.3 %), ...".
        headline: String,
    },
    /// Adapting the angles would not have left a valid stone (or could not be done): the
    /// template's own angles were kept.
    KeptTemplateAngles {
        /// The index the template was designed for.
        n_from: f64,
        /// The material's index.
        n_to: f64,
        /// Why the adapted stone was refused.
        reason: String,
    },
}

impl AngleAdaptation {
    /// The sentence to tell the cutter, or `None` when nothing happened to the angles.
    #[must_use]
    pub fn message(&self) -> Option<String> {
        match self {
            Self::NotNeeded => None,
            Self::SafeAsAuthored { n_from, n_to } => Some(format!(
                "The template's angles are used as authored: it was designed for n {n_from:.3}, \
                 and no pavilion facet has to get steeper to stay safe at n {n_to:.3}. \
                 Retarget's Optimize can look for more brilliance."
            )),
            Self::Adapted {
                n_from,
                n_to,
                headline,
            } => Some(format!(
                "Pavilion angles adapted from n {n_from:.3} to n {n_to:.3}, as far as they \
                 need to stay safe; the crown follows the pavilion. {headline}"
            )),
            Self::KeptTemplateAngles {
                n_from,
                n_to,
                reason,
            } => Some(format!(
                "Kept the template's angles: adapting the pavilion from n {n_from:.3} to \
                 n {n_to:.3} would not leave a valid stone ({reason}). Use Retarget to adapt \
                 the angles later."
            )),
        }
    }

    /// Whether the design starts with adapted angles.
    #[must_use]
    pub const fn adapted(&self) -> bool {
        matches!(self, Self::Adapted { .. })
    }

    /// Whether an adaptation was wanted and refused, so the template's angles were kept
    /// against the Shift's rule: the one outcome a front end reports as a warning.
    #[must_use]
    pub const fn refused(&self) -> bool {
        matches!(self, Self::KeptTemplateAngles { .. })
    }
}

/// The adaptation decision with the geometry left out.
///
/// When the indices differ, `attempt` runs (it builds the adapted stone and asks the
/// validity gate) and its `Ok` headline or `Err` reason decides between
/// [`AngleAdaptation::Adapted`] and [`AngleAdaptation::KeptTemplateAngles`]; when they
/// match, `attempt` is never called.
pub fn settle_adaptation(
    n_from: f64,
    n_to: f64,
    attempt: impl FnOnce() -> Result<String, String>,
) -> AngleAdaptation {
    if !adaptation_needed(n_from, n_to) {
        return AngleAdaptation::NotNeeded;
    }
    match attempt() {
        Ok(headline) => AngleAdaptation::Adapted {
            n_from,
            n_to,
            headline,
        },
        Err(reason) => AngleAdaptation::KeptTemplateAngles {
            n_from,
            n_to,
            reason,
        },
    }
}

/// The line under the dialog's material combo: what the chosen material means for this
/// template. `chosen_label` is the material's name (or "this material"), `chosen_n_d`
/// its refractive index.
#[must_use]
pub fn material_note(spec: &TemplateSpec, chosen_label: &str, chosen_n_d: f64) -> String {
    let designed = format!(
        "Designed for {} (n {:.3}).",
        spec.default_material, spec.design_ri
    );
    if adaptation_needed(spec.design_ri, chosen_n_d) && chosen_n_d > spec.design_ri {
        format!(
            "{designed} {chosen_label} has n {chosen_n_d:.3}, a smaller critical angle: every \
             pavilion facet is safer than it was, so the angles are used as authored."
        )
    } else if adaptation_needed(spec.design_ri, chosen_n_d) {
        format!(
            "{designed} {chosen_label} has n {chosen_n_d:.3}, a larger critical angle: where a \
             pavilion facet would lose its margin, the pavilion angles are adapted when the \
             design is created, only as far as they need to stay safe, and the crown follows \
             -- if the adapted stone stays valid; otherwise the template's angles are kept and \
             you are told."
        )
    } else {
        format!("{designed} {chosen_label} has n {chosen_n_d:.3}: the angles are used as authored.")
    }
}

/// What the New Design dialog asks to be built from a template.
#[derive(Debug, Clone)]
pub struct NewDesignChoice {
    /// The template's session index (`1..=N`; `0`, "Empty", is built from the form).
    pub template_index: i32,
    /// The index gear, one of the template's allowed gears.
    pub gear_teeth: i32,
    /// The material the design is cut from.
    pub material: MaterialSelection,
    /// The girdle width in millimetres (the design's `girdle_diameter_mm`), if given.
    pub girdle_diameter_mm: Option<f64>,
    /// The vault's custom materials, for resolving a custom material's index.
    pub custom_materials: Arc<Vec<GemMaterial>>,
}

/// A design built from a dialog choice.
pub struct CreatedDesign {
    /// The new session: no history, clean, generation 0 -- like any fresh design.
    pub session: EditorSession,
    /// What happened to the facet angles.
    pub adaptation: AngleAdaptation,
}

/// Template adaptation only needs the geometry verdict and the checked edit.
fn template_check(design: &Design, plan: &RetargetPlan) -> RetargetCheck {
    check_retarget(&CheckInputs {
        girdle: None,
        design,
        plan,
        current_gem: None,
        metrics: MetricsRequest::Skip,
    })
}

/// Shifts `design`'s angles from index `n_from` to `target`'s and applies them (with the
/// re-anchored masts) when the validity gate passes. `Ok` is the gate's validity; `Err` is
/// why nothing was applied, and `design` is then unchanged.
fn adapt_angles(
    design: &mut Design,
    n_from: f64,
    target: PlanTarget,
) -> Result<RetargetValidity, String> {
    let plan = shift_for_target(design, n_from, target, CrownShift::default())
        .map_err(|error| error.sentence())?;
    if plan.is_empty() {
        return Err("none of the template's angles move".to_string());
    }
    let check = template_check(design, &plan);
    if check.validity.status != ValidityStatus::Valid {
        return Err(check.validity.headline());
    }
    let edit = check.validated_edit(design)?;
    let applied = design.apply_edit(edit);
    applied.map(|_inverse| ()).map_err(|error| {
        format!(
            "the angles could not be applied: {}",
            crate::edit_error_text::edit_error_text(design, &error)
        )
    })?;
    Ok(check.validity)
}

/// What an adapted design's headline adds when its meet points could not be kept.
pub use crate::retarget::keep_meets::MEETS_NOT_KEPT;

/// [`adapt_angles`], reporting the meets it could not keep.
///
/// Every template is a meet-point design: each tier that is not an anchor reaches a point
/// already on the stone when it is cut (`Design::cut_meets`). Moving the angles moves those
/// points, so the retarget engine puts each such tier back at its distance from the point of
/// the same planes and judges that stone with its validity gate (`retarget::keep_meets`).
/// The tiers change in place, with no history: the result is the starting state.
///
/// The validity gate measures on the adapted stone whether every tier that met a point still
/// meets one (`retarget::keep_meets::meets_kept_in`). When a tier no longer meets its point
/// (the new angles leave a point degenerate, or the re-anchored stone was refused and the
/// adapted stone kept as it was), the verdict carries [`MEETS_NOT_KEPT`] as a warning and the
/// headline ends with that sentence. `Err` is [`adapt_angles`]'s refusal, with `design`
/// unchanged.
fn adapt_keeping_meets(
    design: &mut Design,
    n_from: f64,
    target: PlanTarget,
) -> Result<String, String> {
    let validity = adapt_angles(design, n_from, target)?;
    let headline = validity.headline();
    Ok(
        if validity
            .warnings
            .iter()
            .any(|warning| warning == MEETS_NOT_KEPT)
        {
            format!("{headline} {MEETS_NOT_KEPT}")
        } else {
            headline
        },
    )
}

/// A template without a material uses its actual schedule index for angles
/// only. Leave the selection untouched and never infer optics for this case.
fn target_material_or_own_index(
    design: &Design,
    custom: &[GemMaterial],
) -> Result<PlanTarget, String> {
    let selection = &design.material;
    if explicit_name(selection).is_none() && selection.refractive_index_override.is_none() {
        return PlanTarget::template_index(design.meta.refractive_index)
            .map_err(|error| error.sentence());
    }
    resolved_material_from_selection_for_design(selection, custom, design)
        .map(PlanTarget::from)
        .map_err(|error| match error {
            MaterialProblem::NotInCatalog(name) => missing_material(&name),
            other => other.sentence(),
        })
}

/// Builds the design a New Design dialog choice asks for.
///
/// 1. The template on its default preform, cut from the chosen material, seeded as a
///    starting state (no history, clean) exactly like [`EditorSession::try_from_template`],
///    with the template's name as the design's first header line (its title).
/// 2. Remapped to the chosen gear with the gear-remap panel's own edit
///    (`Edit::RemapIndices`, nearest rounding, then `Edit::SetSchedule`).
/// 3. The girdle width written as the design's `girdle_diameter_mm`.
/// 4. If the material's index differs from the template's
///    ([`TemplateSpec::design_ri`]) by more than [`RI_TOLERANCE`], the facet angles are
///    shifted with the retarget engine's Shift, which moves the pavilion only as far as
///    safety asks. When that is no angle at all (always so for a smaller critical angle)
///    the template is used as authored ([`AngleAdaptation::SafeAsAuthored`]). Otherwise
///    adaptation checks the geometry without tracing optical columns.
///    An invalid result leaves the template's angles unchanged
///    ([`AngleAdaptation::KeptTemplateAngles`]). An adapted design keeps the template's
///    meet points: every tier that met a point when it was cut is put back through the
///    point of the same planes, or the headline says the points could not be kept
///    ([`MEETS_NOT_KEPT`]).
///
/// # Errors
///
/// A message when `template_index` names no template (`0`, "Empty", included), or the
/// template cannot be remapped onto `gear_teeth` ([`TemplateSpec::allows_gear`]).
/// A missing catalog name is refused even with an index override. An unusable
/// index is refused before adapting the angles or returning a session.
pub fn create_from_template(choice: &NewDesignChoice) -> Result<CreatedDesign, String> {
    let spec = template_spec(choice.template_index).ok_or_else(|| {
        format!(
            "There is no template number {} to start from.",
            choice.template_index
        )
    })?;
    if !spec.allows_gear(choice.gear_teeth) {
        return Err(format!(
            "{} cannot be cut on a {}-tooth gear: its facets would not land on whole teeth \
             symmetrically. Pick one of the offered gears.",
            spec.name, choice.gear_teeth
        ));
    }
    let mut session = EditorSession::try_from_template(
        spec.fresh_spec(choice.material.clone()),
        choice.template_index,
    )
    .map_err(|error| format!("Could not start {} from its template: {error}", spec.name))?;
    // The template's name is the design's title line, so the title shows in the editor and
    // survives a save and a reload (a restored design has no template source to name it).
    if session.design.meta.headers.is_empty() {
        session.design.meta.headers = vec![spec.name.to_owned()];
    }
    let target = target_material_or_own_index(&session.design, &choice.custom_materials)?;
    if choice.gear_teeth != spec.gear_teeth {
        let applied = session.design.apply_edit(Edit::Batch(vec![
            Edit::RemapIndices {
                from_gear: spec.gear_teeth,
                to_gear: choice.gear_teeth,
                rounding: RemapRounding::Nearest,
            },
            Edit::SetSchedule {
                gear_teeth: choice.gear_teeth,
                symmetry_order: spec.symmetry_order,
                mirror: spec.mirror,
            },
        ]));
        applied.map(|_inverse| ()).map_err(|error| {
            format!(
                "Could not remap {} to {} teeth: {}",
                spec.name,
                choice.gear_teeth,
                crate::edit_error_text::edit_error_text(&session.design, &error)
            )
        })?;
    }
    session.design.girdle_diameter_mm = choice
        .girdle_diameter_mm
        .filter(|mm| mm.is_finite() && *mm > 0.0);
    let n_to = target.n_d();
    // Nothing to shift is neither an adaptation nor a refusal: the Shift moves the pavilion
    // only as far as safety asks, and a material with a smaller critical angle asks nothing.
    let adaptation = if adaptation_needed(spec.design_ri, n_to)
        && shift_part(&session.design, spec.design_ri, n_to, CrownShift::default()) <= 0.0
    {
        AngleAdaptation::SafeAsAuthored {
            n_from: spec.design_ri,
            n_to,
        }
    } else {
        settle_adaptation(spec.design_ri, n_to, || {
            adapt_keeping_meets(&mut session.design, spec.design_ri, target)
        })
    };
    Ok(CreatedDesign {
        session,
        adaptation,
    })
}

#[cfg(test)]
mod tests;
