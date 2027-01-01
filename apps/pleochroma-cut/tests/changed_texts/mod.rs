//! The texts about the optical figures in the manual and in the desktop's `ui/` and
//! `src/`, held to the house rules unit by unit. A part of `manual_figures.rs`.

mod controls;
mod entries;
pub mod units;

/// The phrases of one file, each with the number of units that hold it.
pub type FileEntries = (&'static str, &'static [(&'static str, usize)]);

/// Spellings and product names no text holds, in any case.
const FORBIDDEN: [&str; 5] = [
    concat!("col", "our"),
    concat!("fluor", "escen"),
    concat!("gem", "ray"),
    concat!("gem cut ", "studio"),
    concat!("strick", "land"),
];

/// The words of `text`.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
}

/// `text` without the app's own labels it quotes: what stands in quotes or in bold.
fn without_labels(text: &str) -> String {
    ["\"", "**"]
        .into_iter()
        .fold(text.to_owned(), |text, mark| {
            text.split(mark).step_by(2).collect::<Vec<_>>().join(" ")
        })
}

/// The house rules `unit` breaks: a forbidden spelling or name, the lamp's short name as a
/// word, or words that tell of a change outside the app's labels.
fn rule_breaks(unit: &str) -> Vec<&'static str> {
    let lower = unit.to_lowercase();
    let mut found: Vec<&'static str> = FORBIDDEN
        .into_iter()
        .filter(|needle| lower.contains(needle))
        .collect();
    let lamp = concat!("u", "v");
    found.extend(words(&lower).any(|word| word == lamp).then_some(lamp));
    let own = without_labels(&lower);
    found.extend(
        ["no longer", "as before"]
            .into_iter()
            .filter(|told| own.contains(told)),
    );
    found.extend(
        ["new", "now", "yet"]
            .into_iter()
            .filter(|told| words(&own).any(|word| word == *told)),
    );
    found
}

/// What is wrong with `phrase` in `units`: it stands in another number of units than
/// `times`, or one of its units breaks a rule.
fn phrase_problems(units: &[String], phrase: &str, times: usize) -> Vec<String> {
    let holding: Vec<&String> = units.iter().filter(|unit| unit.contains(phrase)).collect();
    let mut problems = Vec::new();
    if holding.len() != times {
        problems.push(format!(
            "{phrase:?} stands in {} units, wanted {times}",
            holding.len()
        ));
    }
    for unit in holding {
        for broken in rule_breaks(unit) {
            problems.push(format!("{broken:?} beside {phrase:?} in {unit:?}"));
        }
    }
    problems
}

/// The problems of the listed files below the desktop app's folder.
fn file_problems(files: &[FileEntries]) -> Vec<String> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut problems = Vec::new();
    for &(file, wanted) in files {
        let text = std::fs::read_to_string(root.join(file))
            .unwrap_or_else(|error| panic!("{file}: {error}"));
        let units = units::units(file, &text);
        for &(phrase, times) in wanted {
            let found = phrase_problems(&units, phrase, times);
            problems.extend(
                found
                    .into_iter()
                    .map(|problem| format!("{file}: {problem}")),
            );
        }
    }
    problems
}

/// Fails when a listed text of the manual or the app is gone or stands another number
/// of times, or when its label, message, paragraph, entry or row holds a forbidden spelling or
/// name, the lamp's short name as a word or words that tell of a change.
#[test]
fn the_changed_texts_follow_the_house_rules() {
    assert_eq!(file_problems(entries::APP), [] as [String; 0]);
    assert_eq!(file_problems(entries::MANUAL), [] as [String; 0]);
}
