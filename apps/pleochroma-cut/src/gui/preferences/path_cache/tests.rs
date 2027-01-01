use super::*;
use crate::{gui::preferences::tests::install_scratch_persister, settings::model::SettingsFile};
use pleochroma_cut_ui_units::on_ui_thread;
use std::cell::{Cell, RefCell};

/// The sentence for a text that names no limit.
const NOT_A_LIMIT: &str =
    "Enter the disk limit as a whole number of gigabytes, from 1 to 100000.";

/// The text and error flag of the line under the path cache buttons.
fn status(ui: &MainWindow) -> (String, bool) {
    let prefs = ui.global::<PreferencesModel>();
    (
        prefs.get_path_cache_status().to_string(),
        prefs.get_path_cache_status_is_error(),
    )
}

/// The text of the disk limit field.
fn limit_text(ui: &MainWindow) -> String {
    ui.global::<PreferencesModel>()
        .get_path_cache_limit_text()
        .to_string()
}

fn remove_scratch(path: &Path) {
    let _ = std::fs::remove_dir_all(path.parent().expect("a parent directory"));
}

#[test]
fn the_cache_folder_is_made_or_its_refusal_is_told() {
    let root = tempfile::tempdir().expect("folder");
    let new = root.path().join("new").join("cache");
    assert_eq!(made_cache_folder(&new), Ok(new.clone()));
    assert!(new.is_dir());
    assert_eq!(made_cache_folder(&new), Ok(new.clone()));

    let file = root.path().join("file");
    std::fs::write(&file, b"x").expect("a file");
    let problem = made_cache_folder(&file.join("below")).expect_err("a folder below a file");
    assert!(
        problem.text.starts_with("Could not create "),
        "{}",
        problem.text
    );
}

#[test]
fn the_path_cache_viewport_switch_is_off_by_default_saved_and_applied() {
    let (persister, path) = install_scratch_persister("path-cache-viewport");
    let ctx = Mutex::new(RenderContext::default());
    assert!(
        !persister
            .snapshot()
            .settings
            .viewport_flags
            .path_cache_viewport
    );
    assert!(!RenderContext::lock(&ctx).options.path_cache_viewport);

    RenderContext::lock(&ctx).dirty = false;
    apply_path_cache_viewport(&ctx, &persister, true);
    assert!(
        persister
            .snapshot()
            .settings
            .viewport_flags
            .path_cache_viewport
    );
    let guard = RenderContext::lock(&ctx);
    let (applied, dirty) = (guard.options.path_cache_viewport, guard.dirty);
    drop(guard);
    assert!(applied);
    assert!(dirty, "a real change restarts the picture");

    // Setting it to what it already is restarts nothing.
    RenderContext::lock(&ctx).dirty = false;
    apply_path_cache_viewport(&ctx, &persister, true);
    assert!(!RenderContext::lock(&ctx).dirty);

    persister.flush();
    let text = std::fs::read_to_string(&path).expect("flush wrote the file");
    assert!(text.contains("path_cache_viewport = true"), "{text}");
    remove_scratch(&path);
}

#[test]
fn the_instant_lighting_switch_is_off_by_default_saved_and_applied() {
    let (persister, path) = install_scratch_persister("instant-lighting");
    let ctx = Mutex::new(RenderContext::default());
    assert!(
        !persister
            .snapshot()
            .settings
            .viewport_flags
            .instant_lighting
    );
    assert!(!RenderContext::lock(&ctx).options.instant_lighting);

    RenderContext::lock(&ctx).dirty = false;
    apply_instant_lighting(&ctx, &persister, true);
    assert!(
        persister
            .snapshot()
            .settings
            .viewport_flags
            .instant_lighting
    );
    let guard = RenderContext::lock(&ctx);
    let (applied, dirty) = (guard.options.instant_lighting, guard.dirty);
    drop(guard);
    assert!(applied);
    assert!(dirty, "a real change restarts the picture");

    // Setting it to what it already is restarts nothing.
    RenderContext::lock(&ctx).dirty = false;
    apply_instant_lighting(&ctx, &persister, true);
    assert!(!RenderContext::lock(&ctx).dirty);

    persister.flush();
    let text = std::fs::read_to_string(&path).expect("flush wrote the file");
    assert!(text.contains("instant_lighting = true"), "{text}");
    remove_scratch(&path);
}

#[test]
fn a_settings_file_without_the_instant_lighting_key_loads_it_off() {
    let old: SettingsFile = toml::from_str("[settings]\nlarge_handles = true\n")
        .expect("an older settings file parses");
    assert!(!old.settings.viewport_flags.instant_lighting);
    assert!(!AppSettings::default().viewport_flags.instant_lighting);
    let on: SettingsFile = toml::from_str("[settings]\ninstant_lighting = true\n")
        .expect("a file with the key parses");
    assert!(on.settings.viewport_flags.instant_lighting);
}

