//! The lighting of the picture: no request for a map is refused for lack of room, and one writer
//! of the HDR map row.

use crate::hits;
use pleochroma_cut_test_support::app_source::{production_sources, source};
use pleochroma_rules::SourceText;

/// The one file that writes the HDR map row.
const MAP_LINE: &str = "src/gui/render/design_lighting/map_line.rs";

/// The words of a refusal for lack of room.
const REFUSAL: &str = "loader is busy";

/// How often `source` says [`REFUSAL`] in code or in a string.
fn refusals(source: &SourceText) -> usize {
    source.code_and_strings().matches(REFUSAL).count()
}

#[test]
fn no_text_says_that_the_loader_is_busy() {
    let found: Vec<(String, usize)> = production_sources()
        .iter()
        .filter_map(|source| {
            let count = refusals(source);
            (count > 0).then(|| (source.path().to_string(), count))
        })
        .collect();
    assert_eq!(found, Vec::<(String, usize)>::new());

    let sample = SourceText::new(
        "x.rs",
        "// loader is busy\nfn f() { tell(\"The HDR loader is busy.\"); }",
    )
    .expect("a Rust file is read");
    assert_eq!(refusals(&sample), 1);
}

#[test]
fn one_function_writes_the_hdr_map_row() {
    let sources = production_sources();
    let found = |form: &str| -> Vec<String> {
        sources
            .iter()
            .flat_map(|text| hits("hdr_map_row", text, &[form]))
            .map(|hit| hit.path)
            .collect()
    };
    for form in [
        "set_env_map_status(",
        "set_env_map_loaded(",
        "set_env_map_name(",
    ] {
        assert_eq!(found(form), [MAP_LINE], "{form}");
    }
    assert_eq!(found("env_map_name_from_status("), Vec::<String>::new());
    assert!(
        !source("ui/models/settings.slint")
            .code()
            .contains("env_map_status_changed")
    );
}
