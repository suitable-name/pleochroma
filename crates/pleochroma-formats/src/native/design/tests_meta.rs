//! `[meta]` and `[[attachments]]`: round trips, limits, integrity checks, determinism.

use super::{meta::RiRangeChoice, tests::sample, *};
use crate::native::observe::{self, Work};

#[test]
fn every_design_file_the_app_can_write_can_be_read() {
    const {
        assert!(
            MAX_ATTACHMENT_BYTES.div_ceil(3) * 4 + 10 * 1024 * 1024 <= MAX_DESIGN_TEXT_BYTES
        );
    }
}

const UUID: &str = "0b5f0a8e-5a43-4d52-9c1f-7c8f3a1e2d90";

fn full_meta() -> DesignMetadata {
    DesignMetadata {
        id: UUID.to_string(),
        title: "Rundbrillant \u{2014} \u{30c0}\u{30a4}\u{30e4} \u{1f48e}".to_string(),
        designer: "Capps, Jerry".to_string(),
        designer_info: "Capps, Jerry; Lapidary Journal, May 1994, p95".to_string(),
        source_citation: "Lapidary Journal, May 1994, p95".to_string(),
        source_url: "https://example.org/diagram/1".to_string(),
        source_design_id: "D-1".to_string(),
        shape: "Round".to_string(),
        shape_category: "1".to_string(),
        competition: "USFG 2020 Novice".to_string(),
        pdf_file: "booklet.pdf".to_string(),
        gem_file: "round.gem".to_string(),
        license: "CC BY-NC 4.0".to_string(),
        copyright: "(c) the designer".to_string(),
        notes: "line one\nline two with \"quotes\", a tab\t, a CRLF\r\nand 'single'\n".to_string(),
        created_at: "2026-10-02T09:30:00Z".to_string(),
        modified_at: "2026-10-03T10:00:00.250Z".to_string(),
        tags: vec!["round".to_string(), "caf\u{e9}".to_string()],
        planner_excluded: true,
        ignored: true,
        unknown: toml::Table::new(),
    }
}

fn all_bytes() -> Vec<u8> {
    (0..=255u8).chain((0..=255u8).rev()).collect()
}

fn blob(name: &str, data: Vec<u8>) -> AttachmentBlob {
    AttachmentBlob::new(name, AttachmentRole::Other, data)
}

#[test]
fn metadata_round_trips_with_unicode_and_control_text() {
    let file = sample().with_meta(full_meta());
    let text = to_string(&file).expect("serializes");
    let parsed = parse(&text).expect("parses");
    assert_eq!(parsed.meta, full_meta());
    assert_eq!(to_string(&parsed).expect("serializes"), text);
}

#[test]
fn long_text_round_trips_and_an_oversize_text_is_refused() {
    let mut meta = DesignMetadata {
        notes: "n\u{e4}chste Zeile\n".repeat(50_000),
        ..DesignMetadata::default()
    };
    assert!(meta.notes.len() < MAX_META_TEXT_BYTES);
    let text = to_string(&sample().with_meta(meta.clone())).expect("serializes");
    assert_eq!(parse(&text).expect("parses").meta, meta);

    meta.notes = "x".repeat(MAX_META_TEXT_BYTES + 1);
    assert!(matches!(
        to_string(&sample().with_meta(meta)),
        Err(DesignFileError::InvalidField {
            field: "meta.notes",
            ..
        })
    ));
}

#[test]
fn absent_or_empty_meta_loads_as_default_and_writes_no_table() {
    let text = to_string(&sample()).expect("serializes");
    assert!(!text.contains("[meta]") && !text.contains("[[attachments]]"));
    let parsed = parse(&text).expect("parses");
    assert!(parsed.meta.is_empty() && parsed.attachments.is_empty());

    let with_empty_table = text.replacen("[preform]", "[meta]\n\n[preform]", 1);
    assert!(parse(&with_empty_table).expect("parses").meta.is_empty());
}

