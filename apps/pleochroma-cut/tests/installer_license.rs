//! Source checks for the Windows installer and the Store package that run on any test host.

use pleochroma_cut_test_support::markdown::Page;
use pleochroma_formats::native::design::{
    DESIGN_EXTENSION, DESIGN_EXTENSION_DOTTED, DESIGN_FILE_DESCRIPTION, DESIGN_MIME_TYPE,
};
use std::{collections::BTreeSet, fs, path::Path};

const CRATE_LICENSE: &str = include_str!("../LICENSE");
const LICENSE_RTF: &str = include_str!("../wix/License.rtf");
const WIX: &str = include_str!("../wix/main.wxs");
const LICENSE_SOURCE: &str = r"wix\License.rtf";
const PUBLISHER_VARIABLE: &str = "$(var.PleochromaManufacturer)";
const UPGRADE_CODE: &str = "42ECAA9E-4CB2-4663-90DB-92CF7480DF83";
const PRODUCT_NAME: &str = "Pleochroma Cut";
const UAP3_NAMESPACE: &str = "http://schemas.microsoft.com/appx/manifest/uap/windows10/3";
const FILE_TYPE_CATEGORY: &str = "windows.fileTypeAssociation";
/// The characters of Windows-1252 outside ASCII and Latin-1.
const CP1252_EXTRA: &str = "€‚ƒ„…†‡ˆ‰Š‹ŒŽ‘’“”•–—˜™š›œžŸ";

fn normalized_words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn canonical_license() -> (String, Vec<String>) {
    let license = CRATE_LICENSE.replace("\r\n", "\n");
    let mut paragraphs = license.trim_end().split("\n\n");
    assert_eq!(paragraphs.next(), Some("MIT License"));
    let copyright = paragraphs.next().expect("MIT copyright line").to_owned();
    (copyright, paragraphs.map(normalized_words).collect())
}

fn rtf_license(rtf: &str) -> Option<(&str, Vec<String>)> {
    // The setup copy uses plain ASCII paragraphs with one font switch in the disclaimer.
    let (_, body) = rtf
        .strip_prefix(r"{\rtf1")?
        .split_once(r"\pard\sa180\fs24\lang9 ")?;
    let body = body.trim_end_matches(['\r', '\n']).strip_suffix('\0')?;
    let body = body.trim_end().strip_suffix('}')?.trim_end();
    let body = body.strip_suffix(r"\par")?;
    let (copyright, terms) = body.split_once(r"\par")?;
    let terms = terms.split(r"\par").map(|paragraph| {
        let paragraph = paragraph.trim();
        let text = paragraph
            .strip_prefix(r"\f1 ")
            .and_then(|text| text.strip_suffix(r"\f0"))
            .unwrap_or(paragraph);
        normalized_words(text)
    });
    Some((copyright, terms.collect()))
}

fn without_xml_comments(mut xml: &str) -> Option<String> {
    let mut active = String::new();
    while let Some((before, comment)) = xml.split_once("<!--") {
        active.push_str(before);
        (_, xml) = comment.split_once("-->")?;
    }
    active.push_str(xml);
    Some(active)
}

// Read opening tags in this WiX template. Match the complete element name.
fn tags<'a>(xml: &'a str, name: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
    xml.match_indices('<').filter_map(move |(start, _)| {
        let rest = xml[start + 1..].strip_prefix(name)?;
        if !rest.starts_with(char::is_whitespace) {
            return None;
        }
        rest.split_once('>')
    })
}

fn attribute<'a>(mut tag: &'a str, name: &str) -> Option<&'a str> {
    while let Some((key, value)) = tag.split_once('=') {
        let value = value.trim_start();
        let quote = value.chars().next()?;
        if !matches!(quote, '\'' | '"') {
            return None;
        }
        let (value, rest) = value.strip_prefix(quote)?.split_once(quote)?;
        if key.trim() == name {
            return Some(value);
        }
        tag = rest;
    }
    None
}

