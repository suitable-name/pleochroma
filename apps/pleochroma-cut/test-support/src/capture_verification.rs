//! Exact capture selection, fresh report directories and success receipts for verification mode.

use std::{
    cell::RefCell,
    collections::BTreeSet,
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
};

const ARG_VERIFY: &str = "--verify";
// The uiprobe runner reads these in preference to the configured options. ALLOW_FAIL can
// change a failed exit status and WORKER enters the re-executed worker protocol.
const BLOCKED_OVERRIDES: [&str; 7] = [
    "UIPROBE_ALLOW_FAIL",
    "UIPROBE_FILTER",
    "UIPROBE_FORMATS",
    "UIPROBE_JOBS",
    "UIPROBE_JOBS_MAX",
    "UIPROBE_SIZES",
    "UIPROBE_WORKER",
];

/// Which capture harness owns the verification run.
#[derive(Clone, Copy, Debug)]
pub enum Target {
    Screens,
    Videos,
}

impl Target {
    const fn folder(self) -> &'static str {
        match self {
            Self::Screens => "ui-screens",
            Self::Videos => "tutorial-videos",
        }
    }
}

#[derive(Debug, Default)]
struct Receipts {
    passed: BTreeSet<String>,
    invalid: bool,
    finished: bool,
}

/// One serial verification run. Reports and captures belong only in its fresh directory.
#[derive(Debug)]
pub struct Verification {
    target: Target,
    directory: PathBuf,
    requested: BTreeSet<String>,
    receipts: RefCell<Receipts>,
}

impl Verification {
    /// Reads the arguments before a profile changes the working directory. Ordinary runs return
    /// no verification state and keep their usual selection and output handling.
    ///
    /// # Errors
    ///
    /// Verification requires the first argument to be the exact option, followed by distinct,
    /// registered scenario names. An inherited uiprobe override or an unsafe output folder
    /// also refuses the run.
    pub fn from_args(target: Target, registered: &[String]) -> Result<Option<Self>, String> {
        let arguments: Vec<_> = std::env::args_os().skip(1).collect();
        Self::start(
            target,
            registered,
            &arguments,
            |name| std::env::var_os(name).is_some(),
            || {
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .ancestors()
                    .nth(3)
                    .ok_or_else(|| "could not locate the capture checkout".to_owned())
            },
        )
    }

    fn start<'a>(
        target: Target,
        registered: &[String],
        arguments: &[OsString],
        mut inherited: impl FnMut(&str) -> bool,
        checkout: impl FnOnce() -> Result<&'a Path, String>,
    ) -> Result<Option<Self>, String> {
        let Some(requested) = selection(arguments, registered)? else {
            return Ok(None);
        };
        if let Some(name) = BLOCKED_OVERRIDES.into_iter().find(|name| inherited(name)) {
            return Err(format!("capture verification refuses inherited {name}"));
        }
        let directory = new_run_directory(checkout()?, target).map_err(|error| {
            format!(
                "could not reserve a fresh {} verification directory ({:?})",
                target.folder(),
                error.kind()
            )
        })?;
        Ok(Some(Self {
            target,
            directory,
            requested,
            receipts: RefCell::default(),
        }))
    }

    /// The absolute destination shared by this run's report and capture files.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.directory
    }

    /// Whether this exact registered scenario was requested.
    #[must_use]
    pub fn includes(&self, name: &str) -> bool {
        self.requested.contains(name)
    }

    /// Records a scenario after its checks, teardown and required artifact have succeeded.
    ///
    /// # Errors
    ///
    /// A duplicate, unrequested or late receipt invalidates the run.
    pub fn passed(&self, name: &str) -> Result<(), String> {
        let mut receipts = self.receipts.borrow_mut();
        if receipts.finished {
            receipts.invalid = true;
            return Err("capture verification already finished".to_owned());
        }
        if !self.includes(name) {
            receipts.invalid = true;
            return Err("capture verification received an unrequested case".to_owned());
        }
        if !receipts.passed.insert(name.to_owned()) {
            receipts.invalid = true;
            return Err(format!("capture verification received {name} twice"));
        }
        Ok(())
    }

    /// Prints named success receipts once every verified scenario passed.
    ///
    /// # Errors
    ///
    /// Returns an error if the requested cases and their receipts differ, or if completion
    /// has already been attempted. A skipped case has no success receipt.
    pub fn finish(&self) -> Result<(), String> {
        let mut receipts = self.receipts.borrow_mut();
        if std::mem::replace(&mut receipts.finished, true) {
            return Err("capture verification already finished".to_owned());
        }
        if receipts.invalid {
            return Err("capture verification has invalid case receipts".to_owned());
        }
        let missing: Vec<_> = self
            .requested
            .difference(&receipts.passed)
            .map(String::as_str)
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "capture verification has no pass receipt for {}",
                missing.join(", ")
            ));
        }
        let target = self.target.folder();
        for name in &receipts.passed {
            println!("{target} verification passed: {name}");
        }
        println!(
            "{target} verification complete: {}/{} cases passed",
            receipts.passed.len(),
            self.requested.len()
        );
        Ok(())
    }
}