#[test]
fn unknown_keys_inside_meta_and_attachments_survive() {
    let mut meta = full_meta();
    meta.unknown.insert(
        "future_meta".to_string(),
        toml::Value::String("kept".into()),
    );
    let mut file = sample()
        .with_meta(meta)
        .with_attachments(&[blob("a.bin", vec![1, 2, 3])]);
    file.attachments[0]
        .unknown
        .insert("future_att".to_string(), toml::Value::Integer(9));
    let text = to_string(&file).expect("serializes");
    let parsed = parse(&text).expect("parses");
    assert_eq!(parsed, file);
    assert_eq!(to_string(&parsed).expect("serializes"), text);
}

/// The three range keys of `meta` as the file stores them, in a fixed order.
fn range_keys(meta: &DesignMetadata) -> Vec<&'static str> {
    ["ri_min", "ri_max", "ri_range_source"]
        .into_iter()
        .filter(|key| meta.unknown.contains_key(*key))
        .collect()
}

#[test]
fn the_ri_range_choice_round_trips_through_the_file() {
    for choice in [
        RiRangeChoice::Off,
        RiRangeChoice::Designer {
            low: 1.7,
            high: Some(2.15),
        },
        RiRangeChoice::Designer {
            low: 1.63,
            high: None,
        },
        RiRangeChoice::Estimate,
    ] {
        let mut meta = full_meta();
        meta.set_ri_range_choice(choice);
        assert_eq!(meta.ri_range_choice(), choice);
        let text = to_string(&sample().with_meta(meta.clone())).expect("serializes");
        let parsed = parse(&text).expect("parses");
        assert_eq!(parsed.meta.ri_range_choice(), choice, "{choice:?}");
        assert_eq!(parsed.meta, meta);
        assert_eq!(to_string(&parsed).expect("serializes"), text);
    }
}

#[test]
fn the_three_keys_follow_the_choice() {
    let mut meta = DesignMetadata::default();
    assert_eq!(meta.ri_range_choice(), RiRangeChoice::Off);
    meta.set_ri_range_choice(RiRangeChoice::Designer {
        low: 1.54,
        high: Some(1.8),
    });
    assert_eq!(range_keys(&meta), ["ri_min", "ri_max", "ri_range_source"]);
    meta.set_ri_range_choice(RiRangeChoice::Designer {
        low: 1.54,
        high: None,
    });
    assert_eq!(range_keys(&meta), ["ri_min", "ri_range_source"]);
    // An estimate writes the source only, never a number, and drops the old numbers.
    meta.set_ri_range_choice(RiRangeChoice::Estimate);
    assert_eq!(range_keys(&meta), ["ri_range_source"]);
    assert_eq!(
        meta.unknown
            .get("ri_range_source")
            .and_then(toml::Value::as_str),
        Some("estimate")
    );
    meta.set_ri_range_choice(RiRangeChoice::Off);
    assert_eq!(range_keys(&meta), [] as [&str; 0]);
    assert!(meta.is_empty(), "Off leaves nothing behind");
}

#[test]
fn a_range_in_a_hand_written_or_older_file_reads_as_the_designers() {
    let mut meta = DesignMetadata::default();
    meta.unknown
        .insert("ri_min".to_string(), toml::Value::Float(1.6));
    assert_eq!(
        meta.ri_range_choice(),
        RiRangeChoice::Designer {
            low: 1.6,
            high: None
        },
        "no source key"
    );
    meta.unknown
        .insert("ri_max".to_string(), toml::Value::Integer(2));
    assert_eq!(
        meta.ri_range_choice(),
        RiRangeChoice::Designer {
            low: 1.6,
            high: Some(2.0)
        },
        "a whole number is read too"
    );
    meta.unknown.insert(
        "ri_range_source".to_string(),
        toml::Value::String("estimate".to_string()),
    );
    assert_eq!(meta.ri_range_choice(), RiRangeChoice::Estimate);
    let mut stray = DesignMetadata::default();
    stray
        .unknown
        .insert("ri_max".to_string(), toml::Value::Float(2.0));
    assert_eq!(stray.ri_range_choice(), RiRangeChoice::Off, "no low end");
}

