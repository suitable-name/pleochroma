//! Rules the data reader enforces on an entry's key and band sets: the key name is made of the
//! words of the label, and an isotropic entry stores equal `o_ray` and `e_ray` sets.

use super::data;

const ROW: &str = "{ center_nm = 500.0, width_nm = 30.0, peak = 0.1, shape = \"wavelength\" }";
const OTHER_ROW: &str =
    "{ center_nm = 500.0, width_nm = 30.0, peak = 0.2, shape = \"wavelength\" }";

/// One entry of `material` under `key` with `label`; the two rays are given as row lists.
fn entry(material: &str, key: &str, label: &str, pleochroic: bool, o: &str, e: &str) -> String {
    format!(
        "data_version = 1\n[[variant]]\nmaterial = \"{material}\"\nkey = \"{key}\"\nlabel = \"{label}\"\n\
         unit = \"per_mm\"\nreference_path_mm = 7.0\nestimated = true\nsources = [\"s\"]\n\
         [variant.absorption]\npleochroic = {pleochroic}\no_ray = [{o}]\ne_ray = [{e}]\n"
    )
}

/// A key whose name is not made of the words of its label is refused: the three keys
/// (`ruby.pigeons_blood`, `quartz.pink_crystalline`, `rutile.blue_reduced`) are the label's words
/// and pass, a typo or a name of another stone does not.
#[test]
fn a_key_name_must_be_made_of_the_words_of_its_label() {
    let accepted = [
        ("Pigeon's Blood", "pigeons_blood"),
        ("Pink (Crystalline)", "pink_crystalline"),
        ("Blue (Reduced)", "blue_reduced"),
        ("Titanium Pink (Lab)", "titanium_pink"),
        ("Orange (Diffused)", "diffused_orange"),
        ("Red-Brown", "red_brown"),
        ("Deep Blue", "blue_deep"),
    ];
    for (label, name) in accepted {
        let key = format!("sapphire.{name}");
        let src = entry("Sapphire", &key, label, true, ROW, OTHER_ROW);
        let parsed = data::parse(&src);
        assert!(parsed.is_ok(), "{label:?} / {name}: {:?}", parsed.err());
    }
    let refused = [
        ("Pink", "blue"),
        ("Pink", "pink_crystalline"),
        ("Pink Orange", "pink"),
        ("Blue (Reduced)", "blue_reducd"),
        ("Pigeon's Blood", "pigeon_blood"),
    ];
    for (label, name) in refused {
        let key = format!("sapphire.{name}");
        let src = entry("Sapphire", &key, label, true, ROW, OTHER_ROW);
        let error = data::parse(&src).expect_err("a key that is not the label's words");
        assert!(error.contains("words of the label"), "{error}");
    }
}

/// Every shipped entry's key name is made of the words of its label.
#[test]
fn every_shipped_key_name_follows_its_label() {
    for variant in data::file_entries() {
        let name = variant.key.split_once('.').map_or("", |(_, n)| n);
        assert!(
            data::key_follows_label(name, &variant.label),
            "{}: {:?}",
            variant.key,
            variant.label
        );
    }
}

/// An isotropic entry (`pleochroic = false`) with different `o_ray` and `e_ray` sets is refused: the
/// renderer reads one set for every direction, so the other would be ignored without a word.
#[test]
fn an_isotropic_entry_needs_equal_rays() {
    let equal = entry("Diamond", "diamond.x", "X", false, ROW, ROW);
    let parsed = data::parse(&equal);
    assert!(parsed.is_ok(), "{:?}", parsed.err());
    let differ = entry("Diamond", "diamond.x", "X", false, ROW, OTHER_ROW);
    let error = data::parse(&differ).expect_err("o_ray differs from e_ray");
    assert!(error.contains("o_ray equal to e_ray"), "{error}");
    let longer = format!("{ROW}, {OTHER_ROW}");
    let src = entry("Diamond", "diamond.x", "X", false, ROW, &longer);
    assert!(data::parse(&src).is_err());
}
