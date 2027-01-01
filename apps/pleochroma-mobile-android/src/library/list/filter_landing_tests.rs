//! How the phone lands filter choices and reports failures from both reads.

use super::*;

fn chosen_tag() -> (FilterState, FilterOptions) {
    let tag = "keep".to_owned();
    let filters = FilterState {
        tag: Some(tag.clone()),
        ..FilterState::default()
    };
    let shown = FilterOptions {
        tags: vec![tag],
        ..FilterOptions::default()
    };
    (filters, shown)
}

#[test]
fn a_disappeared_tag_and_a_failed_search_are_both_reported() {
    let (mut filters, mut shown) = chosen_tag();
    let landed = land_options(&mut filters, &mut shown, Ok(FilterOptions::default()));
    assert!(landed.as_ref().is_ok_and(PrunedFilters::changed));
    assert!(filters.tag.is_none());
    assert_eq!(shown.tags, [] as [String; 0]);
    let lost = "No design has the tag \"keep\" any more. The tag filter is off again.";
    assert_eq!(search_notice(&landed, None).as_deref(), Some(lost));
    let both = format!("{lost}\nSearch failed: the rows could not be read");
    assert_eq!(
        search_notice(&landed, Some("the rows could not be read")).as_deref(),
        Some(both.as_str())
    );
}

#[test]
fn failed_filter_options_preserve_the_choice_and_report_both_reads() {
    let (mut filters, mut shown) = chosen_tag();
    let error = "the tags could not be read";
    let landed = land_options(&mut filters, &mut shown, Err(error.to_owned()));
    assert_eq!(filters.tag.as_deref(), Some("keep"));
    assert_eq!(shown.tags, ["keep"]);
    assert!(!landed.as_ref().is_ok_and(PrunedFilters::changed));
    let failed = format!("The filter choices could not be read: {error}");
    assert_eq!(search_notice(&landed, None).as_deref(), Some(failed.as_str()));
    let both = format!("{failed}\nSearch failed: the rows could not be read");
    assert_eq!(
        search_notice(&landed, Some("the rows could not be read")).as_deref(),
        Some(both.as_str())
    );
}