#[test]
fn the_unknown_key_path_keeps_the_range_keys_as_read() {
    // A file with the three keys written by hand, read and written back as an older reader that
    // knows no accessor would: every key survives, in the same text.
    let mut meta = full_meta();
    meta.unknown
        .insert("ri_min".to_string(), toml::Value::Float(1.7));
    meta.unknown
        .insert("ri_max".to_string(), toml::Value::Float(2.15));
    meta.unknown.insert(
        "ri_range_source".to_string(),
        toml::Value::String("designer".to_string()),
    );
    let file = sample().with_meta(meta);
    let text = to_string(&file).expect("serializes");
    assert!(text.contains("ri_min = 1.7") && text.contains("ri_max = 2.15"));
    assert!(text.contains("ri_range_source = \"designer\""));
    let parsed = parse(&text).expect("parses");
    assert_eq!(parsed, file);
    assert_eq!(to_string(&parsed).expect("serializes"), text);
    assert_eq!(
        parsed.meta.ri_range_choice(),
        RiRangeChoice::Designer {
            low: 1.7,
            high: Some(2.15)
        }
    );
}

#[test]
fn malformed_ids_dates_and_tags_are_refused() {
    let bad = |edit: fn(&mut DesignMetadata)| {
        let mut meta = full_meta();
        edit(&mut meta);
        to_string(&sample().with_meta(meta))
    };
    assert!(bad(|m| m.id = "not-a-uuid".to_string()).is_err());
    assert!(bad(|m| m.created_at = "2026-10-02".to_string()).is_err());
    assert!(bad(|m| m.modified_at = "2026-13-02T00:00:00Z".to_string()).is_err());
    assert!(bad(|m| m.tags.push("  ".to_string())).is_err());
    assert!(is_iso8601_utc("2026-10-02T09:30:00Z"));
    assert!(is_iso8601_utc("2026-10-02T09:30:00.123456789Z"));
    assert!(!is_iso8601_utc("2026-10-02T09:30:00+02:00"));
    assert!(is_uuid(UUID) && !is_uuid("0b5f0a8e5a434d529c1f7c8f3a1e2d90"));
}

#[test]
fn binary_attachments_round_trip_with_every_byte_value() {
    let blobs = vec![
        AttachmentBlob {
            source_url: "https://example.org/booklet.pdf".to_string(),
            role: AttachmentRole::Pdf,
            ..blob("booklet.pdf", all_bytes())
        },
        blob("empty.bin", Vec::new()),
        blob("one.bin", vec![0xff]),
        blob("two.bin", vec![0xff, 0x00]),
    ];
    let text = to_string(&sample().with_attachments(&blobs)).expect("serializes");
    assert!(text.contains("mime_type = \"application/pdf\""));
    let parsed = parse(&text).expect("parses");
    assert_eq!(
        attachment_blobs(&parsed.attachments).expect("decodes"),
        blobs
    );
}

#[test]
fn a_sha256_mismatch_is_refused_on_read() {
    let text = to_string(&sample().with_attachments(&[blob("a.bin", vec![1, 2, 3, 4])]))
        .expect("serializes");
    // Same size, different bytes: AQIDBA== is 1,2,3,4; AQIDBQ== is 1,2,3,5.
    let damaged = text.replace("AQIDBA==", "AQIDBQ==");
    assert_ne!(damaged, text);
    match parse(&damaged) {
        Err(DesignFileError::Attachments(AttachmentsError::Entry {
            problem: AttachmentProblem::HashMismatch,
            ..
        })) => {}
        other => panic!("expected a hash mismatch, got {other:?}"),
    }
}

#[test]
fn a_size_mismatch_and_bad_base64_are_refused() {
    let text = to_string(&sample().with_attachments(&[blob("a.bin", vec![1, 2, 3, 4])]))
        .expect("serializes");
    let wrong_size = text.replace("size = 4", "size = 5");
    assert!(matches!(
        parse(&wrong_size),
        Err(DesignFileError::Attachments(AttachmentsError::Entry {
            problem: AttachmentProblem::SizeMismatch { .. },
            ..
        }))
    ));
    let bad_data = text.replace("AQIDBA==", "AQID*A==");
    assert!(matches!(
        parse(&bad_data),
        Err(DesignFileError::Attachments(AttachmentsError::Entry {
            problem: AttachmentProblem::BadEncoding,
            ..
        }))
    ));
}

