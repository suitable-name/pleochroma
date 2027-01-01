//! The one value read straight from the file, before any check of the settings.

use super::{DEFAULT_PATH_CACHE_DISK_LIMIT_GB, peek_path_cache_disk_limit_gb_at};

#[test]
fn the_disk_limit_read_from_the_file_is_limited() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let path = folder.path().join("settings.toml");
    for (written, read) in [
        (0_u64, 1),
        (1, 1),
        (100_000, 100_000),
        (100_001, 100_000),
        (4_000_000_000, 100_000),
        (5_000_000_000, DEFAULT_PATH_CACHE_DISK_LIMIT_GB),
    ] {
        let text = format!("[settings]\npath_cache_disk_limit_gb = {written}\n");
        std::fs::write(&path, text).expect("the file is written");
        assert_eq!(peek_path_cache_disk_limit_gb_at(&path), read, "{written}");
    }
}