#[test]
fn the_path_cache_disk_limit_defaults_to_fifty_and_is_saved_within_its_range() {
    // An older settings file has no key: 50 GB. A file with the key keeps it.
    let old: SettingsFile = toml::from_str("[settings]\nlarge_handles = true\n")
        .expect("an older settings file parses");
    assert_eq!(old.settings.path_cache_disk_limit_gb, 50);
    assert_eq!(AppSettings::default().path_cache_disk_limit_gb, 50);
    assert!(!old.settings.viewport_flags.path_cache_viewport);
    let kept: SettingsFile =
        toml::from_str("[settings]\npath_cache_disk_limit_gb = 120\npath_cache_viewport = true\n")
            .expect("a file with the keys parses");
    assert_eq!(kept.settings.path_cache_disk_limit_gb, 120);
    assert!(kept.settings.viewport_flags.path_cache_viewport);

    let (persister, path) = install_scratch_persister("path-cache-limit");
    assert_eq!(save_path_cache_limit(&persister, 200), 200);
    assert_eq!(persister.snapshot().settings.path_cache_disk_limit_gb, 200);
    assert_eq!(save_path_cache_limit(&persister, 0), 1, "never below 1 GB");
    assert_eq!(
        save_path_cache_limit(&persister, u32::MAX),
        100_000,
        "never above the field's range"
    );
    persister.flush();
    let text = std::fs::read_to_string(&path).expect("flush wrote the file");
    assert!(text.contains("path_cache_disk_limit_gb = 100000"), "{text}");
    remove_scratch(&path);
    assert_eq!(disk_limit_bytes(50), 50_000_000_000);

    on_ui_thread(|| {
        let ui = MainWindow::new().expect("a window");
        for (saved, shown) in [(1, "1"), (120, "120"), (100_000, "100000")] {
            let settings = AppSettings {
                path_cache_disk_limit_gb: saved,
                ..AppSettings::default()
            };
            seed_path_cache(&ui, &settings);
            assert_eq!(limit_text(&ui), shown, "{saved}");
        }
    });
}

/// A scratch folder under the system temp folder, removed when dropped.
struct ScratchRoot(std::path::PathBuf);

impl ScratchRoot {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "pleochroma-cut-path-cache-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch directory");
        Self(dir)
    }

    /// A folder named like a cache key (32 lowercase hex digits) holding `bytes` bytes.
    fn add_cache(&self, digit: char, bytes: usize) -> String {
        let name = digit.to_string().repeat(32);
        let dir = self.0.join(&name);
        std::fs::create_dir_all(&dir).expect("cache folder");
        std::fs::write(dir.join("chunk.bin"), vec![0_u8; bytes]).expect("cache file");
        name
    }

    /// A cache folder written through the library: finished, or unfinished and stamped now
    /// (the cache of a running render). Returns its folder name.
    fn add_written_cache(&self, byte: u8, finished: bool) -> String {
        use pleochroma::renderer::{
            accel::CacheCompression,
            path_cache::{
                BuildSettings, CacheKey, CacheKeyInputs, CacheMeta, KeyFolder, persist::unix_now,
            },
        };

        let key = CacheKey::from_bytes([byte; 16]);
        let now = unix_now();
        let material = pleochroma::optics::materials::GemMaterial::diamond();
        let camera = pleochroma::optics::raytracer::Camera::new(0.35, 0.28, 5.0, 18.0)
            .expect("a fixed pose is valid");
        let settings = BuildSettings {
            tile: 8,
            k0: 1,
            k_max: 1,
            ..BuildSettings::default()
        };
        let inputs = CacheKeyInputs {
            planes: &[],
            facet_finishes: &[],
            material: &material,
            camera: &camera,
            width: 8,
            height: 8,
            max_bounces: 8,
            settings: &settings,
            optics_tables: pleochroma::optics::tables::OpticsTables::Off,
        };
        let mut meta = CacheMeta::describe(&inputs, &key, CacheCompression::None, now);
        meta.plane_count = 6;
        meta.material = "test".to_owned();
        let mut folder = KeyFolder::create(&self.0, &key, meta).expect("creates the cache");
        if finished {
            folder.finish(10).expect("finishes the cache");
        }
        key.to_string()
    }
}

