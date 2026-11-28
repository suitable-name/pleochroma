//! Size limits on the texts and lists a [`super::LibraryRequest`] carries, checked by
//! [`super::LibraryRequest::validate`] before the serving side uses the request.
//!
//! A request is bounded on the wire only by the control frame (1 MiB), which would let one
//! request carry tens of thousands of filters or a text of that size into a database query.
//! The limits sit far above what a front end sends: a search box, a shape, a gear and a tag
//! name are a few dozen bytes, and a search carries one performance filter per metric and
//! tilt radius a user adds by hand.

use super::{
    filter::{PerformanceBoundWire, RangeFilterWire},
    protocol::LibraryRequest,
};

/// The most bytes any one text of a request (`query`, `shape_filter`, `gear_filter`,
/// `tag_filter`) may have.
pub const MAX_REQUEST_TEXT_BYTES: usize = 512;

/// The most entries [`RangeFilterWire::performance`] may have.
pub const MAX_PERFORMANCE_FILTERS: usize = 16;

/// Refuses `text` when it is longer than [`MAX_REQUEST_TEXT_BYTES`].
fn check_text(name: &str, text: &str) -> Result<(), String> {
    if text.len() > MAX_REQUEST_TEXT_BYTES {
        return Err(format!(
            "{name} is {} bytes, more than the {MAX_REQUEST_TEXT_BYTES} a library request allows",
            text.len()
        ));
    }
    Ok(())
}

impl RangeFilterWire {
    /// Checks the limits of the filter: at most [`MAX_PERFORMANCE_FILTERS`] performance
    /// predicates, each with a finite bound and a finite tilt radius.
    ///
    /// # Errors
    ///
    /// A message naming the limit that the filter breaks.
    pub fn validate(&self) -> Result<(), String> {
        if self.performance.len() > MAX_PERFORMANCE_FILTERS {
            return Err(format!(
                "range.performance has {} entries, more than the {MAX_PERFORMANCE_FILTERS} a library request allows",
                self.performance.len()
            ));
        }
        for (position, filter) in self.performance.iter().enumerate() {
            let (PerformanceBoundWire::AtMost(bound) | PerformanceBoundWire::AtLeast(bound)) =
                filter.bound;
            if !bound.is_finite() || !filter.tilt_radius_deg.is_finite() {
                return Err(format!(
                    "range.performance[{position}] has a bound or a tilt radius that is not finite"
                ));
            }
        }
        Ok(())
    }
}

/// The text fields and the range of a search request, in one shape for both search variants.
fn check_search(
    query: &str,
    shape_filter: &str,
    gear_filter: &str,
    range: &RangeFilterWire,
    tag_filter: Option<&str>,
) -> Result<(), String> {
    check_text("query", query)?;
    check_text("shape_filter", shape_filter)?;
    check_text("gear_filter", gear_filter)?;
    if let Some(tag) = tag_filter {
        check_text("tag_filter", tag)?;
    }
    range.validate()
}

