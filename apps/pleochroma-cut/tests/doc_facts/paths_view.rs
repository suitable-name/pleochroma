//! What `ui/README.md` says about a group name on a layout, which the size tiles of the Paths
//! view rely on.

use pleochroma_cut_test_support::markdown::Page;
use pleochroma_rules::flat;

#[test]
fn the_readme_allows_a_group_name_on_a_layout() {
    let section =
        flat(&Page::open("ui/README.md").section("Tooltips, keyboard reach and screen readers"));
    assert!(!section.contains("A layout cannot carry"), "{section}");
    assert!(section.contains("layout may carry `accessible-*`"), "{section}");
}