impl Drop for ScratchRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Clear Path Cache runs `lru::clear`; a folder being written and foreign entries stay.
#[test]
fn the_clear_button_clears_through_the_library_and_spares_what_is_not_a_finished_cache() {
    let root = ScratchRoot::new("button");
    let first = root.add_written_cache(0xaa, true);
    let second = root.add_written_cache(0xbb, true);
    let writing = root.add_written_cache(0xcc, false);
    std::fs::create_dir_all(root.0.join("notes")).expect("foreign folder");
    std::fs::write(root.0.join("loose.txt"), "keep me").expect("foreign file");

    assert_eq!(
        clear_path_cache_status(&root.0),
        Ok("Cleared 2 path caches.".to_owned())
    );
    assert!(!root.0.join(first).exists());
    assert!(!root.0.join(second).exists());
    assert!(root.0.join(writing).is_dir(), "a cache being written stays");
    assert!(root.0.join("notes").is_dir());
    assert!(root.0.join("loose.txt").is_file());
    assert_eq!(
        clear_path_cache_status(&root.0),
        Ok("There was no path cache to clear.".to_owned())
    );
    let one = root.add_written_cache(0xdd, true);
    assert_eq!(
        clear_path_cache_status(&root.0),
        Ok("Cleared 1 path cache.".to_owned())
    );
    assert!(!root.0.join(one).exists());
}

#[test]
fn a_path_cache_failure_is_an_error_and_a_clear_is_not() {
    let root = ScratchRoot::new("clear");
    let first = root.add_written_cache(0xaa, true);
    let second = root.add_written_cache(0xbb, true);
    std::fs::create_dir_all(root.0.join("notes")).expect("foreign folder");
    std::fs::write(root.0.join("loose.txt"), "keep me").expect("foreign file");

    assert_eq!(
        clear_path_cache_status(&root.0),
        Ok("Cleared 2 path caches.".to_owned())
    );
    assert!(!root.0.join(first).exists());
    assert!(!root.0.join(second).exists());
    assert!(
        root.0.join("notes").is_dir(),
        "a folder that is no cache stays"
    );
    assert!(
        root.0.join("loose.txt").is_file(),
        "a file that is no cache stays"
    );
    assert!(root.0.is_dir(), "the cache folder itself stays");

    assert_eq!(
        clear_path_cache_status(&root.0),
        Ok("There was no path cache to clear.".to_owned())
    );
    let one = root.add_written_cache(0xcc, true);
    assert_eq!(
        clear_path_cache_status(&root.0),
        Ok("Cleared 1 path cache.".to_owned())
    );
    assert!(!root.0.join(one).exists());
    // A folder that was never created has nothing to clear.
    assert_eq!(
        clear_path_cache_status(&root.0.join("not-there")),
        Ok("There was no path cache to clear.".to_owned())
    );
    // A path that is a file cannot be listed.
    let failed = clear_path_cache_status(&root.0.join("loose.txt"));
    assert!(
        matches!(&failed, Err(text) if text.starts_with("The path cache could not be cleared: ")),
        "{failed:?}"
    );

    assert_eq!(limit_failure_status(&Ok(3)), None);
    assert_eq!(
        limit_failure_status(&Err("disk full".to_owned())),
        Some("The path cache limit could not be applied: disk full".to_owned())
    );
}

#[test]
fn the_disk_limit_leaves_caches_under_it_alone_and_a_missing_folder_is_fine() {
    let root = ScratchRoot::new("limit");
    let kept = root.add_cache('d', 10);
    // 1 GB is the lowest limit; a cache of ten bytes stays.
    assert_eq!(enforce_path_cache_limit(1, &root.0), Ok(0));
    assert!(root.0.join(kept).is_dir());
    // A folder that does not exist has nothing to delete either.
    assert_eq!(
        enforce_path_cache_limit(1, &root.0.join("not-there")),
        Ok(0)
    );
}

/// A limit that could not be applied reaches the status line; a success posts nothing.
#[test]
fn a_failed_disk_limit_is_posted_and_a_success_is_not() {
    assert_eq!(limit_failure_status(&Ok(0)), None);
    assert_eq!(limit_failure_status(&Ok(3)), None);
    assert_eq!(
        limit_failure_status(&Err("disk full".to_owned())),
        Some("The path cache limit could not be applied: disk full".to_owned())
    );
}

#[test]
fn a_limit_nobody_can_apply_is_told_in_the_dialog() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("a window");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let (store, path) = install_scratch_persister("path-cache-refused");
        // Armed before the setup: without the refusal this test would work on the real folder.
        let fault = crate::harness_support::refuse_next_thread("path-cache-maintenance");
        setup_path_cache_callbacks(&ui, &ctx, &store);
        assert!(fault.reached(), "the maintenance thread was never started");

        let prefs = ui.global::<PreferencesModel>();
        prefs.set_path_cache_limit_text("60".into());
        prefs.invoke_path_cache_limit_entered();
        assert_eq!(status(&ui), (LIMIT_NOT_APPLIED.to_owned(), true));
        assert_eq!(store.snapshot().settings.path_cache_disk_limit_gb, 60);

        prefs.invoke_clear_path_cache();
        assert_eq!(status(&ui), (CLEAR_NOT_DONE.to_owned(), true));
        remove_scratch(&path);
    });
}

