//! What a filmed route has to know before it types into a form, and how it judges what the form
//! left.
//!
//! What a form shows is known without a lookup: the Tier form is seeded from `tier_form_fields`,
//! and a new tier starts blank. A field scrolled out of a form is not in the element tree, so
//! reading the screen would not do. What a route left is judged from the design itself.

use pleochroma_cut_core::{ConstraintTier, Design};
use pleochroma_editor::{
    guide::{TierEntry, same_index_set},
    loading::{ConcaveTierFormFields, eval_number, parse_angle_only, parse_index_list},
    tier_save::is_relation_text,
    view_model::{
        live_margin::relation_angle_deg,
        row_format::{TierForm, tier_form_fields},
    },
};

/// The spoken label of the D/W field.
pub const DIAMETER_FIELD: &str = "D/W, Tool Diameter over Girdle Width";

/// Whether a field that reads `shown` needs no typing to read `wanted`.
///
/// The trimmed texts are the same, or both are plain numbers of the same value and sign: "0.0"
/// and "0" are, "0.0" and "-0" are not (that is a culet).
#[must_use]
pub fn reads_already(shown: &str, wanted: &str) -> bool {
    let (shown, wanted) = (shown.trim(), wanted.trim());
    shown == wanted
        || matches!(
            (shown.parse::<f64>(), wanted.parse::<f64>()),
            (Ok(left), Ok(right)) if left.to_bits() == right.to_bits()
        )
}

/// The place of the entry `name` in `options`: trimmed, ASCII case ignored.
///
/// `None` when it is not offered.
#[must_use]
pub fn list_place<'a>(options: impl IntoIterator<Item = &'a str>, name: &str) -> Option<i32> {
    let wanted = name.trim();
    options
        .into_iter()
        .position(|option| option.trim().eq_ignore_ascii_case(wanted))
        .and_then(|at| i32::try_from(at).ok())
}

/// The Tier form as "+ Add Tier" opens it.
///
/// The angle reads "0.0", the vertex is unspecified and the rest is blank.
#[must_use]
pub fn blank_tier_form() -> TierForm {
    TierForm {
        index: -1,
        angle: "0.0".to_owned(),
        constraint_kind: 0,
        constraint_text: String::new(),
        name: String::new(),
        indices: String::new(),
    }
}

/// The new tier's form after the Girdle Facet Preset.
///
/// The angle is "90" and the tier is cut to the scale value "1".
#[must_use]
pub fn girdle_preset_form() -> TierForm {
    TierForm {
        angle: "90".to_owned(),
        constraint_kind: 2,
        constraint_text: "1".to_owned(),
        ..blank_tier_form()
    }
}

/// The names of a Meets text, without case and surrounding spaces.
fn meet_names(text: &str) -> Vec<String> {
    text.split(',')
        .map(|name| name.trim().to_ascii_lowercase())
        .collect()
}

/// Whether two Meets texts name the same facets in the same order.
fn same_names(shown: &str, wanted: &str) -> bool {
    meet_names(shown) == meet_names(wanted)
}

/// Whether the form's Meets segment and text already say `kind` and `text`.
fn meets_reads_already(shown: &TierForm, kind: i32, text: &str) -> bool {
    if kind != shown.constraint_kind {
        return false;
    }
    match kind {
        0 | 6 => true,
        1 => same_names(&shown.constraint_text, text),
        _ => reads_already(&shown.constraint_text, text),
    }
}

/// `entry` without the fields that `shown` reads already.
#[must_use]
pub fn entry_left(entry: &TierEntry, shown: &TierForm) -> TierEntry {
    TierEntry {
        edit: entry.edit.clone(),
        angle: entry
            .angle
            .clone()
            .filter(|angle| !reads_already(&shown.angle, angle)),
        name: entry
            .name
            .clone()
            .filter(|name| name.trim() != shown.name.trim()),
        indices: entry
            .indices
            .clone()
            .filter(|indices| indices.trim() != shown.indices.trim()),
        meets: entry
            .meets
            .clone()
            .filter(|(kind, text)| !meets_reads_already(shown, *kind, text)),
    }
}

