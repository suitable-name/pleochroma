//! The filter half of the in-memory search: [`Filter`] resolves the query, the shape and gear
//! text and the range filter once per call, and decides per record whether it passes.
//!
//! The cheap attribute, range, flag and id tests run before the free-text test, and the text
//! test allocates nothing per record beyond one reused scratch buffer.

use super::{SearchOptions, SearchRecord, fold_into, is_local_url};
use crate::model::filter::RangeFilter;
use std::collections::HashSet;

/// Maps a shape or gear choice as a front end holds it to the filter the searches take.
///
/// The text is trimmed first. The empty or blank text and the literal `"All"` mean "no filter"
/// in a front end and give `None`; any other text restricts and gives `Some(trimmed text)`. The one definition of this convention: the
/// in-memory search resolves its shape and gear text with it (in `Filter::new`), and the SQL
/// search of the vault's `db` module re-exports it for the callers that hold a front end's text.
/// Inside the vault `None` is the only way to say "no filter", so a shape that is itself named
/// "All" is reachable only through a caller that does not use this function.
#[must_use]
pub fn filter_text(text: &str) -> Option<&str> {
    let text = text.trim();
    (!text.is_empty() && text != "All").then_some(text)
}

/// The gear filter, resolved once.
#[derive(Debug, Clone, Copy)]
enum GearFilter {
    Any,
    Exactly(i64),
    /// Text that is not a number: no design has such a gear.
    Nothing,
}

/// The free-text needle in the two forms the columns compare in.
struct Needle {
    folded: String,
    ascii_lower: String,
}

/// Everything [`super::search`] filters on, resolved once per call.
pub(super) struct Filter<'a> {
    needle: Option<Needle>,
    shape: Option<&'a str>,
    gear: GearFilter,
    range: &'a RangeFilter,
    local_only: bool,
    tag: Option<&'a str>,
    ids: Option<HashSet<i64>>,
}

impl<'a> Filter<'a> {
    pub(super) fn new(
        query: &str,
        shape_filter: &'a str,
        gear_filter: &str,
        range: &'a RangeFilter,
        options: SearchOptions<'a>,
    ) -> Self {
        let query = query.trim();
        let needle = (!query.is_empty()).then(|| {
            let mut folded = String::new();
            fold_into(query, &mut folded);
            Needle {
                folded,
                ascii_lower: query.to_ascii_lowercase(),
            }
        });
        let gear = filter_text(gear_filter).map_or(GearFilter::Any, |text| {
            parse_integer(text).map_or(GearFilter::Nothing, GearFilter::Exactly)
        });
        Self {
            needle,
            shape: filter_text(shape_filter),
            gear,
            range,
            local_only: options.local_only,
            tag: options.tag_filter.map(str::trim),
            ids: options
                .id_filter
                .filter(|ids| !ids.is_empty())
                .map(|ids| ids.iter().copied().collect()),
        }
    }

    /// Whether `record` passes every filter except the performance ones.
    ///
    /// `scratch` is the buffer the folded text is built in; the caller keeps one for the whole
    /// walk so a record costs no allocation.
    pub(super) fn accepts(&self, record: &SearchRecord, scratch: &mut String) -> bool {
        (self.range.include_ignored || !record.ignored)
            && (!self.local_only || is_local_url(&record.url))
            && self.ids.as_ref().is_none_or(|ids| ids.contains(&record.id))
            && self.accepts_attributes(record)
            && self.accepts_ranges(record)
            && self.tag.is_none_or(|tag| {
                record
                    .tags
                    .iter()
                    .any(|t| t.trim().eq_ignore_ascii_case(tag))
            })
            && self.accepts_text(record, scratch)
    }

    fn accepts_text(&self, record: &SearchRecord, scratch: &mut String) -> bool {
        let Some(needle) = &self.needle else {
            return true;
        };
        let mut folded_hit = |text: &str| {
            fold_into(text, scratch);
            scratch.contains(&needle.folded)
        };
        if folded_hit(&record.title)
            || record.designer_info.as_deref().is_some_and(&mut folded_hit)
            || record.designer.as_deref().is_some_and(&mut folded_hit)
        {
            return true;
        }
        let ascii_hit = |text: &str| contains_ascii_case_insensitive(text, &needle.ascii_lower);
        record.design_id.as_deref().is_some_and(ascii_hit)
            || record.notes.iter().any(|n| ascii_hit(n))
    }

    fn accepts_attributes(&self, record: &SearchRecord) -> bool {
        if let Some(shape) = self.shape
            && record.shape.as_deref() != Some(shape)
        {
            return false;
        }
        match self.gear {
            GearFilter::Any => true,
            GearFilter::Exactly(gear) => record.index_gear == Some(gear),
            GearFilter::Nothing => false,
        }
    }

    fn accepts_ranges(&self, record: &SearchRecord) -> bool {
        let range = self.range;
        within(record.refractive_index, range.ri_min, range.ri_max)
            && within(record.lw_ratio, range.lw_min, range.lw_max)
            && within(record.volume, range.volume_min, range.volume_max)
            && within(record.facets, range.facets_min, range.facets_max)
            && range.ri_tolerance.is_none_or(|(center, tolerance)| {
                within(
                    record.refractive_index,
                    Some(center - tolerance),
                    Some(center + tolerance),
                )
            })
            && match range.has_concave {
                Some(true) => record.concave_tiers > 0,
                Some(false) => record.concave_tiers == 0,
                None => true,
            }
    }
}

/// Whether `haystack` contains `needle_lower` (already ASCII-lowercased and not empty) when the
/// ASCII letters of `haystack` are compared without case.
///
/// The same answer as `haystack.to_ascii_lowercase().contains(needle_lower)`, without the copy:
/// only ASCII bytes change under that lowering, and a match of a valid UTF-8 needle always starts
/// on a character boundary.
fn contains_ascii_case_insensitive(haystack: &str, needle_lower: &str) -> bool {
    let needle = needle_lower.as_bytes();
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

/// Whether `value` lies in `[min, max]`; an absent value fails any bound that is set.
fn within<T: PartialOrd>(value: Option<T>, min: Option<T>, max: Option<T>) -> bool {
    if min.is_none() && max.is_none() {
        return true;
    }
    let Some(value) = value else {
        return false;
    };
    min.is_none_or(|min| value >= min) && max.is_none_or(|max| value <= max)
}

/// `raw` as a finite number, `None` if blank or not a number.
pub(super) fn parse_real(raw: Option<&str>) -> Option<f64> {
    let value = raw?.trim().parse::<f64>().ok()?;
    value.is_finite().then_some(value)
}

/// `raw` as a whole number; `"96"` and `"96.0"` are 96, anything else is `None`.
pub(super) fn parse_integer(raw: &str) -> Option<i64> {
    let text = raw.trim();
    if let Ok(value) = text.parse::<i64>() {
        return Some(value);
    }
    let (whole, fraction) = text.split_once('.')?;
    if fraction.chars().all(|c| c == '0') {
        whole.parse::<i64>().ok()
    } else {
        None
    }
}