#[test]
fn a_status_carries_its_kind() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("a window");
        show_status(&ui, Err("a".into()));
        assert_eq!(status(&ui), ("a".to_owned(), true));
        show_status(&ui, Ok("b".into()));
        assert_eq!(status(&ui), ("b".to_owned(), false));
    });
}

#[test]
fn a_limit_is_a_whole_number_in_its_range() {
    for (text, limit) in [("1", 1), ("120", 120), (" 50 ", 50), ("100000", 100_000)] {
        assert_eq!(parse_limit(text), Ok(limit), "{text:?}");
    }
    let sentence = format!(
        "Enter the disk limit as a whole number of gigabytes, from \
         {MIN_PATH_CACHE_DISK_LIMIT_GB} to {MAX_PATH_CACHE_DISK_LIMIT_GB}."
    );
    assert_eq!(sentence, NOT_A_LIMIT);
    for text in [
        "",
        "0",
        "-5",
        "1.5",
        "1,5",
        "abc",
        "100001",
        "99999999999",
    ] {
        assert_eq!(parse_limit(text), Err(sentence.clone()), "{text:?}");
    }
}

#[test]
fn what_an_entered_limit_means() {
    let refused = |put_back| LimitStep::Refused {
        why: NOT_A_LIMIT.to_owned(),
        put_back,
    };
    for (text, dialog_open, expected) in [
        ("50", true, LimitStep::Same),
        (" 050 ", false, LimitStep::Same),
        ("120", true, LimitStep::Apply(120)),
        ("abc", true, refused(false)),
        ("abc", false, refused(true)),
    ] {
        assert_eq!(limit_step(text, 50, dialog_open), expected, "{text:?}");
    }
}

#[test]
fn an_entered_limit_is_saved_shown_and_applied_once() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("a window");
        // No worker is started: the real one deletes in the real cache folder.
        let (store, path) = install_scratch_persister("path-cache-enter");
        let submitted = RefCell::new(Vec::new());
        let accepts = Cell::new(true);
        let submit = |op| {
            submitted.borrow_mut().push(op);
            accepts.get()
        };
        let prefs = ui.global::<PreferencesModel>();
        prefs.set_dialog_open(true);
        let enter = |text: &str| {
            prefs.set_path_cache_limit_text(text.into());
            enter_limit(&ui, &store, submit);
            submitted.take()
        };
        let saved = || store.snapshot().settings.path_cache_disk_limit_gb;
        let none = (String::new(), false);

        assert_eq!(enter("120"), [CacheOp::Limit(120)]);
        assert_eq!((saved(), limit_text(&ui)), (120, "120".to_owned()));
        assert_eq!(status(&ui), none);

        assert_eq!(enter("120"), [] as [CacheOp; 0]);

        assert_eq!(enter("abc"), [] as [CacheOp; 0]);
        assert_eq!((saved(), limit_text(&ui)), (120, "abc".to_owned()));
        assert_eq!(status(&ui), (NOT_A_LIMIT.to_owned(), true));

        assert_eq!(enter(" 120 "), [] as [CacheOp; 0]);
        assert_eq!(limit_text(&ui), "120");
        assert_eq!(status(&ui), none);

        accepts.set(false);
        assert_eq!(enter("60"), [CacheOp::Limit(60)]);
        assert_eq!((saved(), limit_text(&ui)), (60, "60".to_owned()));
        assert_eq!(status(&ui), (LIMIT_NOT_APPLIED.to_owned(), true));

        accepts.set(true);
        assert_eq!(enter("70"), [CacheOp::Limit(70)]);
        assert_eq!(saved(), 70);
        assert_eq!(status(&ui), none);

        prefs.set_dialog_open(false);
        assert_eq!(enter("7x"), [] as [CacheOp; 0]);
        assert_eq!(limit_text(&ui), "70");
        assert_eq!(status(&ui), (NOT_A_LIMIT.to_owned(), true));

        show_status(&ui, Ok("Cleared 2 path caches.".into()));
        assert_eq!(enter("70"), [] as [CacheOp; 0]);
        assert_eq!(status(&ui), ("Cleared 2 path caches.".to_owned(), false));
        remove_scratch(&path);
    });
}