fn resembles_verify(argument: &OsStr) -> bool {
    let argument = argument.to_string_lossy();
    argument.starts_with('-')
        && argument
            .trim_start_matches('-')
            .get(..6)
            .is_some_and(|word| word.eq_ignore_ascii_case("verify"))
}

fn selection(
    arguments: &[OsString],
    registered: &[String],
) -> Result<Option<BTreeSet<String>>, String> {
    let Some((option, names)) = arguments.split_first() else {
        return Ok(None);
    };
    if !arguments.iter().any(|argument| resembles_verify(argument)) {
        return Ok(None);
    }
    if option != ARG_VERIFY || names.is_empty() {
        return Err("use --verify first, followed by at least one exact case name".to_owned());
    }
    let mut requested = BTreeSet::new();
    for (index, name) in names.iter().enumerate() {
        let number = index + 1;
        let name = name
            .to_str()
            .ok_or_else(|| format!("verification case {number} is not valid UTF-8"))?;
        if name.is_empty()
            || name.starts_with('-')
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b':'))
        {
            return Err(format!("verification case {number} is not a valid case name"));
        }
        if registered.iter().filter(|entry| entry.as_str() == name).count() != 1 {
            return Err(format!(
                "verification case {number} must match exactly one registered case"
            ));
        }
        if !requested.insert(name.to_owned()) {
            return Err(format!("verification case {name} was requested twice"));
        }
    }
    Ok(Some(requested))
}

fn new_run_directory(checkout: &Path, target: Target) -> io::Result<PathBuf> {
    let checkout = checkout.canonicalize()?;
    let target_dir = checked_child(&checkout, "target")?;
    let verification = checked_child(&target_dir, "capture-verification")?;
    let parent = checked_child(&verification, target.folder())?;
    let run = super::capture_files::reserve_directory(&parent, "run")?;
    check_directory(&run)?;
    Ok(run)
}

fn checked_child(parent: &Path, name: &str) -> io::Result<PathBuf> {
    check_directory(parent)?;
    let dir = parent.join(name);
    if let Err(error) = fs::create_dir(&dir)
        && error.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(error);
    }
    check_directory(&dir)?;
    Ok(dir)
}

