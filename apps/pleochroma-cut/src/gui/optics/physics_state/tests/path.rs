use super::*;

#[test]
fn the_default_path_of_every_stone_can_be_set_by_hand() {
    for (width, expected) in [
        (0.0_f32, 5.0_f32),
        (0.2, 0.5),
        (0.5, 0.75),
        (6.0, 9.0),
        (30.0, 45.0),
        (200.0, 100.0),
    ] {
        let mut s = PhysicsState::open("", [0.0; 3], "Ruby", width, cat(), 0);
        s.set_mode(true, None, cat());
        s.solving = false;
        assert!(s.select_host("corundum", cat()));
        let shown = s.reference_path_mm();
        assert!((shown - expected).abs() < 1e-6, "{width}: {shown}");
        assert!(
            (PATH_RANGE_MM.0..=PATH_RANGE_MM.1).contains(&shown),
            "{width}: {shown}"
        );
        s.set_path(shown, cat());
        let after = s.reference_path_mm();
        assert!((after - shown).abs() < 1e-6, "{width}: {after}");
    }
}

#[test]
fn a_path_stops_at_the_ends_of_the_range() {
    let mut s = ruby_state();
    for (set, expected) in [
        (0.1_f32, 0.5_f32),
        (0.5, 0.5),
        (0.6, 0.6),
        (99.9, 99.9),
        (100.0, 100.0),
        (250.0, 100.0),
        (f32::NAN, 100.0),
    ] {
        s.set_path(set, cat());
        let path = s.reference_path_mm();
        assert!((path - expected).abs() < 1e-6, "{set}: {path}");
    }

    let mut mode = stored_physics_mode([0.0; 3]);
    mode.last_recipe
        .as_mut()
        .expect("a recipe")
        .reference_path_mm = 0.2;
    let json = mode.try_to_json().expect("serializes");
    let stored = PhysicsState::open(&json, [0.0; 3], "x", 0.0, cat(), 0);
    assert!((stored.reference_path_mm() - 0.2).abs() < 1e-6);
    assert!(!stored.is_dirty());
}

#[test]
fn the_path_hint_says_when_the_default_was_limited() {
    assert!(!path_hint(6.0).contains("limited"));
    let large = path_hint(200.0);
    assert!(large.contains("1.5 \u{d7} girdle width"), "{large}");
    assert!(large.ends_with(", limited to 100 mm)"), "{large}");
    let small = path_hint(0.2);
    assert!(small.ends_with(", limited to 0.5 mm)"), "{small}");
    assert!(path_hint(0.0).contains("no design size"));
    assert_eq!(path_range_hint(), "From 0.5 to 100 millimeters.");
}

#[test]
fn the_stone_row_names_its_path() {
    let mut s = PhysicsState::open("", [0.0; 3], "Ruby", 6.0, cat(), 0);
    s.set_mode(true, None, cat());
    assert!(s.select_host("corundum", cat()));
    s.set_path(12.0, cat());
    let view = s.view(cat());
    assert_eq!(view.stone_text, "Along this stone's path (9.0 mm)");
    assert!(view.stone.is_some());
    s.set_path(9.0, cat());
    let view = s.view(cat());
    assert!(view.stone.is_none());
    assert_eq!(view.stone_text, "");
    assert_eq!(
        path_hint(6.0),
        "equivalent path (default 1.5 \u{d7} girdle width 6.0 mm)"
    );
    assert_eq!(
        path_hint(0.0),
        "equivalent path (no design size: default 5 mm)"
    );
}

/// Corundum with one copy of an offered chromium chromophore per entry of `confidences`.
fn corundum_of(confidences: &[&str]) -> HostData {
    let mut host = cat().host("corundum").expect("corundum").clone();
    let template = host
        .chromophores
        .iter()
        .find(|c| c.is_offered() && drivers(c).iter().any(|d| d == "Cr"))
        .expect("an offered chromium chromophore")
        .clone();
    host.chromophores = confidences
        .iter()
        .map(|confidence| {
            let mut copy = template.clone();
            copy.confidence = (*confidence).to_owned();
            copy
        })
        .collect();
    host
}

#[test]
fn counts_are_written_in_words_that_fit() {
    let v = "verified";
    for (confidences, detail) in [
        (
            &["estimate", v, v, v, v][..],
            Some("1 of 5 chromophores is secondary-source or estimated (1 estimated)."),
        ),
        (
            &["secondary", v, v, v, v][..],
            Some("1 of 5 chromophores is secondary-source."),
        ),
        (
            &["secondary", "secondary", v, v, v][..],
            Some("2 of 5 chromophores are secondary-source."),
        ),
        (
            &["secondary"][..],
            Some("1 of 1 chromophore is secondary-source."),
        ),
        (
            &["estimate", "secondary", v, v, v][..],
            Some("2 of 5 chromophores are secondary-source or estimated (1 estimated)."),
        ),
        (&[v, v, v, v, v][..], None),
    ] {
        let banner = host_banner(&corundum_of(confidences));
        let said = banner
            .as_deref()
            .and_then(|text| text.split_once("approximate. "))
            .map(|(_, detail)| detail);
        assert_eq!(said, detail, "{confidences:?}");
    }

    for (left_out, line) in [
        (0, None),
        (1, Some("1 band skipped (suspect or no coefficient)")),
        (3, Some("3 bands skipped (suspect or no coefficient)")),
    ] {
        let mut host = corundum_of(&[v]);
        let usable = host.chromophores[0]
            .usable_bands()
            .next()
            .expect("a usable band")
            .clone();
        let mut unusable = usable.clone();
        unusable.peak_coeff = None;
        let mut bands = vec![usable];
        bands.extend(std::iter::repeat_n(unusable, left_out));
        host.chromophores[0].bands = bands;
        let (_, sources) = item_sources(&host, "Cr");
        match line {
            Some(line) => assert!(sources.lines().any(|l| l.trim() == line), "{sources}"),
            None => assert!(!sources.contains("skipped"), "{sources}"),
        }
    }
}

#[test]
fn the_special_builds_page_names_the_path_range() {
    let (low, high) = PATH_RANGE_MM;
    let sentence = format!("The slider goes from {low} to {high} mm.");
    assert_eq!(sentence, "The slider goes from 0.5 to 100 mm.");
    let page = pleochroma_rules::flat(include_str!("../../../../../docs/special-builds.md"));
    assert!(page.contains(&sentence), "{page}");
}