#[test]
fn the_total_size_cap_is_enforced_when_writing_and_reading() {
    // Declared sizes are summed before anything is decoded, so the cap is exercised
    // without allocating 64 MiB.
    let half = MAX_ATTACHMENT_BYTES / 2;
    let sized = |sizes: [u64; 3]| {
        let mut file = sample().with_attachments(&[
            blob("a.bin", vec![1]),
            blob("b.bin", vec![2]),
            blob("c.bin", vec![3]),
        ]);
        for (table, size) in file.attachments.iter_mut().zip(sizes) {
            table.size = size;
        }
        file
    };
    let over = sized([half, half, 1]);
    assert!(matches!(
        to_string(&over),
        Err(DesignFileError::Attachments(
            AttachmentsError::TotalTooLarge { total }
        )) if total == MAX_ATTACHMENT_BYTES + 1
    ));
    let text = toml::to_string_pretty(&over).expect("raw serialization");
    assert!(matches!(
        parse(&text),
        Err(DesignFileError::Attachments(
            AttachmentsError::TotalTooLarge { .. }
        ))
    ));

    // Exactly at the cap passes the size check; only the (fake) size then disagrees
    // with the bytes.
    let at_cap = sized([half, half, 0]);
    assert!(matches!(
        validate_attachments(&at_cap.attachments),
        Err(AttachmentsError::Entry {
            problem: AttachmentProblem::SizeMismatch { .. },
            ..
        })
    ));

    // One attachment alone over the cap.
    let mut single = sample().with_attachments(&[blob("a.bin", vec![1])]);
    single.attachments[0].size = MAX_ATTACHMENT_BYTES + 1;
    assert!(validate_attachments(&single.attachments).is_err());
}

#[test]
fn duplicate_and_invalid_names_are_refused() {
    let dup = [blob("a.bin", vec![1]), blob("a.bin", vec![2])];
    assert!(matches!(
        to_string(&sample().with_attachments(&dup)),
        Err(DesignFileError::Attachments(AttachmentsError::Entry {
            problem: AttachmentProblem::DuplicateName,
            ..
        }))
    ));
    for name in ["", "dir/a.bin", "dir\\a.bin", "tab\there"] {
        assert!(
            to_string(&sample().with_attachments(&[blob(name, vec![1])])).is_err(),
            "{name:?}"
        );
    }
    let long = "n".repeat(MAX_ATTACHMENT_NAME_BYTES + 1);
    assert!(to_string(&sample().with_attachments(&[blob(&long, vec![1])])).is_err());
}

#[test]
fn output_with_meta_and_attachments_is_byte_identical_twice() {
    let make = || {
        sample()
            .with_meta(full_meta())
            .with_attachments(&[blob("a.bin", all_bytes()), blob("b.pdf", vec![5; 1000])])
    };
    let a = to_string(&make()).expect("serializes");
    let b = to_string(&make()).expect("serializes");
    assert_eq!(a, b);
    assert!(a.starts_with("format = \"pleochroma-design\"\nversion = 1\n"));
    assert!(!a.contains('\r'));
}

#[test]
fn base64_matches_the_rfc_vectors_and_refuses_loose_input() {
    use super::base64::{decode, encode};
    for (plain, coded) in [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg=="),
        ("fooba", "Zm9vYmE="),
        ("foobar", "Zm9vYmFy"),
    ] {
        assert_eq!(encode(plain.as_bytes()), coded);
        assert_eq!(decode(coded).as_deref(), Some(plain.as_bytes()));
    }
    for loose in [
        "Zg",
        "Zg=",
        "Zm9v\n",
        "Zm9v YmE=",
        "Zh==",
        "Zg==Zg==",
        "Zm-v",
        "=m9v",
        "AAAA====",
        "Zg==AAAA",
    ] {
        assert_eq!(decode(loose), None, "{loose:?}");
    }
    assert_eq!(decode(""), Some(Vec::new()));
}