fn verify_installer(wix: &str) -> Result<(), &'static str> {
    let wix = without_xml_comments(wix).ok_or("WiX comments")?;
    let mut publishers = wix
        .split("<?define")
        .skip(1)
        .filter_map(|directive| directive.split_once("?>"))
        .filter_map(|(directive, _)| directive.split_once('='))
        .filter(|(name, _)| name.trim() == "PleochromaManufacturer");
    if !matches!(publishers.next(), Some((_, value)) if value.trim() == r#""Niklas Gussek""#)
        || publishers.next().is_some()
    {
        return Err("shared manufacturer definition");
    }

    let (product, _) = tags(&wix, "Product").next().ok_or("Product tag")?;
    if attribute(product, "Manufacturer") != Some(PUBLISHER_VARIABLE) {
        return Err("Product manufacturer");
    }
    if attribute(product, "UpgradeCode") != Some(UPGRADE_CODE) {
        return Err("Product upgrade code");
    }
    let (package, _) = tags(&wix, "Package").next().ok_or("Package tag")?;
    if attribute(package, "Manufacturer") != Some(PUBLISHER_VARIABLE) {
        return Err("Package manufacturer");
    }

    let (_, component) = tags(&wix, "Component")
        .find(|(tag, _)| attribute(tag, "Id") == Some("License"))
        .ok_or("License component")?;
    let (component, _) = component
        .split_once("</Component>")
        .ok_or("License component")?;
    if !tags(component, "File").any(|(tag, _)| {
        attribute(tag, "Id") == Some("LicenseFile")
            && attribute(tag, "Source") == Some(LICENSE_SOURCE)
    }) {
        return Err("installed license source");
    }
    if !tags(&wix, "ComponentRef").any(|(tag, _)| attribute(tag, "Id") == Some("License")) {
        return Err("installed license component reference");
    }
    if !tags(&wix, "WixVariable").any(|(tag, _)| {
        attribute(tag, "Id") == Some("WixUILicenseRtf")
            && attribute(tag, "Value") == Some(LICENSE_SOURCE)
    }) {
        return Err("setup license dialog source");
    }
    Ok(())
}

/// The body of the `WiX` component with the id `id`.
fn component<'a>(wix: &'a str, id: &str) -> Option<&'a str> {
    let (_, rest) = tags(wix, "Component").find(|(tag, _)| attribute(tag, "Id") == Some(id))?;
    rest.split_once("</Component>").map(|(body, _)| body)
}

/// The value of the `WiX` property with the id `id`.
fn property<'a>(wix: &'a str, id: &str) -> Option<&'a str> {
    tags(wix, "Property")
        .find(|(tag, _)| attribute(tag, "Id") == Some(id))
        .and_then(|(tag, _)| attribute(tag, "Value"))
}

fn verify_start_menu(wix: &str) -> Result<(), &'static str> {
    let body = component(wix, "StartMenu").unwrap_or_default();
    if !tags(body, "Shortcut").any(|(tag, _)| {
        attribute(tag, "Target") == Some("[#exe0]")
            && attribute(tag, "Name") == Some(PRODUCT_NAME)
            && attribute(tag, "Icon") == Some("ProductICO")
    }) {
        return Err("Start menu shortcut");
    }
    if !tags(body, "RegistryValue").any(|(tag, _)| {
        attribute(tag, "Root") == Some("HKCU") && attribute(tag, "KeyPath") == Some("yes")
    }) {
        return Err("Start menu key path");
    }
    if !tags(wix, "ComponentRef").any(|(tag, _)| attribute(tag, "Id") == Some("StartMenu")) {
        return Err("Start menu component reference");
    }
    Ok(())
}

fn verify_registration(wix: &str) -> Result<(), &'static str> {
    if !tags(wix, "ProgId")
        .any(|(tag, _)| attribute(tag, "Description") == Some(DESIGN_FILE_DESCRIPTION))
    {
        return Err("design file type");
    }
    if !tags(wix, "Extension").any(|(tag, _)| {
        attribute(tag, "Id") == Some(DESIGN_EXTENSION)
            && attribute(tag, "ContentType") == Some(DESIGN_MIME_TYPE)
    }) {
        return Err("design file extension");
    }
    if !tags(wix, "Verb").any(|(tag, _)| {
        attribute(tag, "Argument") == Some(r#""%1""#)
            && attribute(tag, "TargetFile") == Some("exe0")
    }) {
        return Err("design open command");
    }
    Ok(())
}

