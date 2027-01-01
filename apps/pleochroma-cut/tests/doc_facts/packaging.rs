//! What the packaging scripts declare to a system agrees with what the code writes.

use pleochroma_cut_test_support::{app_source, markdown::Page};
use pleochroma_formats::native::design::{
    DESIGN_EXTENSION, DESIGN_FILE_DESCRIPTION, DESIGN_MIME_TYPE,
};
use pleochroma_rules::flat;

/// The script that builds the macOS bundle.
const MAC_SCRIPT: &str = include_str!("../../../../scripts/package-macos.sh");

/// The bundle's `Info.plist` as the script writes it, without the white space between its tags.
fn info_plist() -> String {
    let (_, rest) = MAC_SCRIPT
        .split_once("<<PLIST")
        .expect("the script writes the list");
    rest.lines()
        .skip(1)
        .take_while(|line| *line != "PLIST")
        .map(str::trim)
        .collect()
}

/// What follows the key `key`.
fn after<'a>(plist: &'a str, key: &str) -> Option<&'a str> {
    plist
        .split_once(&format!("<key>{key}</key>"))
        .map(|(_, rest)| rest)
}

/// The text of the string that is the value of `key`.
fn string_of<'a>(plist: &'a str, key: &str) -> Option<&'a str> {
    after(plist, key)?
        .strip_prefix("<string>")?
        .split_once("</string>")
        .map(|(value, _)| value)
}

/// The extensions of the document types of the rank `Alternate`.
fn alternate_extensions(plist: &str) -> Vec<String> {
    let (documents, _) = after(plist, "CFBundleDocumentTypes")
        .and_then(|rest| rest.split_once("</dict></array>"))
        .expect("the bundle declares document types");
    documents
        .split("</dict><dict>")
        .filter(|document| string_of(document, "LSHandlerRank") == Some("Alternate"))
        .filter_map(|document| after(document, "CFBundleTypeExtensions"))
        .filter_map(|rest| rest.strip_prefix("<array>"))
        .filter_map(|rest| rest.split_once("</array>"))
        .flat_map(|(entries, _)| entries.split("</string>"))
        .filter_map(|entry| entry.strip_prefix("<string>"))
        .map(|extension| format!(".{extension}"))
        .collect()
}

#[test]
fn the_file_type_note_is_true_for_the_mac_bundle() {
    let plist = info_plist();
    let page = Page::open("docs/file-association.md");
    let section = page.section("macOS");
    for said in ["`.psdd`", "double-click then opens the design"] {
        assert!(section.contains(said), "{said}: {section}");
    }

    let (_, offered) = section
        .split_once("offers the program for ")
        .expect("the section says what the program is offered for");
    let (offered, _) = offered
        .split_once(" under **Open With**")
        .expect("the files are offered under Open With");
    let named: Vec<String> = offered
        .split('`')
        .filter(|part| part.starts_with('.'))
        .map(str::to_owned)
        .collect();
    assert_eq!(named, alternate_extensions(&plist));

    let name = string_of(&plist, "CFBundleName").expect("the bundle has a name");
    let command = format!("open -n -a \"{name}\" --args");
    assert!(section.contains(&command), "{command}: {section}");

    for heading in ["Windows", "Linux", "macOS"] {
        assert!(!page.section(heading).is_empty(), "{heading}");
    }
    for said in [
        "So does the macOS app bundle",
        "On Windows and Linux there is no single-instance forwarding",
    ] {
        assert!(page.flat().contains(said), "{said}");
    }
}

#[test]
fn the_module_says_where_the_file_comes_from() {
    let text = app_source::read("src/gui/startup_file.rs");
    let doc: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix("//!"))
        .collect();
    let doc = flat(&doc.join(" "));
    for said in [
        "On Windows and Linux an \"open with\" or a double-click does this too",
        "macOS sends a message instead, which `macos_open` receives",
        "On Windows and Linux a second launch does not forward its file",
    ] {
        assert!(doc.contains(said), "{said}: {doc}");
    }
    assert!(app_source::app_root().join("src/gui/macos_open.rs").is_file());
}

#[test]
fn the_mac_bundle_declares_the_design_type() {
    let plist = info_plist();

    let exported = after(&plist, "UTExportedTypeDeclarations").expect("a type is declared");
    let identifier = string_of(exported, "UTTypeIdentifier").expect("the type has a name");
    assert_eq!(
        string_of(exported, "UTTypeDescription"),
        Some(DESIGN_FILE_DESCRIPTION)
    );
    let (tags, _) = after(exported, "UTTypeTagSpecification")
        .and_then(|rest| rest.split_once("</dict>"))
        .expect("the type has tags");
    for tag in [DESIGN_EXTENSION, DESIGN_MIME_TYPE] {
        assert!(tags.contains(&format!("<string>{tag}</string>")), "{tag}");
    }

    let (documents, _) = after(&plist, "CFBundleDocumentTypes")
        .and_then(|rest| rest.strip_prefix("<array><dict>"))
        .and_then(|rest| rest.split_once("</dict></array>"))
        .expect("the bundle declares document types");
    let documents: Vec<&str> = documents.split("</dict><dict>").collect();
    let [own, others] = documents.as_slice() else {
        panic!("two document types, not {documents:?}");
    };

    assert_eq!(string_of(own, "LSHandlerRank"), Some("Owner"));
    assert_eq!(string_of(own, "CFBundleTypeRole"), Some("Editor"));
    let content = format!("<array><string>{identifier}</string></array>");
    assert!(after(own, "LSItemContentTypes").is_some_and(|rest| rest.starts_with(&content)));

    assert_eq!(string_of(others, "LSHandlerRank"), Some("Alternate"));
    assert_eq!(string_of(others, "CFBundleTypeRole"), Some("Viewer"));
    assert!(after(others, "CFBundleTypeExtensions").is_some_and(|rest| {
        rest.starts_with(
            "<array><string>asc</string><string>gem</string><string>gcs</string></array>",
        )
    }));
}
