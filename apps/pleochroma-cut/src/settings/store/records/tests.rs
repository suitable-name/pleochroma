use super::*;

fn parsed(text: &str) -> Table {
    toml::from_str(text).expect("a table")
}

/// The text of `key` in every record of `list`.
fn column(table: &Table, list: &str, key: &str) -> Vec<Option<String>> {
    table
        .get(list)
        .and_then(Value::as_array)
        .expect("the list")
        .iter()
        .map(|record| record.get(key).and_then(Value::as_str).map(str::to_owned))
        .collect()
}

fn texts(values: &[&str]) -> Vec<Option<String>> {
    values
        .iter()
        .map(|value| (!value.is_empty()).then(|| (*value).to_owned()))
        .collect()
}

/// Makes the records of `text` unique, and checks that a second run changes nothing.
fn run(text: &str) -> (Table, Vec<String>) {
    let mut table = parsed(text);
    let changed = make_records_unique(&mut table);
    let mut again = table.clone();
    assert!(make_records_unique(&mut again).is_empty(), "{text}");
    assert_eq!(again, table, "{text}");
    (table, changed)
}

/// One row: the lighting records, their names and keys afterwards (`""`: none) and the
/// changed places, written without `presets`.
fn row(records: &str, names: &[&str], ids: &[&str], places: &[&str]) {
    let (table, changed) = run(&format!("presets = [{records}]"));
    assert_eq!(column(&table, "presets", "name"), texts(names), "{records}");
    assert_eq!(
        column(&table, "presets", PRESET_ID_KEY),
        texts(ids),
        "{records}"
    );
    let places: Vec<String> = places.iter().map(|p| format!("presets{p}")).collect();
    assert_eq!(changed, places, "{records}");
}

const NAME_1: &str = "[1].name";
const ID_1: &str = "[1].pleochroma_preset_id";

#[test]
fn every_record_gets_a_name_and_an_id_of_its_own() {
    row(
        "{ name = \"Bench\" }, { name = \"Bench\" }",
        &["Bench", "Bench (2)"],
        &["", "legacy:Bench (2)"],
        &[NAME_1, ID_1],
    );
    row(
        "{ name = \"Bench\", pleochroma_preset_id = \"p1\" }, \
         { name = \"Bench B\", pleochroma_preset_id = \"p1\" }",
        &["Bench", "Bench B"],
        &["p1", "legacy:Bench B"],
        &[ID_1],
    );
    row(
        "{ name = \"Bench\", pleochroma_preset_id = \"p1\" }, \
         { name = \"Copy\", pleochroma_preset_id = \"p1\" }, \
         { name = \"Copy\", pleochroma_preset_id = \"p2\" }",
        &["Bench", "Copy", "Copy (2)"],
        &["p1", "legacy:Copy", "p2"],
        &[ID_1, "[2].name"],
    );
    row(
        "{ name = \"Grading tray\" }, { name = \"Grading tray\", built_in = true }",
        &["Grading tray (2)", "Grading tray"],
        &["legacy:Grading tray (2)", ""],
        &["[0].name", "[0].pleochroma_preset_id"],
    );
    row(
        "{ name = \" Bench \" }, { name = \"Bench\" }",
        &["Bench (2)", "Bench"],
        &["legacy: Bench ", ""],
        &["[0].name"],
    );
    row(
        "{ name = \" Grading tray \" }",
        &["Grading tray (2)"],
        &["legacy: Grading tray "],
        &["[0].name"],
    );
    for third in ["{}", "{ name = 5 }"] {
        row(
            &format!("{{ name = \"\" }}, {{ name = \"\" }}, {third}"),
            &[
                "Recovered preset",
                "Recovered preset (2)",
                "Recovered preset (3)",
            ],
            &[
                "legacy:",
                "legacy:Recovered preset (2)",
                "legacy:Recovered preset (3)",
            ],
            &["[0].name", NAME_1, ID_1, "[2].name", "[2].pleochroma_preset_id"],
        );
    }
    row(
        "{ name = \"Bench\" }, { name = \"Bench (2)\" }, { name = \"Bench\" }",
        &["Bench", "Bench (2)", "Bench (3)"],
        &["", "", "legacy:Bench (3)"],
        &["[2].name", "[2].pleochroma_preset_id"],
    );
}

#[test]
fn ids_never_take_a_shipped_or_a_stored_key() {
    row(
        "{ name = \"X\", pleochroma_preset_id = \"legacy:Bench B\" }, { name = \"Bench B\" }",
        &["X", "Bench B"],
        &["legacy:Bench B", "legacy:Bench B (2)"],
        &[ID_1],
    );
    row(
        "{ name = \"Grading tray\" }",
        &["Grading tray (2)"],
        &["legacy:Grading tray (2)"],
        &["[0].name", "[0].pleochroma_preset_id"],
    );
    row(
        "{ name = \"Bench\" }, { name = \"Bench\" }, \
         { name = \"Other\", pleochroma_preset_id = \"legacy:Bench (2)\" }",
        &["Bench", "Bench (2)", "Other"],
        &["", "legacy:Bench (2) (2)", "legacy:Bench (2)"],
        &[NAME_1, ID_1],
    );
    row(
        "{ name = \"Studio Softbox\", built_in = true }, \
         { name = \"Studio Softbox\", built_in = true }",
        &["Studio Softbox", "Studio Softbox (2)"],
        &["", ""],
        &[NAME_1],
    );
}

#[test]
fn rigs_get_names_and_other_entries_are_left_alone() {
    let (table, changed) = run(
        "rig_profiles = [{ name = \"Rig 1\" }, { name = \"Rig 1\" }, { name = \"Rig 1\" }]",
    );
    assert_eq!(
        column(&table, "rig_profiles", "name"),
        texts(&["Rig 1", "Rig 1 (2)", "Rig 1 (3)"])
    );
    assert_eq!(column(&table, "rig_profiles", PRESET_ID_KEY), texts(&["", "", ""]));
    assert_eq!(changed, ["rig_profiles[1].name", "rig_profiles[2].name"]);

    let (table, changed) = run("rig_profiles = [{ name = \"\" }]");
    assert_eq!(column(&table, "rig_profiles", "name"), texts(&["Recovered rig"]));
    assert_eq!(changed, ["rig_profiles[0].name"]);

    let text = "presets = [5, { name = \"Bench\" }]";
    let (table, changed) = run(text);
    assert_eq!(table, parsed(text));
    assert_eq!(changed, [] as [String; 0]);

    let (table, changed) = run("presets = [5, { name = \"\" }]");
    assert_eq!(column(&table, "presets", "name"), texts(&["", "Recovered preset"]));
    assert_eq!(changed, ["presets[1].name"]);

    let text = "[settings]\n";
    let (table, changed) = run(text);
    assert_eq!(table, parsed(text));
    assert_eq!(changed, [] as [String; 0]);
}

#[test]
fn two_windows_give_the_same_double_the_same_id() {
    let document = parsed(
        "presets = [{ name = \"Bench\", pleochroma_preset_id = \"p1\" }, \
         { name = \"Copy\", pleochroma_preset_id = \"p1\" }, \
         { name = \"Copy\", pleochroma_preset_id = \"p2\" }]",
    );
    let (mut first, mut second) = (document.clone(), document);
    make_records_unique(&mut first);
    make_records_unique(&mut second);
    assert_eq!(first, second);
}
