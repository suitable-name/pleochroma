//! Each wavefront kernel hoists exactly the parts of the per-ray constants that
//! its reachable code reads.
//!
//! The pin holds the mechanism (which parts a kernel evaluates), not a timing. It walks the call
//! graph of every kernel entry of the generated units and compares the parts the code reads with
//! the mask the entry passes to `transport_hoist_ray_constants`.
//!
//! This is a child of `shader_validation_tests`.

use crate::shader_fixtures::shader_test_source;
use std::collections::{BTreeMap, BTreeSet};

use super::{
    SHADERS,
    copies::extract_top_level_fns,
    perf_pins::{body, code},
};

const INDICES: u32 = 1;
const ALPHAS: u32 = 2;
const HOIST: &str = "transport_hoist_ray_constants";

/// Whether `text` calls `name`: `name(` at an identifier boundary.
fn is_call(text: &str, name: &str) -> bool {
    let needle = format!("{name}(");
    text.match_indices(&needle).any(|(at, _)| {
        text[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
    })
}

/// The parts of the hoist that the code reachable from `entry` in `unit` reads.
fn hoist_needs(unit: &str, entry: &str) -> u32 {
    let functions: BTreeMap<String, String> =
        extract_top_level_fns(&code(unit)).into_iter().collect();
    let mut seen = BTreeSet::new();
    let mut todo = vec![entry.to_owned()];
    let mut needs = 0;
    while let Some(name) = todo.pop() {
        if name == HOIST || !seen.insert(name.clone()) {
            continue;
        }
        let Some(text) = functions.get(&name) else {
            continue;
        };
        if text.contains("HOIST_N_O") {
            needs |= INDICES;
        }
        if text.contains("HOIST_ALPHA_") {
            needs |= ALPHAS;
        }
        todo.extend(
            functions
                .keys()
                .filter(|callee| is_call(text, callee))
                .cloned(),
        );
    }
    needs
}

/// The mask argument of every `transport_hoist_ray_constants` call in `text`.
fn hoist_masks(text: &str) -> Vec<u32> {
    text.match_indices(&format!("{HOIST}("))
        .map(|(at, _)| {
            let start = at + HOIST.len() + 1;
            let end = start
                + text[start..]
                    .find(')')
                    .unwrap_or_else(|| panic!("unterminated hoist call in `{text}`"));
            let last: String = text[start..end]
                .rsplit(',')
                .next()
                .unwrap_or_default()
                .split_whitespace()
                .collect();
            match last.as_str() {
                "0u" => 0,
                "HOIST_INDICES" => INDICES,
                "HOIST_ALPHAS" => ALPHAS,
                "HOIST_ALL" | "HOIST_INDICES|HOIST_ALPHAS" => INDICES | ALPHAS,
                other => panic!("`{other}` is not a hoist mask (call `{}`)", &text[at..=end]),
            }
        })
        .collect()
}

/// The mask as the constant names the leaf writes at the call.
fn mask_name(mask: u32) -> &'static str {
    match mask {
        0 => "0u",
        INDICES => "HOIST_INDICES",
        ALPHAS => "HOIST_ALPHAS",
        _ => "HOIST_ALL",
    }
}

/// The names of the `@compute` entry functions of `unit`.
fn entries(unit: &str) -> Vec<String> {
    let text = code(unit);
    text.match_indices("@compute")
        .filter_map(|(at, _)| {
            let rest = &text[at..];
            let after = &rest[rest.find("fn ")? + 3..];
            Some(after[..after.find('(')?].trim().to_owned())
        })
        .collect()
}

/// Every event wavefront and sorted wavefront kernel entry passes exactly the
/// parts its reachable code reads, once and outside any loop; the megakernel builds all parts
/// once per path.
#[test]
fn every_wavefront_kernel_hoists_exactly_the_parts_it_reads() {
    let sorted = shader_test_source!("sorted_wavefront.generated.wgsl");
    let mut units: Vec<(&str, &str, bool)> = SHADERS
        .iter()
        .filter(|(name, _)| name.starts_with("ew_"))
        .map(|&(name, source)| (name, source, false))
        .collect();
    assert_eq!(units.len(), 18, "the event wavefront kernels");
    units.push(("sorted_wavefront.generated.wgsl", sorted, true));

    let mut table = Vec::new();
    let mut failures = Vec::new();
    let (mut event_checked, mut sorted_checked) = (0, 0);
    for (label, unit, is_sorted) in units {
        let functions: BTreeMap<String, String> =
            extract_top_level_fns(&code(unit)).into_iter().collect();
        for entry in entries(unit) {
            let text = &functions[&entry];
            let masks = hoist_masks(text);
            let expected = hoist_needs(unit, &entry);
            match masks.as_slice() {
                [mask] => {
                    table.push(format!("{entry}: {}", mask_name(*mask)));
                    if is_sorted {
                        sorted_checked += 1;
                    } else {
                        event_checked += 1;
                    }
                    if *mask != expected {
                        failures.push(format!(
                            "{label} `{entry}`: expected {}, found {}",
                            mask_name(expected),
                            mask_name(*mask)
                        ));
                    }
                    let call = text.find(&format!("{HOIST}(")).unwrap_or(0);
                    if is_sorted && text.find("loop {").is_some_and(|looped| looped < call) {
                        failures.push(format!("{label} `{entry}`: the hoist is inside a loop"));
                    }
                }
                [] if !is_sorted && expected == 0 => {}
                other => failures.push(format!(
                    "{label} `{entry}`: {} hoist calls, the code reads {}",
                    other.len(),
                    mask_name(expected)
                )),
            }
        }
    }
    let masks = table.join("\n");
    assert!(
        failures.is_empty(),
        "{}\nall masks:\n{masks}",
        failures.join("\n")
    );
    assert!(
        event_checked >= 16,
        "only {event_checked} event kernels checked:\n{masks}"
    );
    assert!(
        sorted_checked >= 7,
        "only {sorted_checked} sorted kernels checked:\n{masks}"
    );
    assert!(
        table.iter().any(|row| row.ends_with(": 0u"))
            && table.iter().any(|row| row.ends_with(": HOIST_ALL")),
        "the table has no empty or full mask:\n{masks}"
    );
}

/// The megakernel builds every part once per path.
#[test]
fn the_megakernel_hoists_every_part_once_per_path() {
    let mega = SHADERS
        .iter()
        .find(|(name, _)| *name == "spectral_transport.generated.wgsl")
        .expect("the megakernel unit")
        .1;
    assert_eq!(
        hoist_masks(&body(mega, "transport_main")),
        vec![INDICES | ALPHAS]
    );
}

/// The call-graph walk follows calls and reads fields on a literal snippet.
#[test]
fn the_hoist_walk_follows_calls_to_the_readers() {
    let unit = "fn a() { b(); }\nfn b() { let x = HOIST_N_O[0]; }\n\
                fn c() { let y = HOIST_ALPHA_E[1]; }\n";
    assert_eq!(hoist_needs(unit, "a"), INDICES);
    assert_eq!(hoist_needs(unit, "c"), ALPHAS);
}
