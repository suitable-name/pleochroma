//! Tests of the table of design videos.

use super::{
    series_captions::FOOTER_CHARS,
    series_table::{
        Episode, FOOTER_TABLE_CHARS, MAX_PARTS, Reservations, episode_files, file_id, is_wanted,
        parse, scenario_name, scenario_name_for,
    },
};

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
fn a_footer_that_cannot_fit_is_refused_with_the_table() {
    let table = |footer: String| {
        format!("footer = \"{footer}\"\n[[episode]]\nslug = \"a\"\ndesign = \"a.asc\"\n")
    };
    assert!(parse(&table("x".repeat(46))).is_ok());
    assert_eq!(
        parse(&table("x".repeat(47))),
        Err("the footer has 47 characters; at most 46 fit under the window".to_owned())
    );
    assert!(parse(&table(format!("  {}  ", "x".repeat(46)))).is_ok());
    // The part in front of the footer takes the rest of the line.
    let part = format!("Part {MAX_PARTS} of {MAX_PARTS} \u{b7} ");
    assert_eq!(part.chars().count(), FOOTER_CHARS - FOOTER_TABLE_CHARS);
    assert_eq!(FOOTER_CHARS - FOOTER_TABLE_CHARS, 14);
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

/// A slug that starts with a dash, or that equals a part name of a
/// split episode, is refused with the table; an unsplit episode may still be named `a-part1`.
#[test]
fn derived_episode_names_never_collide() {
    let table = |first: &str, second: &str| {
        format!(
            "[[episode]]\nslug = \"a\"\ndesign = \"a.asc\"\n{first}\n\
             [[episode]]\nslug = \"{second}\"\ndesign = \"b.asc\"\n"
        )
    };
    let error =
        parse(&table("split = true", "a-part1")).expect_err("a-part1 collides with a split");
    assert!(error.contains("would write the same file"), "{error}");
    // The refusal names the file the two episodes meet in, and both episodes.
    assert!(
        error.contains("a-part1") && error.contains("\"a\""),
        "{error}"
    );
    assert!(parse(&table("split = true", &format!("a-part{MAX_PARTS}"))).is_err());
    // Beyond the reserved parts the vertical pass refuses to write (`series_render::render`).
    assert!(parse(&table("split = true", &format!("a-part{}", MAX_PARTS + 1))).is_ok());
    assert!(parse(&table("split = true", "a-parts")).is_ok());
    assert!(parse(&table("split = false", "a-part1")).is_ok());
    let error = parse("[[episode]]\nslug = \"-o\"\ndesign = \"a.asc\"\n").expect_err("dash");
    assert!(error.contains("must not start with a dash"), "{error}");
}

/// The reservation covers every derived file and is made before any write.
///
/// That is log, master, `.cmd`, `.ass`, `.mp4`, and those of every part of a split episode; it
/// is all or none and ignores case. The stage file the run encodes into starts with a dot, which
/// no slug gives, and a kept video `<name>.new.mp4` holds a dot no slug holds, so neither can
/// equal another episode's file. Nothing is written: the check is pure.
#[test]
fn the_run_reserves_every_derived_file_before_any_write() {
    let files = episode_files("a", true);
    for name in [
        "a.track.json",
        "a.landscape.mp4",
        "a.cmd",
        "a.ass",
        "a.mp4",
        "a-part1.cmd",
        "a-part1.ass",
        "a-part1.mp4",
    ] {
        assert!(
            files.iter().any(|file| file == name),
            "{name} is not reserved"
        );
    }
    assert!(
        files
            .iter()
            .any(|file| *file == format!("a-part{MAX_PARTS}.mp4"))
    );
    assert!(!files.iter().any(|file| {
        std::path::Path::new(file)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("part"))
    }));
    assert!(
        !episode_files("a", false)
            .iter()
            .any(|file| file.contains("-part"))
    );

    let mut run = Reservations::default();
    run.reserve("a", &files)
        .expect("the first episode reserves");
    // Each derived file alone is enough to collide, whatever its case.
    for taken in [
        "a-part1.cmd",
        "A-PART2.ASS",
        "a-part3.mp4",
        "a-part4.ass",
        "a.track.json",
    ] {
        let error = run
            .reserve("b", &["b.cmd".to_owned(), taken.to_owned()])
            .unwrap_err();
        assert!(
            error.contains("would write the same file"),
            "{taken}: {error}"
        );
    }
    // A refused reservation holds nothing: `b.cmd` is still free.
    run.reserve("c", &["b.cmd".to_owned()])
        .expect("b.cmd was never held");
    assert!(
        run.reserve("d", &["x.cmd".to_owned(), "X.cmd".to_owned()])
            .is_err()
    );
    run.reserve("d", &["x.cmd".to_owned()])
        .expect("the failed pair held nothing");
}

#[test]
fn an_episode_is_named_by_its_slug() {
    assert_eq!(scenario_name("pentalume"), "series:pentalume");
    assert_eq!(file_id("pentalume"), "series-pentalume");
}

#[test]
fn an_argument_selects_an_episode_as_the_harness_does() {
    let cases: [(&[&str], bool); 6] = [
        (&[], true),
        (&["penta"], true),
        (&["Pentalume Sapphire"], true),
        (&["iris", "penta"], true),
        (&["Iris Sapphire"], false),
        (&["( )"], false),
    ];
    for (arguments, expected) in cases {
        let wanted: Vec<String> = arguments.iter().map(|&text| text.to_owned()).collect();
        assert_eq!(
            is_wanted("pentalume", &["", "Pentalume_Sapphire"], &wanted),
            expected,
            "{arguments:?}"
        );
    }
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
