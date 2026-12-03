//! Tests of the table of design videos.

use super::series_table::{Episode, file_id, parse, scenario_name, scenario_name_for};

const TABLE: &str = r#"
footer = "pleochroma.com"

[[episode]]
slug = "pentalume"
design = "Pentalume_Sapphire/Pentalume_Sapphire.asc"

[[episode]]
slug = "iris-2"
design = "Iris_Sapphire/Iris_Sapphire.asc"
title = "Iris"
split = true
"#;

#[test]
fn a_table_lists_its_episodes_in_order() {
    let series = parse(TABLE).expect("the table reads");
    assert_eq!(series.footer, "pleochroma.com");
    assert_eq!(series.font, "");
    assert_eq!(
        series.episodes,
        [
            Episode {
                slug: "pentalume".to_owned(),
                design: "Pentalume_Sapphire/Pentalume_Sapphire.asc".to_owned(),
                title: String::new(),
                split: false,
            },
            Episode {
                slug: "iris-2".to_owned(),
                design: "Iris_Sapphire/Iris_Sapphire.asc".to_owned(),
                title: "Iris".to_owned(),
                split: true,
            },
        ]
    );
}

#[test]
fn a_design_gets_one_video_unless_the_table_says_otherwise() {
    let series = parse("[[episode]]\nslug = \"a\"\ndesign = \"a.asc\"\n").expect("it reads");
    assert!(!series.episodes[0].split);
}

#[test]
fn a_table_that_cannot_be_filmed_says_why() {
    for (text, part) in [
        ("footer = \"x\"\n", "lists no [[episode]]"),
        (
            "[[episode]]\nslug = \"Has Space\"\ndesign = \"a.asc\"\n",
            "lowercase letters, digits and dashes",
        ),
        (
            "[[episode]]\nslug = \"\"\ndesign = \"a.asc\"\n",
            "lowercase letters, digits and dashes",
        ),
        (
            "[[episode]]\nslug = \"a\"\ndesign = \"a.asc\"\n[[episode]]\nslug = \"a\"\ndesign = \"b.asc\"\n",
            "listed twice",
        ),
        (
            "[[episode]]\nslug = \"a\"\ndesign = \" \"\n",
            "names no design file",
        ),
        (
            "[[episode]]\nslug = \"a\"\ndesign = \"a.asc\"\nspeed = 2\n",
            "speed",
        ),
    ] {
        let error = parse(text).expect_err(text);
        assert!(error.contains(part), "{text:?}: {error}");
    }
}

#[test]
fn an_episode_is_named_by_its_slug() {
    assert_eq!(scenario_name("pentalume"), "series:pentalume");
    assert_eq!(file_id("pentalume"), "series-pentalume");
}

#[test]
fn an_argument_may_name_an_episode_by_its_design() {
    let names = ["", "Pentalume_Sapphire"];
    let pick = |wanted: &[&str]| {
        let wanted: Vec<String> = wanted.iter().map(|&argument| argument.to_owned()).collect();
        scenario_name_for("pentalume", &names, &wanted)
    };
    // No argument, or one the plain name already holds: the plain name.
    assert_eq!(pick(&[]), "series:pentalume");
    assert_eq!(pick(&["pentalume"]), "series:pentalume");
    // The design's own name, written any way: the argument joins the name.
    assert_eq!(
        pick(&["Pentalume Sapphire"]),
        "series:pentalume (Pentalume Sapphire)"
    );
    assert_eq!(
        pick(&["pentalume_sapphire"]),
        "series:pentalume (pentalume_sapphire)"
    );
    assert_eq!(pick(&["Pentalume"]), "series:pentalume (Pentalume)");
    // Another design, or nothing but punctuation: the plain name, so the harness passes it by.
    assert_eq!(pick(&["Iris Sapphire"]), "series:pentalume");
    assert_eq!(pick(&["( )"]), "series:pentalume");
    assert_eq!(
        scenario_name_for("iris-2", &["Iris", "Iris_Sapphire"], &["Iris".to_owned()]),
        "series:iris-2 (Iris)"
    );
}
