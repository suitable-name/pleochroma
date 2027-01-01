//! Tests of the shared privacy rules.

use super::*;
use std::{cell::RefCell, collections::VecDeque, fs, rc::Rc};

#[test]
fn a_private_text_finding_names_the_place_and_never_the_text() {
    // Seeded with a unique marker too: one shared finding serves both harnesses.
    let marker = vec!["zq7marker9x".to_owned()];
    let seeded = finding(&marker, "C:/Users/ZQ7MARKER9X/a.png", "the main window").unwrap();
    assert_eq!(seeded, "private text in the main window");
    let words = vec!["secretname".to_owned()];
    let text = "Saved to C:/Users/SecretName/design.asc";
    let detail = finding(&words, text, "the Help window").unwrap();
    assert_eq!(detail, "private text in the Help window");
    let lower = detail.to_lowercase();
    assert!(
        !lower.contains("secretname") && !lower.contains("design.asc"),
        "{detail}"
    );
    assert_eq!(finding(&words, "Nothing private here", "a toast"), None);
    assert_eq!(first_private(&words, text), Some("secretname"));
}

#[test]
fn the_debug_log_masks_a_private_text_in_every_pointer_field() {
    let words = vec!["zq7marker9x".to_owned()];
    assert_eq!(masked(&words, "C:/Users/ZQ7Marker9X/a.asc"), MASKED);
    assert_eq!(masked(&words, "delta -120"), "delta -120");
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("tutorial_videos")
        .join("debug_log.rs");
    let source = fs::read_to_string(path).expect("the debug log source");
    assert!(source.contains("let detail = self.mask(detail);"));
    assert!(!source.contains("detail: detail.to_owned()"));
}

#[test]
fn a_private_text_is_remembered_and_never_named() {
    let finding = "private text in the Help window";
    let answers = Rc::new(RefCell::new(VecDeque::from([
        Ok(()),
        Err(finding.to_owned()),
        Ok(()),
    ])));
    let asked = Rc::new(RefCell::new(0));
    let guard = ScreenGuard::new({
        let asked = Rc::clone(&asked);
        move || {
            *asked.borrow_mut() += 1;
            answers.borrow_mut().pop_front().unwrap_or(Ok(()))
        }
    });
    assert_eq!(guard.explain("x".to_owned()), "x");
    assert_eq!(guard.texts(), [] as [String; 0]);
    assert_eq!(guard.explain("x".to_owned()), "x");
    assert_eq!(guard.texts(), [PRIVATE_ON_SCREEN]);
    assert_eq!(guard.check(), Err(finding.to_owned()));
    assert_eq!(
        guard.explain("the forbidden text \"private text on screen\" is visible".to_owned()),
        finding
    );
    assert_eq!(*asked.borrow(), 2);
}

/// One run of an action under the guard.
struct Guarded {
    /// The look (from 1) that finds private text; 0 for none.
    failing_look: usize,
    action: Result<u8, String>,
    expected: Result<u8, String>,
    order: &'static [&'static str],
}

#[test]
fn a_debug_run_looks_before_and_after_each_action() {
    let finding = || Err::<u8, _>("private text in the main window".to_owned());
    let ffmpeg = || Err::<u8, _>("ffmpeg".to_owned());
    let case = |failing_look, action, expected, order| Guarded {
        failing_look,
        action,
        expected,
        order,
    };
    let cases = [
        case(0, Ok(7), Ok(7), &["look", "act", "look"][..]),
        case(1, Ok(7), finding(), &["look"][..]),
        case(2, Ok(7), finding(), &["look", "act", "look"][..]),
        case(0, ffmpeg(), ffmpeg(), &["look", "act"][..]),
    ];
    for Guarded {
        failing_look,
        action,
        expected,
        order,
    } in cases
    {
        let log = Rc::new(RefCell::new(Vec::new()));
        let guard = ScreenGuard::new({
            let log = Rc::clone(&log);
            move || {
                log.borrow_mut().push("look");
                let looks = log.borrow().iter().filter(|word| **word == "look").count();
                if looks == failing_look {
                    Err("private text in the main window".to_owned())
                } else {
                    Ok(())
                }
            }
        });
        let seen = guard.around(|| {
            log.borrow_mut().push("act");
            action
        });
        assert_eq!(seen, expected, "look {failing_look}");
        assert_eq!(log.borrow().as_slice(), order, "look {failing_look}");
    }
}

