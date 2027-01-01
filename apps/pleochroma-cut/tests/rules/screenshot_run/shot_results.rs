//! What the pictures may claim: each helper of the shots stands once, every result comes from the
//! program, written rows stay in the look run and a variant is saved after its change.

use std::collections::BTreeMap;

use pleochroma_rules::SourceText;

use super::{item_of, named, occurrences, sample, screens, spoken_item};

/// The name after `fn` or `const` that `line` starts with.
fn item_name(line: &str) -> Option<&str> {
    let mut words = line.split_whitespace();
    let mut word = words.next()?;
    if word.starts_with("pub") {
        word = words.next()?;
    }
    let name = match word {
        "fn" => words.next()?,
        "const" => {
            let next = words.next()?;
            if next == "fn" { words.next()? } else { next }
        }
        _ => return None,
    };
    let end = name
        .find(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
        .unwrap_or(name.len());
    Some(&name[..end]).filter(|name| !name.is_empty())
}

/// Every line of `code` with the name of the free item it belongs to; items inside a block (a
/// `trait`, an `impl`, a function) belong to the block.
fn lines_with_items(code: &str) -> Vec<(Option<&str>, &str, bool)> {
    let mut depth = 0_usize;
    let mut current = None;
    let mut lines = Vec::new();
    for line in code.lines() {
        let mut starts = false;
        if depth == 0 {
            if let Some(name) = item_name(line) {
                current = Some(name);
                starts = true;
            } else if ["impl", "trait", "mod", "macro_rules"]
                .iter()
                .any(|word| line.trim_start().starts_with(word))
            {
                current = None;
            }
        }
        lines.push((current, line, starts));
        for ch in line.chars() {
            match ch {
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    lines
}

/// The names of free functions and constants that stand in two files of `files`.
fn doubled(files: &[SourceText]) -> Vec<String> {
    let mut homes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in files {
        for (name, _, starts) in lines_with_items(&file.code()) {
            if let Some(name) = name.filter(|_| starts) {
                let paths = homes.entry(name.to_owned()).or_default();
                if paths.last().is_none_or(|last| last != file.path()) {
                    paths.push(file.path().to_owned());
                }
            }
        }
    }
    homes
        .into_iter()
        .filter(|(_, paths)| paths.len() > 1)
        .map(|(name, paths)| format!("{name} stands in {}", paths.join(" and ")))
        .collect()
}

#[test]
fn each_helper_of_the_shots_exists_once() {
    let control = [
        sample("tests/ui_screens/a.rs", "fn open_paths() {}"),
        sample("tests/ui_screens/b.rs", "pub fn open_paths() {}\nimpl A { fn other() {} }"),
    ];
    assert_eq!(
        doubled(&control),
        ["open_paths stands in tests/ui_screens/a.rs and tests/ui_screens/b.rs"]
    );
    let files = screens();
    assert_eq!(doubled(&files), [] as [String; 0]);
    for call in [
        "invoke_apply_named_material(",
        "invoke_nudge_angle(",
        "invoke_plan(",
        "invoke_open_cutting_mode(",
    ] {
        let holders: Vec<&str> = files
            .iter()
            .filter(|file| file.code().contains(call))
            .map(SourceText::path)
            .collect();
        assert_eq!(holders.len(), 1, "{call}: {holders:?}");
    }
}

/// Where a shot declares a result itself instead of taking the program's.
fn declared_results(files: &[SourceText]) -> Vec<String> {
    let setters = [
        "set_pattern_sensed(",
        "set_pattern_ready(",
        "set_has_result(",
        "set_has_sensing(",
    ];
    let mut problems = Vec::new();
    for file in files {
        for (name, line, _) in lines_with_items(&file.code()) {
            if !name.is_some_and(|name| name.starts_with("fill_"))
                && setters.iter().any(|setter| line.contains(setter))
            {
                problems.push(format!("{}: {}", file.path(), line.trim()));
            }
        }
    }
    problems
}

#[test]
fn a_shot_never_declares_a_result() {
    let control = sample(
        "tests/ui_screens/sample.rs",
        "fn shot() { m.set_pattern_ready(true); }",
    );
    assert_eq!(declared_results(&[control]).len(), 1);
    let files = screens();
    assert_eq!(declared_results(&files), [] as [String; 0]);
    let layers = item_of(&files, "explore_shots.rs", "fn live_layers_at(");
    for part in [
        "invoke_show_in_live_render(",
        "publish_quality()",
        "wait_live()?",
        "layer_drawn(",
    ] {
        assert!(layers.contains(part), "{part}: {layers}");
    }
}

/// Whether `code` holds `word` as a whole name.
fn names(code: &str, word: &str) -> bool {
    let part = |ch: char| ch.is_alphanumeric() || ch == '_';
    code.match_indices(word)
        .any(|(at, _)| !code[..at].ends_with(part) && !code[at + word.len()..].starts_with(part))
}

/// The code with its strings of the array `name` of `file`, up to its closing bracket.
fn array(file: &SourceText, name: &str) -> String {
    let text = file.code_and_strings();
    text.split_once(&format!("const {name}"))
        .and_then(|(_, after)| after.split_once("= "))
        .and_then(|(_, value)| value.trim_start_matches(['&', '[']).split_once("];"))
        .map_or_else(String::new, |(entries, _)| entries.to_owned())
}

/// The `(file stem, function)` entries of a shot array.
fn entries(array: &str) -> Vec<(String, String)> {
    let parts: Vec<&str> = array.split('"').collect();
    parts
        .iter()
        .skip(1)
        .step_by(2)
        .zip(parts.iter().skip(2).step_by(2))
        .map(|(name, after)| {
            let function = after
                .trim_start_matches([',', ' ', '\r', '\n'])
                .split(')')
                .next()
                .unwrap_or_default()
                .trim()
                .trim_end_matches(',');
            ((*name).to_owned(), function.to_owned())
        })
        .collect()
}

/// Where a written row can reach a published picture.
fn written_rows_outside_the_look_run(files: &[SourceText]) -> Vec<String> {
    let mut problems = Vec::new();
    for file in files {
        let path = file.path();
        let code = file.code();
        if !path.ends_with("/look_paths.rs") {
            for (name, _, starts) in lines_with_items(&code) {
                if let Some(name) = name.filter(|_| starts)
                    && (name.starts_with("fill_") || name == "feed")
                {
                    problems.push(format!("{path}: fn {name}"));
                }
            }
        }
        if !path.ends_with("/main.rs")
            && !path.ends_with("/look_shots.rs")
            && names(&code, "look_paths")
        {
            problems.push(format!("{path} names the written rows"));
        }
    }
    if let Some(main) = named(files, "main.rs") {
        let shots = array(main, "SHOTS");
        for word in ["look_", "feed"] {
            if shots.contains(word) {
                problems.push(format!("SHOTS holds {word}"));
            }
        }
    }
    problems
}

#[test]
fn a_published_picture_shows_no_written_rows() {
    let control = sample("tests/ui_screens/explore_shots.rs", "fn fill_gallery() {}");
    assert_eq!(written_rows_outside_the_look_run(&[control]).len(), 1);
    assert_eq!(
        written_rows_outside_the_look_run(&screens()),
        [] as [String; 0]
    );
}

/// Aliases must name the same callback path in both source registries.
fn callback_conflicts(published: &[(String, String)], look: &[(String, String)]) -> Vec<String> {
    look.iter().filter_map(|(stem, function)| {
        let (_, other) = published.iter().find(|(name, _)| name == stem)?;
        (function != other).then(|| format!("{stem}: {other} vs {function}"))
    }).collect()
}

#[test]
fn the_look_run_takes_the_written_rows() {
    let files = screens();
    let published = entries(&array(named(&files, "main.rs").expect("main.rs"), "SHOTS"));
    let look = entries(&array(
        named(&files, "look_shots.rs").expect("look_shots.rs"),
        "LOOK_SHOTS",
    ));
    assert!(published.len() > 10, "{published:?}");
    let listed = |name: &str| look.iter().any(|(stem, _)| stem == name);
    for name in [
        "look_paths_sensed_640",
        "look_paths_gallery_640",
        "look_paths_detail_640",
        "look_paths_bar_640",
    ] {
        assert!(listed(name), "{name}: {look:?}");
    }
    assert!(!listed("paths_3_gallery"), "{look:?}");
    assert_eq!(callback_conflicts(&published, &look), [] as [String; 0]);
}

#[test]
fn a_cross_registry_alias_cannot_name_another_callback() {
    let primary = sample(
        "main.rs", "const SHOTS: &[ShotSpec] = &shot_list![(\"shared\", shots::correct)];",
    );
    let same = sample(
        "look_shots.rs", "const LOOK_SHOTS: [_; 1] = shot_list![(\"shared\", shots::correct)];",
    );
    let wrong = sample(
        "look_shots.rs", "const LOOK_SHOTS: [_; 1] = shot_list![(\"shared\", shots::wrong)];",
    );
    let published = entries(&array(&primary, "SHOTS"));
    let same = entries(&array(&same, "LOOK_SHOTS"));
    let wrong = entries(&array(&wrong, "LOOK_SHOTS"));
    assert_eq!([published.len(), same.len(), wrong.len()], [1, 1, 1]);
    assert_eq!(callback_conflicts(&published, &same), [] as [String; 0]);
    assert_eq!(
        callback_conflicts(&published, &wrong),
        ["shared: shots::correct vs shots::wrong"]
    );
}

#[test]
fn a_published_paths_shot_makes_a_real_run_at_both_sizes() {
    let files = screens();
    for item in ["fn gallery_at(", "fn detail_at(", "fn preview_bar_at("] {
        let body = item_of(&files, "explore_shots.rs", item);
        let run = body.find("paths_real::result(sc)?");
        let small = body.find("if small");
        assert!(
            run.zip(small).is_some_and(|(run, small)| run < small),
            "{item}: {body}"
        );
    }
    let sensed = item_of(&files, "explore_shots.rs", "fn sensed_at(");
    for part in ["create_design(", "look_at_design("] {
        assert!(sensed.contains(part), "{part}: {sensed}");
    }
}

/// Where the shot of the variants does not save each one after its change.
fn unchanged_variants(body: &str) -> Vec<&'static str> {
    let mut from = 0;
    let mut problems = Vec::new();
    for part in [
        "tilt_side(sc, 'C', 0.85)",
        "\"Shorter Crown\"",
        "invoke_undo(",
        "tilt_side(sc, 'P', 1.1)",
        "\"Steeper Pavilion\"",
        "pictures_differ(",
    ] {
        match body[from..].find(part) {
            Some(at) => from += at + part.len(),
            None => problems.push(part),
        }
    }
    problems
}

#[test]
fn a_variant_is_saved_after_its_change() {
    assert_eq!(
        unchanged_variants("save(\"Shorter Crown\"); tilt_side(sc, 'C', 0.85);").first(),
        Some(&"\"Shorter Crown\"")
    );
    let files = screens();
    let shot = spoken_item(&files, "manual_shots.rs", "fn history_variants(");
    assert_eq!(unchanged_variants(&shot), [] as [&str; 0], "{shot}");
    assert_eq!(occurrences(&files, "make_one_change"), 0);
}
