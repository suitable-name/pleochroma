use super::*;

#[test]
fn an_empty_or_relative_folder_variable_counts_as_unset() {
    let scratch = tempfile::tempdir().expect("a folder");
    let abs = std::path::absolute(scratch.path()).expect("absolute temp directory");
    let absolute = || Some(abs.clone().into_os_string());
    let empty = || Some(OsString::new());
    let relative = || Some("relative".into());
    let windows = |app, xdg, home| config_dir_from("windows", app, xdg, home);
    assert_eq!(windows(absolute(), None, None), Some(abs.clone()));
    assert_eq!(windows(empty(), None, absolute()), None);
    assert_eq!(windows(relative(), absolute(), absolute()), None);

    let mac = |app, xdg, home| config_dir_from("macos", app, xdg, home);
    assert_eq!(
        mac(None, None, absolute()),
        Some(abs.join("Library/Application Support"))
    );
    assert_eq!(mac(absolute(), absolute(), empty()), None);
    assert_eq!(mac(None, None, relative()), None);

    let linux = |app, xdg, home| config_dir_from("linux", app, xdg, home);
    assert_eq!(linux(None, absolute(), None), Some(abs.clone()));
    assert_eq!(linux(None, empty(), absolute()), Some(abs.join(".config")));
    assert_eq!(linux(None, relative(), absolute()), Some(abs.join(".config")));
    assert_eq!(linux(None, None, empty()), None);
    assert_eq!(linux(None, None, relative()), None);
}

#[test]
fn the_working_directory_is_forced_only_while_the_harness_drives() {
    let dir = tempfile::tempdir().expect("a working folder");
    let working = || Some(dir.path().to_path_buf());
    let config = dir.path().join("config");
    let mine = OsString::from("D:/libraries/mine.sqlite");

    assert_eq!(
        library_path(true, Some(mine.clone()), working(), Some(config.clone())),
        dir.path().join(LIBRARY_FILE_NAME)
    );
    assert_eq!(
        library_path(true, None, None, Some(config.clone())),
        PathBuf::from(LIBRARY_FILE_NAME)
    );
    assert_eq!(
        library_path(false, Some(mine.clone()), working(), Some(config.clone())),
        PathBuf::from(mine)
    );
    assert_eq!(
        library_path(false, None, working(), Some(config.clone())),
        config.join(APP_DIR_NAME).join(LIBRARY_FILE_NAME)
    );
}

#[test]
fn an_empty_variable_does_not_move_the_library_into_the_working_folder() {
    let dir = tempfile::tempdir().expect("a working folder");
    let home = tempfile::tempdir().expect("a home folder");
    let home_value = || Some(home.path().as_os_str().to_owned());
    let below_home = |folder: &str| {
        home.path()
            .join(folder)
            .join(APP_DIR_NAME)
            .join(LIBRARY_FILE_NAME)
    };
    for (os, expected) in [
        ("windows", PathBuf::from(LIBRARY_FILE_NAME)),
        ("macos", below_home("Library/Application Support")),
        ("linux", below_home(".config")),
    ] {
        let empty = || Some(OsString::new());
        let config = config_dir_from(os, empty(), empty(), home_value());
        let library = library_path_from(None, Some(dir.path().to_path_buf()), config);
        assert_eq!(library, expected, "{os}");
    }
    let left = std::fs::read_dir(dir.path()).expect("the folder").count();
    assert_eq!(left, 0, "nothing is made in the working folder");
}