/// What the route used last in the Tier form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastTouch {
    /// Nothing was typed or clicked.
    Nothing,
    /// A text field was typed into.
    Field,
    /// A Meets segment was clicked, which applies itself.
    Choice,
}

/// What typing `left` ends with.
///
/// The form is filled in the order Angle, Meets, Name, Indices, and a Meets kind without a text
/// is a click, not a field.
#[must_use]
pub const fn last_touch(left: &TierEntry) -> LastTouch {
    if left.name.is_some() || left.indices.is_some() {
        return LastTouch::Field;
    }
    match &left.meets {
        Some((kind, text)) if matches!(*kind, 0 | 6) || text.is_empty() => LastTouch::Choice,
        Some(_) => LastTouch::Field,
        None if left.angle.is_some() => LastTouch::Field,
        None => LastTouch::Nothing,
    }
}

/// One thing a filmed route does to the blank concave form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConcaveStep {
    /// Types `text` into the field with the spoken label `label`.
    Field {
        /// The spoken label of the field.
        label: &'static str,
        /// What is typed.
        text: String,
    },
    /// Picks the tool with this code.
    Tool(String),
    /// Picks the Back and Forth stroke.
    Reciprocating,
}

/// A step for a field that has a text.
fn typed(label: &'static str, text: &str) -> Option<ConcaveStep> {
    (!text.is_empty()).then(|| ConcaveStep::Field {
        label,
        text: text.to_owned(),
    })
}

/// A step for a field where a blank means 0.
fn unless_zero(label: &'static str, text: &str) -> Option<ConcaveStep> {
    if text.trim().parse::<f64>().is_ok_and(|value| value == 0.0) {
        return None;
    }
    typed(label, text)
}

