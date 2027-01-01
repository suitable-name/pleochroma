//! Attachment names: a file whose names the writer refuses opens and saves again, every name
//! made safe passes the writer, and a portable name is never changed.

use super::{tests::sample, *};

fn blob(name: &str, data: Vec<u8>) -> AttachmentBlob {
    AttachmentBlob::new(name, AttachmentRole::Other, data)
}

/// A file that holds names the writer refuses (a colon, a device
/// name, two names equal without regard to case) opens, its blobs carry writable names, and
/// the design written from them reads back with the same names and bytes.
#[test]
fn a_file_with_legacy_attachment_names_opens_and_saves_again() {
    let payloads: [Vec<u8>; 5] = [vec![1], vec![2, 2], vec![3, 3, 3], vec![4; 4], vec![5; 5]];
    let written = [
        blob("a1.bin", payloads[0].clone()),
        blob("a2.bin", payloads[1].clone()),
        blob("a3.bin", payloads[2].clone()),
        blob("a4.bin", payloads[3].clone()),
        blob("round.gem", payloads[4].clone()),
    ];
    let mut text = to_string(&sample().with_attachments(&written)).expect("writes");
    for (from, to) in [
        ("a1.bin", "notes:v2.txt"),
        ("a2.bin", "CON.pdf"),
        ("a3.bin", "A.pdf"),
        ("a4.bin", "a.pdf"),
    ] {
        let from = format!("name = \"{from}\"");
        assert!(text.contains(&from), "{text}");
        text = text.replacen(&from, &format!("name = \"{to}\""), 1);
    }
    assert!(
        to_string(&parse(&text).expect("the file opens")).is_err(),
        "the writer refuses the names as read"
    );

    let (file, blobs) = parse_verified(&text).expect("the file opens with its bytes");
    let names: Vec<&str> = blobs.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "notes_v2.txt",
            "_CON.pdf",
            "A.pdf",
            "a (2).pdf",
            "round.gem"
        ]
    );
    let data: Vec<&Vec<u8>> = blobs.iter().map(|b| &b.data).collect();
    assert_eq!(data, payloads.iter().collect::<Vec<_>>());

    let again = file.with_attachments(&blobs);
    let saved = to_string(&again).expect("the blobs read from the file save again");
    let (_, reread) = parse_verified(&saved).expect("the saved file opens");
    assert_eq!(reread, blobs);

    let mut renamed = blobs.clone();
    make_names_writable(&mut renamed);
    assert_eq!(renamed, blobs, "writable names are left as they are");
}

/// Whatever a name is, its [`extraction_safe_name`] passes the
/// writer's own rules, stays within the limit and is a fixed point; a set of names is made
/// unique without regard to case.
#[test]
fn every_made_safe_name_passes_the_writers_rules() {
    let long = "x".repeat(300);
    let straddle = format!("{}\u{1f48e}", "x".repeat(254));
    let device_long = format!("CON{}", "x".repeat(260));
    let hostile = [
        "",
        " ",
        ".",
        "..",
        "a/b",
        "a\\b",
        "c:\\x",
        "NUL",
        "nul.txt",
        "COM1",
        "lpt9.",
        "NUL.",
        "name. . .",
        "a\u{0007}b",
        long.as_str(),
        straddle.as_str(),
        device_long.as_str(),
        "aux .txt",
        "ok.pdf",
    ];
    for name in hostile {
        let safe = extraction_safe_name(name);
        assert!(safe.len() <= MAX_ATTACHMENT_NAME_BYTES, "{name:?}");
        assert!(
            to_string(&sample().with_attachments(&[blob(&safe, vec![1])])).is_ok(),
            "{name:?} became {safe:?}, which the writer refuses"
        );
        assert_eq!(extraction_safe_name(&safe), safe, "{name:?}");
    }
    assert_eq!(extraction_safe_name("ok.pdf"), "ok.pdf");

    let mut blobs = ["x.pdf", "X.PDF", "x (2).pdf", "X.pdf"].map(|name| blob(name, vec![1]));
    make_names_writable(&mut blobs);
    let mut lower: Vec<String> = blobs.iter().map(|b| b.name.to_lowercase()).collect();
    lower.sort();
    lower.dedup();
    assert_eq!(lower.len(), 4, "{blobs:?}");
    assert!(to_string(&sample().with_attachments(&blobs)).is_ok());
    assert_eq!(blobs[0].name, "x.pdf");
    assert_eq!(
        blobs[2].name, "x (2).pdf",
        "a portable name later in the list is not taken"
    );
}

/// Fails when a name the writer accepts is trimmed or
/// changed, when a forbidden character or device name survives, or when a name needs a second
/// pass to become portable. The expected names are written out by hand.
#[test]
fn portable_names_stay_and_other_names_become_portable_in_one_pass() {
    let long = "\u{e9}".repeat(200);
    let cut = "\u{e9}".repeat(127);
    for (name, expected) in [
        (" report.pdf", " report.pdf"),
        ("a\u{a0}.", "a\u{a0}"),
        ("bad?.pdf", "bad_.pdf"),
        ("x|y", "x_y"),
        ("q<r>\"s*.txt", "q_r__s_.txt"),
        ("COM\u{b9}.txt", "_COM\u{b9}.txt"),
        ("lpt\u{b3}", "_lpt\u{b3}"),
        ("conout$.log", "_conout$.log"),
        ("NUL. .", "_NUL"),
        (" lead . .", " lead"),
        (long.as_str(), cut.as_str()),
    ] {
        let once = extraction_safe_name(name);
        assert_eq!(once, expected, "{name:?}");
        assert_eq!(extraction_safe_name(&once), expected, "{name:?}");
        let written = to_string(&sample().with_attachments(&[blob(name, vec![1])]));
        assert_eq!(
            written.is_ok(),
            name == expected,
            "the writer accepts {name:?} exactly when it is left as it is"
        );
        let text = to_string(&sample().with_attachments(&[blob(expected, vec![1])]))
            .expect("the portable name is written");
        let (_, blobs) = parse_verified(&text).expect("reads");
        assert_eq!(blobs[0].name, expected);
    }
}

/// Names that coincide once portable or without regard to case get numbers
/// within the byte limit, the one that is portable already keeps its spelling, and a save and
/// open changes nothing more.
#[test]
fn colliding_names_stay_apart_and_stable_through_save_and_open() {
    let long = "\u{e9}".repeat(200);
    let numbered = format!("{} (2)", "\u{e9}".repeat(125));
    let mut blobs = [
        ("x?y", 1_u8),
        ("x|y", 2),
        ("X_Y", 3),
        (long.as_str(), 4),
        (long.as_str(), 5),
    ]
    .map(|(name, byte)| blob(name, vec![byte]));
    make_names_writable(&mut blobs);
    let names: Vec<&str> = blobs.iter().map(|b| b.name.as_str()).collect();
    let cut = "\u{e9}".repeat(127);
    assert_eq!(
        names,
        ["x_y (2)", "x_y (3)", "X_Y", cut.as_str(), numbered.as_str()]
    );
    let text = to_string(&sample().with_attachments(&blobs)).expect("writes");
    let (_, reread) = parse_verified(&text).expect("reads");
    assert_eq!(reread, blobs);
}
