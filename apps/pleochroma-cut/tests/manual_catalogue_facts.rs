//! The names of the chromophore catalogue of `pleochroma` as the documents of this app write
//! them. The catalogue comes through the library's public API; only this app's own documents are
//! read.

use pleochroma::optics::chromophore::ChromophoreCatalogue;
use pleochroma_cut_test_support::markdown::Page;

/// The document on special builds names the beryl heat treatment as the catalogue does: it
/// holds `**{name}**` for the `name` of the treatment `heat_treatment_400`.
#[test]
fn the_special_builds_document_names_the_beryl_heat_treatment() {
    let document = Page::open("docs/special-builds.md").section("Physics Color");
    let treatment = ChromophoreCatalogue::global()
        .host("beryl")
        .expect("the catalogue has the beryl host")
        .treatments
        .iter()
        .find(|t| t.id == "heat_treatment_400")
        .expect("the catalogue has the treatment heat_treatment_400");
    assert!(
        document.contains(&format!("**{}**", treatment.name)),
        "the document does not name the treatment `{}`",
        treatment.name
    );
}
