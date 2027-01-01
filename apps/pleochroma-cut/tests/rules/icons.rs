//! The icon files of the app: each one is used, no two are the same drawing, and the gem mark
//! is symmetric.

use std::fs;

use pleochroma_cut_test_support::app_source::{app_root, source, sources};
use pleochroma_rules::SourceText;

/// Every icon that no `@image-url` names, then every pair with the same content.
///
/// `icons` holds the name and content of each file, `slint` the code of the `.slint` files with
/// their strings. Contents are compared without white space.
fn icon_findings(icons: &[(String, String)], slint: &[String]) -> Vec<String> {
    let used: Vec<&str> = slint
        .iter()
        .flat_map(|text| text.split("@image-url(\"").skip(1))
        .filter_map(|rest| rest.split_once('"').map(|(path, _)| path))
        .collect();
    let mut findings: Vec<String> = icons
        .iter()
        .filter(|(name, _)| {
            let ending = format!("/{name}");
            !used.iter().any(|path| path.ends_with(&ending))
        })
        .map(|(name, _)| format!("{name} is used nowhere"))
        .collect();
    let bare: Vec<String> = icons
        .iter()
        .map(|(_, content)| content.split_whitespace().collect())
        .collect();
    for (first, (name, _)) in icons.iter().enumerate() {
        for (second, (other, _)) in icons.iter().enumerate().skip(first + 1) {
            if bare[first] == bare[second] {
                findings.push(format!("{name} and {other} are the same drawing"));
            }
        }
    }
    findings
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|&(name, content)| (name.to_owned(), content.to_owned()))
        .collect()
}

/// The name and content of every `.svg` file of `ui/icons/`, sorted by name.
fn icon_files() -> Vec<(String, String)> {
    let folder = app_root().join("ui/icons");
    let entries = fs::read_dir(&folder)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", folder.display()));
    let mut icons: Vec<(String, String)> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ending| ending == "svg"))
        .map(|path| {
            let name = path.file_name().map_or_default(|name| name.to_string_lossy().into_owned());
            let content = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
            (name, content)
        })
        .collect();
    icons.sort();
    icons
}

#[test]
fn every_icon_is_used_and_no_two_are_the_same() {
    let icons = icon_files();
    assert!(icons.len() >= 20, "only {} icons were read", icons.len());
    let slint: Vec<String> = sources("ui", "slint")
        .iter()
        .map(SourceText::code_and_strings)
        .collect();
    let findings = icon_findings(&icons, &slint);
    assert_eq!(findings, [] as [String; 0]);

    let text = vec![r#"@image-url("../icons/a.svg") @image-url("../icons/b.svg")"#.to_owned()];
    let twins = pairs(&[("a.svg", "<x/>"), ("b.svg", "< x / >"), ("c.svg", "<y/>")]);
    assert_eq!(
        icon_findings(&twins, &text),
        ["c.svg is used nowhere", "a.svg and b.svg are the same drawing"]
    );
    let all_used = vec![
        r#"@image-url("../icons/a.svg") @image-url("../icons/b.svg") @image-url("c.svg") @image-url("x/c.svg")"#
            .to_owned(),
    ];
    let different = pairs(&[("a.svg", "<x/>"), ("b.svg", "<z/>"), ("c.svg", "<y/>")]);
    assert_eq!(icon_findings(&different, &all_used), [] as [String; 0]);

    let trend = vec![r#"@image-url("../icons/trend-up.svg")"#.to_owned()];
    let ending = pairs(&[("trend-up.svg", "<x/>"), ("up.svg", "<y/>")]);
    assert_eq!(icon_findings(&ending, &trend), ["up.svg is used nowhere"]);
}

#[test]
fn the_filter_panel_resets_with_the_shared_arrow() {
    let panel = source("ui/components/filter_panel.slint").code_and_strings();
    assert!(panel.contains(r#"@image-url("../icons/rotate-ccw.svg")"#));
    assert!(!panel.contains("reset.svg"));
}

/// The points of the one path of an SVG file that draws with `M`, `L` and `Z` only.
fn outline(svg: &str) -> Result<Vec<[f64; 2]>, String> {
    let (_, rest) = svg.split_once(" d=\"").ok_or("there is no d attribute")?;
    let (path, _) = rest.split_once('"').ok_or("the d attribute is not closed")?;
    if let Some(letter) = path
        .chars()
        .find(|ch| ch.is_alphabetic() && !matches!(ch, 'M' | 'L' | 'Z'))
    {
        return Err(format!("the letter \"{letter}\" is not read"));
    }
    let path = path.trim().strip_suffix('Z').ok_or("the path does not end with Z")?;
    let mut points = Vec::new();
    for segment in path.split(['M', 'L']) {
        let numbers = segment
            .split([' ', ','])
            .filter(|text| !text.is_empty())
            .map(|text| text.parse::<f64>().map_err(|error| format!("{text}: {error}")))
            .collect::<Result<Vec<f64>, String>>()?;
        let (couples, odd) = numbers.as_chunks::<2>();
        if !odd.is_empty() {
            return Err(format!("{segment}: a number is left over"));
        }
        points.extend_from_slice(couples);
    }
    Ok(points)
}

/// Whether there are points and each has its mirror image on x = 12 among them.
fn mirrored(points: &[[f64; 2]]) -> bool {
    !points.is_empty()
        && points.iter().all(|&[x, y]| {
            points.iter().any(|&[other_x, other_y]| {
                (other_x - (24.0 - x)).abs() < 1e-9 && (other_y - y).abs() < 1e-9
            })
        })
}

#[test]
fn the_gem_mark_is_symmetric() {
    let points = outline(&gem_svg()).unwrap_or_else(|error| panic!("gem.svg: {error}"));
    let expected: [[f64; 2]; 5] = [[7.0, 5.0], [17.0, 5.0], [22.0, 10.0], [12.0, 21.5], [2.0, 10.0]];
    let read: Vec<[u64; 2]> = points.iter().map(|point| point.map(f64::to_bits)).collect();
    assert_eq!(read, expected.map(|point| point.map(f64::to_bits)));
    assert!(mirrored(&points));

    let relative = outline(r##"<path d="M8 5h8l4 5-9.6 11.5L2 10z" fill="#000000"/>"##);
    assert!(relative.is_err_and(|error| error.contains("\"h\"")));
    assert!(outline("<svg><circle r=\"3\"/></svg>").is_err());

    let crooked = [[8.0, 5.0], [16.0, 5.0], [20.0, 10.0], [10.4, 21.5], [2.0, 10.0]];
    assert_eq!(crooked.len(), 5);
    assert!(!mirrored(&crooked));
    assert!(!mirrored(&[]));
}

fn gem_svg() -> String {
    let path = app_root().join("ui/icons/gem.svg");
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

#[test]
fn the_mark_keeps_one_color_for_colorize() {
    let gem = gem_svg();
    assert_eq!(gem.matches("<path").count(), 1);
    assert_eq!(gem.matches("fill=\"").count(), 1);
    assert_eq!(gem.matches("fill=\"#000000\"").count(), 1);
    assert!(gem.contains("viewBox=\"0 0 24 24\""));
}