/// Whether the installer makes a desktop program of the app.
fn verify_desktop_program(wix: &str) -> Result<(), &'static str> {
    let wix = without_xml_comments(wix).ok_or("WiX comments")?;
    let (product, _) = tags(&wix, "Product").next().ok_or("Product name")?;
    if attribute(product, "Name") != Some(PRODUCT_NAME) {
        return Err("Product name");
    }
    verify_start_menu(&wix)?;
    verify_registration(&wix)?;
    let icon = property(&wix, "ARPPRODUCTICON").ok_or("product icon")?;
    if !tags(&wix, "Icon").any(|(tag, _)| attribute(tag, "Id") == Some(icon)) {
        return Err("product icon");
    }
    if property(&wix, "ARPHELPLINK") != Some(env!("CARGO_PKG_HOMEPAGE")) {
        return Err("help link");
    }
    if !tags(&wix, "Feature").any(|(tag, _)| {
        attribute(tag, "Id") == Some("Environment") && attribute(tag, "Level") == Some("2")
    }) {
        return Err("PATH feature");
    }
    Ok(())
}

#[test]
fn the_installer_makes_a_start_menu_entry_and_registers_designs() {
    assert_eq!(verify_desktop_program(WIX), Ok(()));
}

#[test]
fn the_installer_checks_notice_each_missing_part() {
    for (from, to, reason) in [
        ("Name='Pleochroma Cut'", "Name='pleochroma-cut'", "Product name"),
        (
            "Target='[#exe0]'",
            "Target='[#exe1]'",
            "Start menu shortcut",
        ),
        ("Root='HKCU'", "Root='HKLM'", "Start menu key path"),
        (
            "<ComponentRef Id='StartMenu'/>",
            "<!--<ComponentRef Id='StartMenu'/>-->",
            "Start menu component reference",
        ),
        (
            "Description='Pleochroma design file'",
            "Description='Design'",
            "design file type",
        ),
        (
            "application/vnd.pleochroma.design+toml",
            "text/plain",
            "design file extension",
        ),
        (
            r#"Argument='"%1"'"#,
            "Argument='%1'",
            "design open command",
        ),
        ("Value='ProductICO'", "Value='Other'", "product icon"),
        (
            "https://pleochroma.com",
            "https://docs.rs/pleochroma-cut",
            "help link",
        ),
        ("Level='2'", "Level='1'", "PATH feature"),
    ] {
        let changed = WIX.replacen(from, to, 1);
        assert_ne!(changed, WIX, "{from}");
        assert_eq!(verify_desktop_program(&changed), Err(reason), "{from}");
    }
    let open = format!("{WIX}<!-- ");
    assert_eq!(verify_desktop_program(&open), Err("WiX comments"));
}

