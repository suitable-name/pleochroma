use super::Config;
use std::{ffi::OsString, path::PathBuf};

/// An `OsString` that is not valid Unicode on this platform.
fn not_unicode() -> OsString {
    #[cfg(unix)]
    {
        std::os::unix::ffi::OsStringExt::from_vec(vec![b'x', 0xff, b'y'])
    }
    #[cfg(windows)]
    {
        std::os::windows::ffi::OsStringExt::from_wide(&[0x0078, 0xD800, 0x0079])
    }
}

fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

/// A non-Unicode argument that is not a path value is an error naming it, not a panic
/// of `std::env::args()`.
#[test]
fn a_non_unicode_option_value_is_an_error_not_a_panic() {
    let mut list = args(&["--material"]);
    list.push(not_unicode());
    let error = Config::parse_from(list)
        .err()
        .expect("a non-Unicode value is refused");
    assert!(
        error.to_string().contains("not valid Unicode"),
        "the error names the cause: {error}"
    );

    let mut flag = vec![not_unicode()];
    flag.extend(args(&["1"]));
    assert!(Config::parse_from(flag).is_err());
}

/// A report path with a non-Unicode name is a valid value and arrives unchanged.
#[test]
fn a_non_unicode_path_value_is_kept_as_the_path() {
    let path = not_unicode();
    let mut list = args(&["--json"]);
    list.push(path.clone());
    let config = Config::parse_from(list)
        .ok()
        .flatten()
        .expect("a path may be any OsString");
    assert_eq!(config.json, PathBuf::from(path));
}

/// The option table takes the text options.
#[test]
fn text_options_parse() {
    let config = Config::parse_from(args(&[
        "--passes",
        "5",
        "--ray-aa",
        "4",
        "--denoise",
        "both",
    ]))
    .ok()
    .flatten()
    .expect("valid options");
    assert_eq!(config.passes, 5);
    assert_eq!(config.denoise, vec![false, true]);
    assert!(config.engines.iter().all(|engine| engine.ray.aa_taps == 4));
    assert!(Config::parse_from(args(&["--nope", "1"])).is_err());
}
