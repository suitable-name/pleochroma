use super::*;
use crate::test_support::TempDir;
use zeroize::Zeroizing;

fn bundle(tag: &str) -> ClaimedBundle {
    ClaimedBundle {
        ca_pem: format!("ca {tag}"),
        client_cert_pem: format!("cert {tag}"),
        client_key_pem: Zeroizing::new(format!("key {tag}")),
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    found.sort();
    found
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap()
}

const CRASH_CHILD: &str = "PLEOCHROMA_TEST_BUNDLE_CRASH_CHILD";
const CRASH_TEST: &str = "the_bundle_lock_excludes_another_process_and_releases_on_holder_death";
const FIXTURE_LABEL: &str = "bundle-holder-death";
const FIXTURE_MARKER: &str = "bundle-test-handoff";
const STAGED: &str = "bundle recovery test: interrupted layout ready";

fn read_crash_fixture(input: &mut impl io::BufRead) -> std::path::PathBuf {
    let mut path = String::new();
    let mut proof = String::new();
    input.read_line(&mut path).expect("read the fixture path");
    input
        .read_line(&mut proof)
        .expect("read the one-off handshake");
    let supplied = Path::new(path.trim_end_matches(['\r', '\n']));
    assert!(
        supplied.is_absolute(),
        "the test needs its own absolute fixture path"
    );
    let leaf = supplied
        .file_name()
        .and_then(|name| name.to_str())
        .expect("fixture name");
    assert!(leaf.starts_with(&format!("pleochroma-worker-test-{FIXTURE_LABEL}-")));
    assert_eq!(
        proof.trim_end_matches(['\r', '\n']),
        leaf,
        "the one-off handshake must match"
    );

    let temp_probe = TempDir::new("bundle-holder-temp-base");
    let temp_root = fs::canonicalize(temp_probe.path().parent().expect("system temp root"))
        .expect("resolve the test's temp root");
    let base = fs::canonicalize(supplied).expect("resolve the parent's fixture");
    assert_eq!(
        base,
        temp_root.join(leaf),
        "the fixture must be directly under the system temp root"
    );
    let marker = base.join(FIXTURE_MARKER);
    assert!(
        checked_lock_entry(&marker, fs::Metadata::is_file)
            .expect("marker metadata")
            .is_some()
    );
    assert_eq!(fs::read_to_string(marker).expect("fixture marker"), leaf);
    assert!(
        checked_lock_entry(&base.join("state"), fs::Metadata::is_dir)
            .expect("state metadata")
            .is_some()
    );
    base
}

fn bundle_lock_child() {
    use std::io::{BufRead, Write};

    let mut input = io::stdin().lock();
    let base = read_crash_fixture(&mut input);
    let folder = base.join("certs");
    assert!(
        checked_lock_entry(&folder, fs::Metadata::is_dir)
            .expect("fixture metadata")
            .is_some()
    );
    let _access =
        BundleAccess::acquire_in(&base.join("state"), &folder).expect("hold the bundle lock");
    assert_eq!(
        names(&folder),
        ["ca.pem", "client.key", "client.pem", "notes.txt"]
    );
    for (name, contents) in [
        (pki::CA_CERT_FILE, "ca old"),
        (pki::CLIENT_CERT_FILE, "cert old"),
        (pki::CLIENT_KEY_FILE, "key old"),
        ("notes.txt", "mine"),
    ] {
        assert!(
            checked_lock_entry(&folder.join(name), fs::Metadata::is_file)
                .expect("fixture file metadata")
                .is_some()
        );
        let synthetic = read(&folder, name) == contents;
        assert!(
            synthetic,
            "the crash fixture has unexpected contents at {name}"
        );
    }
    stage_interrupted_bundle(&folder);
    println!("{STAGED}");
    io::stdout().flush().expect("signal the parent");
    input
        .read_line(&mut String::new())
        .expect("wait for the parent");
}

fn stage_interrupted_bundle(folder: &Path) {
    let undecided = folder.join(".pleochroma-bundle.new");
    let ready = folder.join(".pleochroma-bundle.ready");
    let old = folder.join(".pleochroma-bundle.old");
    fs::create_dir(&undecided).expect("create the undecided stage");
    fs::create_dir(&old).expect("create the backup stage");
    for (name, text) in [
        (pki::CA_CERT_FILE, "ca new"),
        (pki::CLIENT_CERT_FILE, "cert new"),
        (pki::CLIENT_KEY_FILE, "key new"),
    ] {
        fs::write(undecided.join(name), text).expect("stage a bundle member");
    }
    fs::rename(undecided, &ready).expect("decide the new bundle");
    for name in [pki::CLIENT_CERT_FILE, pki::CLIENT_KEY_FILE] {
        fs::rename(folder.join(name), old.join(name)).expect("back up the old bundle member");
    }
    let name = pki::CLIENT_CERT_FILE;
    fs::rename(ready.join(name), folder.join(name)).expect("place only the first member");
}

struct Holder(std::process::Child);

impl Drop for Holder {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start_holder(base: &Path) -> Holder {
    use crate::blocks::thread_start::spawn_named;
    use std::{
        io::{BufRead, BufReader, Write},
        process::{Command, Stdio},
        sync::mpsc,
        time::Duration,
    };

    let (_, module) = module_path!()
        .split_once("::")
        .expect("the module follows the crate");
    let test = format!("{module}::{CRASH_TEST}");
    let proof = base
        .file_name()
        .and_then(|name| name.to_str())
        .expect("fixture name");
    fs::write(base.join(FIXTURE_MARKER), proof).expect("mark the parent's isolated fixture");
    let mut holder = Holder(
        Command::new(std::env::current_exe().expect("this test executable"))
            .args([&test, "--exact", "--nocapture", "--test-threads=1"])
            .env(CRASH_CHILD, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start the bundle holder"),
    );
    let input = holder.0.stdin.as_mut().expect("child stdin");
    writeln!(input, "{}\n{proof}", base.display()).expect("send only the test fixture");
    input.flush().expect("deliver the handshake");
    let output = holder.0.stdout.take().expect("child stdout");
    let (send, ready) = mpsc::channel();
    let reader = spawn_named("bundle-holder-handshake", move || {
        let staged = BufReader::new(output)
            .lines()
            .map_while(Result::ok)
            .any(|line| line.contains(STAGED));
        let _ = send.send(staged);
    })
    .expect("start the bundle holder handshake reader");
    assert!(
        ready
            .recv_timeout(Duration::from_secs(30))
            .expect("the child signals readiness")
    );
    reader.join().expect("join the bundle holder handshake reader");
    holder
}

#[test]
fn the_bundle_lock_excludes_another_process_and_releases_on_holder_death() {
    if std::env::var_os(CRASH_CHILD).as_deref() == Some(std::ffi::OsStr::new("1")) {
        bundle_lock_child();
        return;
    }
    let base = TempDir::new(FIXTURE_LABEL);
    let folder = base.join("certs");
    let data = base.join("state");
    let access = BundleAccess::acquire_in(&data, &folder).expect("prepare the first bundle");
    access
        .put_with(&bundle("old"), |path, text| {
            fs::write(path, text).map_err(|error| error.to_string())
        })
        .expect("publish the first bundle");
    drop(access);
    fs::write(folder.join("notes.txt"), "mine").expect("write an unrelated entry");

    let mut holder = start_holder(base.path());
    let observer = open_bundle_lock(&data).expect("open the same lock from another process");
    assert!(matches!(
        observer.try_lock(),
        Err(fs::TryLockError::WouldBlock)
    ));
    assert!(
        !folder.join(pki::CLIENT_KEY_FILE).exists(),
        "the live stage stays unfinished"
    );
    holder
        .0
        .kill()
        .expect("kill the holder before it can drop its lock");
    assert!(!holder.0.wait().expect("reap the holder").success());
    drop(holder);
    observer
        .try_lock()
        .expect("the kernel released the lock on exit");
    drop(observer);

    let access = BundleAccess::acquire_in(&data, &folder).expect("the successor takes the lock");
    access
        .recover()
        .expect("finish the interrupted publication");
    assert_eq!(
        names(&folder),
        ["ca.pem", "client.key", "client.pem", "notes.txt"]
    );
    assert_eq!(read(&folder, pki::CA_CERT_FILE), "ca new");
    assert_eq!(read(&folder, pki::CLIENT_CERT_FILE), "cert new");
    assert_eq!(read(&folder, pki::CLIENT_KEY_FILE), "key new");
    assert_eq!(read(&folder, "notes.txt"), "mine");
    assert_eq!(names(&data.join(LOCK_DIRECTORY)), ["worker-bundles.lock"]);
}

#[test]
fn an_existing_directory_at_the_lock_file_is_refused_without_changes() {
    let base = TempDir::new("bundle-lock-collision");
    drop(open_bundle_lock(base.path()).expect("make the private lock directory"));
    let lock = base.join(LOCK_DIRECTORY).join("worker-bundles.lock");
    fs::remove_file(&lock).expect("remove the closed fixture lock");
    fs::create_dir(&lock).expect("occupy the lock with an unrelated directory");
    fs::write(lock.join("keep.txt"), "keep").expect("write a sentinel");
    let folder = base.join("certs");
    assert!(BundleAccess::acquire_in(base.path(), &folder).is_err());
    assert_eq!(read(&lock, "keep.txt"), "keep");
    assert!(!folder.exists());
}

#[cfg(unix)]
#[test]
fn a_link_at_the_lock_file_is_refused_without_opening_its_target() {
    use std::os::unix::fs::symlink;

    let base = TempDir::new("bundle-lock-link");
    drop(open_bundle_lock(base.path()).expect("make the private lock directory"));
    let lock = base.join(LOCK_DIRECTORY).join("worker-bundles.lock");
    fs::remove_file(&lock).expect("remove the closed fixture lock");
    let sentinel = base.join("keep.txt");
    fs::write(&sentinel, "keep").expect("write a sentinel");
    symlink(&sentinel, &lock).expect("occupy the lock with a link");
    let folder = base.join("certs");
    assert!(BundleAccess::acquire_in(base.path(), &folder).is_err());
    assert_eq!(fs::read_link(lock).expect("the link survives"), sentinel);
    assert_eq!(read(base.path(), "keep.txt"), "keep");
    assert!(!folder.exists());
}

#[test]
fn the_application_lock_directory_is_not_a_certificate_destination() {
    let base = TempDir::new("bundle-lock-location");
    let folder = base.join(LOCK_DIRECTORY);
    assert!(BundleAccess::acquire_in(base.path(), &folder).is_err());
    assert!(!folder.exists());
}

#[test]
fn a_home_directory_can_hold_a_bundle_with_its_lock_in_nested_app_state() {
    let base = TempDir::new("bundle-home-destination");
    let home = base.create_dir("home");
    let destination = home.join(".");
    let data = home.join(".local/share/pleochroma");
    fs::create_dir_all(&data).expect("create the simulated application data");
    fs::write(home.join("notes.txt"), "mine").expect("write an unrelated home file");
    fs::write(data.join("state.txt"), "existing app state").expect("write unrelated state");

    let access = BundleAccess::acquire_in(&data, &destination).expect("the home folder is usable");
    access
        .put_with(&bundle("home"), pleochroma_net::tls::write_private_key_pem)
        .expect("publish directly into the home folder");
    drop(access);

    assert_eq!(
        names(&home),
        [".local", "ca.pem", "client.key", "client.pem", "notes.txt"]
    );
    assert_eq!(read(&home, pki::CA_CERT_FILE), "ca home");
    assert_eq!(read(&home, pki::CLIENT_CERT_FILE), "cert home");
    assert_eq!(read(&home, pki::CLIENT_KEY_FILE), "key home");
    assert_eq!(read(&home, "notes.txt"), "mine");
    assert_eq!(read(&data, "state.txt"), "existing app state");
    assert_eq!(names(&data), [LOCK_DIRECTORY, "state.txt"]);
    assert_eq!(names(&data.join(LOCK_DIRECTORY)), ["worker-bundles.lock"]);
}

#[cfg(unix)]
#[test]
fn aliases_of_the_private_lock_directory_are_refused_before_and_after_creation() {
    use std::os::unix::fs::symlink;

    let base = TempDir::new("bundle-lock-location-alias");
    let data = base.create_dir("state");
    let alias = base.join("state-alias");
    symlink(&data, &alias).expect("create an alias of application state");
    let lock_dir = data.join(LOCK_DIRECTORY);
    let pending_output = alias.join(LOCK_DIRECTORY);
    assert!(BundleAccess::acquire_in(&data, &pending_output).is_err());
    let direct_alias = base.join("lock-alias");
    symlink(&lock_dir, &direct_alias).expect("link directly to the not-yet-created lock directory");
    assert!(BundleAccess::acquire_in(&data, &direct_alias).is_err());
    assert!(!lock_dir.exists());

    drop(open_bundle_lock(&data).expect("create the dedicated lock directory"));
    assert!(BundleAccess::acquire_in(&data, &direct_alias).is_err());
    assert_eq!(names(&lock_dir), ["worker-bundles.lock"]);
}

#[test]
fn a_failing_key_write_leaves_the_old_bundle_and_no_staging_folder() {
    let base = TempDir::new("bundle-fails-late");
    let out = base.path().join("certs");
    write_bundle(&out, &bundle("old")).unwrap();

    let error = write_bundle_with(&out, &bundle("new"), |_, _| {
        Err("the key file could not be written".to_string())
    })
    .unwrap_err()
    .to_string();

    assert!(
        error.contains("the key file could not be written"),
        "{error}"
    );
    assert_eq!(read(&out, pki::CA_CERT_FILE), "ca old");
    assert_eq!(read(&out, pki::CLIENT_CERT_FILE), "cert old");
    assert_eq!(read(&out, pki::CLIENT_KEY_FILE), "key old");
    assert_eq!(
        names(base.path()),
        vec!["certs"],
        "no staging folder is left"
    );
}

#[test]
fn a_failing_first_write_into_a_new_folder_leaves_nothing_behind() {
    let base = TempDir::new("bundle-fails-fresh");
    let out = base.path().join("certs");
    write_bundle_with(&out, &bundle("new"), |_, _| Err("refused".to_string())).unwrap_err();
    assert_eq!(names(base.path()), Vec::<String>::new());
}

#[test]
fn a_bundle_is_written_without_copying_what_lies_beside_it() {
    use std::time::{Duration, UNIX_EPOCH};

    let base = TempDir::new("bundle-keeps-neighbors");
    let certs = base.create_dir("certs");
    let notes = certs.join("notes.txt");
    fs::write(&notes, "mine").expect("write unrelated file");
    let modified = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    fs::File::options()
        .write(true)
        .open(&notes)
        .expect("open unrelated file")
        .set_modified(modified)
        .expect("backdate unrelated file");
    write_bundle(&certs, &bundle("new")).expect("write the bundle");
    assert_eq!(
        fs::metadata(&notes)
            .expect("notes metadata")
            .modified()
            .expect("notes time"),
        modified
    );

    write_bundle(&certs.join(".."), &bundle("up")).expect("write into a path ending in ..");
    assert_eq!(read(base.path(), pki::CA_CERT_FILE), "ca up");
    assert_eq!(
        names(&certs),
        ["ca.pem", "client.key", "client.pem", "notes.txt"]
    );
    assert_eq!(read(&certs, "notes.txt"), "mine");
    assert_eq!(read(&certs, pki::CA_CERT_FILE), "ca new");
    assert_eq!(read(&certs, pki::CLIENT_CERT_FILE), "cert new");
    assert_eq!(read(&certs, pki::CLIENT_KEY_FILE), "key new");
    let error = write_bundle(&notes.join("below-a-file"), &bundle("blocked"))
        .expect_err("a file cannot contain a certificate");
    assert!(
        error.starts_with("could not write the bundle to "),
        "{error}"
    );

    let missing = base.join("missing");
    recover_bundle(&missing);
    assert!(!missing.exists());

    let ready = certs.join(".pleochroma-bundle.ready");
    let old = certs.join(".pleochroma-bundle.old");
    fs::create_dir(&ready).expect("create decided staging folder");
    fs::create_dir(&old).expect("create folder for replaced files");
    for name in [pki::CLIENT_CERT_FILE, pki::CLIENT_KEY_FILE] {
        fs::rename(certs.join(name), old.join(name)).expect("move aside the old file");
    }
    fs::write(certs.join(pki::CLIENT_CERT_FILE), "cert recovered").expect("first file placed");
    fs::write(ready.join(pki::CLIENT_KEY_FILE), "key recovered").expect("second file waiting");
    fs::write(ready.join(pki::CA_CERT_FILE), "ca recovered").expect("third file waiting");

    recover_bundle(&certs);
    assert_eq!(
        names(&certs),
        ["ca.pem", "client.key", "client.pem", "notes.txt"]
    );
    assert_eq!(read(&certs, pki::CA_CERT_FILE), "ca recovered");
    assert_eq!(read(&certs, pki::CLIENT_CERT_FILE), "cert recovered");
    assert_eq!(read(&certs, pki::CLIENT_KEY_FILE), "key recovered");
    assert_eq!(read(&certs, "notes.txt"), "mine");
}

// Fails when the try leaves a folder or a staging folder behind, or makes the folder asked
// about.
#[test]
fn a_folder_is_tested_without_leaving_a_trace() {
    type KeyWriter = fn(&Path) -> Result<(), String>;
    let real: KeyWriter = |key| pleochroma_net::tls::write_private_key_pem(key, "");
    let refused: KeyWriter = |_| Err("icacls is missing".to_owned());
    let base = TempDir::new("bundle-folder-check");
    let blocker = base.join("blocker");
    fs::write(&blocker, "a file").expect("blocker");
    let rows = [
        (base.path().to_path_buf(), real, true),
        (base.join("a/b/c"), real, true),
        (blocker.join("certs"), real, false),
        (base.path().to_path_buf(), refused, false),
    ];
    for (folder, write_key, fits) in rows {
        let before = names(base.path());
        let answer = check_bundle_folder_with(&folder, write_key);
        assert_eq!(answer.is_ok(), fits, "{}: {answer:?}", folder.display());
        assert_eq!(names(base.path()), before, "{}", folder.display());
    }
    assert_eq!(
        check_bundle_folder_with(base.path(), refused),
        Err("icacls is missing".to_owned())
    );
    assert_eq!(check_bundle_folder(base.path()), Ok(()));
}

#[test]
fn the_key_probe_cleans_an_interrupted_write_in_a_child_of_the_existing_ancestor() {
    let base = TempDir::new("bundle-probe-interrupted");
    let existing = base.create_dir("existing");
    fs::write(existing.join("notes.txt"), "mine").expect("write unrelated content");
    let missing = existing.join("missing");
    let requested = missing.join("certs");
    let mut staged = None;

    let result = check_bundle_folder_with(&requested, |key| {
        assert_eq!(
            key.file_name().and_then(std::ffi::OsStr::to_str),
            Some(pki::CLIENT_KEY_FILE)
        );
        let directory = key.parent().expect("the temporary child directory");
        assert!(directory.is_dir());
        assert_eq!(directory.parent(), Some(existing.as_path()));
        assert_ne!(directory, requested.as_path());
        assert!(!missing.exists());
        let partial = key.with_extension("key.tmp");
        fs::write(&partial, "partial synthetic key").expect("leave an interrupted key write");
        staged = Some((directory.to_path_buf(), partial));
        Err("key write interrupted".to_owned())
    });

    assert_eq!(result, Err("key write interrupted".to_owned()));
    let (directory, partial) = staged.expect("the key writer ran");
    assert!(!partial.exists());
    assert!(!directory.exists());
    assert!(!missing.exists());
    assert_eq!(names(&existing), ["notes.txt"]);
    assert_eq!(read(&existing, "notes.txt"), "mine");
}

#[test]
fn occupied_bundle_paths_are_refused_before_the_key_is_probed() {
    let base = TempDir::new("bundle-preflight-collisions");
    for (index, (name, directory)) in [
        (pki::CA_CERT_FILE, true),
        (pki::CLIENT_CERT_FILE, true),
        (pki::CLIENT_KEY_FILE, true),
        (".pleochroma-bundle.new", false),
        (".pleochroma-bundle.ready", false),
        (".pleochroma-bundle.old", false),
    ]
    .into_iter()
    .enumerate()
    {
        let folder = base.create_dir(format!("blocked-{index}"));
        let blocked = folder.join(name);
        let kept = if directory {
            fs::create_dir(&blocked).expect("occupy a bundle member");
            blocked.join("notes.txt")
        } else {
            blocked
        };
        fs::write(&kept, "keep").expect("write the user's data");
        let refusal =
            check_bundle_folder_with(&folder, |_| panic!("a collision needs no key probe"))
                .expect_err("an occupied bundle path is refused");
        assert!(refusal.contains(name), "{refusal}");
        assert_eq!(names(&folder), [name]);
        assert_eq!(
            fs::read_to_string(&kept).expect("read preserved data"),
            "keep"
        );
    }
}

#[test]
fn an_existing_bundle_and_its_neighbors_survive_the_preflight() {
    let base = TempDir::new("bundle-preflight-existing");
    let out = base.join("certs");
    write_bundle(&out, &bundle("old")).expect("write the old bundle");
    fs::write(out.join("notes.txt"), "mine").expect("write an unrelated file");
    fs::create_dir(out.join("more")).expect("write an unrelated directory");
    fs::write(out.join("more").join("inner.txt"), "inner").expect("write a nested file");

    check_bundle_folder(&out).expect("the existing bundle can be replaced");
    assert_eq!(
        names(&out),
        ["ca.pem", "client.key", "client.pem", "more", "notes.txt"]
    );
    assert_eq!(read(&out, pki::CA_CERT_FILE), "ca old");
    assert_eq!(read(&out, pki::CLIENT_CERT_FILE), "cert old");
    assert_eq!(read(&out, pki::CLIENT_KEY_FILE), "key old");
    assert_eq!(read(&out, "notes.txt"), "mine");
    assert_eq!(read(&out.join("more"), "inner.txt"), "inner");
    assert_eq!(names(base.path()), ["certs"]);
}

#[test]
fn a_new_bundle_replaces_the_old_one_and_keeps_other_files() {
    let base = TempDir::new("bundle-replaces");
    let out = base.path().join("certs");
    write_bundle(&out, &bundle("old")).unwrap();
    fs::write(out.join("notes.txt"), "mine").unwrap();
    fs::create_dir(out.join("more")).unwrap();
    fs::write(out.join("more").join("inner.txt"), "inner").unwrap();

    write_bundle(&out, &bundle("new")).unwrap();

    assert_eq!(read(&out, pki::CA_CERT_FILE), "ca new");
    assert_eq!(read(&out, pki::CLIENT_CERT_FILE), "cert new");
    assert_eq!(read(&out, pki::CLIENT_KEY_FILE), "key new");
    assert_eq!(read(&out, "notes.txt"), "mine");
    assert_eq!(read(&out.join("more"), "inner.txt"), "inner");
    assert_eq!(names(base.path()), vec!["certs"]);
}