/// The table-driven chunked encoder and decoder round-trip every length and byte pattern.
#[test]
fn base64_round_trips_every_length_and_byte_pattern() {
    use super::base64::{decode, encode};
    let bytes: Vec<u8> = (0..1000_u32)
        .map(|i| u8::try_from((i * 37 + i / 7) % 256).expect("below 256"))
        .collect();
    for len in 0..bytes.len() {
        let coded = encode(&bytes[..len]);
        assert_eq!(coded.len(), len.div_ceil(3) * 4);
        assert_eq!(decode(&coded).as_deref(), Some(&bytes[..len]), "{len}");
    }
}

/// An attachment role of a newer build is parked in `unknown` and written back as read,
/// not replaced by `other`.
#[test]
fn an_unknown_attachment_role_is_written_back_as_read() {
    let file = sample().with_attachments(&[blob("a.bin", vec![1, 2, 3])]);
    let text = to_string(&file).expect("serializes");
    assert!(text.contains("role = \"other\""), "{text}");
    let future = text.replacen("role = \"other\"", "role = \"hologram\"", 1);
    let parsed = parse(&future).expect("a role of a newer build does not fail the file");
    assert_eq!(parsed.attachments[0].role, AttachmentRole::Other);
    assert_eq!(
        parsed.attachments[0]
            .unknown
            .get("role")
            .and_then(toml::Value::as_str),
        Some("hologram")
    );
    let saved = to_string(&parsed).expect("serializes");
    assert!(saved.contains("role = \"hologram\""), "{saved}");
    assert!(!saved.contains("role = \"other\""), "{saved}");
    assert_eq!(saved.matches("role =").count(), 1);
    assert_eq!(parse(&saved).expect("parses"), parsed);
    assert_eq!(
        to_string(&parse(&saved).expect("parses")).expect("serializes"),
        saved
    );

    // A known role is read as itself and keeps nothing in `unknown`.
    let pdf = text.replacen("role = \"other\"", "role = \"pdf\"", 1);
    let parsed = parse(&pdf).expect("parses");
    assert_eq!(parsed.attachments[0].role, AttachmentRole::Pdf);
    assert!(parsed.attachments[0].unknown.is_empty());
    // An absent role reads as `other`.
    let none = text.replacen("role = \"other\"\n", "", 1);
    assert_eq!(
        parse(&none).expect("parses").attachments[0].role,
        AttachmentRole::Other
    );
}

/// The text of a file with one attachment, named `name` by editing the written text: the writer
/// refuses some names that the reader accepts.
fn text_with_attachment_named(name: &str) -> String {
    let text = to_string(&sample().with_attachments(&[blob("ok.pdf", vec![1])])).expect("writes");
    assert!(text.contains("name = \"ok.pdf\""), "{text}");
    text.replacen("name = \"ok.pdf\"", &format!("name = \"{name}\""), 1)
}

