use super::{Anneal, Command, SapphireArgs, Topic, parse};
use pleochroma::optics::chromophore::{Atmosphere, Growth};

fn argv(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_string).collect()
}

fn parsed(line: &str) -> SapphireArgs {
    match parse(&argv(line)) {
        Ok(Command::Sapphire(args)) => args,
        other => panic!("{line:?} should parse as sapphire, got {other:?}"),
    }
}

fn error(line: &str) -> String {
    parse(&argv(line)).expect_err("this line should not parse")
}

#[test]
fn one_dopant_gets_the_defaults() {
    let args = parsed("sapphire --dopant Cr=20");
    assert_eq!(args.dopants, vec![("Cr".to_string(), 20.0)]);
    assert_eq!(args.atmosphere, Atmosphere::Neutral);
    assert_eq!(args.growth, Growth::Melt);
    assert_eq!(args.fermi_ev, None);
    assert_eq!(args.anneals, [] as [Anneal; 0]);
    assert!((args.path_mm - 5.0).abs() < f32::EPSILON);
    assert!(!args.json);
}

#[test]
fn every_option_is_read() {
    let args = parsed(
        "sapphire --dopant Ni=20 --dopant mg=5.5 --atmosphere strongly-oxidizing --growth flux \
         --fermi 3.3 --anneal reducing --anneal beryllium --anneal reducing --path-mm 7.5 --json",
    );
    assert_eq!(
        args.dopants,
        vec![("Ni".to_string(), 20.0), ("Mg".to_string(), 5.5)]
    );
    assert_eq!(args.atmosphere, Atmosphere::StronglyOxidizing);
    assert_eq!(args.growth, Growth::Flux);
    assert_eq!(args.fermi_ev, Some(3.3));
    assert_eq!(args.anneals, vec![Anneal::Reducing, Anneal::Beryllium]);
    assert!((args.path_mm - 7.5).abs() < f32::EPSILON);
    assert!(args.json);
}

#[test]
fn the_anneals_stand_for_the_corundum_treatments() {
    assert_eq!(Anneal::Reducing.treatment_id(), "reducing_anneal");
    assert_eq!(Anneal::Oxidizing.treatment_id(), "oxidizing_anneal");
    assert_eq!(Anneal::Beryllium.treatment_id(), "beryllium_diffusion");
}

#[test]
fn a_dopant_needs_an_element_and_an_amount_above_zero() {
    for line in [
        "sapphire --dopant Cr",
        "sapphire --dopant =20",
        "sapphire --dopant 7=20",
        "sapphire --dopant Chrome=20",
        "sapphire --dopant Cr=abc",
        "sapphire --dopant Cr=0",
        "sapphire --dopant Cr=-1",
    ] {
        assert!(error(line).contains("--dopant"), "{line}");
    }
    assert!(error("sapphire --dopant").contains("needs a value"));
}

#[test]
fn an_element_may_be_given_only_once() {
    let message = error("sapphire --dopant Cr=1 --dopant CR=2");
    assert!(message.contains("twice"), "{message}");
}

#[test]
fn a_dopant_is_required() {
    assert!(error("sapphire").contains("at least one --dopant"));
    assert!(error("sapphire --json").contains("at least one --dopant"));
}

#[test]
fn the_words_and_numbers_are_checked() {
    assert!(error("sapphire --dopant Cr=1 --atmosphere air").contains("unknown atmosphere"));
    assert!(error("sapphire --dopant Cr=1 --growth hydrothermal").contains("unknown growth"));
    assert!(error("sapphire --dopant Cr=1 --anneal hot").contains("unknown anneal"));
    assert!(error("sapphire --dopant Cr=1 --fermi -1").contains("--fermi"));
    assert!(error("sapphire --dopant Cr=1 --fermi 12").contains("--fermi"));
    assert!(error("sapphire --dopant Cr=1 --fermi x").contains("needs a number"));
    assert!(error("sapphire --dopant Cr=1 --path-mm 0").contains("--path-mm"));
    assert!(error("sapphire --dopant Cr=1 --bogus").contains("unknown flag"));
}

#[test]
fn help_names_the_sapphire_page() {
    assert_eq!(
        parse(&argv("sapphire --help")),
        Ok(Command::Help(Topic::Sapphire))
    );
}