#[test]
fn the_installer_icon_is_in_the_tree() {
    let wix = without_xml_comments(WIX).expect("closed comments");
    let app = Path::new(env!("CARGO_MANIFEST_DIR"));
    let id = property(&wix, "ARPPRODUCTICON").expect("the product icon property");
    let icon = tags(&wix, "Icon")
        .find(|(tag, _)| attribute(tag, "Id") == Some(id))
        .and_then(|(tag, _)| attribute(tag, "SourceFile"))
        .expect("the icon file");
    let sources = tags(&wix, "File")
        .filter_map(|(tag, _)| attribute(tag, "Source"))
        .filter(|source| source.starts_with(r"wix\") || source.starts_with(r"..\"));
    for source in std::iter::once(icon).chain(sources) {
        assert!(app.join(source.replace('\\', "/")).is_file(), "{source}");
    }
    let bytes = fs::read(app.join(icon.replace('\\', "/"))).expect("the icon is readable");
    assert!(bytes.starts_with(&[0, 0, 1, 0]), "{icon}");
}

/// Whether the MSI database can hold every character of `value`.
fn storable(value: &str) -> bool {
    value
        .chars()
        .all(|c| c.is_ascii() || ('\u{a0}'..='\u{ff}').contains(&c) || CP1252_EXTRA.contains(c))
}

#[test]
fn the_installer_source_is_declared_as_the_utf_8_it_is() {
    assert!(WIX.starts_with("<?xml version='1.0' encoding='utf-8'?>"));
    assert!(!WIX.contains("windows-1252"));
    let wix = without_xml_comments(WIX).expect("closed comments");
    let (product, _) = tags(&wix, "Product").next().expect("Product tag");
    let (package, _) = tags(&wix, "Package").next().expect("Package tag");
    assert_eq!(attribute(product, "Codepage"), Some("1252"));
    assert_eq!(attribute(package, "SummaryCodepage"), Some("1252"));
    for tag in [product, package] {
        for name in ["Name", "Description", "Keywords", "Manufacturer"] {
            if let Some(value) = attribute(tag, name) {
                assert!(storable(value), "{name}: {value}");
            }
        }
    }
}

#[test]
fn a_character_the_msi_cannot_store_is_noticed() {
    for (value, expected) in [
        ("Pleochroma Cut", true),
        ("Schliff für Edelsteine", true),
        ("Pleochroma \u{2014} Cut", true),
        ("\u{85}", false),
        ("\u{6f22}", false),
    ] {
        assert_eq!(storable(value), expected, "{value:?}");
    }
    assert_eq!(CP1252_EXTRA.chars().count(), 27);
}

/// The `Name` of the element `element` with the id `id`.
fn name_of<'a>(wix: &'a str, element: &'a str, id: &str) -> Option<&'a str> {
    tags(wix, element)
        .find(|(tag, _)| attribute(tag, "Id") == Some(id))
        .and_then(|(tag, _)| attribute(tag, "Name"))
}

/// The first `reg` block of the Windows section of the page, as flat text.
fn registry_block(page: &Page) -> String {
    let section = page.section("Windows");
    let (_, block) = section.split_once("```reg").expect("a reg block");
    let (block, _) = block.split_once("```").expect("the end of the reg block");
    block.to_owned()
}

#[test]
fn the_file_type_note_agrees_with_the_installer() {
    let wix = without_xml_comments(WIX).expect("closed comments");
    let path = format!(
        r"C:\Program Files\{}\{}\{}",
        name_of(&wix, "Directory", "APPLICATIONFOLDER").expect("the program folder"),
        name_of(&wix, "Directory", "Bin").expect("the bin folder"),
        name_of(&wix, "File", "exe0").expect("the program"),
    );
    let block = registry_block(&Page::open("docs/file-association.md"))
        .replace(r"\\", r"\")
        .replace(r#"\""#, r#"""#);
    let stated: Vec<&str> = block
        .match_indices(r"C:\")
        .filter_map(|(at, _)| {
            let rest = &block[at..];
            rest.find(".exe").map(|end| &rest[..end + ".exe".len()])
        })
        .collect();
    assert_eq!(stated, [path.as_str(), path.as_str()]);
    let command = format!(r#""{path}" "%1""#);
    assert!(block.contains(&command), "{block}");

    let (prog_id, _) = tags(&wix, "ProgId").next().expect("ProgId tag");
    let prog_id = attribute(prog_id, "Id").expect("the ProgId");
    for claim in [
        prog_id,
        DESIGN_MIME_TYPE,
        DESIGN_FILE_DESCRIPTION,
        DESIGN_EXTENSION_DOTTED,
    ] {
        assert!(block.contains(claim), "{claim}: {block}");
    }
}

#[test]
fn the_file_type_note_names_a_check_that_sees_the_keys() {
    let page = Page::open("docs/file-association.md");
    let block = registry_block(&page);
    let (_, key) = block.split_once('[').expect("a key");
    let (key, _) = key.split_once(']').expect("the end of the key");
    assert_eq!(key, r"HKEY_CURRENT_USER\Software\Classes\.psdd");
    let short = key.replace("HKEY_CURRENT_USER", "HKCU");
    let (_, check) = page
        .flat()
        .split_once("To check the keys, run ")
        .expect("the check");
    assert!(check.starts_with(&format!("`reg query {short} /ve`")), "{check}");
    assert!(!page.flat().contains("run `assoc .psdd` to check it"));
    let (introduction, _) = page
        .flat()
        .split_once("## What the Program Does")
        .expect("the introduction");
    assert!(
        introduction.contains("The Windows installer (`wix/main.wxs`)"),
        "{introduction}"
    );
    assert!(!introduction.contains("Nothing here is installed by the program itself"));
}

fn store_manifest() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../msix/AppxManifest.xml");
    fs::read_to_string(path).expect("the package manifest")
}

/// The opening tag and the body of each `Application` element.
fn application_bodies(xml: &str) -> Vec<(&str, &str)> {
    tags(xml, "Application")
        .filter_map(|(tag, rest)| {
            rest.split_once("</Application>")
                .map(|(body, _)| (tag, body))
        })
        .collect()
}

/// The text of the first element `name` that has no attributes.
fn element_text<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = xml.split_once(&format!("<{name}>"))?;
    rest.split_once(&format!("</{name}>")).map(|(text, _)| text)
}

/// Checks the association in `extensions` of the program with the body `body`.
fn verify_association(extensions: &str, body: &str) -> Result<(), &'static str> {
    let (tag, rest) = tags(extensions, "uap3:FileTypeAssociation")
        .next()
        .ok_or("name of the association")?;
    let lower = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'.';
    if !attribute(tag, "Name")
        .is_some_and(|name| (1..=64).contains(&name.len()) && name.bytes().all(lower))
    {
        return Err("name of the association");
    }
    if attribute(tag, "Parameters") != Some("&quot;%1&quot;") {
        return Err("open command");
    }
    if attribute(tag, "MultiSelectModel") != Some("Document") {
        return Err("one start for each file");
    }
    let (association, _) = rest
        .split_once("</uap3:FileTypeAssociation>")
        .ok_or("name of the association")?;
    if element_text(association, "uap:DisplayName") != Some(DESIGN_FILE_DESCRIPTION) {
        return Err("design file description");
    }
    let logo = element_text(association, "uap:Logo").ok_or("picture of the file type")?;
    if !tags(body, "uap:VisualElements")
        .any(|(elements, _)| attribute(elements, "Square44x44Logo") == Some(logo))
    {
        return Err("picture of the file type");
    }
    let mut found = tags(association, "uap:FileType");
    let (Some((file_type, rest)), None) = (found.next(), found.next()) else {
        return Err("design file extension");
    };
    if rest.split_once("</uap:FileType>").map(|(text, _)| text) != Some(DESIGN_EXTENSION_DOTTED) {
        return Err("design file extension");
    }
    if attribute(file_type, "ContentType") != Some(DESIGN_MIME_TYPE) {
        return Err("media type");
    }
    Ok(())
}

/// Whether the Store package hands a design file to the desktop program.
fn verify_store_file_type(manifest: &str) -> Result<(), &'static str> {
    let manifest = without_xml_comments(manifest).ok_or("manifest comments")?;
    let (package, _) = tags(&manifest, "Package").next().ok_or("uap3 namespace")?;
    let ignorable = attribute(package, "IgnorableNamespaces")
        .is_some_and(|names| names.split_whitespace().any(|name| name == "uap3"));
    if attribute(package, "xmlns:uap3") != Some(UAP3_NAMESPACE) || !ignorable {
        return Err("uap3 namespace");
    }
    let applications = application_bodies(&manifest);
    let (_, body) = applications
        .first()
        .copied()
        .filter(|(tag, _)| {
            attribute(tag, "Executable") == Some("pleochroma-cut.exe")
                && attribute(tag, "EntryPoint") == Some("Windows.FullTrustApplication")
        })
        .ok_or("first program")?;
    let extensions = body
        .split_once("</uap:VisualElements>")
        .and_then(|(_, behind)| element_text(behind, "Extensions"))
        .ok_or("place of the extensions")?;
    if !tags(extensions, "uap:Extension")
        .any(|(tag, _)| attribute(tag, "Category") == Some(FILE_TYPE_CATEGORY))
    {
        return Err("file type extension");
    }
    verify_association(extensions, body)?;
    if applications
        .iter()
        .skip(1)
        .any(|(_, other)| other.contains(FILE_TYPE_CATEGORY))
    {
        return Err("second program");
    }
    let build = tags(&manifest, "TargetDeviceFamily")
        .next()
        .and_then(|(tag, _)| attribute(tag, "MinVersion"))
        .and_then(|version| version.split('.').nth(2))
        .and_then(|build| build.parse::<u32>().ok());
    if build.is_none_or(|build| build < 14_393) {
        return Err("Windows version");
    }
    Ok(())
}

#[test]
fn the_store_package_registers_designs_for_the_first_program() {
    assert_eq!(verify_store_file_type(&store_manifest()), Ok(()));
}

#[test]
fn the_store_manifest_checks_notice_each_wrong_part() {
    const FILE_TYPE: &str = r#"<uap:FileType ContentType="application/vnd.pleochroma.design+toml">.psdd</uap:FileType>"#;
    let good = store_manifest();
    let twice = format!("{FILE_TYPE}{FILE_TYPE}");
    let name = r#"Name="pleochromadesign""#;
    let multi = r#" MultiSelectModel="Document""#;
    for (from, to, reason) in [
        ("windows10/3\"", "windows10/2\"", "uap3 namespace"),
        ("\"uap uap3 rescap\"", "\"uap rescap\"", "uap3 namespace"),
        (
            r#"Executable="pleochroma-cut.exe""#,
            r#"Executable="other.exe""#,
            "first program",
        ),
        (
            "<Extensions>",
            "<!--<Extensions>-->",
            "place of the extensions",
        ),
        (FILE_TYPE_CATEGORY, "windows.protocol", "file type extension"),
        (name, r#"Name="Pleochroma Design""#, "name of the association"),
        (name, r#"Name="""#, "name of the association"),
        ("&quot;%1&quot;", "%1", "open command"),
        (multi, "", "one start for each file"),
        (
            multi,
            r#" MultiSelectModel="Player""#,
            "one start for each file",
        ),
        (
            "<uap:DisplayName>Pleochroma design file",
            "<uap:DisplayName>Design",
            "design file description",
        ),
        (
            r"<uap:Logo>assets\Square44x44Logo.png",
            r"<uap:Logo>assets\Other.png",
            "picture of the file type",
        ),
        (">.psdd<", ">.asc<", "design file extension"),
        (FILE_TYPE, twice.as_str(), "design file extension"),
        (DESIGN_MIME_TYPE, "text/plain", "media type"),
        (
            r#"MinVersion="10.0.17763.0""#,
            r#"MinVersion="10.0.10586.0""#,
            "Windows version",
        ),
    ] {
        let changed = good.replacen(from, to, 1);
        assert_ne!(changed, good, "{from}");
        assert_eq!(verify_store_file_type(&changed), Err(reason), "{from} {to}");
    }

    assert_inserted_parts_are_noticed(&good);
}

/// The two faults that add text to the manifest instead of replacing it.
fn assert_inserted_parts_are_noticed(good: &str) {
    let start = good.find("<Extensions>").expect("the extensions");
    let end = good.find("</Extensions>").expect("their end") + "</Extensions>".len();
    let last = good.rfind("</Application>").expect("the last program");
    let mut second = good.to_owned();
    second.insert_str(last, &good[start..end]);
    assert_eq!(verify_store_file_type(&second), Err("second program"));

    let last_line = good.trim_end().rfind('\n').expect("several lines") + 1;
    let mut open = good.to_owned();
    open.insert_str(last_line, "<!-- ");
    assert_eq!(verify_store_file_type(&open), Err("manifest comments"));
}

#[test]
fn the_store_script_packs_every_file_the_manifest_names() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let script = fs::read_to_string(root.join("scripts/make-store-package.ps1"))
        .expect("the package script");
    let manifest = without_xml_comments(&store_manifest()).expect("closed comments");
    let pictures: BTreeSet<&str> = manifest
        .split(['"', '<', '>'])
        .filter(|piece| piece.starts_with(r"assets\"))
        .collect();
    assert!(pictures.len() >= 7, "{pictures:?}");
    for picture in pictures {
        let file = root.join("msix").join(picture.replace('\\', "/"));
        assert!(
            fs::read(&file).is_ok_and(|bytes| bytes.starts_with(b"\x89PNG")),
            "{}",
            file.display()
        );
        assert!(script.contains(&format!(r".\msix\{picture}")), "{picture}");
    }
    let programs: Vec<&str> = tags(&manifest, "Application")
        .filter_map(|(tag, _)| attribute(tag, "Executable"))
        .collect();
    assert_eq!(programs, ["pleochroma-cut.exe", "pleochroma-worker.exe"]);
    for program in programs {
        assert!(script.contains(&format!("= '{program}'")), "{program}");
    }
    assert!(script.contains(r"Copy-Item .\msix\AppxManifest.xml"));
}

#[test]
fn installer_store_package_and_page_name_one_file_type() {
    assert_eq!(verify_desktop_program(WIX), Ok(()));
    assert_eq!(verify_store_file_type(&store_manifest()), Ok(()));
    let page = Page::open("docs/file-association.md");
    for claim in [
        "The Windows installer (`wix/main.wxs`) and the Microsoft Store package \
         (`msix/AppxManifest.xml` in the workspace root) register the type.",
        "Several files opened together start the program once for each file",
        "The installer and the Store package do this for you.",
        DESIGN_FILE_DESCRIPTION,
        DESIGN_MIME_TYPE,
        DESIGN_EXTENSION_DOTTED,
    ] {
        assert!(page.flat().contains(claim), "{claim}");
    }
    assert!(
        !page
            .flat()
            .contains("Nothing here is installed by the program itself")
    );
}

#[test]
fn installer_license_matches_the_crate_mit_license() {
    let (copyright, terms) = canonical_license();
    assert_eq!(rtf_license(LICENSE_RTF), Some((copyright.as_str(), terms)));
}

#[test]
fn license_comparison_detects_changes_to_copyright_and_legal_terms() {
    let expected = canonical_license();
    for (original, changed) in [
        ("2026", "2025"),
        ("Niklas Gussek", "Example Publisher"),
        (
            "Permission is hereby granted",
            "Permission is hereby withheld",
        ),
        ("without restriction", "with restriction"),
        ("substantial portions", "all portions"),
        ("WITHOUT WARRANTY", "WITH WARRANTY"),
    ] {
        let modified = LICENSE_RTF.replacen(original, changed, 1);
        let (copyright, terms) = rtf_license(&modified).expect("the changed text is still RTF");
        assert_ne!(
            (copyright, terms.as_slice()),
            (expected.0.as_str(), expected.1.as_slice())
        );
    }
    assert!(rtf_license(&LICENSE_RTF.replace('\0', "")).is_none());
}

#[test]
fn wix_uses_the_same_license_and_manufacturer_and_keeps_its_upgrade_code() {
    assert_eq!(verify_installer(WIX), Ok(()));
}

#[test]
fn wix_checks_detect_divergent_license_sources_publishers_and_upgrade_code() {
    let (before_package, package) = WIX
        .split_once(PUBLISHER_VARIABLE)
        .expect("Product manufacturer reference");
    let (before_dialog, dialog) = WIX
        .split_once(LICENSE_SOURCE)
        .expect("installed license source");
    let other_source = r"wix\Other.rtf";
    let other_publisher = "Example Publisher";
    for (modified, reason) in [
        (
            WIX.replacen(LICENSE_SOURCE, other_source, 1),
            "installed license source",
        ),
        (
            WIX.replace(
                "<ComponentRef Id='License'/>",
                "<!--<ComponentRef Id='License'/>-->",
            ),
            "installed license component reference",
        ),
        (
            format!(
                "{before_dialog}{LICENSE_SOURCE}{}",
                dialog.replacen(LICENSE_SOURCE, other_source, 1)
            ),
            "setup license dialog source",
        ),
        (
            WIX.replacen("Niklas Gussek", other_publisher, 1),
            "shared manufacturer definition",
        ),
        (
            WIX.replacen(PUBLISHER_VARIABLE, other_publisher, 1),
            "Product manufacturer",
        ),
        (
            format!(
                "{before_package}{PUBLISHER_VARIABLE}{}",
                package.replacen(PUBLISHER_VARIABLE, other_publisher, 1)
            ),
            "Package manufacturer",
        ),
        (
            WIX.replacen(UPGRADE_CODE, "00000000-0000-0000-0000-000000000001", 1),
            "Product upgrade code",
        ),
    ] {
        assert_eq!(verify_installer(&modified), Err(reason));
    }
}
