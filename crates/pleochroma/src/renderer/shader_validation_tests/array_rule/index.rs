//! Checks which shader functions can write the private index tables.
//! Used by the array rule's hit-record and index setup regression.

use std::collections::BTreeSet;

/// The writes `IDX_N_<NAME>[index] = value` of the comment-free `text`, as (offset, table). A
/// comparison `==` is not a write.
pub(super) fn index_table_writes(text: &str) -> Vec<(usize, String)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    for (at, _) in text.match_indices("IDX_N_") {
        let name_len = bytes[at..]
            .iter()
            .take_while(|b| b.is_ascii_uppercase() || **b == b'_')
            .count();
        let mut i = at + name_len;
        if bytes.get(i) != Some(&b'[') {
            continue;
        }
        let mut depth = 0usize;
        while i < bytes.len() {
            match bytes[i] {
                b'[' => depth += 1,
                b']' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        i += 1;
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        if bytes.get(i) == Some(&b'=') && bytes.get(i + 1) != Some(&b'=') {
            out.push((at, text[at..at + name_len].to_owned()));
        }
    }
    out
}

/// The helpers `bounce_index_setup` calls to fill the `IDX_` tables.
const INDEX_FILL_HELPERS: [&str; 3] = [
    "index_fill_uniaxial",
    "index_fill_biaxial",
    "index_fill_medium",
];

/// Asserts that every write of an `IDX_N_` table in `source` stands in `bounce_index_setup` or one
/// of its [`INDEX_FILL_HELPERS`], that each helper is called once, from `bounce_index_setup`, and
/// returns the set of tables written.
pub(super) fn assert_index_tables_have_one_writer(unit: &str, source: &str) -> BTreeSet<String> {
    use super::super::perf_pins::{body, code};

    let text = code(source);
    if !source.contains("fn bounce_index_setup(") {
        assert!(
            index_table_writes(&text).is_empty(),
            "{unit}: an IDX_ table is written"
        );
        return BTreeSet::new();
    }
    let range_of = |name: &str| {
        let function = body(source, name);
        let start = text.find(&function).expect("the body is in the text");
        start..start + function.len()
    };
    let setup = body(source, "bounce_index_setup");
    let mut ranges = vec![range_of("bounce_index_setup")];
    for helper in INDEX_FILL_HELPERS {
        ranges.push(range_of(helper));
        assert_eq!(
            text.matches(&format!("{helper}(")).count(),
            2,
            "{unit}: {helper} calls"
        );
        assert!(
            setup.contains(&format!("{helper}(")),
            "{unit}: {helper} is not called by the setup"
        );
    }
    let mut written = BTreeSet::new();
    for (at, table) in index_table_writes(&text) {
        assert!(
            ranges.iter().any(|range| range.contains(&at)),
            "{unit}: {table} is written outside bounce_index_setup and its helpers"
        );
        written.insert(table);
    }
    written
}