/// The steps that turn the blank concave form into `fields`, in the order the lessons name them.
///
/// The blank form already has the One Way stroke.
#[must_use]
pub fn concave_steps(fields: &ConcaveTierFormFields) -> Vec<ConcaveStep> {
    [
        typed("Facet Name", &fields.name),
        typed("Angle in Degrees", &fields.angle_deg),
        typed("Index Positions", &fields.indices),
        typed("Note, Cutting Instructions", &fields.instructions),
        Some(ConcaveStep::Tool(fields.tool.clone())),
        typed(
            "Tool Angle, Included Angle in Degrees",
            &fields.tool_angle_deg,
        ),
        typed(DIAMETER_FIELD, &fields.diameter_ratio),
        unless_zero("Turn, Tool Azimuth in Degrees", &fields.tool_azimuth_deg),
        unless_zero("Position X, Tool Displacement", &fields.x),
        unless_zero("Position Y, Tool Displacement", &fields.y),
        unless_zero("Position Z, Tool Displacement", &fields.z),
        fields.reciprocating.then_some(ConcaveStep::Reciprocating),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// An angle a step typed: its text, and the degrees it stands for in the design.
#[derive(Clone, Copy, Debug)]
pub struct TypedAngle<'a> {
    /// The text the step typed.
    pub text: &'a str,
    /// The degrees it stands for, or `None` when the Tier form could not read it.
    pub degrees: Option<f64>,
}

impl<'a> TypedAngle<'a> {
    /// Reads `text` as the Tier form does: a number, arithmetic (`34.5+0.3`) or a relation
    /// (`=Step1+2`). `degrees` is `None` when the form could not read it either.
    #[must_use]
    pub fn read(design: &Design, text: &'a str) -> Self {
        let degrees = if is_relation_text(text) {
            relation_angle_deg(design, text)
        } else {
            parse_angle_only(text).ok()
        };
        Self { text, degrees }
    }
}

/// The typed name, when it is not blank and the row shows another.
fn name_mismatch(entry: &TierEntry, shown: &TierForm) -> Option<String> {
    let text = entry.name.as_deref()?;
    let differs = !text.trim().is_empty() && text.trim() != shown.name.trim();
    differs.then(|| format!("name typed {text:?}, row shows {:?}", shown.name))
}

/// The typed angle, compared by its size and by whether it is a relation.
fn angle_mismatch(
    entry: &TierEntry,
    design: &Design,
    tier: &ConstraintTier,
    shown: &TierForm,
) -> Option<String> {
    let text = entry.angle.as_deref()?;
    let Some(degrees) = TypedAngle::read(design, text).degrees else {
        return Some(format!(
            "angle typed {text:?} is no angle the Tier form reads"
        ));
    };
    let same = (degrees.abs() - tier.angle_deg.abs()).abs() <= 1e-6
        && is_relation_text(text) == shown.angle.starts_with('=');
    (!same).then(|| format!("angle typed {text:?}, row shows {:?}", shown.angle))
}

/// The typed index list, when it is not blank and names another set of positions.
fn indices_mismatch(
    entry: &TierEntry,
    design: &Design,
    tier: &ConstraintTier,
    shown: &TierForm,
) -> Option<String> {
    let text = entry
        .indices
        .as_deref()
        .filter(|text| !text.trim().is_empty())?;
    let gear = design.meta.gear_teeth_abs();
    match parse_index_list(text, gear) {
        Err(why) => Some(format!("indices typed {text:?} cannot be read: {why}")),
        Ok(wanted) => (!same_index_set(&tier.indices, &wanted, f64::from(gear)))
            .then(|| format!("indices typed {text:?}, row shows {:?}", shown.indices)),
    }
}

/// The typed Meets kind, when the row shows another.
fn meets_kind_mismatch(entry: &TierEntry, shown: &TierForm) -> Option<String> {
    let (kind, _) = entry.meets.as_ref()?;
    (*kind != shown.constraint_kind).then(|| {
        format!(
            "Meets kind typed {kind}, row shows {}",
            shown.constraint_kind
        )
    })
}

/// Whether two Meets values are the same text or the same number. A share (`7%`) is no number
/// and equals only itself.
fn same_meets_value(shown: &str, wanted: &str) -> bool {
    shown.trim() == wanted.trim()
        || matches!(
            (eval_number(shown, None), eval_number(wanted, None)),
            (Ok(left), Ok(right)) if (left - right).abs() <= 1e-6
        )
}

/// The typed Meets text, for the kinds that have one.
fn meets_text_mismatch(entry: &TierEntry, shown: &TierForm) -> Option<String> {
    let (kind, text) = entry.meets.as_ref()?;
    let same = match *kind {
        0 | 6 => true,
        1 => same_names(&shown.constraint_text, text),
        _ => same_meets_value(&shown.constraint_text, text),
    };
    (!same).then(|| {
        format!(
            "Meets value typed {text:?}, row shows {:?}",
            shown.constraint_text
        )
    })
}

/// What the learner typed that flat tier `row` of the committed design does not hold; `None` only
/// when every supplied field was compared and reads back.
#[must_use]
pub fn supplied_tier_mismatch(entry: &TierEntry, design: &Design, row: usize) -> Option<String> {
    let (Some(shown), Some(tier)) = (tier_form_fields(design, row), design.tiers.get(row)) else {
        return Some(format!("row {} is no flat tier of the design", row + 1));
    };
    name_mismatch(entry, &shown)
        .or_else(|| angle_mismatch(entry, design, tier, &shown))
        .or_else(|| indices_mismatch(entry, design, tier, &shown))
        .or_else(|| meets_kind_mismatch(entry, &shown))
        .or_else(|| meets_text_mismatch(entry, &shown))
}

/// A text field that changed although the step does not type it.
fn field_changed(field: &str, supplied: bool, before: &str, after: &str) -> Option<String> {
    (!supplied && before != after).then(|| {
        format!("the {field} changed from {before:?} to {after:?}, but the step does not type it")
    })
}

/// The Meets, when it changed although the step does not set it.
fn meets_changed(entry: &TierEntry, before: &TierForm, after: &TierForm) -> Option<String> {
    let kept = before.constraint_kind == after.constraint_kind
        && before.constraint_text == after.constraint_text;
    (entry.meets.is_none() && !kept).then(|| {
        format!(
            "the Meets changed from {} {:?} to {} {:?}, but the step does not type it",
            before.constraint_kind,
            before.constraint_text,
            after.constraint_kind,
            after.constraint_text
        )
    })
}

/// A field that `entry` leaves out and that differs between the row before and after the edit.
#[must_use]
pub fn omitted_field_changed(
    entry: &TierEntry,
    before: &TierForm,
    after: &TierForm,
) -> Option<String> {
    field_changed("name", entry.name.is_some(), &before.name, &after.name)
        .or_else(|| field_changed("angle", entry.angle.is_some(), &before.angle, &after.angle))
        .or_else(|| {
            field_changed(
                "indices",
                entry.indices.is_some(),
                &before.indices,
                &after.indices,
            )
        })
        .or_else(|| meets_changed(entry, before, after))
}

/// The height of every row of the tier table, a block heading included, in pixels.
pub const TABLE_ROW_HEIGHT: f32 = 52.0;

/// The wheel distance that brings table row `wanted` to the middle of the rows `on_view`.
///
/// The sign is Slint's (negative scrolls down). `None` when no row is on view. All numbers are
/// places in the table, block headings included.
#[must_use]
pub fn wheel_to_row(on_view: &[i32], wanted: i32) -> Option<f32> {
    let first = on_view.iter().min()?;
    let last = on_view.iter().max()?;
    // Twice the way from the wanted row to the middle, so that it stays a whole number.
    let half_rows = i16::try_from(first + last - 2 * wanted).ok()?;
    Some(f32::from(half_rows) * (TABLE_ROW_HEIGHT / 2.0))
}

/// What a filmed click does when the glide to its control has ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aim {
    /// The control is where it was aimed at.
    Press,
    /// The control moved; glide to this point.
    Follow((f32, f32)),
    /// The control is gone.
    Lost,
    /// The control still moves after the last glide.
    Restless,
}