/// The writer refuses colons, trailing dots or spaces, `.`/`..`, device names and names
/// equal without regard to case; the reader keeps its old rules so an older file still opens.
#[test]
fn attachment_names_must_be_plain_file_names_unique_without_case() {
    for name in [
        "D:x.pdf",
        "x.pdf:stream",
        ".",
        "..",
        "name.",
        "name ",
        "NUL",
        "nul.txt",
        "CON.pdf",
        "Aux",
        "com1",
        "LPT9.txt",
    ] {
        assert!(
            matches!(
                to_string(&sample().with_attachments(&[blob(name, vec![1])])),
                Err(DesignFileError::Attachments(AttachmentsError::Entry {
                    problem: AttachmentProblem::NameInvalid,
                    ..
                }))
            ),
            "{name:?}"
        );
        // The reader keeps its old rules: a file that carries such a name still opens.
        let text = text_with_attachment_named(name);
        let parsed = parse(&text).unwrap_or_else(|e| panic!("{name:?} reads: {e}"));
        assert_eq!(parsed.attachments[0].name, name);
        let (_, blobs) = parse_verified(&text).expect("reads with its bytes");
        // The blob read from it carries the writable form of the name.
        assert_eq!(blobs[0].name, extraction_safe_name(name));
        assert_eq!(blobs[0].data, vec![1]);
    }
    // A path separator or a control character is refused in both directions.
    for name in ["a/b.pdf", "a\\\\b.pdf"] {
        let text = text_with_attachment_named(name);
        assert!(
            matches!(
                parse(&text),
                Err(DesignFileError::Attachments(AttachmentsError::Entry {
                    problem: AttachmentProblem::NameInvalid,
                    ..
                }))
            ),
            "{name:?}"
        );
    }
    for name in [
        "a.pdf",
        "console.pdf",
        "com10.txt",
        "COM.pdf",
        "lpt0",
        "nul_x.pdf",
    ] {
        assert!(
            to_string(&sample().with_attachments(&[blob(name, vec![1])])).is_ok(),
            "{name:?}"
        );
    }
    let same = [blob("A.pdf", vec![1]), blob("a.PDF", vec![2])];
    assert!(matches!(
        to_string(&sample().with_attachments(&same)),
        Err(DesignFileError::Attachments(AttachmentsError::Entry {
            problem: AttachmentProblem::DuplicateName,
            ..
        }))
    ));
    // Read: names that differ only in case are two names, so such a file still opens.
    let two = [blob("A.pdf", vec![1]), blob("B.pdf", vec![2])];
    let text = to_string(&sample().with_attachments(&two)).expect("writes");
    let text = text.replacen("name = \"B.pdf\"", "name = \"a.PDF\"", 1);
    let (_, blobs) = parse_verified(&text).expect("a file with A.pdf and a.PDF reads");
    assert_eq!(blobs.len(), 2);
    assert_eq!(blobs[1].name, "a (2).PDF");
    // An exact duplicate is refused on read too.
    let text = text.replacen("name = \"a.PDF\"", "name = \"A.pdf\"", 1);
    assert!(matches!(
        parse(&text),
        Err(DesignFileError::Attachments(AttachmentsError::Entry {
            problem: AttachmentProblem::DuplicateName,
            ..
        }))
    ));
}

/// `to_blob` compares the declared size with the data length before it decodes anything.
#[test]
fn a_declared_size_is_compared_with_the_data_length_before_decoding() {
    let mut table = AttachmentTable::from_blob(&blob("a.bin", vec![1, 2, 3, 4]));
    // The data is not base64 at all, but the mismatch is found from its length alone:
    // a decoding reader would answer BadEncoding.
    table.size = 1;
    table.data = "!!!!!!!!".to_string();
    observe::take();
    assert!(matches!(
        table.to_blob(),
        Err(AttachmentProblem::SizeMismatch {
            declared: 1,
            actual: 6
        })
    ));
    assert_eq!(
        observe::take(),
        [] as [(Work, Vec<u8>); 0],
        "nothing was decoded"
    );
    let mut table = AttachmentTable::from_blob(&blob("a.bin", vec![1, 2, 3, 4]));
    table.size = 4;
    table.data.push('A');
    assert_eq!(table.to_blob(), Err(AttachmentProblem::BadEncoding));
}

#[test]
fn the_writer_checks_the_attachment_lengths_without_decoding() {
    let mut file = sample().with_attachments(&[blob("a.bin", vec![1, 2, 3, 4])]);
    file.attachments[0].size = 40;
    assert!(matches!(
        to_string(&file),
        Err(DesignFileError::Attachments(AttachmentsError::Entry {
            problem: AttachmentProblem::SizeMismatch { .. },
            ..
        }))
    ));
    let mut file = sample().with_attachments(&[blob("a.bin", vec![1, 2, 3, 4])]);
    file.attachments[0].sha256 = "abc".to_string();
    assert!(matches!(
        to_string(&file),
        Err(DesignFileError::Attachments(AttachmentsError::Entry {
            problem: AttachmentProblem::BadHash,
            ..
        }))
    ));
}