impl LibraryRequest {
    /// Checks the size limits of the request: every text at most [`MAX_REQUEST_TEXT_BYTES`]
    /// bytes, and the range filter within [`RangeFilterWire::validate`]. The serving side
    /// calls it before it uses the request.
    ///
    /// # Errors
    ///
    /// A message naming the field that breaks a limit, for the `LIBRARY_REQUEST_INVALID`
    /// reply.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Search {
                query,
                shape_filter,
                gear_filter,
                range,
                tag_filter,
                ..
            }
            | Self::SearchPage {
                query,
                shape_filter,
                gear_filter,
                range,
                tag_filter,
                ..
            } => check_search(
                query,
                shape_filter,
                gear_filter,
                range,
                tag_filter.as_deref(),
            ),
            Self::FilterOptions
            | Self::FetchDesign { .. }
            | Self::FetchAttachment { .. }
            | Self::FetchDesignSource { .. }
            | Self::FetchDesignNative { .. } => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{
        PerformanceAggregateWire, PerformanceFilterWire, PerformanceMetricWire, SortOrderWire,
    };

    fn search(
        query: String,
        shape: String,
        gear: String,
        range: RangeFilterWire,
        tag: Option<String>,
    ) -> LibraryRequest {
        LibraryRequest::Search {
            query,
            shape_filter: shape,
            gear_filter: gear,
            range,
            order: SortOrderWire::default(),
            tag_filter: tag,
        }
    }

    fn page(
        query: String,
        shape: String,
        gear: String,
        range: RangeFilterWire,
        tag: Option<String>,
    ) -> LibraryRequest {
        LibraryRequest::SearchPage {
            query,
            shape_filter: shape,
            gear_filter: gear,
            range,
            cursor: None,
            tag_filter: tag,
        }
    }

    fn filter(bound: PerformanceBoundWire, tilt_radius_deg: f32) -> PerformanceFilterWire {
        PerformanceFilterWire {
            metric: PerformanceMetricWire::Brilliance,
            bound,
            tilt_radius_deg,
            aggregate: PerformanceAggregateWire::Mean,
        }
    }

    fn text(len: usize) -> String {
        "a".repeat(len)
    }

    #[test]
    fn a_request_at_every_limit_is_accepted() {
        let range = RangeFilterWire {
            performance: vec![filter(PerformanceBoundWire::AtLeast(50.0), 30.0); 16],
            ..RangeFilterWire::default()
        };
        let at = MAX_REQUEST_TEXT_BYTES;
        for request in [
            search(text(at), text(at), text(at), range.clone(), Some(text(at))),
            page(text(at), text(at), text(at), range, Some(text(at))),
            LibraryRequest::FilterOptions,
            LibraryRequest::FetchDesign { entry_id: 1 },
        ] {
            assert_eq!(request.validate(), Ok(()), "{request:?}");
        }
    }

    /// Each text field, in both search variants, is refused one byte above the limit.
    #[test]
    fn every_text_is_limited_in_both_search_variants() {
        let over = MAX_REQUEST_TEXT_BYTES + 1;
        let none = RangeFilterWire::default;
        for (field, request, paged) in [
            (
                "query",
                search(text(over), String::new(), String::new(), none(), None),
                page(text(over), String::new(), String::new(), none(), None),
            ),
            (
                "shape_filter",
                search(String::new(), text(over), String::new(), none(), None),
                page(String::new(), text(over), String::new(), none(), None),
            ),
            (
                "gear_filter",
                search(String::new(), String::new(), text(over), none(), None),
                page(String::new(), String::new(), text(over), none(), None),
            ),
            (
                "tag_filter",
                search(
                    String::new(),
                    String::new(),
                    String::new(),
                    none(),
                    Some(text(over)),
                ),
                page(
                    String::new(),
                    String::new(),
                    String::new(),
                    none(),
                    Some(text(over)),
                ),
            ),
        ] {
            for request in [request, paged] {
                let message = request.validate().unwrap_err();
                assert!(message.starts_with(field), "{field}: {message}");
            }
        }
    }

    #[test]
    fn the_number_of_performance_filters_is_limited() {
        let range = |count| RangeFilterWire {
            performance: vec![filter(PerformanceBoundWire::AtMost(10.0), 20.0); count],
            ..RangeFilterWire::default()
        };
        assert_eq!(range(MAX_PERFORMANCE_FILTERS).validate(), Ok(()));
        let message = range(MAX_PERFORMANCE_FILTERS + 1).validate().unwrap_err();
        assert!(message.starts_with("range.performance has 17"), "{message}");
        let request = page(String::new(), String::new(), String::new(), range(17), None);
        assert!(request.validate().is_err());
    }

    #[test]
    fn performance_bounds_and_radii_must_be_finite() {
        for bad in [
            filter(PerformanceBoundWire::AtMost(f32::NAN), 20.0),
            filter(PerformanceBoundWire::AtLeast(f32::INFINITY), 20.0),
            filter(PerformanceBoundWire::AtLeast(5.0), f32::NAN),
            filter(PerformanceBoundWire::AtLeast(5.0), f32::NEG_INFINITY),
        ] {
            let range = RangeFilterWire {
                performance: vec![filter(PerformanceBoundWire::AtLeast(1.0), 1.0), bad],
                ..RangeFilterWire::default()
            };
            let message = range.validate().unwrap_err();
            assert!(message.contains("range.performance[1]"), "{message}");
        }
    }
}