#[test]
fn an_ip_address_is_private_text() {
    let moved = crate::bridge::remote::rediscover::moved_status(
        "Render Server",
        &["192.168.1.40:7878".to_owned()],
    );
    let cases = [
        (moved.as_str(), true),
        ("Connected to 10.0.0.5:7878", true),
        ("[2001:db8::7]:7878", true),
        ("fe80::1%eth0", true),
        ("10.0.0.5:", true),
        ("127.0.0.1:1 does not answer", false),
        ("[::1]:80", false),
        ("0.0.0.0:7878", false),
        ("Version 0.13.0", false),
        ("12:30:45", false),
        ("std::fs::read", false),
        ("1.2.3.4.5", false),
        ("", false),
    ];
    for (text, private) in cases {
        assert_eq!(names_an_address(text), private, "{text:?}");
        assert_eq!(
            finding(&[], text, "a toast"),
            private.then(|| "private text in a toast".to_owned()),
            "{text:?}"
        );
    }
    assert_eq!(masked(&[], "10.0.0.5"), MASKED);
    assert_eq!(masked(&[], "delta -120"), "delta -120");
    assert_eq!(first_private(&[], "10.0.0.5"), None);
    assert_eq!(
        safe_text(&["attic".into()], "Attic Box", "a toast"),
        "private text in a toast"
    );
}

#[test]
fn an_address_beside_its_label_is_private_in_each_output() {
    for text in [
        "Host:192.0.2.7",
        "Host:192.0.2.7:7878",
        "Host:192.0.2.7:7878:",
        "Network_Host:2001:db8::7.",
        "Network_Host:[2001:db8::7]:7878",
        "2001:db8::7: unreachable",
        "Host:2001:db8::7:",
        "fe80::1%eth0: timeout",
        "Peer:fe80::1%eth0",
        "Peer:fe80::1%eth0: timeout",
        "Peer:::ffff:192.0.2.7",
        "Peer::192.0.2.7",
        "Network:Host:192.0.2.7",
    ] {
        assert!(names_an_address(text), "{text}");
        assert_eq!(
            finding(&[], text, "an overlay").as_deref(),
            Some("private text in an overlay"),
            "{text}"
        );
        assert_eq!(masked(&[], text), MASKED, "{text}");
        assert_eq!(
            safe_text(&[], text, "an overlay"),
            "private text in an overlay",
            "{text}"
        );
    }
}

#[test]
fn labels_do_not_expose_a_subset_of_an_address_or_accept_an_invalid_suffix() {
    for text in [
        "Host:127.0.0.1:7878",
        "Host:0.0.0.0",
        "Host:::1",
        "Host:::",
        "Host:[::1]:7878",
        "::1:",
        ":::",
        "Version:0.13.0",
        "Clock:12:30:45",
        "std::fs::read",
        "Host:192.0.2.7.5",
        "Host:192.0.2.7:65536",
        "Host:192.0.2.7:bad",
        "Host:192.0.2.7%eth0",
        "Host:2001:db8::7:badport",
        "Host:fe80::1%",
        "Host:fe80::1%eth0:bad",
        "face:2001:db8::7:badport",
        "fffff:2001:db8::7",
        "2001:db8:::192.0.2.7",
    ] {
        assert!(!names_an_address(text), "{text}");
        assert_eq!(finding(&[], text, "an overlay"), None, "{text}");
        assert_eq!(masked(&[], text), text, "{text}");
        assert_eq!(safe_text(&[], text, "an overlay"), text, "{text}");
    }

    let malformed = format!("{}2001:db8::7", "cafebabe:".repeat(4096));
    assert!(!names_an_address(&malformed));
    let labelled = format!("{}192.0.2.7", "Network:".repeat(4096));
    assert!(names_an_address(&labelled));
}