/// The writer holds a hand-edited attachment table to its size and the shape of its hash only;
/// the reader decodes and hashes it.
#[test]
fn a_hand_edited_hash_is_written_but_refused_on_read() {
    let mut file = sample().with_attachments(&[blob("a.bin", vec![1, 2, 3, 4])]);
    file.attachments[0].sha256 = "0".repeat(64);
    let text = to_string(&file).expect("the writer checks the shape of the hash only");
    assert!(matches!(
        parse(&text),
        Err(DesignFileError::Attachments(AttachmentsError::Entry {
            problem: AttachmentProblem::HashMismatch,
            ..
        }))
    ));
    assert!(matches!(
        validate_extras(&file),
        Err(DesignFileError::Attachments(AttachmentsError::Entry {
            problem: AttachmentProblem::HashMismatch,
            ..
        }))
    ));
}

/// Padding is at most two characters: a run of four is not base64, whatever the size.
#[test]
fn a_run_of_padding_is_a_bad_encoding_not_a_size_mismatch() {
    let mut table = AttachmentTable::from_blob(&blob("a.bin", Vec::new()));
    table.data = "====".to_string();
    assert_eq!(table.to_blob(), Err(AttachmentProblem::BadEncoding));
}

/// Fails when a payload is encoded, decoded or hashed more or less often
/// than once in a phase that needs it, or at all in one that does not. The base64 texts are
/// written out by hand.
#[test]
fn each_attachment_is_processed_once_per_operation() {
    let (first, second): (&[u8], &[u8]) = (&[1, 2, 3, 4], &[9, 8, 7]);
    let blobs = [
        blob("a.bin", first.to_vec()),
        blob("b.bin", second.to_vec()),
    ];
    let expected = |work: &[(Work, &[u8])]| {
        let mut all: Vec<(Work, Vec<u8>)> = work
            .iter()
            .map(|&(work, input)| (work, input.to_vec()))
            .collect();
        all.sort();
        all
    };
    let build = expected(&[
        (Work::Encode, first),
        (Work::Encode, second),
        (Work::Digest, first),
        (Work::Digest, second),
    ]);
    let read = expected(&[
        (Work::Decode, b"AQIDBA==".as_slice()),
        (Work::Decode, b"CQgH".as_slice()),
        (Work::Digest, first),
        (Work::Digest, second),
    ]);
    let none = expected(&[]);

    observe::take();
    let file = sample().with_attachments(&blobs);
    assert_eq!(observe::take(), build, "blob-to-table construction");

    let text = to_string(&file).expect("serializes");
    assert_eq!(observe::take(), none, "serializing the tables");

    validate_without_attachments(&file).expect("valid");
    parse_structure(&text).expect("parses");
    assert_eq!(observe::take(), none, "a structure-only call");

    let (_, got) = parse_verified(&text).expect("parses");
    assert_eq!(observe::take(), read, "parse_verified");
    assert_eq!(got, blobs);

    parse(&text).expect("parses");
    assert_eq!(observe::take(), read, "parse");

    validate_without_attachments(&file).expect("valid");
    let got = attachment_blobs(&file.attachments).expect("decodes");
    assert_eq!(
        observe::take(),
        read,
        "structure check then attachment_blobs, the path of design_from_file"
    );
    assert_eq!(got, blobs);
}

#[test]
fn parse_verified_returns_the_blobs_of_one_pass() {
    let blobs = vec![
        AttachmentBlob {
            role: AttachmentRole::Pdf,
            ..blob("booklet.pdf", all_bytes())
        },
        blob("empty.bin", Vec::new()),
    ];
    let text = to_string(&sample().with_attachments(&blobs)).expect("serializes");
    let (file, got) = parse_verified(&text).expect("parses");
    assert_eq!(got, blobs);
    assert_eq!(file, parse(&text).expect("parses"));
    assert_eq!(attachment_blobs(&file.attachments).expect("decodes"), blobs);

    // A damaged attachment is refused by both readers.
    let damaged = to_string(&sample().with_attachments(&[blob("a.bin", vec![1, 2, 3, 4])]))
        .expect("serializes")
        .replace("AQIDBA==", "AQIDBQ==");
    assert!(parse_verified(&damaged).is_err());
    assert!(parse(&damaged).is_err());
}