/// What to do after glide number `glides` (from 1) to `aimed` when the control is at `now`: press
/// when it moved by at most 2 px, else follow it, up to three glides in all.
#[must_use]
pub fn aim_step(aimed: (f32, f32), now: Option<(f32, f32)>, glides: u8) -> Aim {
    let Some(now) = now else {
        return Aim::Lost;
    };
    if (now.0 - aimed.0).hypot(now.1 - aimed.1) <= 2.0 {
        Aim::Press
    } else if glides < 3 {
        Aim::Follow(now)
    } else {
        Aim::Restless
    }
}

/// The top edge of the entry `name`, when it stands once in `list`.
fn only_top(list: &[(String, f32)], name: &str) -> Option<f32> {
    let mut tops = list.iter().filter(|(other, _)| other == name);
    match (tops.next(), tops.next()) {
        (Some((_, top)), None) => Some(*top),
        _ => None,
    }
}

/// Whether a wheel turn moved a form, judged from two looks at it.
///
/// An entry is an element's role and label with its top edge. Only names that stand once in each
/// look are compared: `true` when one of them moved by more than 0.5 px, or when no name is in
/// both (then nothing can be said).
#[must_use]
pub fn form_moved(before: &[(String, f32)], after: &[(String, f32)]) -> bool {
    let mut shared = before
        .iter()
        .filter_map(|(name, _)| Some((only_top(before, name)?, only_top(after, name)?)))
        .peekable();
    shared.peek().is_none() || shared.any(|(was, now)| (now - was).abs() > 0.5)
}

/// Why the design does not hold the number typed into the field `label`; `None` when it does.
#[must_use]
pub fn setting_mismatch(label: &str, typed: &str, held: Option<f64>) -> Option<String> {
    if let (Ok(wanted), Some(found)) = (eval_number(typed, None), held)
        && (wanted - found).abs() <= 1e-9
    {
        return None;
    }
    let held = held.map_or_else(|| "nothing".to_owned(), |value| value.to_string());
    Some(format!("{label}: typed {typed:?}, the design holds {held}"))
}

#[cfg(test)]
mod tests;