#[test]
fn a_debug_printed_profile_path_is_replaced() {
    let root = Path::new(r"C:\Users\Name\AppData\Local\Temp\run-1");
    let path = r"C:\Users\Name\AppData\Local\Temp\run-1\a.sqlite";
    let slashed = path.replace('\\', "/");
    let replaced = [
        format!("cannot open {path}"),
        format!("cannot open {path:?}"),
        format!("cannot open {slashed}"),
        format!("{:?}", format!("{path:?}")),
        format!("{path} and {slashed}"),
    ];
    for (at, text) in replaced.iter().enumerate() {
        let cleaned = folder_replaced(text, root, "<profile>");
        let expected = if at == 4 { 2 } else { 1 };
        assert_eq!(cleaned.matches("<profile>").count(), expected, "{cleaned}");
        assert!(!cleaned.contains("Name"), "{cleaned}");
    }
    assert_eq!(
        folder_replaced("nothing to hide", root, "<profile>"),
        "nothing to hide"
    );
    assert_eq!(folder_replaced(path, Path::new(""), "<profile>"), path);
}

#[test]
fn the_report_names_no_home_folder() {
    let home = PathBuf::from(r"C:\Users\Name");
    let temp = PathBuf::from(r"C:\Users\Name\AppData\Local\Temp");
    let forms = spellings(&home);
    assert_eq!(forms.len(), 4);
    assert_eq!(forms[0], r"C:\\\\Users\\\\Name");
    assert_eq!(forms[1], r"C:\\Users\\Name");
    assert!(forms.contains(&r"C:\Users\Name".to_owned()));
    assert!(forms.contains(&"C:/Users/Name".to_owned()));
    assert_eq!(spellings(Path::new("/home/name")), ["/home/name"]);
    assert_eq!(spellings(Path::new("")), [] as [String; 0]);

    let plain = r"C:\Users\Name\a.png";
    let quoted = format!("{:?}", Path::new(plain));
    let json = serde_json::to_string(&quoted).expect("encode a report value");
    let homes = [home, temp];
    for text in [plain, "C:/Users/Name/a.png", quoted.as_str(), json.as_str()] {
        let cleaned = scrubbed(text, &homes);
        assert!(
            cleaned.contains("<home>") && !cleaned.contains("Name"),
            "{cleaned}"
        );
    }

    let cleaned_json = scrubbed(&json, &homes);
    let parsed =
        serde_json::from_str::<String>(&cleaned_json).expect("the cleaned report remains JSON");
    assert_eq!(parsed, format!("{:?}", Path::new(r"<home>\a.png")));
    let nested = Path::new(r"C:\Users\Name\AppData\Local\Temp\a.png");
    assert_eq!(
        scrubbed(nested.to_str().expect("fixture path"), &homes),
        r"<home>\a.png"
    );
    let nested_json = serde_json::to_string(&format!("{nested:?}")).expect("encode a report value");
    let cleaned_nested = scrubbed(&nested_json, &homes);
    assert_eq!(
        serde_json::from_str::<String>(&cleaned_nested).expect("parse the cleaned nested path"),
        format!("{:?}", Path::new(r"<home>\a.png")),
    );
    assert_eq!(
        scrubbed("the rest of the report", &homes),
        "the rest of the report"
    );
    assert_eq!(scrubbed(plain, &[]), plain);
}

#[test]
fn the_report_line_never_holds_the_library_path() {
    let variable = "PLEOCHROMA_HARNESS_LIBRARY";
    let copied = "library: a copy of the library named by PLEOCHROMA_HARNESS_LIBRARY (opened \
                  read-only for one snapshot and never written)";
    assert_eq!(library_line(variable, true, None), copied);
    assert_eq!(library_line(variable, true, Some("n")), copied);
    assert_eq!(
        library_line(variable, false, Some(&no_file_note(variable))),
        "library: the fixture library (PLEOCHROMA_HARNESS_LIBRARY names no file; the fixture \
         library is used instead)"
    );
    assert_eq!(
        library_line(variable, false, None),
        "library: the fixture library (PLEOCHROMA_HARNESS_LIBRARY is not set)"
    );
}

#[test]
fn the_owners_words_are_collected_once() {
    let names = [
        Some(" Niko ".into()),
        Some("niko".into()),
        Some("ab".into()),
        None,
        Some("Anna".into()),
    ];
    let fragments = [r"\users\", "/users/", "/home/", r"appdata\"];
    assert_eq!(
        owner_words_from(&names, "Pleochroma-UI-Screens"),
        [
            fragments.as_slice(),
            &["pleochroma-ui-screens", "niko", "anna"]
        ]
        .concat(),
    );
    assert_eq!(owner_words_from(&[], ""), fragments);
}