fn check_directory(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() && path.canonicalize()? == path {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "capture directory is not a directory at its designated path",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_root::TestRoot;

    fn args(words: &[&str]) -> Vec<OsString> {
        words.iter().copied().map(OsString::from).collect()
    }

    fn registry(names: &[&str]) -> Vec<String> {
        names.iter().copied().map(str::to_owned).collect()
    }

    fn start(
        root: &TestRoot,
        target: Target,
        registered: &[&str],
        arguments: &[&str],
    ) -> Verification {
        Verification::start(
            target,
            &registry(registered),
            &args(arguments),
            |_| false,
            || Ok(root.path()),
        )
        .expect("verification setup succeeds")
        .expect("verification was requested")
    }

    #[test]
    fn ordinary_arguments_leave_configuration_and_storage_untouched() {
        for words in [&[][..], &["--series", "pentalume"], &["look"], &["--nocapture"]] {
            let result = Verification::start(
                Target::Videos,
                &[],
                &args(words),
                |_| panic!("ordinary mode must not check verification overrides"),
                || panic!("ordinary mode must not open the verification checkout"),
            );
            assert!(result.unwrap().is_none());
        }
    }

    #[test]
    fn verification_validates_every_choice_before_opening_the_checkout() {
        let registered = registry(&["outer", "outer_640", "look_outer", "video:welcome"]);
        for words in [
            &["--verify"][..],
            &["--verify=outer"],
            &["--verify-only", "outer"],
            &["-verify", "outer"],
            &["--Verify", "outer"],
            &["outer", "--verify"],
            &["--nocapture", "--verify", "outer"],
            &["--verify", "--verify", "outer"],
            &["--verify", "outer", "--series"],
            &["--verify", "outer", "--series-render"],
            &["--verify", "outer", "--out=assets"],
            &["--verify", "outer", ""],
            &["--verify", "outer", "../assets"],
            &["--verify", "OUTER"],
            &["--verify", "out"],
            &["--verify", "welcome"],
            &["--verify", "outer", "missing"],
            &["--verify", "outer", "outer"],
        ] {
            let result = Verification::start(
                Target::Screens,
                &registered,
                &args(words),
                |_| panic!("verification must validate all arguments first"),
                || panic!("invalid selection must not open the checkout"),
            );
            assert!(result.is_err(), "{words:?}");
        }
        let ambiguous = selection(&args(&["--verify", "outer"]), &registry(&["outer", "outer"]));
        assert_eq!(
            ambiguous.unwrap_err(),
            "verification case 1 must match exactly one registered case"
        );
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_verification_arguments_are_refused() {
        use std::os::unix::ffi::OsStringExt;

        let mut words = args(&["--verify", "outer"]);
        words.push(OsString::from_vec(vec![0xff]));
        assert_eq!(
            selection(&words, &registry(&["outer"])).unwrap_err(),
            "verification case 2 is not valid UTF-8"
        );
    }

    #[test]
    fn inherited_runner_overrides_cannot_restart_filter_or_approve_verification() {
        for setting in [
            "UIPROBE_ALLOW_FAIL",
            "UIPROBE_FILTER",
            "UIPROBE_FORMATS",
            "UIPROBE_JOBS",
            "UIPROBE_JOBS_MAX",
            "UIPROBE_SIZES",
            "UIPROBE_WORKER",
        ] {
            let result = Verification::start(
                Target::Screens,
                &registry(&["outer"]),
                &args(&["--verify", "outer"]),
                |name| name == setting,
                || panic!("unsafe configuration must not open the checkout"),
            );
            assert_eq!(
                result.unwrap_err(),
                format!("capture verification refuses inherited {setting}")
            );
        }
    }

    #[test]
    fn verification_reserves_fresh_directories_and_keeps_prior_runs_and_owner_assets() {
        let root = TestRoot::new();
        fs::create_dir(root.path().join("assets")).unwrap();
        fs::create_dir(root.path().join("videos")).unwrap();
        let image = root.path().join("assets/outer.png");
        let playlist = root.path().join("videos/playlist.md");
        fs::write(&image, b"existing picture").unwrap();
        fs::write(&playlist, b"existing playlist").unwrap();

        let screens: Vec<_> = (0..5)
            .map(|index| {
                let proof = start(&root, Target::Screens, &["outer"], &["--verify", "outer"]);
                assert_eq!(
                    fs::read_dir(proof.dir()).unwrap().count(),
                    0,
                    "a new run starts empty"
                );
                fs::write(proof.dir().join("outer.png"), index.to_string()).unwrap();
                proof
            })
            .collect();
        let video = start(
            &root,
            Target::Videos,
            &["video:welcome"],
            &["--verify", "video:welcome"],
        );
        let base = root.path().canonicalize().unwrap().join("target/capture-verification");
        for (index, run) in screens.iter().enumerate() {
            assert_eq!(run.dir().parent(), Some(base.join("ui-screens").as_path()));
            assert_eq!(
                fs::read_to_string(run.dir().join("outer.png")).unwrap(),
                index.to_string()
            );
        }
        assert_eq!(video.dir().parent(), Some(base.join("tutorial-videos").as_path()));
        assert_eq!(fs::read(image).unwrap().as_slice(), b"existing picture");
        assert_eq!(fs::read(playlist).unwrap().as_slice(), b"existing playlist");
    }

    #[test]
    fn a_file_in_the_verification_base_is_not_replaced() {
        let root = TestRoot::new();
        let target = root.path().join("target");
        fs::write(&target, b"existing data").unwrap();
        let result = new_run_directory(root.path(), Target::Screens).unwrap_err();
        assert_eq!(result.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(fs::read(target).unwrap().as_slice(), b"existing data");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_at_each_verification_directory_level_is_refused() {
        use std::os::unix::fs::symlink;

        let outside = TestRoot::new();
        for relative in [
            "target",
            "target/capture-verification",
            "target/capture-verification/ui-screens",
        ] {
            let root = TestRoot::new();
            let link = root.path().join(relative);
            fs::create_dir_all(link.parent().unwrap()).unwrap();
            symlink(outside.path(), &link).unwrap();
            let result = new_run_directory(root.path(), Target::Screens).unwrap_err();
            assert_eq!(result.kind(), io::ErrorKind::InvalidInput, "{relative}");
            assert!(fs::symlink_metadata(link).unwrap().is_symlink(), "{relative}");
        }
        assert_eq!(outside.names(), [] as [String; 0]);
    }

    #[test]
    fn all_requested_cases_must_pass_once_and_only_exact_names_are_included() {
        let root = TestRoot::new();
        let proof = start(
            &root,
            Target::Screens,
            &["outer", "outer_640", "look_outer"],
            &["--verify", "outer", "look_outer"],
        );
        assert!(proof.includes("outer"));
        assert!(proof.includes("look_outer"));
        assert!(!proof.includes("outer_640"));
        assert!(!proof.includes("out"));
        proof.passed("look_outer").unwrap();
        proof.passed("outer").unwrap();
        proof.finish().unwrap();
        assert_eq!(
            proof.finish().unwrap_err(),
            "capture verification already finished"
        );
        assert_eq!(
            proof.passed("outer").unwrap_err(),
            "capture verification already finished"
        );
    }

    #[test]
    fn a_skipped_or_missing_case_has_no_success_receipt() {
        let root = TestRoot::new();
        let proof = start(
            &root,
            Target::Videos,
            &["video:one", "video:two"],
            &["--verify", "video:one", "video:two"],
        );
        proof.passed("video:one").unwrap();
        assert_eq!(
            proof.finish().unwrap_err(),
            "capture verification has no pass receipt for video:two"
        );
    }

    #[test]
    fn duplicate_or_unrequested_receipts_poison_the_run_even_if_the_error_is_ignored() {
        let root = TestRoot::new();
        for (other, problem) in [
            ("outer", "capture verification received outer twice"),
            ("outer_640", "capture verification received an unrequested case"),
            ("out", "capture verification received an unrequested case"),
        ] {
            let proof = start(
                &root,
                Target::Screens,
                &["outer", "outer_640"],
                &["--verify", "outer"],
            );
            proof.passed("outer").unwrap();
            assert_eq!(proof.passed(other).unwrap_err(), problem);
            assert_eq!(
                proof.finish().unwrap_err(),
                "capture verification has invalid case receipts"
            );
        }
    }
}

