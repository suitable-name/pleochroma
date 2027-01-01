use pleochroma_cut_test_support::markdown::Page;
use pleochroma_render_jobs::job::JOB_FORMAT_VERSION;
use pleochroma_rules::{Fact, Rel, check_facts, values_after};

#[test]
fn the_job_pages_state_the_format_of_the_code() {
    let settings = Page::open("docs/settings.md");
    let export = Page::open("docs/export.md");
    check_facts(&[Fact {
        row: "the format for Ray-Traced jobs with color zones",
        file: "docs/settings.md",
        stated: values_after(settings.flat(), "a Ray-Traced job with color zones format "),
        rel: Rel::Equal,
        code: vec![JOB_FORMAT_VERSION.to_string()],
    }]);

    assert!(!settings.flat().contains("protocol-44 workers"));
    let export = export.flat();
    assert!(!export.contains("wins over every other format"));
    assert!(!export.contains("wins over the others"));
    assert!(export.contains("highest rule wins"));
    assert!(export.contains(
        "Ray-Traced with color zones 10; a posed stone 8; a moved stone 7; a turned HDR map 6; \
         color zones 5; a tray reflection above 0 4; the shadow 3; the Ray-Traced engine 2; \
         anything else 1."
    ));
    assert!(export.contains("raised to at least `format: 9`"));
    assert!(export.contains(
        "a hand-edited file that states a format below the lowest its content needs is refused"
    ));
}
